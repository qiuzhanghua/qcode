use super::*;
use crate::approval::ApprovalJudge;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;

/// Adjacent calls of the same parallel kind in one provider batch run together:
/// reads with reads, and file writes (`write_file`, `edit_file`, `apply_patch`)
/// with file writes. Writes take per-file locks inside the tools, so only
/// writes to different files overlap and same-file writes stay in provider
/// order. Shell, MCP and other calls keep their original position and run
/// alone, so a read never jumps over a write that could change what it sees.
pub(crate) const MAX_PARALLEL_TOOL_CALLS: usize = 10;

/// Consecutive one-call read rounds before the engine nudges the model to
/// batch independent lookups.
pub(crate) const SINGLE_READ_HINT_ROUNDS: u32 = 3;

/// Ephemeral hint appended after the tool results of a batch; it is context
/// only and never enters the event log.
pub(crate) const BATCH_HINT: &str = "Hint: independent reads and searches can be issued \
together in one round so they run in parallel.";

/// A whole-tree pre-image running on the blocking pool. It is started before a
/// batch executes and awaited only when `run_shell` is about to start, so
/// read-only calls in the same batch overlap with the walk.
pub(crate) struct ShellSnapshot {
    handle: Option<tokio::task::JoinHandle<std::io::Result<crate::snapshot::TreeReport>>>,
}

impl ShellSnapshot {
    pub(crate) fn start(
        snapshots: crate::snapshot::SnapshotStore,
        session_id: String,
        turn: u32,
        root: std::path::PathBuf,
    ) -> Self {
        let handle =
            tokio::task::spawn_blocking(move || snapshots.snapshot_tree(&session_id, turn, &root));
        Self {
            handle: Some(handle),
        }
    }

    pub(crate) async fn wait(&mut self) {
        let Some(handle) = self.handle.take() else {
            return;
        };
        match handle.await {
            // The cap is per turn, so report it once. A turn that was already
            // full adds nothing: saying "hit its cap" there reads like a new
            // truncation and repeats forever on turns recorded before toolchain
            // caches were skipped.
            Ok(Ok(report)) if report.capped => {
                if report.added_bytes > 0 {
                    tracing::warn!(
                        files = report.files,
                        bytes = report.bytes,
                        "workspace snapshot hit its size cap; rollback may be partial"
                    );
                } else {
                    tracing::debug!(
                        files = report.files,
                        bytes = report.bytes,
                        "workspace snapshot for this turn is already at its size cap; nothing added"
                    );
                }
            }
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                tracing::warn!(%error, "cannot snapshot the workspace before run_shell")
            }
            Err(error) => tracing::warn!(%error, "workspace snapshot task failed"),
        }
    }
}

/// Counts consecutive rounds that issue a single read-only call. Fires at most
/// once per turn so the hint never turns into noise.
#[derive(Default)]
pub(crate) struct BatchHints {
    single_read_rounds: u32,
    fired: bool,
}

impl BatchHints {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Observes one planned round; returns true when the hint should be added.
    pub(crate) fn observe(&mut self, planned: &[PlannedCall]) -> bool {
        let single_read = planned.len() == 1
            && planned[0].class == Some(ApprovalClass::Read)
            && planned[0].terminal.is_none();
        if !single_read {
            self.single_read_rounds = 0;
            return false;
        }
        self.single_read_rounds += 1;
        if self.single_read_rounds >= SINGLE_READ_HINT_ROUNDS && !self.fired {
            self.single_read_rounds = 0;
            self.fired = true;
            return true;
        }
        false
    }
}

/// How one executed call ended, as far as the progress tracker is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolOutcomeKind {
    /// The call did useful work.
    Ok,
    /// A search tool completed and found nothing.
    NoMatches,
    /// The call succeeded but produced empty output.
    Empty,
    /// The call errored, was denied, or was cancelled.
    Failed,
}

