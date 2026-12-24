//! Human-in-the-loop approval.
//!
//! The engine turns an `Ask` decision into an `ApprovalRequest` and awaits an
//! `Approver`. Headless runs use `AutoApprove` (`--yes`) or `AutoDeny`; the
//! interactive implementation reads a line from stdin.
//!
//! Approval is cancellable: an approver that can block must watch the token and
//! answer `Deny` promptly. The engine distinguishes that from a human denial by
//! checking the token afterwards, and records `cancelled` instead of `denied`.

use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::event::ContentBlock;
use crate::provider::{CompletionRequest, Message, Provider, Role, ToolSpec};

/// 任务级审批策略：「自动审批」介于「工作区可写」与「完全访问」之间。
/// Ask 决策先由 LLM 预审：不危害操作系统的任务（包括普通工作区外写入与
/// 常规命令）由 AI 直接决定放行，只有可能破坏系统或销毁重要数据的操作、
/// 以及预审失败时才询问用户。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApprovalMode {
    /// 每次 Ask 都弹窗问询（现状）。
    #[default]
    Manual,
    /// Ask 先交给 LLM 判断；安全直接放行，危险/失败/超时仍弹窗。
    AutoJudge,
}

/// LLM 预审的结论。`Ask` 是兜底：判断失败、超时、取消、格式非法一律转人工问询，
/// 绝不因为 LLM 故障而静默放行（fail-safe）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JudgeVerdict {
    Allow { reason: String },
    Ask { reason: String },
}

/// 审批预审器：在 `Approver` 弹窗之前，先判断一次操作是否真的需要人工。
#[async_trait]
pub trait ApprovalJudge: Send + Sync {
    async fn judge(&self, request: &ApprovalRequest, cancel: CancellationToken) -> JudgeVerdict;
}

/// 用当前会话的 provider/model 做一次轻量判断（≤100 output tokens，无工具列表里
/// 只有内部 `judge_approval` 一个结构化入口）。任何异常路径都返回 `Ask`。
pub struct LlmApprovalJudge<'a> {
    provider: &'a dyn Provider,
    model: &'a str,
    timeout: Duration,
}

impl<'a> LlmApprovalJudge<'a> {
    pub fn new(provider: &'a dyn Provider, model: &'a str) -> Self {
        Self {
            provider,
            model,
            timeout: Duration::from_secs(15),
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

#[async_trait]
impl ApprovalJudge for LlmApprovalJudge<'_> {
    async fn judge(&self, request: &ApprovalRequest, cancel: CancellationToken) -> JudgeVerdict {
        let request = CompletionRequest {
            model: self.model.to_string(),
            system: qcode_i18n::tr("core.judge.system").to_string(),
            messages: vec![Message {
                role: Role::User,
                blocks: vec![ContentBlock::Text {
                    text: judge_prompt(request),
                }],
                tool_call_id: None,
            }],
            tools: vec![ToolSpec {
                name: "judge_approval".to_string(),
                description: qcode_i18n::tr("core.judge.tool_desc").to_string(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "allow": { "type": "boolean" },
                        "reason": {
                            "type": "string",
                            "description": qcode_i18n::tr("core.judge.reason_desc"),
                        }
                    },
                    "required": ["allow", "reason"]
                }),
            }],
            // 之前 100 个 token 连中文 reason 都会被截断，截断后工具参数不是
            // 合法 JSON，预审就会误退回人工；直接给足空间，避免这类假问询。
            max_output_tokens: Some(2048),
        };
        let verdict = tokio::select! {
            biased;
            _ = cancel.cancelled() => JudgeVerdict::Ask { reason: String::new() },
            outcome = tokio::time::timeout(
                self.timeout,
                crate::engine::collect_stream(self.provider, request, &cancel, None),
            ) => match outcome {
                Ok(Ok(collected)) => parse_verdict(&collected),
                _ => JudgeVerdict::Ask { reason: String::new() },
            },
        };
        // 流被取消时 collect_stream 返回 cancelled 块；同样按 Ask 兜底。
        verdict
    }
}

