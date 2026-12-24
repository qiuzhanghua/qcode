//! Provider retry policy (SPEC §10) and parallel-tool capability gating.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use qcode_core::approval::AutoApprove;
use qcode_core::engine::{Delta, DeltaSink, RunOptions, TurnContext, run_turn};
use qcode_core::event::SessionStarted;
use qcode_core::policy::Policy;
use qcode_core::provider::{
    Capabilities, CompletionRequest, EventStream, Provider, ProviderError, StopReason, StreamEvent,
    ToolSpec,
};
use qcode_core::store::SessionStore;
use qcode_core::tool::{ApprovalClass, Tool, ToolContext, ToolOutput, ToolRegistry};
use qcode_providers::MockProvider;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

enum Flaky {
    /// First call hits a rate limit, the second succeeds.
    RateLimitThenOk,
    /// First call hits a rate limit; the second answers with a tool call only
    /// (no text, no reasoning), and a third call finishes the turn.
    RateLimitThenToolCall,
    /// Emits one token, then the stream dies.
    FailAfterToken,
}

struct FlakyProvider {
    attempts: Arc<AtomicUsize>,
    mode: Flaky,
}

#[async_trait]
impl Provider for FlakyProvider {
    fn name(&self) -> &str {
        "flaky"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            tools: true,
            parallel_tools: true,
            ..Capabilities::default()
        }
    }

    async fn stream(
        &self,
        _request: CompletionRequest,
        _cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        let attempt = self.attempts.fetch_add(1, Ordering::SeqCst) + 1;
        match self.mode {
            Flaky::RateLimitThenOk if attempt == 1 => Err(ProviderError::RateLimit {
                retry_after_secs: Some(0),
                detail: String::new(),
            }),
            Flaky::RateLimitThenOk => Ok(Box::pin(tokio_stream::iter(vec![
                Ok(StreamEvent::Started),
                Ok(StreamEvent::TextDelta("recovered".to_string())),
                Ok(StreamEvent::Ended {
                    stop_reason: StopReason::EndTurn,
                }),
            ]))),
            Flaky::RateLimitThenToolCall if attempt == 1 => Err(ProviderError::RateLimit {
                retry_after_secs: Some(0),
                detail: String::new(),
            }),
            Flaky::RateLimitThenToolCall if attempt == 2 => Ok(Box::pin(tokio_stream::iter(vec![
                Ok(StreamEvent::Started),
                Ok(StreamEvent::ToolCallDone {
                    call_id: "c1".to_string(),
                    name: "slow_read".to_string(),
                    arguments: json!({}),
                }),
                Ok(StreamEvent::Ended {
                    stop_reason: StopReason::ToolUse,
                }),
            ]))),
            Flaky::RateLimitThenToolCall => Ok(Box::pin(tokio_stream::iter(vec![
                Ok(StreamEvent::Started),
                Ok(StreamEvent::TextDelta("done".to_string())),
                Ok(StreamEvent::Ended {
                    stop_reason: StopReason::EndTurn,
                }),
            ]))),
            Flaky::FailAfterToken => Ok(Box::pin(tokio_stream::iter(vec![
                Ok(StreamEvent::Started),
                Ok(StreamEvent::TextDelta("partial".to_string())),
                Err(ProviderError::Network("connection reset".to_string())),
            ]))),
        }
    }
}

fn options<'a>(session: &'a str, workspace: &std::path::Path) -> RunOptions<'a> {
    RunOptions {
        session_id: session,
        model: "mock-1",
        input: "go".to_string(),
        cwd: workspace.to_path_buf(),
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
    }
}

fn meta() -> SessionStarted {
    SessionStarted {
        model: "mock-1".to_string(),
        provider: "flaky".to_string(),
        cwd: "/tmp".to_string(),
        version: "0.1.0".to_string(),
        parent: None,
    }
}

#[tokio::test]
async fn retries_before_the_first_token() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = SessionStore::new(dir.path());
    let (id, _) = store.create(&meta()).expect("create");
    let attempts = Arc::new(AtomicUsize::new(0));
    let provider = FlakyProvider {
        attempts: attempts.clone(),
        mode: Flaky::RateLimitThenOk,
    };
    let tools = ToolRegistry::default();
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
        options(&id, dir.path()),
        |_| {},
    )
    .await
    .expect("run turn");

    assert_eq!(outcome.text, "recovered");
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
}