#[derive(Debug, Clone)]
pub(crate) struct ToolOutcome {
    pub tool: String,
    pub kind: ToolOutcomeKind,
}

pub(crate) struct PlannedCall {
    call: ToolCallBlock,
    class: Option<ApprovalClass>,
    tool: Option<Arc<dyn Tool>>,
    /// 审批通过后仅对本次调用生效的额外权限（越界写 / shell 提权）。
    grant: ApprovalGrant,
    /// A result that was decided before execution: unknown tool, denied, or
    /// cancelled while waiting for approval.
    terminal: Option<ToolOutput>,
}

impl PlannedCall {
    fn terminal(call: ToolCallBlock, class: Option<ApprovalClass>, output: ToolOutput) -> Self {
        Self {
            call,
            class,
            tool: None,
            grant: ApprovalGrant::default(),
            terminal: Some(output),
        }
    }
}

/// Which neighbouring calls may overlap in one provider batch.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ParallelKind {
    /// Read-only calls (`ApprovalClass::Read`, except `run_shell`).
    Read,
    /// Single- or multi-file writes. The tools themselves take per-file locks,
    /// so writes to the same file serialize while different files overlap.
    FileWrite,
}

/// `None` means the call cannot join a parallel run: its result was already
/// decided, or it is a serial tool that keeps its position alone.
fn parallel_kind(planned: &PlannedCall) -> Option<ParallelKind> {
    if planned.terminal.is_some() {
        return None;
    }
    // `run_shell` 永远不进并行批：整树预映像还没落盘时它不能开跑，而等它的
    // `snapshot.wait()` 在串行路径上。名字为准（引擎对快照的承诺本来就是按
    // 名字下的），所以哪怕某个工具把自己声明成 `Read`，也不会绕过。
    if planned.class == Some(ApprovalClass::Read) && planned.call.name != "run_shell" {
        return Some(ParallelKind::Read);
    }
    if matches!(
        planned.class,
        Some(ApprovalClass::WriteInside | ApprovalClass::WriteOutside)
    ) && matches!(
        planned.call.name.as_str(),
        "write_file" | "edit_file" | "apply_patch"
    ) {
        return Some(ParallelKind::FileWrite);
    }
    None
}

/// Run one contiguous run of same-kind calls concurrently. Results come back
/// keyed by slot so the caller can restore provider order; the cap bounds how
/// many tool bodies are in flight at once.
async fn run_parallel(
    tool_context: &ToolContext,
    planned: &[PlannedCall],
    slots: std::ops::Range<usize>,
) -> Vec<(usize, ToolOutput)> {
    futures_util::stream::iter(slots.map(|slot| {
        let tool = planned[slot]
            .tool
            .as_ref()
            .expect("parallel call has a tool")
            .clone();
        let arguments = planned[slot].call.arguments.clone();
        let call_id = planned[slot].call.call_id.clone();
        let context = tool_context.clone();
        let grant = planned[slot].grant;
        async move {
            let call_context = context.with_call_id(&call_id).with_grant(grant);
            let output = match tool.execute(&call_context, arguments).await {
                Ok(output) => output,
                Err(err) => ToolOutput::error(err.to_string()),
            };
            (slot, output)
        }
    }))
    .buffer_unordered(MAX_PARALLEL_TOOL_CALLS)
    .collect()
    .await
}

