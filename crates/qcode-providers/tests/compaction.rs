//! Compaction end-to-end: a session with three archived turns gets its older
//! two summarized before the next provider call, and replay rebuilds the same
//! compacted context.

use qcode_core::approval::AutoApprove;
use qcode_core::engine::{RunOptions, TurnContext, run_turn};
use qcode_core::event::{
    AssistantMessage, ContentBlock, Event, EventKind, SessionStarted, TurnEnded, TurnStarted,
    TurnStatus, Usage, UserMessage,
};
use qcode_core::history;
use qcode_core::policy::Policy;
use qcode_core::store::SessionStore;
use qcode_core::tool::ToolRegistry;
use qcode_providers::MockProvider;
use serde_json::json;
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

fn append(store: &SessionStore, session: &str, seq: &mut u64, turn: u32, kind: EventKind) {
    *seq += 1;
    store
        .append(&Event::new(*seq, session, turn, kind))
        .expect("append event");
}

/// Seed three completed turns, each with a large assistant message so the
/// estimate is well above a tiny test window.
fn seed_three_turns(store: &SessionStore) -> String {
    let (session, _) = store.create(&meta()).expect("create session");
    let mut seq = 1;
    for turn in 1..=3u32 {
        append(
            store,
            &session,
            &mut seq,
            turn,
            EventKind::TurnStarted(TurnStarted {
                input: format!("turn {turn}"),
            }),
        );
        append(
            store,
            &session,
            &mut seq,
            turn,
            EventKind::UserMessage(UserMessage {
                starts_segment: false,
                queued_id: None,
                text: format!("turn {turn}"),
                attachments: Vec::new(),

                continuation: None,
                question_reply: None,
                scheduled: None,
                goal_round: None,
            }),
        );
        append(
            store,
            &session,
            &mut seq,
            turn,
            EventKind::AssistantMessage(AssistantMessage {
                blocks: vec![ContentBlock::Text {
                    text: format!("OLD-{turn} {}", "x".repeat(2_000)),
                }],
                provider_raw: json!({}),
                usage: Usage::default(),
            }),
        );
        append(
            store,
            &session,
            &mut seq,
            turn,
            EventKind::TurnEnded(TurnEnded {
                status: TurnStatus::Completed,
                usage: Usage::default(),
                cost_usd: 0.0,

                pause: None,
            }),
        );
    }
    session
}

#[tokio::test]
async fn old_turns_are_summarized_and_replay_uses_the_summary() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("data"));
    let session = seed_three_turns(&store);

    let provider = MockProvider::scripted(vec![
        vec![
            qcode_core::provider::StreamEvent::Started,
            qcode_core::provider::StreamEvent::TextDelta("SUMMARY".to_string()),
            qcode_core::provider::StreamEvent::Ended {
                stop_reason: qcode_core::provider::StopReason::EndTurn,
            },
        ],
        vec![
            qcode_core::provider::StreamEvent::Started,
            qcode_core::provider::StreamEvent::TextDelta("done".to_string()),
            qcode_core::provider::StreamEvent::Ended {
                stop_reason: qcode_core::provider::StopReason::EndTurn,
            },
        ],
    ]);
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
        RunOptions {
            session_id: &session,
            model: "mock-1",
            input: "fourth".to_string(),
            cwd: dir.path().to_path_buf(),
            max_turns: 4,
            cancel: CancellationToken::new(),
            pricing: None,
            max_cost_usd: None,
            on_delta: None,
            context_window: Some(1_000),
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
    .expect("run turn");

    assert_eq!(outcome.text, "done");

    let events = store.load(&session).unwrap();
    let compaction = events
        .iter()
        .find_map(|event| match &event.kind {
            EventKind::Compaction(compaction) => Some(compaction),
            _ => None,
        })
        .expect("compaction event");
    assert_eq!(compaction.trigger, "context_78_percent");
    assert_eq!(compaction.summary, "SUMMARY");
    assert_eq!(compaction.replaced_from, 3); // first user message of turn 1
    assert_eq!(compaction.replaced_to, 9); // before turn 3 starts at seq 10
    assert!(
        compaction.tokens_after < compaction.tokens_before,
        "compaction did not shrink the context estimate"
    );

    // Replay sees the summary and the two recent turns, never the old text.
    let messages = history::messages_from_events(&events);
    let flattened: String = messages
        .iter()
        .flat_map(|message| message.blocks.iter())
        .map(|block| match block {
            ContentBlock::Text { text } | ContentBlock::Reasoning { text, .. } => text.clone(),
            ContentBlock::ToolCall { .. } => String::new(),
            ContentBlock::Image { .. } => String::new(),
        })
        .collect();
    assert!(flattened.contains("Conversation summary (compacted):"));
    assert!(flattened.contains("SUMMARY"));
    assert!(!flattened.contains("OLD-1"), "old turn survived compaction");
    assert!(flattened.contains("OLD-3"), "recent turn was dropped");

    assert!(matches!(
        events.last().map(|event| &event.kind),
        Some(EventKind::TurnEnded(ended)) if ended.status == TurnStatus::Completed
    ));
}

