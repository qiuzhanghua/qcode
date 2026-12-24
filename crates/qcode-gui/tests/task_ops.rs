//! 任务行状态与「等 turn 结束再落盘」的决策逻辑（ADR-0058 §7）。

use qcode_core::event::{
    AssistantMessage, Event, EventKind, ToolCall, TurnEnded, TurnStarted, TurnStatus,
};
use qcode_gui::task_ops::{
    Destination, TaskState, destination, edit_must_wait, marks_unread, park_slot, task_state,
};
use qcode_ui_bridge::{ApprovalView, SessionTarget, UiEvent};

fn event(kind: EventKind) -> UiEvent {
    UiEvent::Event(Event::new(1, "s", 1, kind))
}

fn turn_ended() -> UiEvent {
    event(EventKind::TurnEnded(TurnEnded {
        status: TurnStatus::Completed,
        usage: Default::default(),
        cost_usd: 0.0,
        pause: None,
    }))
}

fn assistant_message() -> UiEvent {
    event(EventKind::AssistantMessage(AssistantMessage {
        blocks: Vec::new(),
        provider_raw: serde_json::Value::Null,
        usage: Default::default(),
    }))
}

#[test]
fn running_wins_over_every_other_state() {
    assert_eq!(task_state(true, false, false), TaskState::Running);
    assert_eq!(task_state(true, false, true), TaskState::Running);
    assert_eq!(
        task_state(true, true, true),
        TaskState::WaitingApproval,
        "an approval blocks the engine, so it is the more useful badge"
    );
}

#[test]
fn an_unread_session_that_stopped_is_unread_not_running() {
    assert_eq!(task_state(false, false, true), TaskState::Unread);
    assert_eq!(task_state(false, false, false), TaskState::Idle);
}

#[test]
fn only_a_running_task_has_to_queue_its_edits() {
    // The point of §7: another task running must not delay this one's rename.
    assert!(edit_must_wait(TaskState::Running));
    assert!(edit_must_wait(TaskState::WaitingApproval));
    assert!(!edit_must_wait(TaskState::Unread));
    assert!(!edit_must_wait(TaskState::Idle));
}

#[test]
fn turn_boundaries_and_final_messages_mark_unread() {
    assert!(marks_unread(&turn_ended()));
    assert!(marks_unread(&assistant_message()));
    assert!(marks_unread(&UiEvent::TurnFailed {
        message: "provider exploded".to_string(),
    }));
}

#[test]
fn work_in_progress_does_not_mark_unread() {
    assert!(!marks_unread(&event(EventKind::TurnStarted(TurnStarted {
        input: "question".to_string(),
    }))));
    assert!(!marks_unread(&event(EventKind::ToolCall(ToolCall {
        call_id: "c1".to_string(),
        name: "shell".to_string(),
        arguments: serde_json::Value::Null,
    }))));
    assert!(!marks_unread(&UiEvent::Delta(
        qcode_core::engine::Delta::Text("partial".to_string())
    )));
    assert!(!marks_unread(&UiEvent::Approval(ApprovalView {
        call_id: "c1".to_string(),
        tool: "shell".to_string(),
        summary: String::new(),
        reason: String::new(),
        rule_id: None,
        argv: None,
        cwd: None,
        workspace_roots: Vec::new(),
        requested_scope: None,
        justification: None,
        judged: false,
        judge_reason: None,
    })));
    // 只说话不动 turn 的事件不是「这个任务有话说」：turn 还在跑，未读要点亮
    // 等它自己结束。把它们算进未读会在跑到一半时给任务行点上红点。
    assert!(!marks_unread(&UiEvent::Notice {
        message: "无法切换到 openai".to_string(),
    }));
}

/// 草稿发出第一条消息：引擎新建的会话名还不在屏上，按 target 分流会把它算成
/// 后台会话，窗口就永远停在草稿上（ADR-0058 §7 的回归）。
#[test]
fn session_changed_is_window_level_even_when_its_session_is_not_on_screen() {
    let changed = UiEvent::SessionChanged {
        id: Some("01NEW".to_string()),
    };
    assert_eq!(
        destination(&changed, false, false, true),
        Destination::Window
    );
    assert_eq!(
        destination(&changed, false, true, true),
        Destination::Window
    );
    assert_eq!(
        destination(&changed, true, false, true),
        Destination::Window
    );
    assert_eq!(
        destination(&changed, false, false, false),
        Destination::Window
    );
}

#[test]
fn background_events_stay_in_the_background() {
    let delta = UiEvent::Delta(qcode_core::engine::Delta::Text("partial".to_string()));
    assert_eq!(
        destination(&delta, false, false, true),
        Destination::Background
    );
    assert_eq!(
        destination(&delta, true, false, true),
        Destination::OnScreen
    );
}

#[test]
fn a_parked_session_keeps_its_own_view() {
    let delta = UiEvent::Delta(qcode_core::engine::Delta::Text("partial".to_string()));
    assert_eq!(destination(&delta, false, true, true), Destination::Parked);
}

#[test]
fn a_draft_event_with_no_session_has_nowhere_to_go() {
    let delta = UiEvent::Delta(qcode_core::engine::Delta::Text("partial".to_string()));
    assert_eq!(destination(&delta, false, false, false), Destination::Draft);
}

/// 有内容的草稿必须能停放（ADR-0058 §4 的回归）。
///
/// 原来 `park_and_clear` 只问 `active`：草稿没有会话 id，于是每次切任务都
/// 直接丢掉刚打的字。用户看到的是「点了一下侧栏，输入框空了」。
#[test]
fn an_unsent_draft_parks_instead_of_being_dropped() {
    assert_eq!(
        park_slot(None, true),
        Some(SessionTarget::Draft),
        "a draft with typed text has somewhere to go: its own slot"
    );
}

/// 空草稿照旧丢掉：留着它只会让下一次 `+` 装回一个空输入框，而不是建任务。
#[test]
fn an_empty_draft_is_still_dropped() {
    assert_eq!(park_slot(None, false), None);
}

/// 真任务不看有没有内容：它的键是会话 id，内容归它自己的视图。
#[test]
fn a_session_parks_under_its_id_even_with_an_empty_composer() {
    assert_eq!(
        park_slot(Some("01J8ZK"), false),
        Some(SessionTarget::Session("01J8ZK".to_string()))
    );
}

/// 草稿键不是哨兵字符串：一个真名叫 `"draft"` 的会话必须落在另一个槽位上，
/// 否则它的视图和草稿会互相覆盖。
#[test]
fn a_session_named_draft_does_not_share_the_draft_slot() {
    let session = park_slot(Some("draft"), false);
    assert_eq!(session, Some(SessionTarget::Session("draft".to_string())));
    assert_ne!(session, Some(SessionTarget::Draft));
}