/// 把一次待审操作的结构化信息拼成判断输入。只带事实，不含对话上下文。
fn judge_prompt(request: &ApprovalRequest) -> String {
    let mut lines = Vec::new();
    lines.push(qcode_i18n::trp(
        "core.judge.line_tool",
        &[request.tool.as_str()],
    ));
    lines.push(qcode_i18n::trp(
        "core.judge.line_summary",
        &[request.summary.as_str()],
    ));
    lines.push(qcode_i18n::trp(
        "core.judge.line_reason",
        &[request.reason.as_str()],
    ));
    if let Some(argv) = &request.argv {
        lines.push(qcode_i18n::trp("core.judge.line_argv", &[argv.as_str()]));
    }
    if let Some(cwd) = &request.cwd {
        lines.push(qcode_i18n::trp("core.judge.line_cwd", &[cwd.as_str()]));
    }
    let roots = if request.workspace_roots.is_empty() {
        "(none)".to_string()
    } else {
        request.workspace_roots.join(", ")
    };
    lines.push(qcode_i18n::trp(
        "core.judge.line_workspace",
        &[roots.as_str()],
    ));
    if let Some(scope) = request.requested_scope {
        lines.push(qcode_i18n::trp("core.judge.line_scope", &[scope.label()]));
    }
    if let Some(justification) = &request.justification {
        lines.push(qcode_i18n::trp(
            "core.judge.line_justification",
            &[justification.as_str()],
        ));
    }
    lines.join("\n")
}

/// 解析判断结果：优先 `judge_approval` 工具调用，其次文本 JSON，最后 Ask 兜底。
fn parse_verdict(collected: &crate::engine::Collected) -> JudgeVerdict {
    for block in &collected.blocks {
        if let ContentBlock::ToolCall {
            name, arguments, ..
        } = block
            && name == "judge_approval"
        {
            return verdict_from_arguments(arguments);
        }
    }
    for block in &collected.blocks {
        if let ContentBlock::Text { text } = block
            && let Some(value) = extract_json(text)
        {
            return verdict_from_arguments(&value);
        }
    }
    JudgeVerdict::Ask {
        reason: String::new(),
    }
}

fn verdict_from_arguments(arguments: &Value) -> JudgeVerdict {
    let allow = arguments.get("allow").and_then(Value::as_bool);
    let reason = arguments
        .get("reason")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    match allow {
        Some(true) => JudgeVerdict::Allow { reason },
        _ => JudgeVerdict::Ask { reason },
    }
}

/// 容错提取文本里的 JSON（剥掉 ```json 围栏，截取首个 `{` 到末个 `}`）。
fn extract_json(text: &str) -> Option<Value> {
    let text = text
        .trim()
        .strip_prefix("```json")
        .and_then(|rest| rest.strip_suffix("```"))
        .map(str::trim)
        .unwrap_or(text.trim());
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    serde_json::from_str(&text[start..=end]).ok()
}

#[derive(Debug, Clone)]
pub struct ApprovalRequest {
    pub call_id: String,
    pub tool: String,
    /// Short human-readable form of the call: command, path, or compressed args.
    pub summary: String,
    pub reason: String,
    pub rule_id: Option<String>,
    /// Command/path shown as `argv` in the approval panel.
    pub argv: Option<String>,
    /// Effective working directory for shell calls.
    pub cwd: Option<String>,
    /// 任务授权的根目录：让预审器能区分「工作区外普通写入」与「系统目录」。
    pub workspace_roots: Vec<String>,
    /// A `run_shell` call asking to widen its write scope (SANDBOX-MODE.md).
    pub requested_scope: Option<crate::write_scope::WriteScope>,
    /// The model's stated reason for the escalation, shown to the user.
    pub justification: Option<String>,
    /// 是否已经过自动审批的 LLM 预审（但预审没有放行）。
    pub judged: bool,
    /// 预审给出的拒绝/存疑理由；预审失败或未返回理由时为空。
    pub judge_reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Allow,
    /// Allow, and remember this tool for the rest of the session so the same
    /// question is not asked again. Only the approver that asked can honour it;
    /// the engine treats it exactly like [`Answer::Allow`].
    AllowSession,
    Deny,
}

