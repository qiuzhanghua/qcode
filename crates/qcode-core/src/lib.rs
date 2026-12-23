//! qcode-core: domain model, event log, turn state machine and provider port.
//!
//! This crate deliberately knows nothing about HTTP, the filesystem layout of a
//! particular OS, or how a tool is executed. Implementations live in sibling
//! crates and are injected through the traits defined here.

/// `AGENTS.md` 的发现与读取。
///
/// 与 [`lifecycle`] 同一个理由搬进来：`qcd` 也要守同一套项目规矩，否则一条定时
/// 任务会做出与前台回合不一样的事——而两边都会认为自己是对的。
pub mod agents;
pub mod approval;
pub mod compact;
pub mod cost;
/// daemon 的客户端视角：在不在、怎么起、怎么停（ADR-0092、ADR-0098）。
///
/// 放在 core 而不是三个前端各写一份：`Scope::QCD` 的锁与通道、`DriverStatus` 的
/// 锁与心跳都已经在这里，组合起来的答案也该在这里。
pub mod daemon;
pub mod engine;
pub mod event;
pub mod goal;
pub mod history;
pub mod inbox;
pub mod launch;
/// The first and last line of every run (ADR-0082).
///
/// Lives in `qcode-core` rather than in the `qc` binary because `qcd` needs the
/// same two boundary lines: it has no terminal either, so `qc.log` is its only
/// record of having run at all (ADR-0092 §2, stage 2).
pub mod lifecycle;
pub mod network;
pub mod paths;
pub mod policy;
pub mod progress;
pub mod provider;
pub mod question;
pub mod schedule;
pub mod scheduler;
pub mod single_instance;
pub mod snapshot;
pub mod state;
pub mod store;
pub mod task;
pub mod title;
pub mod todo;
pub mod tool;
pub mod write_scope;

pub use approval::{Answer, ApprovalRequest, Approver, AutoApprove, AutoDeny, InteractiveApprover};
pub use cost::Pricing;
pub use engine::{
    Delta, DeltaSink, EngineError, RunOptions, RunOutcome, SYSTEM_PROMPT, SessionWriter,
    TurnContext, run_turn,
};
pub use event::*;
pub use goal::{Goal, GoalPhase, GoalRound};
pub use inbox::{Inbox, QueuedMessage};
pub use network::{Network, SharedNetwork};
pub use paths::{choose_workspace, dangerous_write_root, real_home};
pub use policy::{Action, Decision, Policy, Rule};
pub use progress::{CommandLine, FailureNote, ProgressReport};
pub use provider::*;
pub use question::{
    AnswerItem, InteractiveQuestioner, QuestionAnswer, QuestionError, QuestionIntent, QuestionItem,
    QuestionOption, QuestionReply, QuestionRequest, Questioner, answer_covers, pending_result,
    reply_text, validate_request,
};
pub use schedule::{
    Advance, CronSpec, DeliveryReceipt, Origin, Overlap, Schedule, ScheduledTask, Target,
    TaskStatus, TaskTick, UNATTENDED_APPROVAL_TIMEOUT, advance_rule, append_delivery, now_local,
    parse_rule, task_tick,
};
pub use scheduler::{
    EditTask, NewTask, ReconcileReport, ScheduleError, Scheduler, SchedulerHandle, approval_footer,
    driver_footer,
};
pub use state::{TransitionError, Trigger, TurnState};
pub use store::{SessionState, SessionStore, SessionSummary, StoreError};
pub use task::{AccessPreset, MAX_ROOTS, Root, RootAccess, Task, TaskError};
pub use todo::{TodoItem, TodoStatus};
pub use tool::{ApprovalClass, Tool, ToolContext, ToolError, ToolOutput, ToolRegistry};
pub use write_scope::{WriteScope, is_escalation, wider_scopes};
