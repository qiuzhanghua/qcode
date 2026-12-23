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
        !events.iter().any(|event| matches!(
            &event.kind,
            EventKind::Error(error) if error.kind == "context_overflow"
        )),
        "an internal compaction retry must not surface as an error event"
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
        !events.iter().any(|event| matches!(
            &event.kind,
            EventKind::Error(error) if error.kind == "compaction_empty"
        )),
        "an internally handled empty summary must not surface as an error event"
    );
}

/// 一轮里跑上百次工具调用时，「保留最近两轮」会把压缩变成原地换摘要。
///
/// 2026-12-10 现场（会话 01M8AKRC189KZPQ8EAQA8ZTX8Y，quickjs-rs）：turn 176 与
/// 177 各 130 次工具调用，两轮的体量就有 20 万 token，而窗口是 128k。边界一直停
/// 在同一个 seq，于是同一轮里压了 64 次，每次都是「区间 5..64779 的摘要」换掉
/// 「同一区间的旧摘要」，上下文从 20 万涨到 24 万，最后 provider 回
/// `上下文窗口已经超出`，整轮连同用户的下一条消息一起没了。
///
/// 现在保留轮数按预算逐级降档（2 → 1 → 只留最后一步），所以压一次就真的往下走；
/// 最小档位仍放不下时记一条 `compaction_insufficient` 并关掉本轮剩余的压缩，而
/// 不是继续每轮白花一次模型调用。
#[tokio::test]
async fn a_long_turn_is_compacted_towards_a_smaller_kept_window_instead_of_looping() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("data"));
    let (session, _) = store.create(&meta()).expect("create session");
    let mut seq = 1;

    // 前两轮：短。
    for turn in 1..=2u32 {
        append(
            &store,
            &session,
            &mut seq,
            turn,
            EventKind::TurnStarted(TurnStarted {
                input: format!("turn {turn}"),
            }),
        );
        append(
            &store,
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
            &store,
            &session,
            &mut seq,
            turn,
            EventKind::AssistantMessage(AssistantMessage {
                blocks: vec![ContentBlock::Text {
                    text: format!("OLD-{turn}"),
                }],
                provider_raw: json!({}),
                usage: Usage::default(),
            }),
        );
    }

    // 第三轮：一个很长的回合，200 个各 400 汉字的消息 —— 只这一轮就 8 万 token。
    append(
        &store,
        &session,
        &mut seq,
        3,
        EventKind::TurnStarted(TurnStarted {
            input: "the long one".into(),
        }),
    );
    append(
        &store,
        &session,
        &mut seq,
        3,
        EventKind::UserMessage(UserMessage {
            starts_segment: false,
            queued_id: None,
            text: "the long one".into(),
            attachments: Vec::new(),
            continuation: None,
            question_reply: None,
            scheduled: None,
            goal_round: None,
        }),
    );
    for step in 1..=200u32 {
        let mut event = Event::new(
            {
                seq += 1;
                seq
            },
            &session,
            3,
            EventKind::AssistantMessage(AssistantMessage {
                blocks: vec![ContentBlock::Text {
                    text: "汉".repeat(400),
                }],
                provider_raw: json!({}),
                usage: Usage::default(),
            }),
        );
        event.step = step;
        store.append(&event).expect("append");
    }
    append(
        &store,
        &session,
        &mut seq,
        3,
        EventKind::TurnEnded(TurnEnded {
            status: TurnStatus::Completed,
            usage: Usage::default(),
            cost_usd: 0.0,
            pause: None,
        }),
    );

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
            // 78% 的阈值是 78 000，而第三轮一个人就 8 万：留两轮放不下、留一轮
            // 也放不下，只有「只留最后一步」才装得下。
            context_window: Some(100_000),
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
    let compactions: Vec<_> = events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::Compaction(compaction) => Some(compaction),
            _ => None,
        })
        .collect();
    assert_eq!(
        compactions.len(),
        1,
        "一轮里只该压一次：再压就是拿同一区间的摘要换旧摘要"
    );
    let compaction = compactions[0];
    // 第三轮从 seq 7 开始、有 200 条消息。留两轮切在 seq 4（replaced_to = 3），
    // 只留最后一步才切到第三轮末尾 —— 断言必须能区分这两者。
    assert!(
        compaction.replaced_to > 100,
        "边界必须真的降到「只留最后一步」（replaced_to = {}）",
        compaction.replaced_to
    );
    // 降档成功找到了装得下的档位，就不该有「压完还超」那条事件。
    assert!(
        !events.iter().any(|event| matches!(
            &event.kind,
            EventKind::Error(error) if error.kind == "compaction_insufficient"
        )),
        "降档能找到装得下的边界，不该报 compaction_insufficient：{:?}",
        events
            .iter()
            .filter_map(|event| match &event.kind {
                EventKind::Error(error) => Some(error.message.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    );

    // 回放只看到一份摘要 —— 现场那种「64 份摘要叠在一起」不能再出现。
    let rebuilt = history::messages_from_events(&events);
    let summaries = rebuilt
        .iter()
        .filter(|message| {
            message.blocks.iter().any(|block| {
                matches!(
                    block,
                    ContentBlock::Text { text }
                        if text.starts_with("Conversation summary (compacted):")
                )
            })
        })
        .count();
    assert_eq!(summaries, 1, "上下文里只该有一份摘要");
}
