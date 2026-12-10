//! Context compaction.
//!
//! The event log is append-only, so compaction is recorded as an event that
//! names the seq range it replaces. `history::messages_from_events` applies
//! those ranges when rebuilding the provider context, which is what makes
//! replay, resume and forks see the same compacted history.
//!
//! Tokens are estimated from character classes, not from a tokenizer: roughly
//! four Latin characters per token, one token per CJK character. That is
//! deliberately simple and reproducible — no tokenizer dependency, and tests
//! get the same numbers on every machine.

use crate::event::{ContentBlock, Event, EventKind};
use crate::provider::{Message, Role};

/// Stable trigger name written into `compaction` events.
pub const TRIGGER: &str = "context_78_percent";
/// The same, for the compaction a provider's `context_overflow` forced.
pub const TRIGGER_OVERFLOW: &str = "context_overflow";
/// Summary written when a *forced* compaction could not get one from the model.
///
/// Losing the old turns is bad; losing the whole turn (and with it the user's
/// next message) is worse. The text says what happened and what the model must
/// not assume, because a summary-shaped event is all replay will see.
pub const ELIDED_SUMMARY: &str = "Earlier turns were dropped without a summary: the provider \
     rejected this conversation as too large for its context window and the summariser came back \
     empty. Nothing above this line is available any more; do not assume what earlier work \
     concluded, re-read the files you need.";
/// Fraction of the context window that triggers compaction.
pub const THRESHOLD_PERCENT: u64 = 78;
/// Recent turns kept verbatim (the spec asks for two).
pub const KEEP_TURNS: usize = 2;
/// 保留轮数的降档顺序：两轮放不下就留一轮，一轮还放不下就只剩摘要。
///
/// 「最近两轮」是经验值，不是预算保证。一轮可以跑上百次工具调用（2026-12-10
/// 的 quickjs-rs 现场：turn 176 / 177 各 130 次），两轮的体量能超过整个窗口。
/// 那时仍按两轮切，压缩就是拿「区间 5..64779 的摘要」换掉「同一区间的旧摘要」：
/// 上下文既不缩也不减，只是每轮再加一份摘要，一路涨到 24 万 token，最后
/// provider 拒收、整轮连同用户的下一条消息一起失败。
pub const KEEP_LADDER: &[usize] = &[KEEP_TURNS, 1, 0];
/// Cap on the transcript handed to the summarizer.
const SUMMARY_INPUT_CHARS: usize = 60_000;
/// 给「摘要本身」预留的输入预算。
///
/// 摘要不是免费的：压缩完它作为一条 user 消息留在上下文最前面，之后每次请求都要
/// 再付一次。挑保留轮数时把它算进去，否则会出现「压完刚好还压在阈值线上」——
/// 下一轮再压一次，场景原样复现。
pub const SUMMARY_RESERVE_TOKENS: u64 = 4_096;
/// Tool results larger than this are elided before summarization (SPEC §4.6).
const EVICT_TOOL_OUTPUT_CHARS: usize = 4_000;

pub const SUMMARY_SYSTEM: &str = "You compact the earlier part of a coding session for \\
     another model that will continue it. Preserve the user's goal, decisions made, files \\
     changed, open questions and the next step. Be concrete and terse. Reply with the \\
     summary only, no preamble.";

pub fn threshold(window_tokens: u64) -> u64 {
    ((window_tokens as u128 * THRESHOLD_PERCENT as u128) / 100) as u64
}

/// Rough token estimate for a provider message list.
pub fn estimate_tokens(messages: &[Message]) -> u64 {
    messages.iter().map(message_tokens).sum()
}

/// The same estimate for a bare string.
///
/// The system prompt is part of the request but not part of `messages`, so
/// counting only the messages would under-report exactly the sections that grow
/// on their own — AGENTS.md, the skills index and MCP `instructions`
/// (ADR-0068 后果).
pub fn estimate_text_tokens(text: &str) -> u64 {
    tokens_in(text)
}

/// Tokens in one string, from character classes.
///
/// Latin text runs about four characters per token, but CJK does not: one Han
/// character is about one token. Charging Chinese a quarter token per character
/// is what let a 400k-character transcript look like 100k tokens — under a 128k
/// window it never crossed the 78% threshold, so compaction never ran and the
/// provider answered `context_overflow` on a fully grown session instead.
fn tokens_in(text: &str) -> u64 {
    let mut wide = 0u64;
    let mut narrow = 0u64;
    for ch in text.chars() {
        if is_wide(ch) {
            wide += 1;
        } else {
            narrow += 1;
        }
    }
    wide + narrow.div_ceil(4)
}