#[tokio::test]
async fn a_roomy_window_skips_compaction() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("data"));
    let session = seed_three_turns(&store);

    let provider = MockProvider::text("plain");

    let outcome = run_turn(
        TurnContext {
            store: &store,
            provider: &provider,
            tools: &ToolRegistry::default(),
            policy: &Policy::default(),
            approver: &AutoApprove,
            snapshots: None,
            scheduler: None,
            driver: qcode_core::scheduler::DriverStatus::Unknown,
            questioner: None,
        },
        RunOptions {
            session_id: &session,
            model: "mock-1",
            input: "fourth".to_string(),
            cwd: dir.path().to_path_buf(),
            max_turns: 4,
            cancel: CancellationToken::new(),
            pricing: None,
            max_cost_usd: None,
            on_delta: None,
            context_window: Some(10_000_000),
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
    .expect("run turn");

    assert_eq!(outcome.text, "plain");
    assert!(
        !store
            .load(&session)
            .unwrap()
            .iter()
            .any(|event| matches!(event.kind, EventKind::Compaction(_))),
        "compaction ran despite a roomy context window"
    );
}

/// A provider that answers `context_overflow` until it is shown a compacted
/// history, and that can also be told to return an empty summary.
///
/// The real thing is a vendor model refusing a grown session; the mock scripts
/// events, not errors, so this one lives here.
struct OverflowingProvider {
    calls: std::sync::atomic::AtomicUsize,
    /// What the summarizer comes back with: `Some("")` means "no text at all".
    summary: Option<&'static str>,
}

#[async_trait::async_trait]
impl qcode_core::provider::Provider for OverflowingProvider {
    fn name(&self) -> &str {
        "overflowing"
    }

    fn capabilities(&self) -> qcode_core::provider::Capabilities {
        qcode_core::provider::Capabilities {
            tools: true,
            ..qcode_core::provider::Capabilities::default()
        }
    }

    async fn stream(
        &self,
        request: qcode_core::provider::CompletionRequest,
        _cancel: CancellationToken,
    ) -> Result<qcode_core::provider::EventStream, qcode_core::provider::ProviderError> {
        use qcode_core::provider::{ProviderError, StopReason, StreamEvent};
        let summarizer =
            request.system == qcode_core::compact::SUMMARY_SYSTEM && request.tools.is_empty();
        if summarizer {
            let text = self.summary.unwrap_or("SUMMARY");
            return Ok(Box::pin(tokio_stream::iter(vec![
                Ok(StreamEvent::Started),
                Ok(StreamEvent::TextDelta(text.to_string())),
                Ok(StreamEvent::Ended {
                    stop_reason: StopReason::EndTurn,
                }),
            ])));
        }
        // 第一次请求：上下文太大。压缩之后（历史里有 summary 事件）就正常回答。
        let seen_summary = request.messages.iter().any(|message| {
            message.blocks.iter().any(|block| {
                matches!(
                    block,
                    qcode_core::event::ContentBlock::Text { text }
                        if text.contains("Conversation summary (compacted):")
                )
            })
        });
        let call = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if !seen_summary && call == 0 {
            return Err(ProviderError::ContextOverflow);
        }
        Ok(Box::pin(tokio_stream::iter(vec![
            Ok(StreamEvent::Started),
            Ok(StreamEvent::TextDelta("done".to_string())),
            Ok(StreamEvent::Ended {
                stop_reason: StopReason::EndTurn,
            }),
        ])))
    }
}

async fn run_fourth_turn(
    store: &SessionStore,
    session: &str,
    dir: &std::path::Path,
    provider: &dyn qcode_core::provider::Provider,
) -> qcode_core::engine::RunOutcome {
    run_turn(
        TurnContext {
            store,
            provider,
            tools: &ToolRegistry::default(),
            policy: &Policy::default(),
            approver: &AutoApprove,
            snapshots: None,
            scheduler: None,
            driver: qcode_core::scheduler::DriverStatus::Unknown,
            questioner: None,
        },
        RunOptions {
            session_id: session,
            model: "mock-1",
            input: "fourth".to_string(),
            cwd: dir.to_path_buf(),
            max_turns: 4,
            cancel: CancellationToken::new(),
            pricing: None,
            max_cost_usd: None,
            on_delta: None,
            // 窗口给得足够大，估算永远够不到阈值：这条测试要走的是
            // 「provider 说放不下」那条路，不是 78% 那条。
            context_window: Some(10_000_000),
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
    .expect("run turn")
}

/// `context_overflow` 不是「这一轮失败」，是「该压缩了」。
///
/// 2026-12-08 的现场：估算按四字符一 token 算，中文会话被低估到永远够不到 78%
/// 的阈值，压缩不触发，provider 直接回 `context_overflow`，整轮连同用户的下一
/// 条消息一起没了。现在 provider 的这一声拒绝会触发一次强制压缩并重发。
#[tokio::test]
async fn a_context_overflow_compacts_and_retries_instead_of_failing_the_turn() {
    use std::sync::atomic::AtomicUsize;

    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("data"));
    let session = seed_three_turns(&store);
    let provider = OverflowingProvider {
        calls: AtomicUsize::new(0),
        summary: None,
    };

    let outcome = run_fourth_turn(&store, &session, dir.path(), &provider).await;

    assert_eq!(
        outcome.text, "done",
        "the turn did not survive the overflow"
    );

    let events = store.load(&session).unwrap();
    let compaction = events
        .iter()
        .find_map(|event| match &event.kind {
            EventKind::Compaction(compaction) => Some(compaction),
            _ => None,
        })
        .expect("the overflow should have forced a compaction");
    assert_eq!(compaction.trigger, "context_overflow");
    assert_eq!(compaction.summary, "SUMMARY");
    assert!(
        compaction.tokens_after < compaction.tokens_before,
        "the forced compaction did not shrink anything"
    );
    assert!(
        events.iter().any(|event| matches!(
            &event.kind,
            EventKind::Error(error) if error.kind == "context_overflow"
        )),
        "the log should say why it compacted"
    );
    // 被拒的请求不产生 token，所以那一圈不该算掉一次模型调用。
    assert_eq!(outcome.turns, 1, "the rejected request burned a turn");
}

/// 强制压缩拿不到摘要时退化成确定性省略，而不是再发一次同样的请求。
#[tokio::test]
async fn a_forced_compaction_without_a_summary_elides_instead_of_failing() {
    use std::sync::atomic::AtomicUsize;

    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("data"));
    let session = seed_three_turns(&store);
    let provider = OverflowingProvider {
        calls: AtomicUsize::new(0),
        summary: Some(""),
    };

    let outcome = run_fourth_turn(&store, &session, dir.path(), &provider).await;

    assert_eq!(outcome.text, "done");
    let events = store.load(&session).unwrap();
    let compaction = events
        .iter()
        .find_map(|event| match &event.kind {
            EventKind::Compaction(compaction) => Some(compaction),
            _ => None,
        })
        .expect("the forced compaction should still have dropped the old turns");
    assert_eq!(compaction.trigger, "context_overflow");
    assert_eq!(
        compaction.summary,
        qcode_core::compact::ELIDED_SUMMARY,
        "an empty summary is a dead end here; the old turns have to go anyway"
    );
    assert!(
        events.iter().any(|event| matches!(
            &event.kind,
            EventKind::Error(error) if error.kind == "compaction_empty"
        )),
        "the empty summary should still be reported"
    );
}