/// Plan, execute and log one batch of tool calls.
///
/// Planning appends `tool_call` and approval events in provider order. Only
/// then are tools executed, so every call has exactly one result and the
/// results are written in that same order even when reads run concurrently.
/// Returns `true` in the first slot when the turn has to end as cancelled,
/// plus one outcome per call for the progress tracker.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_calls<F>(
    ctx: &TurnContext<'_>,
    tool_context: &ToolContext,
    writer: &mut SessionWriter<'_>,
    calls: Vec<ToolCallBlock>,
    messages: &mut Vec<Message>,
    todos: &mut Option<Vec<TodoItem>>,
    total_usage: &mut Usage,
    total_cost: &mut f64,
    batch_hints: &mut BatchHints,
    mut shell_snapshot: Option<ShellSnapshot>,
    on_event: &mut F,
) -> Result<(bool, Vec<ToolOutcome>), EngineError>
where
    F: FnMut(&Event),
{
    let mut planned = Vec::with_capacity(calls.len());
    for call in calls {
        planned.push(plan_call(ctx, tool_context, writer, call, on_event).await?);
    }
    let emit_batch_hint = batch_hints.observe(&planned);

    let mut outputs: Vec<Option<ToolOutput>> = planned.iter().map(|_| None).collect();
    let mut halted = false;
    let mut index = 0;
    // SPEC §4.9: parallel calls only when the provider advertises them.
    let parallel_tools = ctx.provider.capabilities().parallel_tools;

    while index < planned.len() {
        if halted || tool_context.cancel.is_cancelled() {
            // Keep the one-call-one-result invariant even when the run is
            // going away; replay and resume depend on it.
            outputs[index] = Some(ToolOutput::cancelled(
                qcode_i18n::tr("tool.cancelled").to_string(),
            ));
            halted = true;
            index += 1;
            continue;
        }

        if let Some(output) = planned[index].terminal.take() {
            if output.status == ToolStatus::Cancelled {
                halted = true;
            }
            outputs[index] = Some(output);
            index += 1;
            continue;
        }

        if parallel_tools && let Some(kind) = parallel_kind(&planned[index]) {
            let start = index;
            while index < planned.len() && parallel_kind(&planned[index]) == Some(kind) {
                index += 1;
            }

            let results = run_parallel(tool_context, &planned, start..index).await;
            for (slot, output) in results {
                if output.status == ToolStatus::Cancelled {
                    halted = true;
                }
                outputs[slot] = Some(output);
            }
            if tool_context.cancel.is_cancelled() {
                halted = true;
            }
            continue;
        }

        // `run_shell` can write anywhere, so it starts only once the whole-tree
        // pre-image is on disk; read-only calls ahead of it already ran while
        // the snapshot was still in progress.
        if planned[index].call.name == "run_shell"
            && let Some(snapshot) = shell_snapshot.as_mut()
        {
            snapshot.wait().await;
        }

        let tool = planned[index]
            .tool
            .as_ref()
            .expect("planned call has a tool")
            .clone();
        let call_context = tool_context
            .clone()
            .with_call_id(&planned[index].call.call_id)
            .with_grant(planned[index].grant);
        let output = match tool
            .execute(&call_context, planned[index].call.arguments.clone())
            .await
        {
            Ok(output) => output,
            Err(err) => ToolOutput::error(err.to_string()),
        };
        if output.status == ToolStatus::Cancelled || tool_context.cancel.is_cancelled() {
            halted = true;
        }
        outputs[index] = Some(output);
        index += 1;
    }

    let mut finished = false;
    let mut outcomes = Vec::with_capacity(planned.len());
    // Pictures a tool read (ADR-0081) go in a user message, but only after
    // *every* tool message of this batch: the provider requires the assistant's
    // `tool_calls` to be answered by consecutive tool messages, so pushing the
    // picture next to its own result would split the batch and make the next
    // request invalid. Collected here, appended after the loop.
    let mut image_messages: Vec<Vec<ContentBlock>> = Vec::new();
    for (index, planned) in planned.into_iter().enumerate() {
        let output = outputs[index].take().expect("every call has a result");
        let kind = if output.status != ToolStatus::Ok {
            ToolOutcomeKind::Failed
        } else if output.metadata.no_matches {
            ToolOutcomeKind::NoMatches
        } else if output.output.trim().is_empty() {
            ToolOutcomeKind::Empty
        } else {
            ToolOutcomeKind::Ok
        };
        outcomes.push(ToolOutcome {
            tool: planned.call.name.clone(),
            kind,
        });
        // A tool may have done work on the engine's behalf (a sub-agent).
        // Fold its usage/cost into the parent turn before the output moves.
        total_usage.merge(&output.usage);
        *total_cost += output.cost_usd;
        // `todo_write` is session state: keep the in-memory copy in sync so the
        // next request's system prompt sees the list. The tool result remains
        // the audit trail and the replay source (`todo::current`).
        if output.status == ToolStatus::Ok
            && planned.call.name == "todo_write"
            && let Ok(items) = todo::from_arguments(&planned.call.arguments)
        {
            *todos = (!items.is_empty()).then_some(items);
        }
        append_result(writer, &planned.call.call_id, &output, on_event)?;
        if output.status == ToolStatus::Cancelled {
            finished = true;
        }
        if finished {
            continue;
        }
        messages.push(Message {
            role: Role::Tool,
            blocks: vec![ContentBlock::Text {
                text: output.output,
            }],
            tool_call_id: Some(planned.call.call_id),
        });
        // The pictures this call produced cannot ride on the tool message: a
        // tool-role message may only carry text in every wire format we speak
        // (ADR-0081). Built from the bytes in hand rather than read back from
        // the store — the blobs were just written.
        if !output.images.is_empty() {
            let images = output
                .images
                .iter()
                .map(|image| {
                    (
                        image.mime_type.clone(),
                        BASE64.encode(&image.data),
                        image.label.clone(),
                    )
                })
                .collect();
            if let Some(blocks) = super::history::image_followup(images) {
                image_messages.push(blocks);
            }
        }
    }

    // The batch is fully answered; only now may the pictures follow it. A
    // cancelled run ends the turn right here, so its pictures are moot.
    if !finished {
        // Only after every tool message: a user message between tool results
        // would split the batch and make the next request invalid.
        if emit_batch_hint {
            messages.push(Message {
                role: Role::User,
                blocks: vec![ContentBlock::Text {
                    text: BATCH_HINT.to_string(),
                }],
                tool_call_id: None,
            });
        }
        for blocks in image_messages {
            messages.push(Message {
                role: Role::User,
                blocks,
                tool_call_id: None,
            });
        }
    }

    Ok((finished, outcomes))
}