/// Characters a tokenizer spends about one token on.
///
/// Covers Han, kana, Hangul and the fullwidth forms; the ranges are the usual
/// "wide" set from East-Asian width tables, not a per-tokenizer model.
fn is_wide(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x11FF       // Hangul Jamo
        | 0x2E80..=0x303F     // CJK radicals, punctuation, kana
        | 0x3040..=0x30FF     // Hiragana, Katakana
        | 0x3400..=0x4DBF     // CJK extension A
        | 0x4E00..=0x9FFF     // CJK unified ideographs
        | 0xA000..=0xA4CF     // Yi
        | 0xAC00..=0xD7AF     // Hangul syllables
        | 0xF900..=0xFAFF     // CJK compatibility ideographs
        | 0xFE30..=0xFE4F     // CJK compatibility forms
        | 0xFF00..=0xFF60     // Fullwidth forms
        | 0xFFE0..=0xFFE6     // Fullwidth signs
        | 0x20000..=0x2FA1F   // CJK extension B and beyond
    )
}

fn message_tokens(message: &Message) -> u64 {
    message
        .blocks
        .iter()
        .map(|block| match block {
            ContentBlock::Text { text } | ContentBlock::Reasoning { text, .. } => tokens_in(text),
            ContentBlock::ToolCall {
                name, arguments, ..
            } => tokens_in(name) + tokens_in(&arguments.to_string()),
            // The payload is not sent back to the model, but it is part of the
            // context the provider has to carry.
            ContentBlock::Image { data_base64, .. } => data_base64.len() as u64 / 4,
        })
        .sum()
}

/// Seq of the first event that must stay verbatim for the given rung of
/// [`KEEP_LADDER`]. `None` when there is nothing older to replace.
///
/// `keep == 0` is the last rung: nothing but the newest step stays. It is not
/// "summarise the whole log" — the step is the round the model is answering
/// right now, and dropping its results would make it re-run the call it just
/// made. Logs written before schema v14 have `step == 0` everywhere, so the rung
/// degrades to "the last turn" there.
pub fn keep_from(events: &[Event], keep: usize) -> Option<u64> {
    let turn_starts: Vec<u64> = events
        .iter()
        .filter(|event| matches!(event.kind, EventKind::TurnStarted(_)))
        .map(|event| event.seq)
        .collect();
    if keep == 0 {
        let last_turn = events.iter().map(|event| event.turn).max()?;
        let last_step = events
            .iter()
            .filter(|event| event.turn == last_turn)
            .map(|event| event.step)
            .max()?;
        let boundary = events
            .iter()
            .filter(|event| event.turn == last_turn && event.step == last_step)
            .map(|event| event.seq)
            .min()?;
        let has_old_messages = events
            .iter()
            .any(|event| event.seq < boundary && is_message_event(&event.kind));
        return has_old_messages.then_some(boundary);
    }
    if turn_starts.len() <= keep {
        return None;
    }
    let boundary = turn_starts[turn_starts.len() - keep];
    let has_old_messages = events
        .iter()
        .any(|event| event.seq < boundary && is_message_event(&event.kind));
    has_old_messages.then_some(boundary)
}

/// Where to cut, and whether the cut is enough.
///
/// `over_budget` means even the smallest rung does not fit: compaction cannot
/// bring this conversation under the threshold, so the caller must stop trying
/// rather than summarize the same range again next round.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    pub boundary: u64,
    /// Turns kept verbatim; `KEEP_LADDER` rung that won.
    pub keep: usize,
    pub over_budget: bool,
}

/// Pick the most generous rung of [`KEEP_LADDER`] that fits `budget` tokens.
///
/// The ladder is walked from "two turns verbatim" down to "summary only", so a
/// single huge turn (a hundred tool calls is normal for a long turn) no longer
/// pins the boundary in place: the estimate is what decides, and the result is
/// the *smallest* rung still not fitting when nothing fits.
pub fn plan(events: &[Event], budget: u64) -> Option<Plan> {
    // 摘要的预留也要跟着预算缩：测试里那点小窗口（几百 token）如果硬扣 4096，
    // 任何档位都算「超预算」，选档就退化成永远走最小档。
    let reserve = SUMMARY_RESERVE_TOKENS.min(budget / 4);
    let mut smallest: Option<Plan> = None;
    for &keep in KEEP_LADDER {
        let Some(boundary) = keep_from(events, keep) else {
            continue;
        };
        let kept: Vec<Event> = events
            .iter()
            .filter(|event| event.seq >= boundary)
            .cloned()
            .collect();
        let tokens =
            estimate_tokens(&crate::history::messages_from_events(&kept)).saturating_add(reserve);
        let candidate = Plan {
            boundary,
            keep,
            over_budget: tokens > budget,
        };
        if !candidate.over_budget {
            return Some(candidate);
        }
        smallest = Some(candidate);
    }
    smallest
}

