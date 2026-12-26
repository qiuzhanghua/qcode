use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use qcode_core::approval::{AutoApprove, AutoDeny};
use qcode_core::engine::{RunOptions, TurnContext, run_turn};
use qcode_core::event::{
    Continuation, EventKind, PauseLimit, PauseReason, SessionStarted, ToolStatus, TurnStatus,
};
use qcode_core::policy::{Action, Policy, Rule};
use qcode_core::provider::{
    Capabilities, CompletionRequest, EventStream, Provider, ProviderError, StopReason, StreamEvent,
    ToolSpec,
};
use qcode_core::store::SessionStore;
use qcode_core::tool::{ApprovalClass, Tool, ToolContext, ToolError, ToolOutput, ToolRegistry};
use qcode_providers::MockProvider;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

struct FakeTool;

#[async_trait]
impl Tool for FakeTool {
    fn name(&self) -> &str {
        "fake"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "fake".to_string(),
            description: "returns its arguments".to_string(),
            parameters: json!({"type": "object"}),
        }
    }

    fn approval(&self, _ctx: &ToolContext, _args: &Value) -> ApprovalClass {
        ApprovalClass::Read
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        Ok(ToolOutput::ok(format!("fake:{args}")))
    }
}

struct ExecuteTool;

#[async_trait]
impl Tool for ExecuteTool {
    fn name(&self) -> &str {
        "exec"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "exec".to_string(),
            description: "pretends to run a command".to_string(),
            parameters: json!({"type": "object"}),
        }
    }

    fn approval(&self, _ctx: &ToolContext, _args: &Value) -> ApprovalClass {
        ApprovalClass::Execute
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> Result<ToolOutput, ToolError> {
        Ok(ToolOutput::ok("ran"))
    }
}

fn meta() -> SessionStarted {
    SessionStarted {
        model: "mock-1".to_string(),
        provider: "mock".to_string(),
        cwd: "/tmp".to_string(),
        version: "0.1.0".to_string(),
        parent: None,
    }
}

fn tool_response(name: &str) -> Vec<StreamEvent> {
    vec![
        StreamEvent::Started,
        StreamEvent::ToolCallDone {
            call_id: format!("call-{name}"),
            name: name.to_string(),
            arguments: json!({"x": 1}),
        },
        StreamEvent::Ended {
            stop_reason: StopReason::ToolUse,
        },
    ]
}

fn text_response(text: &str) -> Vec<StreamEvent> {
    vec![
        StreamEvent::Started,
        StreamEvent::TextDelta(text.to_string()),
        StreamEvent::Ended {
            stop_reason: StopReason::EndTurn,
        },
    ]
}

#[tokio::test]
async fn executes_tool_and_continues() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("data"));
    let (id, _) = store.create(&meta()).unwrap();

    let provider = MockProvider::scripted(vec![tool_response("fake"), text_response("done")]);
    let tools = ToolRegistry::new(vec![Arc::new(FakeTool)]);
    let policy = Policy::default();

    let outcome = run_turn(
        TurnContext {
            store: &store,
            provider: &provider,
            tools: &tools,
            policy: &policy,
            approver: &AutoApprove,
            snapshots: None,
            scheduler: None,
            driver: qcode_core::scheduler::DriverStatus::Unknown,
            questioner: None,
        },
        RunOptions {
            session_id: &id,
            model: "mock-1",
            input: "go".to_string(),
            cwd: dir.path().to_path_buf(),
            max_turns: 4,
            cancel: CancellationToken::new(),
            pricing: None,
            max_cost_usd: None,
            on_delta: None,
            context_window: None,
            agents_md: None,
            skills: None,
            network: None,
            attachments: Vec::new(),
            inbox: None,

            continuation: None,
            scheduled: None,
            goal_round: None,
        },
        |_| {},
    )
    .await
    .unwrap();

    assert_eq!(outcome.text, "done");
    assert_eq!(outcome.turns, 2);

    let events = store.load(&id).unwrap();
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        EventKind::ToolResult(result) if result.status == ToolStatus::Ok
    )));
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        EventKind::ApprovalDecided(decided) if decided.decision == qcode_core::event::Decision::Allow
    )));
    assert!(matches!(
        events.last().map(|event| &event.kind),
        Some(EventKind::TurnEnded(ended)) if ended.status == TurnStatus::Completed
    ));
}

