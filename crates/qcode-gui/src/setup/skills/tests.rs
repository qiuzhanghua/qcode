//! The two pure decisions behind the 技能 switches (ADR-0110 §5/§6).
//!
//! They live in `skills.rs` outside `impl SetupView` precisely so they can be
//! tested here: the view methods need a `Window`, and this crate's headless
//! harness cannot be built on this machine (its `test-support` pulls a
//! `proptest ^1.12` the mirror does not carry). Splitting the decision out from
//! the `Context::notify` around it is what makes the behaviour checkable at all.

use super::{
    SKILLS_PAGE_WINDOW, SkillSummary, skill_page_count, skill_page_window, stale_disabled,
    toggle_disabled,
};

fn row(key: &str, name: &str) -> SkillSummary {
    SkillSummary {
        key: key.to_string(),
        name: name.to_string(),
        source: "user".to_string(),
        description: String::new(),
        location: "/x".to_string(),
        files: Vec::new(),
        served: false,
        disabled: false,
    }
}

#[test]
fn switching_a_skill_off_appends_its_key() {
    let keys = toggle_disabled(&[], "pdf", false);
    assert_eq!(keys, ["pdf"]);
}

#[test]
fn switching_a_skill_on_removes_only_its_key() {
    let raw = ["pdf".to_string(), "docs".to_string()];
    let keys = toggle_disabled(&raw, "pdf", true);
    assert_eq!(keys, ["docs"], "the other switch keeps its state");
}

#[test]
fn switching_off_twice_does_not_duplicate_the_entry() {
    let raw = ["pdf".to_string()];
    let keys = toggle_disabled(&raw, "pdf", false);
    assert_eq!(keys, ["pdf"], "one skill, one entry — not two");
}

/// The config is hand-editable, so the same skill can arrive spelled with
/// whitespace. Comparing parsed forms is what keeps a stray duplicate out.
#[test]
fn an_untidy_entry_is_recognised_as_the_same_key() {
    let raw = ["  pdf  ".to_string()];
    let keys = toggle_disabled(&raw, "pdf", true);
    assert!(
        keys.is_empty(),
        "the padded entry is the same skill: {keys:?}"
    );
}

/// A blank entry means nothing, and the switch is not the place to fix it: the
/// key is dropped rather than silently deleted, so 「清理」 decides what to do
/// with an entry nobody can parse.
#[test]
fn a_blank_entry_is_kept_for_the_clean_up_button_to_decide() {
    let raw = ["   ".to_string(), "pdf".to_string()];
    let keys = toggle_disabled(&raw, "pdf", false);
    assert_eq!(
        keys,
        ["   ", "pdf"],
        "a switch flips one skill; it does not police the rest of the file"
    );
}

#[test]
fn a_scoped_key_only_touches_its_own_origin() {
    let raw = ["user:report".to_string(), "mcp:github:report".to_string()];
    let keys = toggle_disabled(&raw, "mcp:github:report", true);
    assert_eq!(keys, ["user:report"], "the local one stays off");
}

#[test]
fn an_entry_that_matches_a_row_is_not_stale() {
    let rows = [row("pdf", "pdf"), row("user:report", "report")];
    let raw = ["pdf".to_string(), "report".to_string()];
    assert!(
        stale_disabled(&raw, &rows).is_empty(),
        "a bare name matches the row with that name"
    );
}

#[test]
fn an_entry_that_matches_nothing_is_stale() {
    let rows = [row("pdf", "pdf")];
    let raw = ["pdf".to_string(), "ghost".to_string()];
    assert_eq!(
        stale_disabled(&raw, &rows),
        ["ghost"],
        "a renamed server or a typo has to stay visible to be fixable"
    );
}

#[test]
fn an_unparseable_entry_is_stale() {
    let rows = [row("pdf", "pdf")];
    let raw = ["   ".to_string()];
    assert_eq!(stale_disabled(&raw, &rows).len(), 1);
}

/// One row per skill means the qualified key is the only identity a switch can
/// write; a bare name would hit both origins.
#[test]
fn a_qualified_entry_does_not_match_a_different_origin() {
    let rows = [row("user:report", "report")];
    let raw = ["mcp:github:report".to_string()];
    assert_eq!(
        stale_disabled(&raw, &rows),
        ["mcp:github:report"],
        "the served one is gone; its entry is stale, the local row is another skill"
    );
}

/// 页码窗口：页数不超过 10 就全列；超过时窗口固定 10 个，选中页尽量居中。
/// 20 页时第 1~6 页都看 1-10，第 7 页滑到 2-11，最后四页看 11-20。
#[test]
fn the_page_window_keeps_the_current_page_in_the_middle() {
    assert_eq!(skill_page_window(1, 1), 1..=1);
    assert_eq!(skill_page_window(1, 10), 1..=10);
    assert_eq!(
        skill_page_window(4, 3),
        1..=3,
        "越界的 current 不该撑破窗口"
    );
    for current in 1..=6 {
        assert_eq!(skill_page_window(current, 20), 1..=10, "current={current}");
    }
    assert_eq!(skill_page_window(7, 20), 2..=11);
    assert_eq!(skill_page_window(10, 20), 5..=14);
    assert_eq!(skill_page_window(11, 20), 6..=15);
    for current in 17..=20 {
        assert_eq!(skill_page_window(current, 20), 11..=20, "current={current}");
    }
}

/// 页数向上取整，且永远至少一页：空列表也要让页码条有个数可数。
#[test]
fn the_page_count_rounds_up_and_never_reaches_zero() {
    assert_eq!(skill_page_count(0), 1);
    assert_eq!(skill_page_count(1), 1);
    assert_eq!(skill_page_count(5), 1);
    assert_eq!(skill_page_count(6), 2);
    assert_eq!(skill_page_count(100), 20);
}

/// 窗口的硬约束：宽度恒为上限、一定含当前页、一定落在 `1..=total` 内。
#[test]
fn the_page_window_always_fits_the_list() {
    for total in 11..=40 {
        for current in 1..=total {
            let window = skill_page_window(current, total);
            assert_eq!(
                window.clone().count(),
                SKILLS_PAGE_WINDOW,
                "total={total} current={current} window={window:?}"
            );
            assert!(
                window.contains(&current),
                "total={total} current={current} window={window:?}"
            );
            assert!(
                *window.start() >= 1 && *window.end() <= total,
                "total={total} current={current} window={window:?}"
            );
        }
    }
}
