//! TUI state: a projection of the event log plus the composer.
//!
//! This module deliberately performs no terminal IO. `handle_action` returns a
//! `UiAction` for the caller to execute, which keeps the key map unit-testable
//! and lets the renderer be exercised with `TestBackend`.

pub mod composer;
pub mod markdown_text;
pub mod pause;
pub mod question_reply;
mod tool_diff;

use std::collections::HashSet;

pub use composer::{Composer, InputEvent};

use qcode_core::engine::Delta;
use qcode_core::event::{
    BudgetHint, ContentBlock, Continuation, Event, EventKind, PauseInfo, ToolDiff, ToolStatus,
    TurnStatus, Usage,
};
use qcode_core::todo::{self, TodoItem};
use time::{Duration, OffsetDateTime};

/// Rows moved by PageUp / PageDown. The UI clamps this to the transcript.
const SCROLL_STEP: usize = 10;

/// One visible item in the transcript.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// The user's question, with the pictures and files that came with it.
    User {
        text: String,
        /// Empty for a text-only message.
        images: Vec<ImageBlock>,
        /// Attached files, shown by name and size (ADR-0061 §7).
        files: Vec<FileBlock>,
        /// Set when this message is a scheduled-task delivery (ADR-0059), so
        /// the UI can render it as a distinct card instead of a typed message.
        scheduled: Option<qcode_core::schedule::ScheduledMessage>,
        /// Set when this message is a late answer to a timed-out `ask_user`
        /// call (event schema v9). The raw `text` still carries the payload
        /// JSON, so an old log replays unchanged; the renderer parses it into
        /// question/answer pairs instead of showing the JSON verbatim.
        question_reply: Option<qcode_core::question::QuestionReply>,
    },
    Assistant(String),
    Tool(Box<ToolEntry>),
    /// Progress from a child agent: text, notices and a nested tool row.
    /// `group` is the child session id, shared with its parent `subagent` row.
    Subagent {
        text: String,
        group: String,
    },
    /// The session todo list as returned by `todo_write`. Rendered inline so
    /// every update stays visible in the transcript.
    Todo(Vec<TodoItem>),
    Notice(String),
    /// A skill body loaded through the `/skills <name>` debug command.
    Skill(String),
    /// Model reasoning. Kept separate from the final answer.
    Reasoning(ReasoningEntry),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImageBlock {
    /// Attachment id: 64 lowercase hex characters.
    pub id: String,
    pub mime: String,
    pub width: u32,
    pub height: u32,
    /// File name, or "pasted image" for the clipboard.
    pub label: String,
}

/// One file attached to the user's message: enough to name it in the
/// transcript. The bytes live in the attachment store, addressed by `id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileBlock {
    /// Attachment id: 64 lowercase hex characters.
    pub id: String,
    pub name: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReasoningEntry {
    pub text: String,
    pub started_at: OffsetDateTime,
    pub elapsed: Option<Duration>,
}

/// One step (one model call) of a turn: the process blocks it owns, grouped
/// for step-wise folding in the transcript.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub step: u32,
    /// Process block indices (into `App.blocks`) belonging to this step.
    pub blocks: Vec<usize>,
    /// Timestamp of the first process event of this step (thinking/tool start).
    pub started_at: Option<OffsetDateTime>,
    /// Timestamp of the last process event of this step (tool result / text).
    pub ended_at: Option<OffsetDateTime>,
}

/// The engine is retrying a provider call that failed before the first token.
/// Transient state driven by `Delta::Retry`; cleared by `Delta::RetryCleared`
/// (the retried call's first output) or when the turn closes.
#[derive(Debug, Clone, PartialEq)]
pub struct RetryInfo {
    /// The attempt that just failed (1-based).
    pub attempt: u32,
    /// Total attempts before giving up.
    pub max_attempts: u32,
    /// When the next attempt starts; the renderer counts down to it.
    pub deadline: OffsetDateTime,
}

/// One user turn: its input, process rows and final answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    /// Stable id derived from the `turn_started` event sequence.
    pub id: u64,
    pub number: u32,
    pub started_at: OffsetDateTime,
    pub ended_at: Option<OffsetDateTime>,
    pub status: Option<TurnStatus>,
    /// Block index of the user message (or activated-skill row).
    pub input_block: Option<usize>,
    /// Block indices for reasoning/tool/notice/subagent/todo rows.
    pub process: Vec<usize>,
    /// Process blocks grouped by `Event::step`; a supplemental view for
    /// step-wise folding. Empty for logs written before schema v14.
    pub steps: Vec<Step>,
    /// Final assistant answer blocks, in order. A running turn can settle
    /// several assistant messages (text between tool batches), so there may
    /// be more than one; the transcript renders every one linearly.
    pub answer_blocks: Vec<usize>,
    pub usage: Usage,
    pub cost_usd: f64,
    /// Set when this turn stopped on a budget: what ran out and the hand-off.
    pub pause: Option<PauseInfo>,
    /// Set when the user continued a paused turn: this turn is a continuation,
    /// not something the user typed.
    pub continuation: Option<Continuation>,
    /// 用户在该轮运行中推送了新消息（steer）：引擎在下一步边界把新消息拆成
    /// 新的 turn，旧轮此后不再产生过程/答案，视为变相停止。UI 据此立刻把
    /// 旧轮封口并宏观折叠，状态行显示「已接收用户新消息」。仅前端投影使用，
    /// 不写进日志——重放时同样由 `starts_segment` 的用户消息推导出来。
    pub superseded: bool,
}