#[tokio::test]
async fn denial_is_reported_to_the_model() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("data"));
    let (id, _) = store.create(&meta()).unwrap();

    let provider = MockProvider::scripted(vec![tool_response("fake"), text_response("done")]);
    let tools = ToolRegistry::new(vec![Arc::new(FakeTool)]);
    let policy = Policy::new(vec![Rule {
        id: "deny-fake".to_string(),
        tool: Some("fake".to_string()),
        command_prefix: None,
        path_glob: None,
        action: Action::Deny,
        scope: None,
    }]);

    let outcome = run_turn(
        TurnContext {
            store: &store,
            provider: &provider,
            tools: &tools,
            policy: &policy,
            approver: &AutoApprove,
            snapshots: None,
            scheduler: None,
            driver: qcode_core::scheduler::DriverStatus::Unknown,
            questioner: None,
        },
        RunOptions {
            session_id: &id,
            model: "mock-1",
            input: "go".to_string(),
            cwd: dir.path().to_path_buf(),
            max_turns: 4,
            cancel: CancellationToken::new(),
            pricing: None,
            max_cost_usd: None,
            on_delta: None,
            context_window: None,
            agents_md: None,
            skills: None,
            network: None,
            attachments: Vec::new(),
            inbox: None,

            continuation: None,
            scheduled: None,
            goal_round: None,
        },
        |_| {},
    )
    .await
    .unwrap();

    assert_eq!(outcome.text, "done");

    let events = store.load(&id).unwrap();
    let result = events
        .iter()
        .find_map(|event| match &event.kind {
            EventKind::ToolResult(result) => Some(result),
            _ => None,
        })
        .expect("tool result");
    assert_eq!(result.status, ToolStatus::Error);
    assert!(result.output.contains("denied"));
}

#[tokio::test]
async fn asking_without_a_tty_denies() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("data"));
    let (id, _) = store.create(&meta()).unwrap();

    let provider = MockProvider::scripted(vec![tool_response("exec"), text_response("ok")]);
    let tools = ToolRegistry::new(vec![Arc::new(ExecuteTool)]);
    let policy = Policy::default();

    run_turn(
        TurnContext {
            store: &store,
            provider: &provider,
            tools: &tools,
            policy: &policy,
            approver: &AutoDeny,
            snapshots: None,
            scheduler: None,
            driver: qcode_core::scheduler::DriverStatus::Unknown,
            questioner: None,
        },
        RunOptions {
            session_id: &id,
            model: "mock-1",
            input: "go".to_string(),
            cwd: dir.path().to_path_buf(),
            max_turns: 4,
            cancel: CancellationToken::new(),
            pricing: None,
            max_cost_usd: None,
            on_delta: None,
            context_window: None,
            agents_md: None,
            skills: None,
            network: None,
            attachments: Vec::new(),
            inbox: None,

            continuation: None,
            scheduled: None,
            goal_round: None,
        },
        |_| {},
    )
    .await
    .unwrap();

    let events = store.load(&id).unwrap();
    assert!(
        events
            .iter()
            .any(|event| matches!(&event.kind, EventKind::ApprovalRequested(_)))
    );
    let result = events
        .iter()
        .find_map(|event| match &event.kind {
            EventKind::ToolResult(result) => Some(result),
            _ => None,
        })
        .expect("tool result");
    assert_eq!(result.status, ToolStatus::Error);
    assert!(result.output.contains("denied"));
}