/// First seq before `boundary` that actually contributes a message.
pub fn first_message_seq_before(events: &[Event], boundary: u64) -> Option<u64> {
    events
        .iter()
        .find(|event| event.seq < boundary && is_message_event(&event.kind))
        .map(|event| event.seq)
}

pub fn is_message_event(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::UserMessage(_) | EventKind::AssistantMessage(_) | EventKind::ToolResult(_)
    )
}

/// Render the events before `boundary` as a plain transcript for the
/// summarizer. Old compactions are already folded into their summaries by
/// `messages_from_events`.
pub fn summary_input(events: &[Event], boundary: u64) -> String {
    let mut old: Vec<Event> = events
        .iter()
        .filter(|event| event.seq < boundary)
        .cloned()
        .collect();
    evict_large_tool_outputs(&mut old);
    let messages = crate::history::messages_from_events(&old);
    let mut text = String::new();
    for message in messages {
        let role = match message.role {
            Role::User => "User",
            Role::Assistant => "Assistant",
            Role::Tool => "Tool",
        };
        for block in message.blocks {
            match block {
                ContentBlock::Text { text: chunk }
                | ContentBlock::Reasoning { text: chunk, .. } => {
                    text.push_str(role);
                    text.push_str(": ");
                    text.push_str(&chunk);
                    text.push('\n');
                }
                // Images are never replayed into a summary: the summarizer
                // cannot read them, and their base64 would dwarf the text.
                ContentBlock::Image { .. } => {}
                ContentBlock::ToolCall {
                    name, arguments, ..
                } => {
                    text.push_str(role);
                    text.push_str(" called "); // i18n:keep 送进摘要模型的输入，不是界面文案
                    text.push_str(&name);
                    text.push(' ');
                    text.push_str(&arguments.to_string());
                    text.push('\n');
                }
            }
        }
    }
    truncate_middle(&text, SUMMARY_INPUT_CHARS)
}

/// Hybrid compaction, step one: keep huge tool results out of the summarizer
/// input. Kept turns still see the original event; only the summary prompt is
/// reduced.
fn evict_large_tool_outputs(events: &mut [Event]) {
    for event in events {
        let EventKind::ToolResult(result) = &mut event.kind else {
            continue;
        };
        let total = result.output.chars().count();
        if total > EVICT_TOOL_OUTPUT_CHARS {
            let head: String = result.output.chars().take(1_000).collect();
            result.output =
                format!("{head}\n… (tool output elided before summarization: {total} chars) …");
        }
    }
}