/// A retried call that answers with tool calls only emits no text or reasoning
/// delta, so nothing would tell the frontend the retry is over; the engine has
/// to send the clear itself, at the first output of the retried call rather
/// than at the end of the turn.
#[tokio::test]
async fn a_tool_call_only_answer_clears_the_retry_row() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = SessionStore::new(dir.path());
    let (id, _) = store.create(&meta()).expect("create");
    let attempts = Arc::new(AtomicUsize::new(0));
    let provider = FlakyProvider {
        attempts: attempts.clone(),
        mode: Flaky::RateLimitThenToolCall,
    };
    let tools = ToolRegistry::new(vec![Arc::new(SlowRead)]);
    let policy = Policy::default();
    let deltas = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = {
        let deltas = deltas.clone();
        DeltaSink::new(move |delta: Delta| {
            deltas.lock().expect("delta lock").push(delta);
        })
    };

    let mut run_options = options(&id, dir.path());
    run_options.on_delta = Some(sink);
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
        run_options,
        |_| {},
    )
    .await
    .expect("run turn");

    let deltas = deltas.lock().expect("delta lock").clone();
    let retry_at = deltas
        .iter()
        .position(|delta| matches!(delta, Delta::Retry { .. }))
        .expect("retry signal");
    let cleared_at = deltas
        .iter()
        .position(|delta| matches!(delta, Delta::RetryCleared))
        .unwrap_or_else(|| panic!("no retry clear in {deltas:?}"));
    assert!(
        retry_at < cleared_at,
        "clear must follow the retry: {deltas:?}"
    );
    assert_eq!(
        deltas
            .iter()
            .filter(|delta| matches!(delta, Delta::Retry { .. }))
            .count(),
        1,
        "exactly one retry signal: {deltas:?}"
    );
    assert!(
        !deltas[retry_at..cleared_at]
            .iter()
            .any(|delta| matches!(delta, Delta::Text(_) | Delta::Reasoning(_))),
        "the clear must not wait for a token delta: {deltas:?}"
    );
}

#[tokio::test]
async fn does_not_retry_after_the_first_token() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = SessionStore::new(dir.path());
    let (id, _) = store.create(&meta()).expect("create");
    let attempts = Arc::new(AtomicUsize::new(0));
    let provider = FlakyProvider {
        attempts: attempts.clone(),
        mode: Flaky::FailAfterToken,
    };
    let tools = ToolRegistry::default();
    let policy = Policy::default();

    let result = run_turn(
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
        options(&id, dir.path()),
        |_| {},
    )
    .await;

    assert!(result.is_err(), "a post-token failure must end the turn");
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
}

/// A read tool that takes long enough to reveal serialization.
struct SlowRead;

#[async_trait]
impl Tool for SlowRead {
    fn name(&self) -> &str {
        "slow_read"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.name().to_string(),
            description: "sleep".to_string(),
            parameters: json!({"type": "object"}),
        }
    }

    fn approval(&self, _ctx: &ToolContext, _args: &Value) -> ApprovalClass {
        ApprovalClass::Read
    }

    async fn execute(
        &self,
        _ctx: &ToolContext,
        _args: Value,
    ) -> Result<ToolOutput, qcode_core::tool::ToolError> {
        tokio::time::sleep(Duration::from_millis(120)).await;
        Ok(ToolOutput::ok("slept"))
    }
}

#[tokio::test]
async fn parallel_reads_require_provider_capability() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = SessionStore::new(dir.path());
    let (id, _) = store.create(&meta()).expect("create");
    let provider = MockProvider::scripted(vec![
        vec![
            StreamEvent::Started,
            StreamEvent::ToolCallDone {
                call_id: "c1".to_string(),
                name: "slow_read".to_string(),
                arguments: json!({}),
            },
            StreamEvent::ToolCallDone {
                call_id: "c2".to_string(),
                name: "slow_read".to_string(),
                arguments: json!({}),
            },
            StreamEvent::Ended {
                stop_reason: StopReason::ToolUse,
            },
        ],
        vec![
            StreamEvent::Started,
            StreamEvent::TextDelta("done".to_string()),
            StreamEvent::Ended {
                stop_reason: StopReason::EndTurn,
            },
        ],
    ])
    .with_capabilities(Capabilities {
        tools: true,
        parallel_tools: false,
        ..Capabilities::default()
    });
    let tools = ToolRegistry::new(vec![Arc::new(SlowRead)]);
    let policy = Policy::default();

    let started = Instant::now();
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
        options(&id, dir.path()),
        |_| {},
    )
    .await
    .expect("run turn");
    let elapsed = started.elapsed();

    assert!(
        elapsed >= Duration::from_millis(220),
        "reads ran in parallel despite parallel_tools=false: {elapsed:?}"
    );

    let events = store.load(&id).expect("load");
    let results = events
        .iter()
        .filter(|event| matches!(event.kind, qcode_core::event::EventKind::ToolResult(_)))
        .count();
    assert_eq!(results, 2);
}