#[tokio::test]
async fn max_turns_pauses_the_loop() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("data"));
    let (id, _) = store.create(&meta()).unwrap();

    // Two tool rounds exhaust a budget of two; the third scripted response is
    // the tool-less hand-off the engine asks for before pausing.
    let provider = MockProvider::scripted(vec![
        tool_response("fake"),
        tool_response("fake"),
        text_response("已完成：读了两遍\n未完成：没写完\n建议下一步：继续"),
    ]);
    let tools = ToolRegistry::new(vec![Arc::new(FakeTool)]);
    let policy = Policy::default();

    let outcome = run_turn(
        TurnContext {
            store: &store,
            provider: &provider,
            tools: &tools,
            policy: &policy,
            approver: &AutoApprove,
            snapshots: None,
            scheduler: None,
            driver: qcode_core::scheduler::DriverStatus::Unknown,
            questioner: None,
        },
        RunOptions {
            session_id: &id,
            model: "mock-1",
            input: "go".to_string(),
            cwd: dir.path().to_path_buf(),
            max_turns: 2,
            cancel: CancellationToken::new(),
            pricing: None,
            max_cost_usd: None,
            on_delta: None,
            context_window: None,
            agents_md: None,
            skills: None,
            network: None,
            attachments: Vec::new(),
            inbox: None,
            continuation: None,
            scheduled: None,
            goal_round: None,
        },
        |_| {},
    )
    .await
    .expect("a budget is not an error");

    let pause = outcome.pause.expect("paused");
    assert_eq!(pause.reason, PauseReason::MaxTurns);
    assert_eq!(pause.limit, PauseLimit::Turns(2));
    assert_eq!(pause.used.turns, 2);
    assert_eq!(pause.window, 1);
    assert!(
        pause.summary.as_deref().unwrap_or("").contains("未完成"),
        "the hand-off is kept: {:?}",
        pause.summary
    );
    assert!(!outcome.cancelled);

    let events = store.load(&id).unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(&event.kind, EventKind::Error(_))),
        "pausing must not write an error event"
    );
    let ended = events
        .iter()
        .find_map(|event| match &event.kind {
            EventKind::TurnEnded(ended) => Some(ended),
            _ => None,
        })
        .expect("turn ended");
    assert_eq!(ended.status, TurnStatus::Paused);
    assert!(ended.pause.as_ref().is_some_and(|p| p.summary.is_some()));
}

/// The hand-off is one tool-less call: it must not consume a tool round, or a
/// model that used every round could never say what it left unfinished.
#[tokio::test]
async fn the_hand_off_call_never_asks_for_tools() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("data"));
    let (id, _) = store.create(&meta()).unwrap();

    let provider = MockProvider::scripted(vec![
        tool_response("fake"),
        text_response("已完成：x\n未完成：y\n建议下一步：z"),
    ]);
    let tools = ToolRegistry::new(vec![Arc::new(FakeTool)]);
    let policy = Policy::default();

    run_turn(
        TurnContext {
            store: &store,
            provider: &provider,
            tools: &tools,
            policy: &policy,
            approver: &AutoApprove,
            snapshots: None,
            scheduler: None,
            driver: qcode_core::scheduler::DriverStatus::Unknown,
            questioner: None,
        },
        RunOptions {
            session_id: &id,
            model: "mock-1",
            input: "go".to_string(),
            cwd: dir.path().to_path_buf(),
            max_turns: 1,
            cancel: CancellationToken::new(),
            pricing: None,
            max_cost_usd: None,
            on_delta: None,
            context_window: None,
            agents_md: None,
            skills: None,
            network: None,
            attachments: Vec::new(),
            inbox: None,
            continuation: None,
            scheduled: None,
            goal_round: None,
        },
        |_| {},
    )
    .await
    .expect("paused");

    let requests = provider.requests();
    assert_eq!(requests.len(), 2, "one tool round + one hand-off");
    assert!(
        requests[1].tools.is_empty(),
        "the hand-off must not offer tools"
    );
    let prompt = &requests[1]
        .messages
        .last()
        .expect("hand-off message")
        .blocks[0];
    assert!(
        format!("{prompt:?}").contains("hand-off"),
        "the hand-off is prompted: {prompt:?}"
    );
}