fn truncate_middle(text: &str, limit: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= limit {
        return text.to_string();
    }
    let head: String = chars[..limit / 3].iter().collect();
    let tail: String = chars[chars.len() - (limit * 2 / 3)..].iter().collect();
    format!("{head}\n… (older middle omitted) …\n{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{
        AssistantMessage, ToolMetadata, ToolResult, ToolStatus, TurnStarted, UserMessage,
    };
    use serde_json::json;

    fn event(seq: u64, kind: EventKind) -> Event {
        Event::new(seq, "s", 1, kind)
    }

    fn user(seq: u64, text: &str) -> Event {
        event(
            seq,
            EventKind::UserMessage(UserMessage {
                starts_segment: false,
                queued_id: None,
                text: text.into(),
                attachments: vec![],

                continuation: None,
                question_reply: None,
                scheduled: None,
                goal_round: None,
            }),
        )
    }

    #[test]
    fn threshold_is_78_percent() {
        assert_eq!(threshold(1_000), 780);
        assert_eq!(threshold(128_000), 99_840);
    }

    #[test]
    fn estimates_four_characters_per_token() {
        let message = Message {
            role: Role::User,
            blocks: vec![ContentBlock::Text {
                text: "x".repeat(400),
            }],
            tool_call_id: None,
        };
        assert_eq!(estimate_tokens(&[message]), 100);
    }

    /// 中文不能按「四字符一 token」算：一个汉字约一个 token，差四倍。
    ///
    /// 差这四倍的后果不是「估得不准」，是压缩永不触发 —— 40 万字的会话在
    /// 128k 窗口下估出来 10 万，永远够不到 78% 的阈值，于是一直发到 provider
    /// 直接回 `context_overflow`，整轮失败（2026-12-08 现场）。
    #[test]
    fn estimates_one_token_per_cjk_character() {
        let han = |text: &str| estimate_text_tokens(text);
        // 400 个汉字 = 400 tokens，不是 100。
        assert_eq!(han(&"中".repeat(400)), 400);
        // 混排按字符类分别算：400 汉字 + 400 拉丁 = 400 + 100。
        let mixed = format!("{}{}", "汉".repeat(400), "x".repeat(400));
        assert_eq!(han(&mixed), 500);
        // 全角标点、假名、谚文同样算宽字符。
        assert_eq!(han("，。！"), 3);
        assert_eq!(han("ひらがな"), 4);
        assert_eq!(han("한글"), 2);
        // 拉丁文本的旧口径不变（四字符一 token），只是向上取整。
        assert_eq!(han("abc"), 1);
        assert_eq!(han(""), 0);
    }

    #[test]
    fn keeps_the_last_two_turns() {
        let events = vec![
            event(
                1,
                EventKind::SessionStarted(crate::event::SessionStarted {
                    model: "m".into(),
                    provider: "p".into(),
                    cwd: "/".into(),
                    version: "0".into(),
                    parent: None,
                }),
            ),
            event(
                2,
                EventKind::TurnStarted(TurnStarted {
                    input: "one".into(),
                }),
            ),
            user(3, "one"),
            event(
                4,
                EventKind::TurnStarted(TurnStarted {
                    input: "two".into(),
                }),
            ),
            user(5, "two"),
            event(
                6,
                EventKind::TurnStarted(TurnStarted {
                    input: "three".into(),
                }),
            ),
            user(7, "three"),
        ];
        // Keep turns "two" and "three"; turn "one" is compactable.
        assert_eq!(keep_from(&events, 2), Some(4));
        assert_eq!(first_message_seq_before(&events, 4), Some(3));
    }

    #[test]
    fn nothing_to_compact_when_only_two_turns_exist() {
        let events = vec![
            event(
                1,
                EventKind::TurnStarted(TurnStarted {
                    input: "one".into(),
                }),
            ),
            user(2, "one"),
            event(
                3,
                EventKind::TurnStarted(TurnStarted {
                    input: "two".into(),
                }),
            ),
            user(4, "two"),
        ];
        assert_eq!(keep_from(&events, 2), None);
    }

    /// 一个长回合（上百次工具调用）钉住「最近两轮」的边界，压缩变成原地换摘要。
    ///
    /// 2026-12-10 现场：turn 176/177 各 130 次工具调用，两轮就是 20 万 token，
    /// 而窗口只有 128k。此时 `keep_from(events, 2)` 的边界一直停在同一个 seq，
    /// 压缩拿同一区间的摘要换旧摘要，上下文每轮再涨一份摘要。
    #[test]
    fn plan_gives_up_kept_turns_until_the_estimate_fits() {
        let mut events = Vec::new();
        let mut seq = 1u64;
        for turn in 1..=3u32 {
            let mut started = event(
                seq,
                EventKind::TurnStarted(TurnStarted {
                    input: format!("turn {turn}"),
                }),
            );
            started.turn = turn;
            events.push(started);
            seq += 1;

            let mut message = user(seq, &format!("turn {turn}"));
            message.turn = turn;
            events.push(message);
            seq += 1;

            // 每一轮都很长：一轮 100 个 400 汉字的消息 ≈ 4 万 token。
            for step in 1..=100u32 {
                let mut assistant = event(
                    seq,
                    EventKind::AssistantMessage(AssistantMessage {
                        blocks: vec![ContentBlock::Text {
                            text: "汉".repeat(400),
                        }],
                        provider_raw: json!({}),
                        usage: Default::default(),
                    }),
                );
                assistant.turn = turn;
                assistant.step = step;
                events.push(assistant);
                seq += 1;
            }
        }

        // 预算宽裕：留两轮（最后两轮约 8 万 token）。
        // 每轮 102 个事件，所以第三轮的 turn_started 在 seq 205，第二轮在 103。
        let chosen = plan(&events, 1_000_000).expect("还有可压的区间");
        assert_eq!(chosen.keep, 2);
        assert_eq!(chosen.boundary, 103, "第二轮 turn_started 的 seq");
        assert!(!chosen.over_budget);

        // 两轮放不下、一轮放不下、最后一步也放不下：降到底，并标记 over_budget。
        let chosen = plan(&events, 500).expect("还有可压的区间");
        assert_eq!(chosen.keep, 0);
        assert!(chosen.over_budget, "最小档位也超预算时必须说出来");
        assert!(chosen.boundary > 205, "边界必须往后走，不能原地换摘要");
    }

    /// 最小档位从「最后一个 turn」改成「最后一步」：一步之内有一百多次调用时，
    /// 整轮不动等于没压。
    #[test]
    fn the_smallest_rung_keeps_only_the_newest_step() {
        let mut events = vec![
            event(
                1,
                EventKind::TurnStarted(TurnStarted {
                    input: "one".into(),
                }),
            ),
            user(2, "one"),
        ];
        for step in 1..=3u32 {
            let mut message = event(
                2 + step as u64,
                EventKind::AssistantMessage(AssistantMessage {
                    blocks: vec![ContentBlock::Text {
                        text: format!("step {step}"),
                    }],
                    provider_raw: json!({}),
                    usage: Default::default(),
                }),
            );
            message.step = step;
            events.push(message);
        }

        let boundary = keep_from(&events, 0).expect("有可压的消息");
        let kept: Vec<&Event> = events
            .iter()
            .filter(|event| event.seq >= boundary)
            .collect();
        assert_eq!(kept.len(), 1, "只留最后一步的事件");
        assert_eq!(kept[0].step, 3);
    }

    /// 老日志（schema v14 之前）没有 step，最小档位退化成「最后一个 turn」。
    #[test]
    fn the_smallest_rung_falls_back_to_the_last_turn_without_steps() {
        let mut events = vec![
            event(
                1,
                EventKind::TurnStarted(TurnStarted {
                    input: "one".into(),
                }),
            ),
            user(2, "one"),
            event(
                3,
                EventKind::AssistantMessage(AssistantMessage {
                    blocks: vec![ContentBlock::Text {
                        text: "汉".repeat(400),
                    }],
                    provider_raw: json!({}),
                    usage: Default::default(),
                }),
            ),
            event(
                4,
                EventKind::TurnStarted(TurnStarted {
                    input: "two".into(),
                }),
            ),
            user(5, "two"),
        ];
        for event in events.iter_mut().skip(3) {
            event.turn = 2;
        }
        let boundary = keep_from(&events, 0).expect("有可压的消息");
        assert_eq!(boundary, 4, "第二个 turn_started（step 全是 0）");
    }

    #[test]
    fn summary_input_uses_roles_and_truncates_the_middle() {
        let events = vec![
            event(
                1,
                EventKind::TurnStarted(TurnStarted { input: "go".into() }),
            ),
            user(2, &"a".repeat(1_000)),
            event(
                3,
                EventKind::AssistantMessage(AssistantMessage {
                    blocks: vec![ContentBlock::ToolCall {
                        call_id: "c1".into(),
                        name: "read_file".into(),
                        arguments: json!({"path": "a"}),
                    }],
                    provider_raw: json!({}),
                    usage: Default::default(),
                }),
            ),
            // A call with no result behind it is dropped on replay (it would
            // otherwise invalidate every later request), so the log has to be
            // a shape a real turn produces: call, then its result.
            event(
                4,
                EventKind::ToolResult(ToolResult {
                    call_id: "c1".into(),
                    status: ToolStatus::Ok,
                    output: "a".into(),
                    metadata: Default::default(),
                    diff: None,
                    images: Vec::new(),
                }),
            ),
        ];
        let text = summary_input(&events, 10);
        assert!(text.contains("User: "));
        assert!(text.contains("Assistant called read_file"));
        assert!(text.len() <= SUMMARY_INPUT_CHARS * 4 + 100);
    }

    #[test]
    fn summary_input_elides_large_tool_results() {
        let huge = "x".repeat(10_000);
        let events = vec![
            event(
                1,
                EventKind::TurnStarted(TurnStarted {
                    input: "go".to_string(),
                }),
            ),
            user(2, "read it"),
            event(
                3,
                EventKind::ToolResult(ToolResult {
                    call_id: "c1".to_string(),
                    status: ToolStatus::Ok,
                    output: huge.clone(),
                    metadata: ToolMetadata::default(),
                    diff: None,
                    images: Vec::new(),
                }),
            ),
            event(
                4,
                EventKind::TurnStarted(TurnStarted {
                    input: "next".to_string(),
                }),
            ),
        ];

        let text = summary_input(&events, 4);
        assert!(text.contains("tool output elided"), "{text}");
        assert!(
            text.len() < 5_000,
            "summary input was not reduced: {}",
            text.len()
        );
    }
}
