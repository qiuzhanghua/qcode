//! Diagnostics for provider-side protocol failures.
//!
//! The streaming tool-arguments accumulators (`openai_compat`, `anthropic`)
//! concatenate delta fragments and parse the result once at the end of the
//! stream. When that parse fails, serde's message alone says *where* the JSON
//! stopped but not *what* was there. The two failure shapes are
//! distinguishable only by looking at the raw string:
//!
//! - `EOF while parsing` — the JSON never closed (a truncated stream);
//! - `trailing characters` — the JSON is complete and extra characters follow
//!   it (a gateway that replayed the full arguments instead of deltas, or a
//!   model that kept talking after the closing brace).
//!
//! [`tool_arguments_error`] embeds a bounded window around the error position
//! in both the error and a `warn` log line, so the raw text that serde choked
//! on is visible to whoever reads the log or the error.

use qcode_core::provider::ProviderError;

/// Half of the snippet window on each side of the error position, in
/// characters. Bounded so a pathological payload cannot blow up the log line
/// (the kernel redacts secrets on the fully rendered line, and the window is
/// what actually needs reading).
const SNIPPET_HALF: usize = 200;

/// Build the `ProviderError::Protocol` for a tool-arguments parse failure,
/// logging a diagnostic with the raw payload around the error position.
pub(crate) fn tool_arguments_error(
    tool: &str,
    raw: &str,
    err: &serde_json::Error,
) -> ProviderError {
    let position = byte_offset(raw, err.line(), err.column());
    let snippet = window_around(raw, position);
    tracing::warn!(
        tool = tool,
        raw_len = raw.len(),
        line = err.line(),
        column = err.column(),
        position = position,
        snippet = %snippet,
        "tool arguments are not valid JSON",
    );
    ProviderError::Protocol(format!(
        "tool arguments for {tool} are not valid JSON: {err}; raw around the error: {snippet}"
    ))
}

/// Map serde's 1-based line/column back to a byte offset into `raw`.
///
/// `serde_json` 1.0.157 no longer exposes `Error::position()`, so the offset
/// has to be reconstructed. For `from_str` (the `StrRead` path this crate
/// always takes) the reported column is a byte offset within the line —
/// `trailing characters at line 1 column 701` points at the byte right after
/// a 700-byte value. Walking the newlines and adding the column reproduces
/// that; the ±1 wobble between peek- and direct-error reporting sits inside
/// the diagnostic window and is harmless.
fn byte_offset(raw: &str, line: usize, column: usize) -> usize {
    let mut line_start = 0usize;
    for _ in 1..line {
        match raw[line_start..].find('\n') {
            Some(i) => line_start += i + 1,
            None => break,
        }
    }
    // Slicing at `line_start` is safe: it is always just after a `\n` (or 0),
    // and everything before it is valid UTF-8.
    let line_end = raw[line_start..]
        .find('\n')
        .map(|i| line_start + i)
        .unwrap_or(raw.len());
    (line_start + column.saturating_sub(1)).clamp(line_start, line_end)
}