#[tokio::test]
async fn continuing_a_paused_turn_opens_the_next_budget_window() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("data"));
    let (id, _) = store.create(&meta()).unwrap();
    let tools = ToolRegistry::new(vec![Arc::new(FakeTool)]);
    let policy = Policy::default();

    let options = |input: &'static str, continuation| RunOptions {
        session_id: &id,
        model: "mock-1",
        input: input.to_string(),
        cwd: dir.path().to_path_buf(),
        max_turns: 1,
        cancel: CancellationToken::new(),
        pricing: None,
        max_cost_usd: None,
        on_delta: None,
        context_window: None,
        agents_md: None,
        skills: None,
        network: None,
        attachments: Vec::new(),
        inbox: None,
        continuation,
        scheduled: None,
        goal_round: None,
    };

    // First window: one tool round then a pause. The window is recorded on the
    // injected user message by the engine, so a stale frontend value cannot
    // forge a fresh budget.
    let provider = MockProvider::scripted(vec![tool_response("fake")]);
    let first = run_turn(
        TurnContext {
            store: &store,
            provider: &provider,
            tools: &tools,
            policy: &policy,
            approver: &AutoApprove,
            snapshots: None,
            scheduler: None,
            driver: qcode_core::scheduler::DriverStatus::Unknown,
            questioner: None,
        },
        options("go", None),
        |_| {},
    )
    .await
    .expect("paused");
    assert_eq!(first.pause.expect("paused").window, 1);

    let provider = MockProvider::text("继续做完了");
    let second = run_turn(
        TurnContext {
            store: &store,
            provider: &provider,
            tools: &tools,
            policy: &policy,
            approver: &AutoApprove,
            snapshots: None,
            scheduler: None,
            driver: qcode_core::scheduler::DriverStatus::Unknown,
            questioner: None,
        },
        options("继续", Some(Continuation::default())),
        |_| {},
    )
    .await
    .expect("completed");
    assert!(second.pause.is_none(), "the second window finished");

    let events = store.load(&id).unwrap();
    let windows: Vec<u32> = events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::UserMessage(message) => message.continuation.as_ref().map(|c| c.window),
            _ => None,
        })
        .collect();
    assert_eq!(windows, vec![2], "only the continuation opens a new window");
    let paused: Vec<u32> = events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::TurnEnded(ended) => ended.pause.as_ref().map(|pause| pause.window),
            _ => None,
        })
        .collect();
    assert_eq!(paused, vec![1], "only the first window ran out");
}

/// Blocks until the run is cancelled, the way `run_shell` blocks on a child.
struct BlockingTool;

#[async_trait]
impl Tool for BlockingTool {
    fn name(&self) -> &str {
        "block"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "block".to_string(),
            description: "waits for cancellation".to_string(),
            parameters: json!({"type": "object"}),
        }
    }

    fn approval(&self, _ctx: &ToolContext, _args: &Value) -> ApprovalClass {
        ApprovalClass::Read
    }

    async fn execute(&self, ctx: &ToolContext, _args: Value) -> Result<ToolOutput, ToolError> {
        ctx.cancel.cancelled().await;
        Ok(ToolOutput::cancelled("cancelled by user"))
    }
}

struct HangingProvider;

#[async_trait]
impl Provider for HangingProvider {
    fn name(&self) -> &str {
        "hanging"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    async fn stream(
        &self,
        _request: CompletionRequest,
        _cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        let (tx, rx) = tokio::sync::mpsc::channel(1);
        // Keep the sender alive so the stream never ends on its own: only the
        // engine's cancellation path can stop this call.
        std::mem::forget(tx);
        Ok(Box::pin(tokio_stream::wrappers::ReceiverStream::new(rx)))
    }
}

async fn cancel_after(cancel: CancellationToken, millis: u64) {
    tokio::time::sleep(Duration::from_millis(millis)).await;
    cancel.cancel();
}

#[tokio::test]
async fn cancellation_stops_a_running_tool() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("data"));
    let (id, _) = store.create(&meta()).unwrap();

    let provider =
        MockProvider::scripted(vec![tool_response("block"), text_response("unreachable")]);
    let tools = ToolRegistry::new(vec![Arc::new(BlockingTool)]);
    let policy = Policy::default();
    let cancel = CancellationToken::new();

    let run = run_turn(
        TurnContext {
            store: &store,
            provider: &provider,
            tools: &tools,
            policy: &policy,
            approver: &AutoApprove,
            snapshots: None,
            scheduler: None,
            driver: qcode_core::scheduler::DriverStatus::Unknown,
            questioner: None,
        },
        RunOptions {
            session_id: &id,
            model: "mock-1",
            input: "go".to_string(),
            cwd: dir.path().to_path_buf(),
            max_turns: 4,
            cancel: cancel.clone(),
            pricing: None,
            max_cost_usd: None,
            on_delta: None,
            context_window: None,
            agents_md: None,
            skills: None,
            network: None,
            attachments: Vec::new(),
            inbox: None,

            continuation: None,
            scheduled: None,
            goal_round: None,
        },
        |_| {},
    );

    let (outcome, ()) = tokio::join!(run, cancel_after(cancel, 50));
    let outcome = outcome.unwrap();

    assert!(outcome.cancelled);
    let events = store.load(&id).unwrap();
    assert!(matches!(
        events.last().map(|event| &event.kind),
        Some(EventKind::TurnEnded(ended)) if ended.status == TurnStatus::Cancelled
    ));
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        EventKind::ToolResult(result) if result.status == ToolStatus::Cancelled
    )));
    // Cancellation ends the turn; the model must not be asked again.
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.kind, EventKind::AssistantMessage(_)))
            .count(),
        1
    );
}