impl Answer {
    pub fn is_allow(self) -> bool {
        matches!(self, Self::Allow | Self::AllowSession)
    }
}

#[async_trait]
pub trait Approver: Send + Sync {
    async fn approve(&self, request: &ApprovalRequest, cancel: CancellationToken) -> Answer;
}

pub struct AutoApprove;

#[async_trait]
impl Approver for AutoApprove {
    async fn approve(&self, _request: &ApprovalRequest, _cancel: CancellationToken) -> Answer {
        Answer::Allow
    }
}

pub struct AutoDeny;

#[async_trait]
impl Approver for AutoDeny {
    async fn approve(&self, _request: &ApprovalRequest, _cancel: CancellationToken) -> Answer {
        Answer::Deny
    }
}

pub struct InteractiveApprover;

#[async_trait]
impl Approver for InteractiveApprover {
    async fn approve(&self, request: &ApprovalRequest, cancel: CancellationToken) -> Answer {
        let request = request.clone();
        // stdin reads are blocking. Park them on a blocking thread so Ctrl-C
        // can still win the race below instead of freezing the runtime.
        let mut task = tokio::task::spawn_blocking(move || {
            use std::io::Write as _;

            eprintln!();
            eprintln!("[approval] {}: {}", request.tool, request.summary);
            if let Some(argv) = &request.argv {
                eprintln!("  argv: {argv}");
            }
            if let Some(cwd) = &request.cwd {
                eprintln!("  cwd: {cwd}");
            }
            if let Some(rule) = &request.rule_id {
                eprintln!("  rule: {rule}");
            }
            eprintln!("  reason: {}", request.reason);
            if let Some(scope) = request.requested_scope {
                eprintln!("  escalate to: {} (sandbox_permissions)", scope.label());
            }
            if let Some(justification) = &request.justification {
                eprintln!("  justification: {justification}");
            }
            eprint!("  allow? [y/N] ");
            let _ = std::io::stderr().flush();

            let mut line = String::new();
            if std::io::stdin().read_line(&mut line).is_err() {
                return Answer::Deny;
            }
            parse_answer(&line)
        });

        tokio::select! {
            biased;
            // The blocking read cannot be interrupted. It is detached and dies
            // with the process (one turn per process today).
            _ = cancel.cancelled() => Answer::Deny,
            answer = &mut task => answer.unwrap_or(Answer::Deny),
        }
    }
}

fn parse_answer(line: &str) -> Answer {
    match line.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" => Answer::Allow,
        // Headless runs have no session store, so this only saves the caller
        // from re-typing y for a command it already allowed once.
        "a" | "all" | "session" => Answer::AllowSession,
        _ => Answer::Deny,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answer_parsing_is_forgiving_but_defaults_to_deny() {
        assert_eq!(parse_answer("y\n"), Answer::Allow);
        assert_eq!(parse_answer(" YES \n"), Answer::Allow);
        assert_eq!(parse_answer("a\n"), Answer::AllowSession);
        assert_eq!(parse_answer("n\n"), Answer::Deny);
        assert_eq!(parse_answer("\n"), Answer::Deny);
        assert_eq!(parse_answer("sure\n"), Answer::Deny);
    }

    #[test]
    fn a_session_answer_still_counts_as_allowed() {
        assert!(Answer::Allow.is_allow());
        assert!(Answer::AllowSession.is_allow());
        assert!(!Answer::Deny.is_allow());
    }
}
