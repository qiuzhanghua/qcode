use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use qcode_core::approval::AutoApprove;
use qcode_core::engine::{Delta, DeltaSink, RunOptions, TurnContext, run_turn};
use qcode_core::event::{ContentBlock, EventKind, SessionStarted, TurnStatus};
use qcode_core::inbox::Inbox;
use qcode_core::policy::Policy;
use qcode_core::provider::{
    Capabilities, CompletionRequest, EventStream, Message, Provider, ProviderError, Role,
};
use qcode_core::store::SessionStore;
use qcode_core::tool::ToolRegistry;
use qcode_providers::MockProvider;
use tokio_util::sync::CancellationToken;

fn meta() -> SessionStarted {
    SessionStarted {
        model: "mock-1".to_string(),
        provider: "mock".to_string(),
        cwd: "/tmp".to_string(),
        version: "0.1.0".to_string(),
        parent: None,
    }
}

fn options<'a>(session_id: &'a str, workspace: &Path) -> RunOptions<'a> {
    RunOptions {
        session_id,
        model: "mock-1",
        input: "hi".to_string(),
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

#[tokio::test]
async fn mock_turn_persists_and_replays() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = SessionStore::new(dir.path());
    let (id, _) = store.create(&meta()).expect("create session");

    let provider = MockProvider::text("hello world");
    let tools = ToolRegistry::default();
    let policy = Policy::default();
    let mut seen = Vec::new();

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
        |event| seen.push(event.clone()),
    )
    .await
    .expect("run turn");

    assert_eq!(outcome.text, "hello world");

    let loaded = store.load(&id).expect("load session");
    // `session_started` is written by `create`, before the turn starts, so the
    // sink only observes the four events produced by the engine.
    assert_eq!(seen.len(), 4, "events observed by the sink");
    assert_eq!(loaded.len(), 5, "session_started + 4 turn events");

    for (index, event) in loaded.iter().enumerate() {
        assert_eq!(event.seq, (index + 1) as u64);
        assert_eq!(event.session, id);
    }

    assert!(matches!(&loaded[0].kind, EventKind::SessionStarted(_)));
    assert!(matches!(&loaded[1].kind, EventKind::TurnStarted(_)));
    assert!(matches!(&loaded[2].kind, EventKind::UserMessage(_)));
    assert!(matches!(
        &loaded[3].kind,
        EventKind::AssistantMessage(message) if message.blocks.len() == 1
    ));
    assert!(matches!(
        &loaded[4].kind,
        EventKind::TurnEnded(ended) if ended.status == TurnStatus::Completed
    ));
}

#[tokio::test]
async fn torn_final_line_is_dropped_on_load() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = SessionStore::new(dir.path());
    let (id, _) = store.create(&meta()).expect("create session");

    let provider = MockProvider::text("ok");
    let tools = ToolRegistry::default();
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
        options(&id, dir.path()),
        |_| {},
    )
    .await
    .expect("run turn");

    let before = store.load(&id).expect("load before").len();

    let path = store.session_path(&id);
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .expect("open session file");
    file.write_all(b"{\"v\":1,\"seq\":99")
        .expect("write torn line");
    file.flush().expect("flush");

    let after = store.load(&id).expect("load after torn write");
    assert_eq!(after.len(), before);
}

#[tokio::test]
async fn stream_deltas_reach_the_frontend() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = SessionStore::new(dir.path());
    let (id, _) = store.create(&meta()).expect("create session");

    let provider = MockProvider::text("hello world");
    let tools = ToolRegistry::default();
    let policy = Policy::default();
    let seen = Arc::new(Mutex::new(String::new()));
    let sink = {
        let seen = seen.clone();
        DeltaSink::new(move |delta: Delta| {
            if let Delta::Text(text) = delta {
                seen.lock().expect("buffer lock").push_str(&text);
            }
        })
    };

    let mut options = options(&id, dir.path());
    options.on_delta = Some(sink);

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
        options,
        |_| {},
    )
    .await
    .expect("run turn");

    assert_eq!(outcome.text, "hello world");
    assert_eq!(&*seen.lock().expect("buffer lock"), "hello world");
}