impl Turn {
    pub fn duration(&self) -> Option<Duration> {
        self.ended_at
            .map(|ended| (ended - self.started_at).max(Duration::ZERO))
    }

    pub fn running(&self) -> bool {
        self.status.is_none() && self.ended_at.is_none()
    }
}

/// Read-only skill metadata handed to the UI for `/skills`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillView {
    pub name: String,
    pub source: String,
    pub description: String,
    pub dir: String,
    pub body: String,
    pub files: Vec<String>,
    pub files_truncated: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolEntry {
    pub call_id: String,
    pub name: String,
    pub summary: String,
    /// Kept so a successful `todo_write` result can be turned back into a
    /// todo block (and, on replay, so the state does not depend on tool output
    /// being re-parsed).
    pub arguments: serde_json::Value,
    /// `None` while the tool is still running.
    pub status: Option<ToolStatus>,
    pub output: String,
    pub expanded: bool,
    /// Where the content came from, when the tool loads third-party material
    /// (ADR-0108 §5). Copied from the result's `metadata.source`; `None` for
    /// every tool that loads nothing.
    pub source: Option<String>,
    /// When the call started, kept to show a duration once it finishes.
    pub started: OffsetDateTime,
    pub elapsed: Option<Duration>,
    /// True for a child agent's tool call (rendered nested).
    pub child: bool,
    /// Child session id for a nested tool row, or the linked child session for
    /// the parent `subagent` row.
    pub group: Option<String>,
    /// What this call changed on disk. Rebuilt from the arguments for logs
    /// written before schema v5.
    pub diff: Option<ToolDiff>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub provider: String,
    pub model: String,
    pub turn: u32,
    pub cost_usd: f64,
    pub running: bool,
    pub last: Option<TurnStatus>,
    /// Follow-up messages waiting for the running turn to end.
    pub queued: usize,
    /// Steering messages waiting for the next step boundary.
    pub steering: usize,
    /// Budget window of the running turn: 1 for the first run of a task, 2
    /// after one continue (ADR-0060 §2.11).
    pub window: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalPrompt {
    pub call_id: String,
    pub tool: String,
    pub summary: String,
    pub reason: String,
    pub rule: Option<String>,
    pub argv: Option<String>,
    pub cwd: Option<String>,
}

/// An `ask_user` question on screen (display only; the answer travels through
/// the frontend's own channel).
#[derive(Debug, Clone, PartialEq)]
pub struct QuestionPrompt {
    pub call_id: String,
    pub questions: Vec<qcode_core::question::QuestionItem>,
    pub intent: qcode_core::question::QuestionIntent,
    /// `None` = blocking, `-1` = wait forever, else seconds.
    pub timeout_secs: Option<i64>,
    /// 每题「其他」自由输入模式（仅展示）：TUI 前端在按键处理时同步进来，
    /// 渲染层据此显示输入中的缓冲内容。
    pub others: Vec<bool>,
    /// 每题「其他」模式下已输入的自由文本缓冲。
    pub customs: Vec<String>,
}

/// What the composer is doing right now (ADR-0042 §1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposerState {
    /// No turn running: typing and sending are free.
    Idle,
    /// A turn is running: sending queues a follow-up or steers.
    Running,
    /// A pending interaction owns the composer (approval, and later plan/question).
    Pending,
    /// The decision was submitted; the editor returns once the engine confirms.
    Restoring,
}

/// Frontend-neutral actions that are not text editing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppAction {
    Submit,
    Newline,
    /// Ctrl-C: cancel a running turn, quit on the second press.
    Interrupt,
    /// Esc: cancel a running turn, or reject a pending approval.
    Escape,
    Up,
    Down,
    PageUp,
    PageDown,
    /// Ctrl-S: steer the composer into the running turn.
    Steer,
    /// Ctrl-End: jump back to the live tail.
    ScrollToTail,
    /// Ctrl-O: expand or collapse the last tool block.
    ExpandLastTool,
    /// Ctrl-T: cycle the context meter between used/left/percent.
    CycleContext,
    /// Ctrl-B: fold or unfold the last child group.
    ToggleChildGroup,
    /// Ctrl-V: attach the clipboard image.
    PasteImage,
    /// Answer a pending approval: (allow, remember for the session).
    Approval(bool, bool),
}