/// A bounded character window around `position` (a byte offset into `raw`),
/// with ellipses on the clipped sides. The window lands on character
/// boundaries so a multi-byte char is never cut in half.
fn window_around(raw: &str, position: usize) -> String {
    let byte_pos = position.min(raw.len());
    // serde reports byte offsets; walk to the nearest char boundary at or
    // before the position so the following slice is always valid UTF-8.
    let char_pos = raw[..byte_pos].chars().count();
    let chars: Vec<char> = raw.chars().collect();

    let start = char_pos.saturating_sub(SNIPPET_HALF);
    let end = (char_pos + SNIPPET_HALF).min(chars.len());

    let mut out: String = chars[start..end].iter().collect();
    if start > 0 {
        out.insert(0, '…');
    }
    if end < chars.len() {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trailing_characters_show_the_extra_text() {
        // A complete JSON object followed by a second one: the gateway
        // replayed the full arguments instead of a delta.
        let raw = r#"{"path": "src/main.rs"}{"path": "src/main.rs"}"#;
        let err = serde_json::from_str::<serde_json::Value>(raw).unwrap_err();
        assert!(err.to_string().contains("trailing characters"), "{err}");

        let error = tool_arguments_error("read_file", raw, &err);
        match error {
            ProviderError::Protocol(message) => {
                assert!(message.contains("trailing characters"), "{message}");
                // The snippet shows the second object — the extra data.
                assert!(message.contains(r#"{"path": "src/main.rs"}"#), "{message}");
            }
            other => panic!("expected Protocol, got {other:?}"),
        }
    }

    #[test]
    fn eof_error_shows_the_unclosed_tail() {
        let raw = r#"{"path": "src/main.rs""#;
        let err = serde_json::from_str::<serde_json::Value>(raw).unwrap_err();
        assert!(err.is_eof(), "{err}");

        let error = tool_arguments_error("read_file", raw, &err);
        match error {
            ProviderError::Protocol(message) => {
                assert!(message.contains("EOF"), "{message}");
                assert!(message.contains("src/main.rs"), "{message}");
            }
            other => panic!("expected Protocol, got {other:?}"),
        }
    }

    #[test]
    fn long_payload_is_clipped_with_ellipses() {
        // 错误位置在**远离起点**的地方：先是一个完整的值，再是足够长的空白
        // （serde 允许尾随空白），最后才是让 serde 报 trailing characters 的 `{}`。
        // 这样窗口左端被截断，摘要必须带省略号。
        let padding = " ".repeat(SNIPPET_HALF + 50);
        let raw = format!("{{\"x\": 1}}{padding}{{}}");
        let err = serde_json::from_str::<serde_json::Value>(&raw).unwrap_err();
        assert!(err.to_string().contains("trailing characters"), "{err}");

        let error = tool_arguments_error("t", &raw, &err);
        match error {
            ProviderError::Protocol(message) => {
                assert!(message.contains('…'), "{message}");
            }
            other => panic!("expected Protocol, got {other:?}"),
        }
    }

    #[test]
    fn position_beyond_end_is_clamped() {
        let raw = r#"{"a": 1}"#;
        // A position past the end behaves like the end itself: no panic, and
        // the whole payload fits the window.
        let snippet = window_around(raw, 10_000);
        assert_eq!(snippet, raw);
    }

    #[test]
    fn multi_byte_char_position_is_a_char_boundary() {
        // serde positions are byte offsets; the window must not slice a
        // multi-byte char in half even when the position lands right after it.
        let raw = "{\"内容\": \"你好世界\"}{\"x\": 1}";
        let err = serde_json::from_str::<serde_json::Value>(raw).unwrap_err();
        let snippet = window_around(raw, byte_offset(raw, err.line(), err.column()));
        assert!(snippet.contains('好'), "{snippet}");
        assert!(!snippet.contains('\u{fffd}'), "{snippet}");
    }

    #[test]
    fn byte_offset_reproduces_serde_columns() {
        // 700-byte value followed by garbage: serde reports the trailing
        // characters at column 701 (one past the value), which must map back
        // to the byte where the garbage starts.
        let value = r#"{"path": "x"}"#;
        let padding = " ".repeat(700 - value.len());
        let raw = format!("{value}{padding}{{}}");
        let err = serde_json::from_str::<serde_json::Value>(&raw).unwrap_err();
        assert_eq!(err.line(), 1, "{err}");
        assert_eq!(err.column(), 701, "{err}");

        let offset = byte_offset(&raw, err.line(), err.column());
        assert_eq!(offset, 700, "byte offset must land on the trailing `{{`");
        let snippet = window_around(&raw, offset);
        // 载荷里是字面的 `{}`（不是 format-string 的 `{{}}`）；窗口左端被截断，
        // 因此带省略号。
        assert!(snippet.contains("{}"), "{snippet}");
        assert!(snippet.contains('…'), "{snippet}");
    }
}