#[tokio::test]
async fn cancellation_stops_a_hanging_stream() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("data"));
    let (id, _) = store.create(&meta()).unwrap();

    let provider = HangingProvider;
    let tools = ToolRegistry::new(Vec::new());
    let policy = Policy::default();
    let cancel = CancellationToken::new();

    let run = run_turn(
        TurnContext {
            store: &store,
            provider: &provider,
            tools: &tools,
            policy: &policy,
            approver: &AutoApprove,
            snapshots: None,
            scheduler: None,
            driver: qcode_core::scheduler::DriverStatus::Unknown,
            questioner: None,
        },
        RunOptions {
            session_id: &id,
            model: "hanging-1",
            input: "go".to_string(),
            cwd: dir.path().to_path_buf(),
            max_turns: 4,
            cancel: cancel.clone(),
            pricing: None,
            max_cost_usd: None,
            on_delta: None,
            context_window: None,
            agents_md: None,
            skills: None,
            network: None,
            attachments: Vec::new(),
            inbox: None,

            continuation: None,
            scheduled: None,
            goal_round: None,
        },
        |_| {},
    );

    let (outcome, ()) = tokio::join!(run, cancel_after(cancel, 50));
    let outcome = outcome.unwrap();

    assert!(outcome.cancelled);
    assert!(outcome.text.is_empty());
    let events = store.load(&id).unwrap();
    assert!(matches!(
        events.last().map(|event| &event.kind),
        Some(EventKind::TurnEnded(ended)) if ended.status == TurnStatus::Cancelled
    ));
}

/// Every call in the log has a result right behind it, or the session can never
/// be resumed: the provider rejects the whole request otherwise.
fn calls_left_without_a_result(events: &[qcode_core::event::Event]) -> Vec<String> {
    use qcode_core::event::ContentBlock;

    let mut pending: Vec<String> = Vec::new();
    let mut dangling: Vec<String> = Vec::new();
    for event in events {
        match &event.kind {
            EventKind::AssistantMessage(message) => {
                dangling.append(&mut pending);
                pending.extend(message.blocks.iter().filter_map(|block| match block {
                    ContentBlock::ToolCall { call_id, .. } => Some(call_id.clone()),
                    _ => None,
                }));
            }
            EventKind::ToolResult(result) => pending.retain(|id| id != &result.call_id),
            EventKind::UserMessage(_) => dangling.append(&mut pending),
            _ => {}
        }
    }
    dangling.append(&mut pending);
    dangling
}