pub(crate) async fn plan_call<F>(
    ctx: &TurnContext<'_>,
    tool_context: &ToolContext,
    writer: &mut SessionWriter<'_>,
    call: ToolCallBlock,
    on_event: &mut F,
) -> Result<PlannedCall, EngineError>
where
    F: FnMut(&Event),
{
    writer.append(
        EventKind::ToolCall(ToolCall {
            call_id: call.call_id.clone(),
            name: call.name.clone(),
            arguments: call.arguments.clone(),
        }),
        on_event,
    )?;

    if tool_context.cancel.is_cancelled() {
        return Ok(PlannedCall::terminal(
            call,
            None,
            ToolOutput::cancelled(qcode_i18n::tr("tool.cancelled").to_string()),
        ));
    }

    // 模型给的参数不是合法 JSON（`StreamEvent::ToolCallMalformed` 记下来的占位
    // 参数）。这不是「这一轮失败」：回一条工具错误，模型看到后照着自己的错误
    // 重发 —— 跟「未知工具」同一条路。审批与执行都不做：一份连语法都解析不出来
    // 的参数无从判断它要干什么。
    if let Some(detail) = call
        .arguments
        .get(super::stream::MALFORMED_ARGUMENTS_KEY)
        .and_then(Value::as_str)
        .map(str::to_string)
    {
        return Ok(PlannedCall::terminal(
            call,
            None,
            ToolOutput::error(qcode_i18n::trp(
                "tool.err.malformed_arguments",
                &[detail.as_str()],
            )),
        ));
    }

    let Some(tool) = ctx.tools.get(&call.name) else {
        // "unknown tool" and "that tool was dropped between turns" are
        // different problems with different fixes, and the model can only pick
        // the right one if it is told which happened (ADR-0067 §5).
        let message = match ctx.tools.retired_reason(&call.name) {
            Some(reason) => format!("tool no longer available: {reason}"),
            None => format!("unknown tool: {}", call.name),
        };
        return Ok(PlannedCall::terminal(
            call,
            None,
            ToolOutput::error(message),
        ));
    };

    let class = tool.approval(tool_context, &call.arguments);
    let decision = ctx.policy.evaluate(&call.name, class, &call.arguments);
    let reason = decision.reason.clone();
    let rule_id = decision.rule_id.clone();

    let mut allowed = decision.action == Action::Allow;
    let mut aborted = false;
    let mut human_approved = false;
    // An escalation request carries its scope and the model's reason
    // (SANDBOX-MODE.md); the prompt shows both, and an allowed request becomes
    // a one-shot grant for this call.
    let requested_scope = (class == ApprovalClass::Escalation)
        .then(|| {
            call.arguments
                .get("sandbox_permissions")
                .and_then(Value::as_str)
                .and_then(crate::write_scope::WriteScope::parse)
        })
        .flatten();
    let justification = (class == ApprovalClass::Escalation)
        .then(|| {
            call.arguments
                .get("justification")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .flatten();

    // 完全访问（FullAccess）：Ask 静默放行，不弹窗、也不做 LLM 预审。
    // `deny` 规则仍然优先——它走 `Action::Deny` 分支，到不了这里。
    if decision.action == Action::Ask && tool_context.preset.is_full_access() {
        allowed = true;
        writer.append(
            EventKind::AccessPresetAllowed(crate::event::AccessPresetAllowed {
                call_id: call.call_id.clone(),
                tool: call.name.clone(),
            }),
            on_event,
        )?;
    } else if decision.action == Action::Ask {
        let mut request = ApprovalRequest {
            call_id: call.call_id.clone(),
            tool: call.name.clone(),
            summary: summarize_call(&call.name, &call.arguments),
            reason: reason.clone(),
            rule_id: rule_id.clone(),
            argv: call
                .arguments
                .get("command")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| {
                    if call.name == "apply_patch" {
                        call.arguments
                            .get("diff")
                            .and_then(Value::as_str)
                            .map(|diff| {
                                let paths = patch_targets(diff);
                                if paths.is_empty() {
                                    "patch (no target paths)".to_string()
                                } else {
                                    format!("paths {}", paths.join(", "))
                                }
                            })
                    } else {
                        call.arguments
                            .get("path")
                            .and_then(Value::as_str)
                            .map(|path| format!("path {path}"))
                    }
                }),
            cwd: (call.name == "run_shell").then(|| {
                let Some(base) = tool_context.shell_cwd() else {
                    return String::from("(no root; nowhere to run)");
                };
                let cwd = call.arguments.get("cwd").and_then(Value::as_str);
                match cwd.filter(|cwd| !cwd.is_empty()) {
                    Some(cwd) if Path::new(cwd).is_absolute() => cwd.to_string(),
                    Some(cwd) => base.join(cwd).display().to_string(),
                    None => base.display().to_string(),
                }
            }),
            workspace_roots: tool_context
                .roots
                .iter()
                .map(|root| root.path.display().to_string())
                .collect(),
            requested_scope,
            justification,
            judged: false,
            judge_reason: None,
        };
        // 自动审批（AutoJudge）：Ask 先交给 LLM 判断，安全直接放行（写
        // `approval_auto_allowed` 事件供状态栏计数）；仅危害系统的操作、或
        // 判断失败/超时/取消才走人工问询。普通模式（Manual）保持现状。
        let judged = tool_context.approval_mode == crate::approval::ApprovalMode::AutoJudge;
        if judged {
            let judge = crate::approval::LlmApprovalJudge::new(ctx.provider, &tool_context.model);
            match judge.judge(&request, tool_context.cancel.clone()).await {
                crate::approval::JudgeVerdict::Allow { .. } => {
                    allowed = true;
                    writer.append(
                        EventKind::ApprovalAutoAllowed(crate::event::ApprovalAutoAllowed {
                            call_id: call.call_id.clone(),
                            tool: call.name.clone(),
                        }),
                        on_event,
                    )?;
                }
                crate::approval::JudgeVerdict::Ask {
                    reason: judge_reason,
                } => {
                    request.judged = true;
                    if !judge_reason.trim().is_empty() {
                        request.judge_reason = Some(judge_reason);
                    }
                    writer.append(
                        EventKind::ApprovalRequested(ApprovalRequested {
                            call_id: call.call_id.clone(),
                            rule_id: rule_id.clone(),
                            reason: reason.clone(),
                        }),
                        on_event,
                    )?;
                    let answer = ctx
                        .approver
                        .approve(&request, tool_context.cancel.clone())
                        .await;
                    allowed = answer.is_allow();
                    human_approved = allowed;
                    // A denial that raced with cancellation is not a user decision.
                    aborted = tool_context.cancel.is_cancelled();
                }
            }
        } else {
            writer.append(
                EventKind::ApprovalRequested(ApprovalRequested {
                    call_id: call.call_id.clone(),
                    rule_id: rule_id.clone(),
                    reason: reason.clone(),
                }),
                on_event,
            )?;
            let answer = ctx
                .approver
                .approve(&request, tool_context.cancel.clone())
                .await;
            allowed = answer.is_allow();
            human_approved = allowed;
            // A denial that raced with cancellation is not a user decision.
            aborted = tool_context.cancel.is_cancelled();
        }
    }

    // A matched rule carries its provenance; defaults are session-scoped.
    let scope = decision.scope.unwrap_or(Scope::Session);

    writer.append(
        EventKind::ApprovalDecided(ApprovalDecided {
            call_id: call.call_id.clone(),
            decision: if allowed {
                Decision::Allow
            } else {
                Decision::Deny
            },
            rule_id,
            scope,
        }),
        on_event,
    )?;

    if aborted {
        // The approver was still waiting when the run was cancelled.
        return Ok(PlannedCall::terminal(
            call,
            Some(class),
            ToolOutput::cancelled(qcode_i18n::tr("tool.cancelled").to_string()),
        ));
    }

    if !allowed {
        return Ok(PlannedCall::terminal(
            call,
            Some(class),
            ToolOutput::error(format!("denied: {reason}")),
        ));
    }

    // 审批通过后只给本次调用发一次性授权，不写回任务预设。
    let mut grant = ApprovalGrant::default();
    match class {
        ApprovalClass::WriteOutside => grant.allow_outside = true,
        ApprovalClass::Escalation => {
            if let Some(scope) = requested_scope
                && crate::write_scope::is_escalation(tool_context.preset.write_scope(), scope)
            {
                grant.shell_scope = Some(scope);
                if scope == crate::write_scope::WriteScope::FullAccess {
                    grant.allow_outside = true;
                }
            }
        }
        // AutoJudge 下被识别为危险的 shell 命令：AI 放行仍留在原沙箱，只有
        // 人工明确批准才授予本次 full_access，让批准后的命令真的能执行。
        ApprovalClass::Execute if call.name == "run_shell" && human_approved => {
            grant.allow_outside = true;
            grant.shell_scope = Some(crate::write_scope::WriteScope::FullAccess);
        }
        _ => {}
    }

    Ok(PlannedCall {
        call,
        class: Some(class),
        tool: Some(tool),
        grant,
        terminal: None,
    })
}

pub(crate) fn append_result<F>(
    writer: &mut SessionWriter<'_>,
    call_id: &str,
    output: &ToolOutput,
    on_event: &mut F,
) -> Result<(), StoreError>
where
    F: FnMut(&Event),
{
    let mut metadata = output.metadata.clone();
    // Large outputs stay out of the transcript but remain readable on disk.
    if metadata.truncated
        && let Some(full) = &output.full_output
    {
        match writer
            .store
            .write_output(writer.session_id(), call_id, full)
        {
            Ok(path) => metadata.full_output_path = Some(path.display().to_string()),
            Err(err) => tracing::warn!(%err, call_id, "failed to persist full tool output"),
        }
    }

    // Pictures the tool handed back (ADR-0081): store the bytes, record a
    // reference. This is the same split a user attachment uses — the log never
    // carries image bytes (ADR-0061 §4) — and it is why `ToolImage` carries
    // bytes rather than a path: the tool does not know where the store is.
    let mut images = Vec::with_capacity(output.images.len());
    if !output.images.is_empty() {
        match qcode_attachments::AttachmentStore::open(writer.store.root()) {
            Ok(store) => {
                for image in &output.images {
                    let Some(mime) = qcode_attachments::ImageMime::from_mime_str(&image.mime_type)
                    else {
                        tracing::warn!(
                            call_id,
                            mime = %image.mime_type,
                            "tool returned an image in a format the store does not take"
                        );
                        continue;
                    };
                    let stored = store.put_image(qcode_attachments::NewImage {
                        bytes: &image.data,
                        mime,
                        name: Some(&image.label),
                    });
                    match stored {
                        Ok(reference) => images.push(reference),
                        Err(err) => {
                            tracing::warn!(%err, call_id, "failed to store a tool's image")
                        }
                    }
                }
            }
            Err(err) => tracing::warn!(%err, call_id, "failed to open the attachment store"),
        }
    }

    writer.append(
        EventKind::ToolResult(ToolResult {
            call_id: call_id.to_string(),
            status: output.status,
            output: output.output.clone(),
            metadata,
            diff: output.diff.clone(),
            images,
        }),
        on_event,
    )?;
    Ok(())
}

pub(crate) fn summarize_call(name: &str, args: &Value) -> String {
    let raw = match name {
        "run_shell" => args
            .get("command")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_string(),
        // 与 UI 侧同规则：任务描述单独收紧到提示性长度（见 ui-state 的
        // `SUBAGENT_TASK_CHARS`），审批弹窗不显示一大段任务文本。
        "subagent" => {
            const SUBAGENT_TASK_CHARS: usize = 48;
            let task = args
                .get("task")
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            let clipped = task.chars().take(SUBAGENT_TASK_CHARS).collect::<String>();
            if task.chars().count() > SUBAGENT_TASK_CHARS {
                format!("{clipped}…")
            } else {
                clipped
            }
        }
        "read_file" | "write_file" | "edit_file" | "list_dir" => args
            .get("path")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_string(),
        "apply_patch" => {
            let paths = args
                .get("diff")
                .and_then(Value::as_str)
                .map(patch_targets)
                .unwrap_or_default();
            if paths.is_empty() {
                args.to_string()
            } else {
                paths.join(", ")
            }
        }
        _ => args.to_string(),
    };

    if raw.chars().count() > 160 {
        format!("{}…", raw.chars().take(160).collect::<String>())
    } else {
        raw
    }
}

/// 从 unified diff 的 `---`/`+++` 头里提取目标路径，去重保序。
pub(crate) fn patch_targets(diff: &str) -> Vec<String> {
    let mut paths = Vec::new();
    for line in diff.lines() {
        let raw = line
            .strip_prefix("+++ ")
            .or_else(|| line.strip_prefix("--- "));
        let Some(raw) = raw else {
            continue;
        };
        let target = raw.split('\t').next().unwrap_or(raw).trim();
        if target.is_empty() || target == "/dev/null" {
            continue;
        }
        let target = target
            .strip_prefix("a/")
            .or_else(|| target.strip_prefix("b/"))
            .unwrap_or(target);
        if !paths.iter().any(|existing| existing == target) {
            paths.push(target.to_string());
        }
    }
    paths
}