/// What the event loop should do after a key press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    Submit(String),
    /// A follow-up sent while a turn was running: the frontend queues it.
    Queue(String),
    /// Steer input for the running turn's next step boundary.
    Steer(String),
    Approve {
        call_id: String,
        allow: bool,
        /// `a`: allow this tool for the rest of the session, no prompt again.
        session: bool,
    },
    Cancel,
    Quit,
    /// /checkpoint: list the recorded checkpoints for this session.
    Checkpoints,
    /// /rollback N: restore the workspace to the state before turn N.
    Rollback(u32),
    /// /queue: list the pending follow-ups.
    QueueList,
    /// /steer N: push queued message N into the running turn.
    QueueSteer(usize),
    /// /drop N: remove queued message N.
    QueueDrop(usize),
    /// /steering: list steering waiting for the next step boundary.
    SteeringList,
    /// /unsteer N: take steering item N back out of the running turn.
    SteeringUndo(usize),
    /// Ctrl-V: attach the image on the clipboard to the next message.
    PasteImage,
    /// /continue: pick a paused turn back up in a fresh budget window. The
    /// engine numbers the window from the log (ADR-0060 §2.11).
    Continue,
    /// `/daemon start|stop|status`：常驻驱动的启停与查询（ADR-0098 §6）。
    ///
    /// 只带**动词**，不带路径或结果：驱动状态是按数据目录与按用户两把锁的事，
    /// 由前端拿自己的 `data_dir` 去问 `qcode_core::daemon`。让这个 crate 知道
    /// 路径就等于让它变成半个 store 客户端。
    Daemon(DaemonVerb),
    /// /wrap: one more turn whose only job is the hand-off summary, so a paused
    /// task leaves a usable note even when the summary call ran out of budget.
    WrapUp,
}

/// `/daemon` 的三个动词，与 `qc daemon` 一一对应（ADR-0098 §6）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaemonVerb {
    Start,
    Stop,
    Status,
}

/// How the status bar renders context usage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ContextDisplay {
    /// Percent on narrow terminals, absolute tokens on wide ones.
    #[default]
    Auto,
    /// Always `ctx 42%`.
    Percent,
    /// Always `ctx 15.4k/128k`.
    Tokens,
}

impl ContextDisplay {
    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::Percent,
            Self::Percent => Self::Tokens,
            Self::Tokens => Self::Auto,
        }
    }
}

/// Namespaced id so a child call cannot update a parent tool row.
fn child_call_id(session: &str, call_id: &str) -> String {
    format!("{session}:{call_id}")
}

/// Last few characters of a session id, enough to tell child runs apart.
fn short_id(id: &str) -> String {
    let count = id.chars().count();
    if count <= 6 {
        return id.to_string();
    }
    let suffix: String = id.chars().skip(count - 6).collect();
    format!("…{suffix}")
}

/// One-line argument summary for the collapsed tool row.
/// User messages produced by `/<skill-name>` start with this marker; the UI
/// renders them as an activation notice instead of echoing the whole body.
fn activated_skill(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("[skill:")?;
    let end = rest.find(']')?;
    Some(&rest[..end])
}

/// 子代理任务描述在折叠行里的截断上限。任务描述是自然语言长句，其他
/// 工具的摘要（命令、路径）通常只有几十字符；同一 76 字符阈值下子代理
/// 几乎总是顶满，观感比其它工具长得多。这里单独收紧到提示性长度。
const SUBAGENT_TASK_CHARS: usize = 48;

pub fn summarize_call(name: &str, arguments: &serde_json::Value) -> String {
    let raw = match name {
        "run_shell" => arguments
            .get("command")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_string(),
        // 子代理的任务描述就是它的摘要；整个参数 JSON（含 max_turns 等）只会
        // 让折叠行显示一段不读的机器文本。
        "subagent" => {
            let task = arguments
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
        "read_file" | "write_file" | "edit_file" | "list_dir" => arguments
            .get("path")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_string(),
        // The patch itself is the argument; showing it inline would bury the
        // row, so name what it touches instead.
        "apply_patch" => {
            let patch = arguments
                .get("diff")
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            let paths: Vec<&str> = patch
                .lines()
                .filter_map(|line| line.strip_prefix("+++ "))
                .map(|path| path.split('\t').next().unwrap_or(path))
                .map(|path| path.strip_prefix("b/").unwrap_or(path))
                .collect();
            match paths.as_slice() {
                [] => String::new(),
                [only] => only.to_string(),
                many => qcode_i18n::trp("ui.progress.file_count", &[many.len().to_string()]),
            }
        }
        _ => arguments.to_string(),
    };
    if raw.chars().count() > 100 {
        format!("{}…", raw.chars().take(100).collect::<String>())
    } else {
        raw
    }
}

mod actions;
mod app;
mod apply;

#[cfg(test)]
mod tests;

pub use app::App;
pub use pause::{PauseCard, PauseCommand};