/// The repeating-call guard stops the turn *after* the model asked for the call
/// again. That last call never runs, so it must not be persisted: an assistant
/// message with `tool_calls` and no results behind it makes every later request
/// of the session invalid ("insufficient tool messages").
#[tokio::test]
async fn the_no_progress_stop_leaves_no_call_without_a_result() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("data"));
    let (id, _) = store.create(&meta()).unwrap();

    // MAX_IDENTICAL_ROUNDS (4) identical rounds trip the guard; one script entry per round.
    let provider = MockProvider::scripted((0..4).map(|_| tool_response("fake")).collect());
    let tools = ToolRegistry::new(vec![Arc::new(FakeTool)]);
    let policy = Policy::default();

    let error = run_turn(
        TurnContext {
            store: &store,
            provider: &provider,
            tools: &tools,
            policy: &policy,
            approver: &AutoApprove,
            snapshots: None,
            scheduler: None,
            driver: qcode_core::scheduler::DriverStatus::Unknown,
            questioner: None,
        },
        RunOptions {
            session_id: &id,
            model: "mock-1",
            input: "loop".to_string(),
            cwd: dir.path().to_path_buf(),
            max_turns: 20,
            cancel: CancellationToken::new(),
            pricing: None,
            max_cost_usd: None,
            on_delta: None,
            context_window: None,
            agents_md: None,
            skills: None,
            network: None,
            attachments: Vec::new(),
            inbox: None,
            continuation: None,
            scheduled: None,
            goal_round: None,
        },
        |_| {},
    )
    .await
    .expect_err("the guard stops the turn");

    assert!(
        matches!(
            error,
            qcode_core::engine::EngineError::NoProgress { rounds: 4, .. }
        ),
        "unexpected error: {error:?}"
    );

    let events = store.load(&id).unwrap();
    assert!(
        events.iter().any(
            |event| matches!(&event.kind, EventKind::Error(error) if error.kind == "no_progress")
        ),
        "the stop is still reported"
    );
    assert_eq!(
        calls_left_without_a_result(&events),
        Vec::<String>::new(),
        "the call that never ran must not be left in the log"
    );
}

/// 模型把参数写坏到连 JSON 都不是（截断、漏出模型自己的标记）时，整轮**不该**
/// 结束：引擎记一次调用、回一条工具错误，模型照着自己的错重发一次就继续了。
///
/// 2026-12-26 现场：deepseek-flash 两次把 `run_shell` 的参数写成没闭合的 JSON，
/// 每次都是整轮 `turn failed`（协议错误），会话就断在那里。模型写坏参数是它的
/// 小失误，不该由用户去重发。
#[tokio::test]
async fn a_malformed_tool_call_is_reported_back_and_the_turn_continues() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("data"));
    let (id, _) = store.create(&meta()).unwrap();

    let malformed = vec![
        StreamEvent::Started,
        StreamEvent::ToolCallMalformed {
            call_id: "call-bad".to_string(),
            name: "fake".to_string(),
            detail: "tool arguments for fake are not valid JSON: EOF while parsing an object"
                .to_string(),
        },
        StreamEvent::Ended {
            stop_reason: StopReason::ToolUse,
        },
    ];
    let provider = MockProvider::scripted(vec![malformed, text_response("done")]);
    let tools = ToolRegistry::new(vec![Arc::new(FakeTool)]);
    let policy = Policy::default();

    let outcome = run_turn(
        TurnContext {
            store: &store,
            provider: &provider,
            tools: &tools,
            policy: &policy,
            approver: &AutoApprove,
            snapshots: None,
            scheduler: None,
            driver: qcode_core::scheduler::DriverStatus::Unknown,
            questioner: None,
        },
        RunOptions {
            session_id: &id,
            model: "mock-1",
            input: "go".to_string(),
            cwd: dir.path().to_path_buf(),
            max_turns: 4,
            cancel: CancellationToken::new(),
            pricing: None,
            max_cost_usd: None,
            on_delta: None,
            context_window: None,
            agents_md: None,
            skills: None,
            network: None,
            attachments: Vec::new(),
            inbox: None,
            continuation: None,
            scheduled: None,
            goal_round: None,
        },
        |_| {},
    )
    .await
    .expect("a malformed tool call must not fail the turn");

    assert_eq!(outcome.text, "done");
    assert_eq!(outcome.turns, 2, "the model got a second round to re-issue");

    let events = store.load(&id).unwrap();
    let result = events
        .iter()
        .find_map(|event| match &event.kind {
            EventKind::ToolResult(result) if result.call_id == "call-bad" => Some(result.clone()),
            _ => None,
        })
        .expect("the malformed call must still get a tool result");
    assert_eq!(result.status, ToolStatus::Error);
    assert!(
        result.output.contains("not valid JSON"),
        "the model must be told what was wrong: {}",
        result.output
    );
    assert!(
        events
            .iter()
            .all(|event| !matches!(&event.kind, EventKind::ApprovalDecided(_))),
        "a payload that does not parse cannot be judged, so nothing is put up for approval"
    );
    assert!(matches!(
        events.last().map(|event| &event.kind),
        Some(EventKind::TurnEnded(ended)) if ended.status == TurnStatus::Completed
    ));
}
