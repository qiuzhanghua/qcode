//! 用户自己敲的文本放进 Markdown 视图时的换行。
//!
//! 用户消息是按 Markdown 渲染的（`TextView::markdown`），而 CommonMark 把段落里的
//! **单个换行**当软换行——渲染成一个空格。用户在输入框里敲的换行是内容，不是排版
//! 折叠，所以渲染前把它补成硬换行（行尾两空格）。围栏代码块里的行原样不动：那里的
//! 换行本来就保留，补两空格反而会改到代码内容。

/// 把段内的单换行补成 Markdown 硬换行（行尾两空格）。
///
/// 只动「下一行还有内容」的那种换行：空行本来就分段，行尾已经是两空格或反斜杠的
/// 已经是硬换行，围栏代码块（```` ``` ```` / `~~~`）里一律不动。
pub fn hard_line_breaks(text: &str) -> String {
    if !text.contains('\n') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    let mut fence: Option<char> = None;
    let mut lines = text.split('\n').peekable();
    while let Some(line) = lines.next() {
        let marker = fence_marker(line);
        let inside_fence = fence.is_some();
        match marker {
            // 围栏行本身原样输出，只切换状态：开标记进入围栏，同字符的标记关掉它。
            Some(marker) if fence == Some(marker) => fence = None,
            Some(marker) if fence.is_none() => fence = Some(marker),
            _ => {}
        }
        out.push_str(line);
        let next = lines.peek();
        let next_has_text = next.is_some_and(|next| !next.trim().is_empty());
        if next.is_some()
            && next_has_text
            && !inside_fence
            && marker.is_none()
            && !line.trim().is_empty()
            && !line.ends_with("  ")
            && !line.ends_with('\\')
        {
            out.push_str("  ");
        }
        if next.is_some() {
            out.push('\n');
        }
    }
    out
}

/// 这一行是不是围栏标记（```` ``` ```` 或 `~~~`，三个以上），是则回它用的字符。
fn fence_marker(line: &str) -> Option<char> {
    let trimmed = line.trim_start();
    ['`', '~']
        .into_iter()
        .find(|marker| trimmed.chars().take_while(|c| c == marker).count() >= 3)
}

#[cfg(test)]
mod tests {
    use super::hard_line_breaks;

    #[test]
    fn a_single_newline_becomes_a_hard_break() {
        assert_eq!(hard_line_breaks("第一行\n第二行"), "第一行  \n第二行");
        assert_eq!(
            hard_line_breaks("一\n二\n三"),
            "一  \n二  \n三",
            "每一处单换行都补"
        );
    }

    #[test]
    fn text_without_newlines_is_untouched() {
        assert_eq!(hard_line_breaks("就一行"), "就一行");
    }

    #[test]
    fn a_blank_line_already_ends_the_paragraph() {
        assert_eq!(hard_line_breaks("第一段\n\n第二段"), "第一段\n\n第二段");
    }

    #[test]
    fn an_existing_hard_break_is_not_doubled() {
        assert_eq!(hard_line_breaks("第一行  \n第二行"), "第一行  \n第二行");
        assert_eq!(hard_line_breaks("第一行\\\n第二行"), "第一行\\\n第二行");
    }

    #[test]
    fn code_fences_are_left_alone() {
        let text = "看这段：\n```rust\nlet a = 1;\nlet b = 2;\n```\n就这样";
        let expected = "看这段：  \n```rust\nlet a = 1;\nlet b = 2;\n```\n就这样";
        assert_eq!(hard_line_breaks(text), expected);
    }

    #[test]
    fn a_trailing_newline_stays_a_single_newline() {
        assert_eq!(hard_line_breaks("一行\n"), "一行\n");
    }
}
