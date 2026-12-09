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
/// Cap on the transcript handed to the summarizer.
const SUMMARY_INPUT_CHARS: usize = 60_000;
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

/// Seq of the first event that must stay verbatim: the start of the last
/// `keep` turns. `None` when there is nothing older to replace.
pub fn keep_from(events: &[Event], keep: usize) -> Option<u64> {
    let turn_starts: Vec<u64> = events
        .iter()
        .filter(|event| matches!(event.kind, EventKind::TurnStarted(_)))
        .map(|event| event.seq)
        .collect();
    if turn_starts.len() <= keep {
        return None;
    }
    let boundary = turn_starts[turn_starts.len() - keep];
    let has_old_messages = events
        .iter()
        .any(|event| event.seq < boundary && is_message_event(&event.kind));
    has_old_messages.then_some(boundary)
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