#[tokio::test]
async fn context_usage_is_reported_to_the_frontend() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = SessionStore::new(dir.path());
    let (id, _) = store.create(&meta()).expect("create session");

    let provider = MockProvider::text("hello");
    let tools = ToolRegistry::default();
    let policy = Policy::default();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let seen = seen.clone();
        DeltaSink::new(move |delta: Delta| {
            seen.lock().expect("delta lock").push(delta);
        })
    };

    let mut options = options(&id, dir.path());
    // The estimator counts characters / 4, so make the prompt big enough to
    // produce a non-zero estimate.
    options.input = "x".repeat(400);
    options.context_window = Some(16_000);
    options.on_delta = Some(sink);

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
        options,
        |_| {},
    )
    .await
    .expect("run turn");

    let seen = seen.lock().expect("delta lock");
    let (tokens, window) = seen
        .iter()
        .find_map(|delta| match delta {
            Delta::Context { tokens, window } => Some((*tokens, *window)),
            _ => None,
        })
        .expect("context delta");
    assert_eq!(window, 16_000);
    assert!(tokens > 0);
}

fn user_texts(messages: &[Message]) -> Vec<String> {
    messages
        .iter()
        .filter(|message| message.role == Role::User)
        .filter_map(|message| {
            message.blocks.iter().find_map(|block| match block {
                ContentBlock::Text { text } => Some(text.clone()),
                _ => None,
            })
        })
        .collect()
}

/// A provider that steers while the final request is in flight: the claim for
/// this request already ran, so the message must be promoted to a follow-up
/// turn instead of leaking into the next run.
struct LateSteer {
    inner: MockProvider,
    inbox: Arc<Inbox>,
}

#[async_trait]
impl Provider for LateSteer {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }

    async fn stream(
        &self,
        request: CompletionRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        self.inbox.steer("too late".to_string(), Vec::new());
        self.inner.stream(request, cancel).await
    }
}

#[tokio::test]
async fn steering_after_the_last_boundary_becomes_a_followup_turn() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = SessionStore::new(dir.path());
    let (id, _) = store.create(&meta()).expect("create session");

    let inbox = Arc::new(Inbox::new());
    let provider = LateSteer {
        inner: MockProvider::text("ok"),
        inbox: inbox.clone(),
    };
    let tools = ToolRegistry::default();
    let policy = Policy::default();

    let mut options = options(&id, dir.path());
    options.inbox = Some(inbox.clone());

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
        options,
        |_| {},
    )
    .await
    .expect("run turn");

    // The late steer must not have reached this turn's request...
    let requests = provider.inner.requests();
    let texts = user_texts(&requests[0].messages);
    assert!(
        !texts.iter().any(|text| text.contains("too late")),
        "the steer arrived after the claim, so it cannot be in this request: {texts:?}"
    );

    // ...and must have been promoted to the follow-up queue at turn end.
    assert!(
        inbox.claim_next_step().is_empty(),
        "nothing may be left in next-step"
    );
    let queued: Vec<String> = inbox.queued().into_iter().map(|m| m.text).collect();
    assert_eq!(queued, vec!["too late"]);
}

#[tokio::test]
async fn steering_lands_in_the_running_turn_request() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = SessionStore::new(dir.path());
    let (id, _) = store.create(&meta()).expect("create session");

    let provider = MockProvider::text("ok");
    let tools = ToolRegistry::default();
    let policy = Policy::default();
    let inbox = Arc::new(Inbox::new());
    // Steering pushed before the turn starts must be claimed by the first
    // model request, appended after the original input.
    let steered = inbox.steer("steer me".to_string(), Vec::new());

    let mut options = options(&id, dir.path());
    options.inbox = Some(inbox.clone());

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
        options,
        |_| {},
    )
    .await
    .expect("run turn");

    let requests = provider.requests();
    assert!(!requests.is_empty(), "the provider saw a request");
    let texts = user_texts(&requests[0].messages);
    assert!(texts.iter().any(|text| text.contains("hi")), "{texts:?}");
    assert!(
        texts.iter().any(|text| text.contains("steer me")),
        "the steering message must reach the model request: {texts:?}"
    );

    // The steering message is durable in the transcript as a second user
    // message, marked as a segment boundary and linked to the inbox item.
    let loaded = store.load(&id).expect("load session");
    let messages: Vec<_> = loaded
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::UserMessage(message) => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(messages.len(), 2, "input + steering message");
    assert!(!messages[0].starts_segment, "the input does not split");
    assert_eq!(messages[1].queued_id.as_deref(), Some(steered.id.as_str()));
    assert!(messages[1].starts_segment, "steering opens a segment");
}
