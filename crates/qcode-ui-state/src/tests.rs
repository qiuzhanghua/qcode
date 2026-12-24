use qcode_core::event::{
    AssistantMessage, Event, EventKind, SessionStarted, ToolCall, ToolResult, TurnStarted, Usage,
    UserMessage,
};
use serde_json::json;

use super::*;

/// 这些断言钉在一种语言上：`pin_for_tests()` 钉中文（ADR-0105 §6）。
/// 不钉的话，并行测试里谁先跑决定 `CURRENT_LOCALE`，断言会随机红。
fn pin() {
    qcode_i18n::pin_for_tests();
}

fn event(kind: EventKind) -> Event {
    Event::new(1, "s1", 1, kind)
}

/// Send one named key, the way a frontend would: text goes in as input
/// events, everything else as an action.
fn press(app: &mut App, name: &str) -> Option<UiAction> {
    match name {
        "enter" => app.handle_action(AppAction::Submit),
        "esc" => app.handle_action(AppAction::Escape),
        "up" => app.handle_action(AppAction::Up),
        "down" => app.handle_action(AppAction::Down),
        "page-up" | "ctrl-u" => app.handle_action(AppAction::PageUp),
        "page-down" | "ctrl-d" => app.handle_action(AppAction::PageDown),
        "ctrl-c" => app.handle_action(AppAction::Interrupt),
        "ctrl-n" | "shift-enter" | "alt-enter" => app.handle_action(AppAction::Newline),
        "ctrl-end" => app.handle_action(AppAction::ScrollToTail),
        "ctrl-o" => app.handle_action(AppAction::ExpandLastTool),
        "ctrl-t" => app.handle_action(AppAction::CycleContext),
        "ctrl-b" => app.handle_action(AppAction::ToggleChildGroup),
        "ctrl-v" => app.handle_action(AppAction::PasteImage),
        "ctrl-s" => app.handle_action(AppAction::Steer),
        other => {
            let mut chars = other.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) => app.handle_input(InputEvent::Insert(ch)),
                _ => None,
            }
        }
    }
}

fn type_text(app: &mut App, text: &str) {
    app.handle_input(InputEvent::InsertStr(text.to_string()));
}
fn demo_skill() -> SkillView {
    SkillView {
        name: "demo".to_string(),
        source: "config".to_string(),
        description: "demo skill".to_string(),
        dir: "/tmp/demo".to_string(),
        body: "Follow the steps.".to_string(),
        files: vec!["references/x.md".to_string()],
        files_truncated: false,
    }
}

#[test]
fn slash_skills_lists_and_shows_a_skill() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.skills = vec![demo_skill()];

    type_text(&mut app, "/skills");
    assert_eq!(press(&mut app, "enter"), None);
    assert!(!app.status.running);
    assert!(matches!(
        app.blocks.last(),
        Some(Block::Notice(text))
            if text.contains("demo [config]") && text.contains("demo skill")
    ));

    type_text(&mut app, "/skills demo");
    assert_eq!(press(&mut app, "enter"), None);
    assert!(matches!(
        app.blocks.last(),
        Some(Block::Skill(text))
            if text.contains("# Skill: demo")
                && text.contains("references/x.md")
                && text.contains("Follow the steps.")
    ));
}

#[test]
fn slash_skills_reports_unknown_and_empty_cases() {
    pin();
    let mut app = App::new("mock", "mock-1");
    type_text(&mut app, "/skills");
    press(&mut app, "enter");
    assert!(matches!(
        app.blocks.last(),
        Some(Block::Notice(text)) if text.contains("没有发现技能")
    ));

    app.skills = vec![demo_skill()];
    type_text(&mut app, "/skills nope");
    press(&mut app, "enter");
    assert!(matches!(
        app.blocks.last(),
        Some(Block::Notice(text)) if text.contains("不认识的技能 `nope`")
    ));
}

#[test]
fn unknown_slash_command_is_not_sent_to_the_model() {
    pin();
    let mut app = App::new("mock", "mock-1");
    type_text(&mut app, "/nope");
    assert_eq!(press(&mut app, "enter"), None);
    assert!(!app.status.running);
    assert!(matches!(
        app.blocks.last(),
        Some(Block::Notice(text)) if text.contains("不认识的命令 `/nope`")
    ));
}

#[test]
fn slash_skill_name_activates_it_as_a_user_message() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.skills = vec![demo_skill()];

    type_text(&mut app, "/demo 盘点本机");
    let action = press(&mut app, "enter");
    let Some(UiAction::Submit(text)) = action else {
        panic!("expected a submit action");
    };
    assert!(text.starts_with("[skill:demo]\n"));
    assert!(text.contains("Follow the steps."));
    assert!(text.ends_with("盘点本机"));
    assert!(app.status.running);

    app.apply(&event(EventKind::UserMessage(UserMessage {
        starts_segment: false,
        queued_id: None,
        text,
        attachments: Vec::new(),

        continuation: None,
        question_reply: None,
        scheduled: None,
        goal_round: None,
    })));
    assert!(matches!(
        app.blocks.last(),
        Some(Block::Skill(text)) if text == "activated skill demo"
    ));
}

#[test]
fn an_image_attachment_rides_on_the_question_row() {
    pin();
    use qcode_attachments::{AttachmentId, AttachmentRef, ImageMime, ImageRef};

    let mut app = App::new("mock", "mock-1");
    app.status.running = true;
    app.apply(&event(EventKind::TurnStarted(
        qcode_core::event::TurnStarted {
            input: "what is this?".to_string(),
        },
    )));
    let image = ImageRef {
        id: AttachmentId::from_bytes([7; 32]),
        mime: ImageMime::Png,
        bytes: 1234,
        width: 640,
        height: 480,
        origin: None,
        name: Some("shot.png".to_string()),
    };
    app.apply(&event(EventKind::UserMessage(UserMessage {
        starts_segment: true,
        queued_id: None,
        text: "what is this?".to_string(),
        attachments: vec![AttachmentRef::Image(image)],
        continuation: None,
        question_reply: None,
        scheduled: None,
        goal_round: None,
    })));

    let Some(Block::User { images, .. }) = app.blocks.last() else {
        panic!("expected the question row: {:?}", app.blocks);
    };
    let [row] = images.as_slice() else {
        panic!("expected one picture on the question: {images:?}");
    };
    assert_eq!(row.id, "07".repeat(32));
    assert_eq!(row.mime, "image/png");
    assert_eq!((row.width, row.height), (640, 480));
    assert_eq!(row.label, "shot.png");
}

#[test]
fn a_late_question_reply_keeps_its_marker_and_payload_text() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::TurnStarted(
        qcode_core::event::TurnStarted {
            input: "do it".to_string(),
        },
    )));
    let reply = qcode_core::question::QuestionReply {
        call_id: "call_1".to_string(),
        answers: vec![qcode_core::question::AnswerItem {
            id: "ui2".to_string(),
            selected: vec!["A".to_string()],
            custom: None,
        }],
    };
    app.apply(&event(EventKind::UserMessage(UserMessage {
        starts_segment: true,
        queued_id: None,
        text: serde_json::json!({
            "question_reply": {
                "call_id": "call_1",
                "questions": [{ "id": "ui2", "question": "怎么处理？" }],
                "answers": [{ "id": "ui2", "selected": ["A"] }],
            }
        })
        .to_string(),
        attachments: Vec::new(),
        continuation: None,
        question_reply: Some(reply),
        scheduled: None,
        goal_round: None,
    })));
    let Some(Block::User {
        text,
        question_reply,
        ..
    }) = app.blocks.last()
    else {
        panic!("expected a user block: {:?}", app.blocks);
    };
    assert_eq!(
        question_reply.as_ref().map(|reply| reply.call_id.as_str()),
        Some("call_1"),
        "迟到回答的结构化标记必须投影到块上"
    );
    assert!(text.contains("question_reply"), "payload 原文仍在 text 里");
}

#[test]
fn a_file_attachment_rides_on_the_question_row() {
    pin();
    use qcode_attachments::{AttachmentId, AttachmentRef, FileRef};

    let mut app = App::new("mock", "mock-1");
    app.status.running = true;
    app.apply(&event(EventKind::TurnStarted(
        qcode_core::event::TurnStarted {
            input: "read this".to_string(),
        },
    )));
    let file = FileRef {
        id: AttachmentId::from_bytes([9; 32]),
        name: "notes.txt".to_string(),
        bytes: 2048,
    };
    app.apply(&event(EventKind::UserMessage(UserMessage {
        starts_segment: true,
        queued_id: None,
        text: "read this".to_string(),
        attachments: vec![AttachmentRef::File(file)],
        continuation: None,
        question_reply: None,
        scheduled: None,
        goal_round: None,
    })));

    let Some(Block::User { files, .. }) = app.blocks.last() else {
        panic!("expected the question row: {:?}", app.blocks);
    };
    let [row] = files.as_slice() else {
        panic!("expected one file on the question: {files:?}");
    };
    assert_eq!(row.id, "09".repeat(32));
    assert_eq!(row.name, "notes.txt");
    assert_eq!(row.bytes, 2048);
}

#[test]
fn slash_skill_activation_is_rejected_while_running() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.skills = vec![demo_skill()];
    app.status.running = true;

    type_text(&mut app, "/demo");
    assert_eq!(press(&mut app, "enter"), None);
    assert!(matches!(
        app.blocks.last(),
        Some(Block::Notice(text)) if text.contains("已经有一个回合在跑")
    ));
}

#[test]
fn enter_submits_and_clears_the_composer() {
    pin();
    let mut app = App::new("mock", "mock-1");
    for character in "fix tests".chars() {
        press(&mut app, &character.to_string());
    }
    let action = press(&mut app, "enter");
    assert_eq!(action, Some(UiAction::Submit("fix tests".to_string())));
    assert!(app.composer.is_empty());
    assert!(app.blocks.is_empty());
    assert!(app.status.running);
}

#[test]
fn esc_cancels_only_while_running() {
    pin();
    let mut app = App::new("mock", "mock-1");
    assert_eq!(press(&mut app, "esc"), None);

    app.apply(&event(EventKind::TurnStarted(TurnStarted {
        input: "go".to_string(),
    })));
    assert_eq!(press(&mut app, "esc"), Some(UiAction::Cancel));
}

#[test]
fn replay_of_an_unfinished_turn_ends_idle() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::TurnStarted(TurnStarted {
        input: "go".to_string(),
    })));
    assert!(app.status.running, "live TurnStarted still runs");

    // 恢复会话时日志可能停在 TurnStarted，重放结束必须回到空闲。
    app.finish_replay();
    assert!(!app.status.running);
    // 并且把那个没有 TurnEnded 的 turn 封口，避免卡片永远显示 running。
    assert!(!app.turns[0].running());
    assert_eq!(app.turns[0].status, Some(TurnStatus::Cancelled));
}

#[test]
fn ctrl_c_cancels_then_quits() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::TurnStarted(TurnStarted {
        input: "go".to_string(),
    })));

    assert_eq!(press(&mut app, "ctrl-c"), Some(UiAction::Cancel));
    assert_eq!(press(&mut app, "ctrl-c"), Some(UiAction::Quit));
}

#[test]
fn approval_prompt_answers_with_y_or_n() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::ToolCall(ToolCall {
        call_id: "c1".to_string(),
        name: "run_shell".to_string(),
        arguments: json!({"command": "cargo test"}),
    })));
    app.apply(&event(EventKind::ApprovalRequested(
        qcode_core::event::ApprovalRequested {
            call_id: "c1".to_string(),
            rule_id: None,
            reason: "process execution".to_string(),
        },
    )));

    let prompt = app.approval.clone().expect("prompt");
    assert_eq!(prompt.tool, "run_shell");
    assert_eq!(prompt.summary, "cargo test");

    let action = press(&mut app, "y");
    assert_eq!(
        action,
        Some(UiAction::Approve {
            call_id: "c1".to_string(),
            allow: true,
            session: false,
        })
    );
    assert!(app.approval.is_none());
}

#[test]
fn a_answers_allow_for_the_session() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::ToolCall(ToolCall {
        call_id: "c1".to_string(),
        name: "run_shell".to_string(),
        arguments: json!({"command": "cargo test"}),
    })));
    app.apply(&event(EventKind::ApprovalRequested(
        qcode_core::event::ApprovalRequested {
            call_id: "c1".to_string(),
            rule_id: None,
            reason: "process execution".to_string(),
        },
    )));

    assert_eq!(
        press(&mut app, "a"),
        Some(UiAction::Approve {
            call_id: "c1".to_string(),
            allow: true,
            session: true,
        })
    );
    assert!(app.approval.is_none());
}

#[test]
fn composer_supports_cjk_and_shift_enter_newlines() {
    pin();
    let mut app = App::new("mock", "mock-1");
    for character in "中文".chars() {
        press(&mut app, &character.to_string());
    }
    press(&mut app, "shift-enter");
    press(&mut app, "!");
    assert_eq!(app.composer.text(), "中文\n!");

    let action = press(&mut app, "enter");
    assert_eq!(action, Some(UiAction::Submit("中文\n!".to_string())));
    assert!(app.composer.is_empty());
}

#[test]
fn ctrl_n_and_modified_enter_insert_newlines() {
    pin();
    let mut app = App::new("mock", "mock-1");
    press(&mut app, "a");
    press(&mut app, "ctrl-n");
    press(&mut app, "b");
    press(&mut app, "shift-enter");
    press(&mut app, "c");
    press(&mut app, "alt-enter");
    press(&mut app, "d");
    assert_eq!(app.composer.text(), "a\nb\nc\nd");

    let action = press(&mut app, "enter");
    assert_eq!(action, Some(UiAction::Submit("a\nb\nc\nd".to_string())));
}

#[test]
fn page_keys_move_the_scroll_offset() {
    pin();
    let mut app = App::new("mock", "mock-1");
    press(&mut app, "page-up");
    press(&mut app, "page-up");
    assert_eq!(app.scroll, 20);

    press(&mut app, "page-down");
    assert_eq!(app.scroll, 10);

    press(&mut app, "ctrl-u");
    assert_eq!(app.scroll, 20);
    press(&mut app, "ctrl-d");
    assert_eq!(app.scroll, 10);

    press(&mut app, "x");
    assert_eq!(app.scroll, 0);
    assert_eq!(app.composer.text(), "x");
}

#[test]
fn arrows_do_nothing_when_the_draft_is_a_single_line() {
    // 设计变更（PROMPT-HISTORY）：单行草稿 Up/Down 不再滚动 transcript，
    // 也不翻历史/移动内容；滚动保留在 Ctrl-U/Ctrl-D（见 page_keys_move_the_scroll_offset）。
    pin();
    let mut app = App::new("mock", "mock-1");
    type_text(&mut app, "draft");
    app.scroll = 10;
    press(&mut app, "up");
    press(&mut app, "up");
    assert_eq!(app.scroll, 10, "single-line draft arrows must not scroll");
    press(&mut app, "down");
    assert_eq!(app.scroll, 10);
    assert_eq!(
        app.composer.text(),
        "draft",
        "single-line draft arrows must not change the text"
    );
}

#[test]
fn arrows_edit_the_composer_when_the_draft_has_multiple_lines() {
    pin();
    let mut app = App::new("mock", "mock-1");
    type_text(&mut app, "a");
    press(&mut app, "shift-enter");
    type_text(&mut app, "b");
    assert_eq!(app.composer.line_count(), 2);

    press(&mut app, "up");
    assert_eq!(app.scroll, 0, "a multi-line draft keeps the arrow");
    assert_eq!(
        app.composer.cursor(),
        (1, 2),
        "up moves to the previous line"
    );
}

#[test]
fn slash_exit_quits_in_three_spellings() {
    pin();
    for command in ["/exit", "/quit", "/q"] {
        let mut app = App::new("mock", "mock-1");
        type_text(&mut app, command);
        assert_eq!(
            press(&mut app, "enter"),
            Some(UiAction::Quit),
            "{command} should quit"
        );
    }
}

#[test]
fn slash_checkpoint_and_rollback_are_local_actions() {
    pin();
    let mut app = App::new("mock", "mock-1");
    type_text(&mut app, "/checkpoint");
    assert_eq!(press(&mut app, "enter"), Some(UiAction::Checkpoints));

    type_text(&mut app, "/rollback 3");
    assert_eq!(press(&mut app, "enter"), Some(UiAction::Rollback(3)));

    // A turn number is required; the UI explains instead of guessing.
    type_text(&mut app, "/rollback");
    assert_eq!(press(&mut app, "enter"), None);
    let notices: Vec<&str> = app
        .blocks
        .iter()
        .filter_map(|block| match block {
            Block::Notice(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        notices
            .iter()
            .any(|notice| notice.contains("/rollback <turn>")),
        "{notices:?}"
    );
}

#[test]
fn ctrl_v_asks_the_loop_to_paste_an_image() {
    pin();
    let mut app = App::new("mock", "mock-1");

    assert_eq!(press(&mut app, "ctrl-v"), Some(UiAction::PasteImage));
    // The UI has no clipboard access, so the key must not touch the composer.
    assert!(app.composer.text().is_empty());
}

#[test]
fn tool_result_updates_the_matching_row() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::ToolCall(ToolCall {
        call_id: "c1".to_string(),
        name: "run_shell".to_string(),
        arguments: json!({"command": "cargo test"}),
    })));
    app.apply(&event(EventKind::ToolResult(ToolResult {
        call_id: "c1".to_string(),
        status: ToolStatus::Ok,
        output: "ok".to_string(),
        metadata: Default::default(),
        diff: None,
        images: Vec::new(),
    })));

    match app.blocks.last() {
        Some(Block::Tool(tool)) => {
            assert_eq!(tool.status, Some(ToolStatus::Ok));
            assert_eq!(tool.output, "ok");
            assert!(!tool.expanded);
        }
        other => panic!("unexpected block: {other:?}"),
    }

    press(&mut app, "ctrl-o");
    assert!(matches!(app.blocks.last(), Some(Block::Tool(tool)) if tool.expanded));
}

/// ADR-0108 §5: a served skill names its origin on the result, and the row
/// carries it so the transcript can show a badge instead of re-parsing the
/// tool's own text.
#[test]
fn a_tool_result_carries_its_source_onto_the_row() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::ToolCall(ToolCall {
        call_id: "c1".to_string(),
        name: "skill".to_string(),
        arguments: json!({"name": "pdf"}),
    })));
    app.apply(&event(EventKind::ToolResult(ToolResult {
        call_id: "c1".to_string(),
        status: ToolStatus::Ok,
        output: "# Skill: pdf".to_string(),
        metadata: qcode_core::event::ToolMetadata {
            source: Some("mcp:github".to_string()),
            ..Default::default()
        },
        diff: None,
        images: Vec::new(),
    })));

    match app.blocks.last() {
        Some(Block::Tool(tool)) => {
            assert_eq!(tool.source.as_deref(), Some("mcp:github"));
        }
        other => panic!("unexpected block: {other:?}"),
    }
}

#[test]
fn todo_write_result_becomes_a_todo_block() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::ToolCall(ToolCall {
        call_id: "c1".to_string(),
        name: "todo_write".to_string(),
        arguments: json!({"items": [
            {"content": "read spec", "status": "completed"},
            {"content": "build tool", "status": "in_progress"},
            {"content": "run tests"},
        ]}),
    })));
    app.apply(&event(EventKind::ToolResult(ToolResult {
        call_id: "c1".to_string(),
        status: ToolStatus::Ok,
        output: "Todo list (1/3 done):".to_string(),
        metadata: Default::default(),
        diff: None,
        images: Vec::new(),
    })));

    match app.blocks.last() {
        Some(Block::Todo(items)) => {
            assert_eq!(items.len(), 3);
            assert_eq!(items[0].status, qcode_core::todo::TodoStatus::Completed);
            assert_eq!(items[2].content, "run tests");
        }
        other => panic!("unexpected block: {other:?}"),
    }
}

#[test]
fn failed_todo_write_does_not_replace_the_list() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::ToolCall(ToolCall {
        call_id: "c1".to_string(),
        name: "todo_write".to_string(),
        arguments: json!({"items": [{"content": "ok"}]}),
    })));
    app.apply(&event(EventKind::ToolResult(ToolResult {
        call_id: "c1".to_string(),
        status: ToolStatus::Ok,
        output: "Todo list (0/1 done):".to_string(),
        metadata: Default::default(),
        diff: None,
        images: Vec::new(),
    })));
    app.apply(&event(EventKind::ToolCall(ToolCall {
        call_id: "c2".to_string(),
        name: "todo_write".to_string(),
        arguments: json!({"items": [{"content": ""}]}),
    })));
    app.apply(&event(EventKind::ToolResult(ToolResult {
        call_id: "c2".to_string(),
        status: ToolStatus::Error,
        output: "item 1 has empty `content`".to_string(),
        metadata: Default::default(),
        diff: None,
        images: Vec::new(),
    })));

    assert_eq!(
        app.blocks
            .iter()
            .filter(|block| matches!(block, Block::Todo(_)))
            .count(),
        1,
        "{:?}",
        app.blocks
    );
}

#[test]
fn empty_todo_write_clears_the_list_with_a_notice() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::ToolCall(ToolCall {
        call_id: "c1".to_string(),
        name: "todo_write".to_string(),
        arguments: json!({"items": []}),
    })));
    app.apply(&event(EventKind::ToolResult(ToolResult {
        call_id: "c1".to_string(),
        status: ToolStatus::Ok,
        output: "todo list cleared".to_string(),
        metadata: Default::default(),
        diff: None,
        images: Vec::new(),
    })));

    assert!(matches!(
        app.blocks.last(),
        Some(Block::Notice(text)) if text.contains("cleared")
    ));
}

#[test]
fn assistant_text_and_usage_reach_the_transcript() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::AssistantMessage(AssistantMessage {
        blocks: vec![
            ContentBlock::Reasoning {
                text: "thinking".to_string(),
                signature: None,
            },
            ContentBlock::Text {
                text: "done".to_string(),
            },
        ],
        provider_raw: json!({}),
        usage: Usage::default(),
    })));
    assert_eq!(app.blocks.len(), 2);
    assert!(matches!(
        &app.blocks[0],
        Block::Reasoning(entry) if entry.text == "thinking"
    ));
    assert_eq!(app.blocks[1], Block::Assistant("done".to_string()));
    assert_eq!(app.turns.len(), 1);
    assert_eq!(app.turns[0].process, vec![0]);
    assert_eq!(app.turns[0].answer_blocks, vec![1]);
}

#[test]
fn turns_track_input_process_answer_and_usage() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&Event::new(
        1,
        "s1",
        1,
        EventKind::TurnStarted(TurnStarted {
            input: "go".to_string(),
        }),
    ));
    app.apply(&Event::new(
        2,
        "s1",
        1,
        EventKind::UserMessage(UserMessage {
            starts_segment: false,
            queued_id: None,
            text: "go".to_string(),
            attachments: Vec::new(),

            continuation: None,
            question_reply: None,
            scheduled: None,
            goal_round: None,
        }),
    ));
    app.apply(&Event::new(
        3,
        "s1",
        1,
        EventKind::ToolCall(ToolCall {
            call_id: "c1".to_string(),
            name: "read_file".to_string(),
            arguments: json!({"path": "src/lib.rs"}),
        }),
    ));
    app.apply(&Event::new(
        4,
        "s1",
        1,
        EventKind::AssistantMessage(AssistantMessage {
            blocks: vec![
                ContentBlock::Reasoning {
                    text: "look first".to_string(),
                    signature: None,
                },
                ContentBlock::Text {
                    text: "answer".to_string(),
                },
            ],
            provider_raw: json!({}),
            usage: Usage::default(),
        }),
    ));
    app.apply(&Event::new(
        5,
        "s1",
        1,
        EventKind::TurnEnded(qcode_core::event::TurnEnded {
            status: TurnStatus::Completed,
            usage: Usage {
                input_tokens: Some(10),
                output_tokens: Some(3),
                ..Usage::default()
            },
            cost_usd: 0.01,

            pause: None,
        }),
    ));

    assert_eq!(app.turns.len(), 1);
    let turn = &app.turns[0];
    assert_eq!(turn.number, 1);
    assert_eq!(turn.status, Some(TurnStatus::Completed));
    assert!(turn.input_block.is_some());
    assert!(!turn.answer_blocks.is_empty());
    assert_eq!(turn.process.len(), 2);
    assert_eq!(turn.usage.output_tokens, Some(3));
    assert_eq!(turn.cost_usd, 0.01);
}

#[test]
fn steered_follow_up_message_becomes_its_own_turn() {
    pin();
    let mut app = App::new("mock", "mock-1");
    // A 开场：TurnStarted + 输入 + 一个工具调用。
    app.apply(&Event::new(
        1,
        "s1",
        1,
        EventKind::TurnStarted(TurnStarted {
            input: "a".to_string(),
        }),
    ));
    app.apply(&Event::new(
        2,
        "s1",
        1,
        EventKind::UserMessage(UserMessage {
            starts_segment: false,
            queued_id: None,
            text: "A".to_string(),
            attachments: Vec::new(),

            continuation: None,
            question_reply: None,
            scheduled: None,
            goal_round: None,
        }),
    ));
    app.apply(&Event::new(
        3,
        "s1",
        1,
        EventKind::ToolCall(ToolCall {
            call_id: "c1".to_string(),
            name: "read_file".to_string(),
            arguments: json!({"path": "x"}),
        }),
    ));
    // 排队追加的 B 被推进运行中的 A：引擎不发出新的 TurnStarted，只在同
    // 一个 turn number 下追加 UserMessage，并用 starts_segment 标记边界。
    let steer = Event::new(
        4,
        "s1",
        1,
        EventKind::UserMessage(UserMessage {
            starts_segment: true,
            queued_id: Some("q1".to_string()),
            text: "B".to_string(),
            attachments: Vec::new(),

            continuation: None,
            question_reply: None,
            scheduled: None,
            goal_round: None,
        }),
    );
    let steer_ts = steer.ts;
    app.apply(&steer);
    // 新消息插入的当刻旧轮即封口并标记 superseded：GUI 据此立刻把旧轮按
    // 「已接收用户新消息」宏观折叠，而不是等整次 run 结束。
    assert!(app.turns[0].superseded, "A 被新消息插队标记为 superseded");
    assert!(!app.turns[0].running(), "A 在 split 当刻就停止 running");
    assert_eq!(
        app.turns[0].ended_at,
        Some(steer_ts),
        "A 的耗时算到新消息插入那一刻"
    );
    assert!(app.turns[1].running(), "B 接棒运行");
    assert!(!app.turns[1].superseded);
    app.apply(&Event::new(
        5,
        "s1",
        1,
        EventKind::ToolCall(ToolCall {
            call_id: "c2".to_string(),
            name: "read_file".to_string(),
            arguments: json!({"path": "y"}),
        }),
    ));
    // run 结束：A 和拆出的 B 一起收口。
    let ended = Event::new(
        6,
        "s1",
        1,
        EventKind::TurnEnded(qcode_core::event::TurnEnded {
            status: TurnStatus::Completed,
            usage: Usage::default(),
            cost_usd: 0.0,

            pause: None,
        }),
    );
    let ended_ts = ended.ts;
    app.apply(&ended);

    assert_eq!(app.turns.len(), 2, "A 与排队追加的 B 是两个独立 turn");
    let a = &app.turns[0];
    let b = &app.turns[1];
    assert_eq!(
        app.blocks[a.input_block.expect("A has input")],
        Block::User {
            text: "A".to_string(),
            images: Vec::new(),
            files: Vec::new(),
            scheduled: None,
            question_reply: None,
        }
    );
    assert_eq!(
        app.blocks[b.input_block.expect("B has input")],
        Block::User {
            text: "B".to_string(),
            images: Vec::new(),
            files: Vec::new(),
            scheduled: None,
            question_reply: None,
        }
    );
    assert_eq!(a.process.len(), 1, "A 的工具属于 A");
    assert_eq!(b.process.len(), 1, "B 的工具属于 B");
    assert!(!a.running(), "A 随 TurnEnded 收口");
    assert!(!b.running(), "B 随 TurnEnded 收口");
    assert_eq!(a.status, Some(TurnStatus::Completed));
    assert_eq!(b.status, Some(TurnStatus::Completed));
    assert!(
        a.superseded,
        "A 保持 superseded：状态行仍是「已接收用户新消息」"
    );
    assert_eq!(a.ended_at, Some(steer_ts), "TurnEnded 不覆盖旧轮的封口时间");
    assert_eq!(b.ended_at, Some(ended_ts));
}

#[test]
fn v4_plain_user_message_does_not_split_a_turn() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&Event::new(
        1,
        "s1",
        1,
        EventKind::TurnStarted(TurnStarted {
            input: "a".to_string(),
        }),
    ));
    app.apply(&Event::new(
        2,
        "s1",
        1,
        EventKind::UserMessage(UserMessage {
            starts_segment: false,
            queued_id: None,
            text: "A".to_string(),
            attachments: Vec::new(),

            continuation: None,
            question_reply: None,
            scheduled: None,
            goal_round: None,
        }),
    ));
    // v4 without the explicit marker: a second user message stays in the
    // same turn instead of being guessed into a new one.
    app.apply(&Event::new(
        3,
        "s1",
        1,
        EventKind::UserMessage(UserMessage {
            starts_segment: false,
            queued_id: None,
            text: "B".to_string(),
            attachments: Vec::new(),

            continuation: None,
            question_reply: None,
            scheduled: None,
            goal_round: None,
        }),
    ));

    assert_eq!(app.turns.len(), 1);
    assert_eq!(
        app.blocks[app.turns[0].input_block.expect("input")],
        Block::User {
            text: "A".to_string(),
            images: Vec::new(),
            files: Vec::new(),
            scheduled: None,
            question_reply: None,
        }
    );
}

#[test]
fn v3_log_without_the_marker_falls_back_to_the_heuristic() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&Event::new(
        1,
        "s1",
        1,
        EventKind::TurnStarted(TurnStarted {
            input: "a".to_string(),
        }),
    ));
    app.apply(&Event::new(
        2,
        "s1",
        1,
        EventKind::UserMessage(UserMessage {
            starts_segment: false,
            queued_id: None,
            text: "A".to_string(),
            attachments: Vec::new(),

            continuation: None,
            question_reply: None,
            scheduled: None,
            goal_round: None,
        }),
    ));
    let mut older = Event::new(
        3,
        "s1",
        1,
        EventKind::UserMessage(UserMessage {
            starts_segment: false,
            queued_id: None,
            text: "B".to_string(),
            attachments: Vec::new(),

            continuation: None,
            question_reply: None,
            scheduled: None,
            goal_round: None,
        }),
    );
    older.v = 3;
    app.apply(&older);

    assert_eq!(app.turns.len(), 2, "v3 日志仍用启发式拆分");
    assert_eq!(
        app.blocks[app.turns[1].input_block.expect("B has input")],
        Block::User {
            text: "B".to_string(),
            images: Vec::new(),
            files: Vec::new(),
            scheduled: None,
            question_reply: None,
        }
    );
}

#[test]
fn turns_are_closed_and_indexed_independently() {
    pin();
    let mut app = App::new("mock", "mock-1");
    for (turn, input, answer) in [(1u32, "first", "one"), (2u32, "second", "two")] {
        app.apply(&Event::new(
            u64::from(turn * 10),
            "s1",
            turn,
            EventKind::TurnStarted(TurnStarted {
                input: input.to_string(),
            }),
        ));
        app.apply(&Event::new(
            u64::from(turn * 10 + 1),
            "s1",
            turn,
            EventKind::UserMessage(UserMessage {
                starts_segment: false,
                queued_id: None,
                text: input.to_string(),
                attachments: Vec::new(),

                continuation: None,
                question_reply: None,
                scheduled: None,
                goal_round: None,
            }),
        ));
        app.apply(&Event::new(
            u64::from(turn * 10 + 2),
            "s1",
            turn,
            EventKind::AssistantMessage(AssistantMessage {
                blocks: vec![ContentBlock::Text {
                    text: answer.to_string(),
                }],
                provider_raw: json!({}),
                usage: Usage::default(),
            }),
        ));
        app.apply(&Event::new(
            u64::from(turn * 10 + 3),
            "s1",
            turn,
            EventKind::TurnEnded(qcode_core::event::TurnEnded {
                status: TurnStatus::Completed,
                usage: Usage::default(),
                cost_usd: 0.0,

                pause: None,
            }),
        ));
    }
    assert_eq!(app.turns.len(), 2);
    assert_eq!(app.turns[0].number, 1);
    assert_eq!(app.turns[1].number, 2);
    assert!(app.turns[0].duration().is_some());
    assert!(app.turns[1].duration().is_some());
    assert_eq!(app.turns[0].input_block, Some(0));
    assert_eq!(app.turns[1].input_block, Some(2));
    assert_eq!(app.turns[0].answer_blocks, vec![1]);
    assert_eq!(app.turns[1].answer_blocks, vec![3]);
}

#[test]
fn streamed_reasoning_keeps_its_place_before_later_tools() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::TurnStarted(TurnStarted {
        input: "go".to_string(),
    })));
    app.apply_delta(&Delta::Reasoning("look first".to_string()));
    app.apply(&Event::new(
        2,
        "s1",
        1,
        EventKind::ToolCall(ToolCall {
            call_id: "c1".to_string(),
            name: "read_file".to_string(),
            arguments: json!({"path": "src/lib.rs"}),
        }),
    ));
    app.apply(&Event::new(
        3,
        "s1",
        1,
        EventKind::AssistantMessage(AssistantMessage {
            blocks: vec![
                ContentBlock::Reasoning {
                    text: "look first".to_string(),
                    signature: None,
                },
                ContentBlock::Text {
                    text: "done".to_string(),
                },
            ],
            provider_raw: json!({}),
            usage: Usage::default(),
        }),
    ));
    assert_eq!(app.turns[0].process.len(), 2);
    assert!(matches!(
        &app.blocks[app.turns[0].process[0]],
        Block::Reasoning(entry) if entry.text == "look first"
    ));
    assert!(matches!(
        &app.blocks[app.turns[0].process[1]],
        Block::Tool(tool) if tool.call_id == "c1"
    ));
}

#[test]
fn reasoning_delta_is_kept_until_the_authoritative_message() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::TurnStarted(TurnStarted {
        input: "go".to_string(),
    })));
    app.apply_delta(&Delta::Reasoning("step ".to_string()));
    app.apply_delta(&Delta::Reasoning("two".to_string()));
    assert_eq!(app.reasoning_streaming, "step two");

    app.apply(&event(EventKind::AssistantMessage(AssistantMessage {
        blocks: vec![
            ContentBlock::Reasoning {
                text: "step two".to_string(),
                signature: None,
            },
            ContentBlock::Text {
                text: "done".to_string(),
            },
        ],
        provider_raw: json!({}),
        usage: Usage::default(),
    })));
    assert!(app.reasoning_streaming.is_empty());
    assert!(matches!(
        &app.blocks[0],
        Block::Reasoning(entry) if entry.text == "step two"
    ));
}

#[test]
fn child_events_are_nested_and_do_not_move_parent_status() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::TurnStarted(TurnStarted {
        input: "go".to_string(),
    })));
    app.apply(&event(EventKind::ToolCall(ToolCall {
        call_id: "c1".to_string(),
        name: "subagent".to_string(),
        arguments: json!({"task": "investigate"}),
    })));

    let child = |seq: u64, kind: EventKind| Event::new(seq, "child-1", 1, kind);
    app.apply_child(&child(
        1,
        EventKind::SessionStarted(SessionStarted {
            model: "mock-1".to_string(),
            provider: "mock".to_string(),
            cwd: "/tmp".to_string(),
            version: "0.1.0".to_string(),
            parent: None,
        }),
    ));
    app.apply_child(&child(
        2,
        EventKind::AssistantMessage(AssistantMessage {
            blocks: vec![ContentBlock::Text {
                text: "child thinking".to_string(),
            }],
            provider_raw: json!({}),
            usage: Usage::default(),
        }),
    ));
    // Same call_id as the parent: the session prefix must keep them apart.
    app.apply_child(&child(
        3,
        EventKind::ToolCall(ToolCall {
            call_id: "c1".to_string(),
            name: "read_file".to_string(),
            arguments: json!({"path": "a.txt"}),
        }),
    ));
    app.apply_child(&child(
        4,
        EventKind::ToolResult(ToolResult {
            call_id: "c1".to_string(),
            status: ToolStatus::Ok,
            output: "contents".to_string(),
            metadata: Default::default(),
            diff: None,
            images: Vec::new(),
        }),
    ));
    app.apply_child(&child(
        5,
        EventKind::TurnEnded(qcode_core::event::TurnEnded {
            status: TurnStatus::Completed,
            usage: Usage::default(),
            cost_usd: 0.0,

            pause: None,
        }),
    ));

    // Parent turn is still running and the parent tool row is untouched.
    assert!(app.status.running);
    let parent = app
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::Tool(tool) if !tool.child && tool.call_id == "c1" => Some(tool),
            _ => None,
        })
        .expect("parent tool row");
    assert_eq!(parent.status, None);
    assert_eq!(parent.group.as_deref(), Some("child-1"));

    let child_tool = app
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::Tool(tool) if tool.child && tool.name == "read_file" => Some(tool),
            _ => None,
        })
        .expect("child tool row");
    assert_eq!(child_tool.status, Some(ToolStatus::Ok));
    assert_eq!(child_tool.output, "contents");

    assert!(
        app.blocks
            .iter()
            .any(|block| matches!(block, Block::Subagent { text, .. } if text == "child thinking"))
    );
    assert!(
        app.blocks.iter().any(
            |block| matches!(block, Block::Subagent { text, .. } if text.contains("finished"))
        )
    );
    assert_eq!(app.child_groups, vec!["child-1"]);
    assert_eq!(app.child_block_count("child-1"), 4);
}

#[test]
fn context_deltas_update_the_status_fields() {
    pin();
    let mut app = App::new("mock", "mock-1");
    assert_eq!(app.context_tokens, 0);
    assert_eq!(app.context_window, None);

    app.apply_delta(&Delta::Context {
        tokens: 15_360,
        window: 128_000,
    });
    assert_eq!(app.context_tokens, 15_360);
    assert_eq!(app.context_window, Some(128_000));
}

#[test]
fn ctrl_b_folds_the_newest_child_group() {
    pin();
    let mut app = App::new("mock", "mock-1");
    assert!(app.child_groups.is_empty());

    app.apply(&event(EventKind::ToolCall(ToolCall {
        call_id: "p1".to_string(),
        name: "subagent".to_string(),
        arguments: json!({"task": "x"}),
    })));
    app.apply_child(&Event::new(
        1,
        "child-1",
        1,
        EventKind::SessionStarted(SessionStarted {
            model: "mock-1".to_string(),
            provider: "mock".to_string(),
            cwd: "/tmp".to_string(),
            version: "0.1.0".to_string(),
            parent: None,
        }),
    ));
    assert_eq!(app.child_groups, vec!["child-1"]);
    // 默认折叠：新组不在展开集合里。
    assert!(app.child_group_folded("child-1"));

    press(&mut app, "ctrl-b");
    assert!(!app.child_group_folded("child-1"));
    press(&mut app, "ctrl-b");
    assert!(app.child_group_folded("child-1"));
}

#[test]
fn subagents_command_lists_and_toggles_groups() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::ToolCall(ToolCall {
        call_id: "p1".to_string(),
        name: "subagent".to_string(),
        arguments: json!({"task": "x"}),
    })));
    app.apply_child(&Event::new(
        1,
        "child-1",
        1,
        EventKind::SessionStarted(SessionStarted {
            model: "mock-1".to_string(),
            provider: "mock".to_string(),
            cwd: "/tmp".to_string(),
            version: "0.1.0".to_string(),
            parent: None,
        }),
    ));

    type_text(&mut app, "/subagents");
    assert_eq!(press(&mut app, "enter"), None);
    assert!(matches!(
        app.blocks.last(),
        // 文案跟随界面语言：中文是「子代理分组」，英文是 "sub-agent groups"。
        Some(Block::Notice(text))
            if text.contains("子代理") || text.contains("sub-agent")
    ));

    type_text(&mut app, "/subagents 1");
    assert_eq!(press(&mut app, "enter"), None);
    assert!(!app.child_group_folded("child-1"));
}

#[test]
fn ctrl_t_cycles_the_context_display() {
    pin();
    let mut app = App::new("mock", "mock-1");
    assert_eq!(app.context_display, ContextDisplay::Auto);

    press(&mut app, "ctrl-t");
    assert_eq!(app.context_display, ContextDisplay::Percent);
    press(&mut app, "ctrl-t");
    assert_eq!(app.context_display, ContextDisplay::Tokens);
    press(&mut app, "ctrl-t");
    assert_eq!(app.context_display, ContextDisplay::Auto);
}

#[test]
fn streamed_text_is_replaced_by_the_final_message() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::TurnStarted(TurnStarted {
        input: "go".to_string(),
    })));
    app.apply_delta(&Delta::Text("hel".to_string()));
    app.apply_delta(&Delta::Text("lo".to_string()));
    assert_eq!(app.streaming, "hello");

    app.apply(&event(EventKind::AssistantMessage(AssistantMessage {
        blocks: vec![ContentBlock::Text {
            text: "hello".to_string(),
        }],
        provider_raw: json!({}),
        usage: Usage::default(),
    })));
    assert!(app.streaming.is_empty());
    assert_eq!(app.blocks, vec![Block::Assistant("hello".to_string())]);
}

#[test]
fn retry_delta_sets_state_and_first_token_clears_it() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::TurnStarted(TurnStarted {
        input: "go".to_string(),
    })));
    assert!(app.retry.is_none());

    app.apply_delta(&Delta::Retry {
        attempt: 2,
        max_attempts: 5,
        delay_ms: 3000,
    });
    let retry = app.retry.clone().expect("retry set");
    assert_eq!(retry.attempt, 2);
    assert_eq!(retry.max_attempts, 5);
    assert!(
        retry.deadline > OffsetDateTime::now_utc(),
        "deadline must lie in the future"
    );

    // The next attempt's first token clears the retry state.
    app.apply_delta(&Delta::Text("ok".to_string()));
    assert!(app.retry.is_none());
}

#[test]
fn retry_cleared_delta_drops_the_row_without_any_token() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::TurnStarted(TurnStarted {
        input: "go".to_string(),
    })));
    app.apply_delta(&Delta::Retry {
        attempt: 1,
        max_attempts: 5,
        delay_ms: 1000,
    });
    assert!(app.retry.is_some());

    // A retried call that answers with tool calls only emits no text or
    // reasoning delta, so the engine clears the row explicitly.
    app.apply_delta(&Delta::RetryCleared);
    assert!(app.retry.is_none());
}

#[test]
fn retry_cleared_on_reasoning_turn_start_and_close() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::TurnStarted(TurnStarted {
        input: "go".to_string(),
    })));

    // Reasoning delta (first reasoning token) clears it too.
    app.apply_delta(&Delta::Retry {
        attempt: 1,
        max_attempts: 5,
        delay_ms: 1000,
    });
    app.apply_delta(&Delta::Reasoning("hmm".to_string()));
    assert!(app.retry.is_none());

    // A fresh turn starts with a clean slate.
    app.apply_delta(&Delta::Retry {
        attempt: 1,
        max_attempts: 5,
        delay_ms: 1000,
    });
    app.apply(&event(EventKind::TurnStarted(TurnStarted {
        input: "again".to_string(),
    })));
    assert!(app.retry.is_none());

    // Turn close clears it.
    app.apply_delta(&Delta::Retry {
        attempt: 3,
        max_attempts: 5,
        delay_ms: 1000,
    });
    app.apply(&event(EventKind::TurnEnded(qcode_core::event::TurnEnded {
        status: TurnStatus::Completed,
        usage: Usage::default(),
        cost_usd: 0.0,

        pause: None,
    })));
    assert!(app.retry.is_none());
}

#[test]
fn retry_cleared_on_abort_and_replay() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::TurnStarted(TurnStarted {
        input: "go".to_string(),
    })));

    app.apply_delta(&Delta::Retry {
        attempt: 4,
        max_attempts: 5,
        delay_ms: 1000,
    });
    app.abort_turn(TurnStatus::Failed);
    assert!(app.retry.is_none());

    app.apply(&event(EventKind::TurnStarted(TurnStarted {
        input: "again".to_string(),
    })));
    app.apply_delta(&Delta::Retry {
        attempt: 1,
        max_attempts: 5,
        delay_ms: 1000,
    });
    app.finish_replay();
    assert!(app.retry.is_none());
}

#[test]
fn turn_ended_updates_status_and_cost() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::TurnStarted(TurnStarted {
        input: "go".to_string(),
    })));
    app.apply(&event(EventKind::TurnEnded(qcode_core::event::TurnEnded {
        status: TurnStatus::Completed,
        usage: Usage::default(),
        cost_usd: 0.000_015,

        pause: None,
    })));
    assert!(!app.status.running);
    assert_eq!(app.status.last, Some(TurnStatus::Completed));
    assert!((app.status.cost_usd - 0.000_015).abs() < f64::EPSILON);
}

#[test]
fn follow_up_while_running_is_queued() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.status.running = true;
    type_text(&mut app, "next");
    let action = press(&mut app, "enter");

    assert_eq!(action, Some(UiAction::Queue("next".to_string())));
    assert!(app.composer.text().is_empty(), "the draft is consumed");
    assert!(app.status.running, "the running turn is unchanged");
}

#[test]
fn composer_state_tracks_pending_and_restoring() {
    pin();
    use qcode_core::event::{ApprovalDecided, Decision, Scope};

    let mut app = App::new("mock", "mock-1");
    assert_eq!(app.composer_state(), ComposerState::Idle);

    app.apply(&event(EventKind::TurnStarted(TurnStarted {
        input: "hi".to_string(),
    })));
    assert_eq!(app.composer_state(), ComposerState::Running);

    app.approval = Some(ApprovalPrompt {
        call_id: "c1".to_string(),
        tool: "run_shell".to_string(),
        summary: "ls".to_string(),
        reason: "policy".to_string(),
        rule: None,
        argv: None,
        cwd: None,
    });
    assert_eq!(app.composer_state(), ComposerState::Pending);

    // Answering enters Restoring and locks the interaction's submissions
    // until the engine confirms with approval_decided.
    let answer = app.handle_action(AppAction::Approval(true, false));
    assert!(matches!(answer, Some(UiAction::Approve { .. })));
    assert_eq!(app.composer_state(), ComposerState::Restoring);

    type_text(&mut app, "too early");
    assert_eq!(press(&mut app, "enter"), None, "submit is locked");
    assert_eq!(press(&mut app, "ctrl-s"), None, "steer is locked");

    app.apply(&event(EventKind::ApprovalDecided(ApprovalDecided {
        call_id: "c1".to_string(),
        decision: Decision::Allow,
        rule_id: None,
        scope: Scope::Session,
    })));
    assert_eq!(app.composer_state(), ComposerState::Running);

    app.apply(&event(EventKind::TurnEnded(qcode_core::event::TurnEnded {
        status: TurnStatus::Completed,
        usage: Usage::default(),
        cost_usd: 0.0,

        pause: None,
    })));
    assert_eq!(app.composer_state(), ComposerState::Idle);
}

#[test]
fn steer_on_send_turns_a_running_submit_into_steering() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.steer_on_send = true;
    app.status.running = true;
    type_text(&mut app, "hurry");

    assert_eq!(
        press(&mut app, "enter"),
        Some(UiAction::Steer("hurry".to_string()))
    );
    assert!(app.composer.text().is_empty());
}

#[test]
fn steer_requires_a_running_turn_and_takes_the_draft() {
    pin();
    let mut app = App::new("mock", "mock-1");
    type_text(&mut app, "hurry");
    assert_eq!(press(&mut app, "ctrl-s"), None, "idle: steer is refused");
    assert!(
        !app.composer.text().is_empty(),
        "the draft stays when steer is refused"
    );

    app.status.running = true;
    assert_eq!(
        press(&mut app, "ctrl-s"),
        Some(UiAction::Steer("hurry".to_string()))
    );
    assert!(app.composer.text().is_empty());
    assert!(app.status.running);
}

#[test]
fn queue_commands_map_to_frontend_actions() {
    pin();
    let mut app = App::new("mock", "mock-1");

    type_text(&mut app, "/queue");
    assert_eq!(press(&mut app, "enter"), Some(UiAction::QueueList));

    type_text(&mut app, "/steer 2");
    assert_eq!(press(&mut app, "enter"), Some(UiAction::QueueSteer(2)));

    type_text(&mut app, "/drop 1");
    assert_eq!(press(&mut app, "enter"), Some(UiAction::QueueDrop(1)));

    type_text(&mut app, "/drop 0");
    assert_eq!(press(&mut app, "enter"), None);
    assert!(
        app.blocks
            .iter()
            .any(|block| matches!(block, Block::Notice(text) if (text.contains("用法") || text.contains("usage"))))
    );
}

#[test]
fn steering_commands_map_to_frontend_actions() {
    pin();
    let mut app = App::new("mock", "mock-1");

    type_text(&mut app, "/steering");
    assert_eq!(press(&mut app, "enter"), Some(UiAction::SteeringList));

    type_text(&mut app, "/unsteer 1");
    assert_eq!(press(&mut app, "enter"), Some(UiAction::SteeringUndo(1)));

    type_text(&mut app, "/unsteer x");
    assert_eq!(press(&mut app, "enter"), None);
    assert!(
        app.blocks
            .iter()
            .any(|block| matches!(block, Block::Notice(text) if (text.contains("用法") || text.contains("usage"))))
    );
}

#[test]
fn diff_command_lists_changes_and_prints_a_patch() {
    pin();
    use qcode_core::event::{DiffFileStat, DiffKind, ToolDiff, ToolResult, ToolStatus};

    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::ToolCall(qcode_core::event::ToolCall {
        call_id: "c1".to_string(),
        name: "edit_file".to_string(),
        arguments: serde_json::json!({"path": "notes.md"}),
    })));
    app.apply(&event(EventKind::ToolResult(ToolResult {
        call_id: "c1".to_string(),
        status: ToolStatus::Ok,
        output: "replaced 1 occurrence(s) in @workspace/notes.md".to_string(),
        images: Vec::new(),
        metadata: Default::default(),
        diff: Some(ToolDiff {
            patch: "--- a/notes.md\n+++ b/notes.md\n@@ -1 +1 @@\n-one\n+1\n".to_string(),
            files: vec![DiffFileStat {
                path: "notes.md".to_string(),
                kind: DiffKind::Modified,
                additions: 1,
                deletions: 1,
                bytes: 2,
            }],
            truncated: false,
        }),
    })));

    app.run_command("/diff");
    let listing = app
        .blocks
        .iter()
        .rev()
        .find_map(|block| match block {
            Block::Notice(text) => Some(text.clone()),
            _ => None,
        })
        .expect("a listing");
    assert!(listing.contains("file changes (1)"), "{listing}");
    assert!(listing.contains("edit_file"), "{listing}");
    assert!(listing.contains("+1 -1"), "{listing}");

    app.run_command("/diff 1");
    let patch = app
        .blocks
        .iter()
        .rev()
        .find_map(|block| match block {
            Block::Notice(text) => Some(text.clone()),
            _ => None,
        })
        .expect("a patch");
    assert!(patch.contains("+1\n"), "{patch}");
    assert!(patch.contains("--- a/notes.md"), "{patch}");

    app.run_command("/diff 2");
    let out_of_range = app
        .blocks
        .iter()
        .rev()
        .find_map(|block| match block {
            Block::Notice(text) => Some(text.clone()),
            _ => None,
        })
        .expect("an error");
    assert!(
        (out_of_range.contains("用法") || out_of_range.contains("usage")),
        "{out_of_range}"
    );
}

#[test]
fn submitted_text_is_rendered_once_the_event_arrives() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.composer.apply(InputEvent::InsertStr("hi".to_string()));
    press(&mut app, "enter");
    app.apply(&event(EventKind::UserMessage(UserMessage {
        starts_segment: false,
        queued_id: None,
        text: "hi".to_string(),
        attachments: Vec::new(),

        continuation: None,
        question_reply: None,
        scheduled: None,
        goal_round: None,
    })));
    assert_eq!(
        app.blocks,
        vec![Block::User {
            text: "hi".to_string(),
            images: Vec::new(),
            files: Vec::new(),
            scheduled: None,
            question_reply: None,
        }]
    );
}

#[test]
fn toggle_tool_flips_only_the_requested_card() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::ToolCall(qcode_core::event::ToolCall {
        call_id: "c1".to_string(),
        name: "read_file".to_string(),
        arguments: serde_json::json!({"path": "a"}),
    })));
    app.apply(&event(EventKind::ToolCall(qcode_core::event::ToolCall {
        call_id: "c2".to_string(),
        name: "read_file".to_string(),
        arguments: serde_json::json!({"path": "b"}),
    })));
    app.toggle_tool("c1");
    let expanded: Vec<bool> = app
        .blocks
        .iter()
        .filter_map(|block| match block {
            Block::Tool(tool) => Some(tool.expanded),
            _ => None,
        })
        .collect();
    assert_eq!(expanded, [true, false]);
    app.toggle_tool("c1");
    assert!(matches!(
        &app.blocks[0],
        Block::Tool(tool) if !tool.expanded
    ));
}

/// ADR-0103 §1：配置变更的警告必须是一条**对话记录行**，不是状态栏一闪。
///
/// 用户不会盯着屏幕等警告；他是在后面某次 `run_shell` 行为不对、回头翻记录时
/// 才发现「原来配置早就改了、进程还用着旧的」。所以这条要能回看得到，并且要
/// 顶到可见处（`scroll = 0`）。
#[test]
fn a_notice_lands_in_the_transcript_where_it_can_be_read_back() {
    pin();
    let mut app = App::new("deepseek", "deepseek-flash");
    app.blocks.push(Block::Assistant("earlier".into()));
    app.scroll = 7;

    app.notice("config.toml changed on disk; this process is still running the startup config");

    // 进了对话记录，且作为独立一行（`loose_blocks` 不挂在任何 turn 上）。
    assert_eq!(app.blocks.len(), 2);
    assert_eq!(app.loose_blocks, vec![1]);
    assert!(
        matches!(&app.blocks[1], Block::Assistant(text) if text.contains("still running the startup config")),
        "{:?}",
        app.blocks[1]
    );
    // 顶到可见处，否则用户当下根本看不到它。
    assert_eq!(app.scroll, 0);
}

#[test]
fn reset_transcript_keeps_configuration_and_clears_state() {
    pin();
    let mut app = App::new("deepseek", "deepseek-flash");
    app.push_notice("old");
    app.status.running = true;
    app.status.turn = 3;
    app.status.cost_usd = 1.5;
    app.context_tokens = 42;
    app.child_groups.push("child".to_string());
    app.reset_transcript();
    assert!(app.blocks.is_empty());
    assert!(app.streaming.is_empty());
    assert!(!app.status.running);
    assert_eq!(app.status.turn, 0);
    assert_eq!(app.status.cost_usd, 0.0);
    assert_eq!(app.status.provider, "deepseek");
    assert_eq!(app.status.model, "deepseek-flash");
    assert_eq!(app.context_tokens, 0);
    assert!(app.child_groups.is_empty());
}

/// A session whose first turn ended paused on its turn budget.
fn paused_session() -> App {
    let mut app = App::new("mock", "mock-1");
    app.apply(&event(EventKind::TurnStarted(TurnStarted {
        input: "refactor it".to_string(),
    })));
    app.apply(&event(EventKind::UserMessage(UserMessage {
        text: "refactor it".to_string(),
        attachments: Vec::new(),
        queued_id: None,
        starts_segment: false,
        continuation: None,
        question_reply: None,
        scheduled: None,
        goal_round: None,
    })));
    app.apply(&event(EventKind::TurnEnded(qcode_core::event::TurnEnded {
        status: qcode_core::event::TurnStatus::Paused,
        usage: Usage::default(),
        cost_usd: 0.4,
        pause: Some(qcode_core::event::PauseInfo {
            reason: qcode_core::event::PauseReason::MaxTurns,
            limit: qcode_core::event::PauseLimit::Turns(64),
            used: qcode_core::event::PauseUsage {
                turns: 64,
                cost_usd: 0.4,
            },
            window: 1,
            summary: Some("done: half\nleft: the rest".to_string()),
        }),
    })));
    app
}

#[test]
fn continue_requires_a_paused_turn() {
    pin();
    let mut app = App::new("mock", "mock-1");
    type_text(&mut app, "/continue");
    assert_eq!(press(&mut app, "enter"), None);
    // Nothing paused: the command explains itself instead of starting a turn.
    assert!(!app.status.running);
    assert!(matches!(
        app.blocks.last(),
        Some(Block::Notice(text)) if text.contains("没有暂停的回合")
    ));
}

#[test]
fn continue_and_wrap_actions_on_a_paused_turn() {
    pin();
    let mut app = paused_session();
    type_text(&mut app, "/continue");
    assert_eq!(press(&mut app, "enter"), Some(UiAction::Continue));
    assert!(app.status.running);

    let mut app = paused_session();
    type_text(&mut app, "/wrap");
    assert_eq!(press(&mut app, "enter"), Some(UiAction::WrapUp));
    assert!(app.status.running);
}

#[test]
fn continue_is_refused_while_a_turn_runs() {
    pin();
    let mut app = paused_session();
    app.status.running = true;
    type_text(&mut app, "/continue");
    assert_eq!(press(&mut app, "enter"), None);
    assert!(matches!(
        app.blocks.last(),
        Some(Block::Notice(text)) if text.contains("已经有一个回合在跑")
    ));
}

/// The GUI owns its own text field and hands the raw line to `App::command`
/// instead of going through `submit` (ADR-0087). Both must agree: the command
/// table has exactly one implementation, so the only difference is who reads
/// the composer.
#[test]
fn command_entry_point_matches_submit_for_the_same_line() {
    pin();
    let mut app = App::new("mock", "mock-1");
    app.skills = vec![demo_skill()];

    // A local action: the frontend is told what to do, the model sees nothing.
    assert_eq!(app.command("/checkpoint"), Some(UiAction::Checkpoints));
    assert_eq!(app.command("  /rollback 7  "), Some(UiAction::Rollback(7)));
    assert_eq!(app.command("/exit"), Some(UiAction::Quit));

    // Fully local: it reports through a notice and returns nothing to execute.
    assert_eq!(app.command("/diff"), None);
    assert!(
        matches!(app.blocks.last(), Some(Block::Notice(text)) if text.contains("文件改动")),
        "a bare /diff should explain itself"
    );

    // Skill activation is a `Submit`: the composed instructions are the message.
    match app.command("/demo tidy the imports") {
        Some(UiAction::Submit(text)) => {
            assert!(text.starts_with("[skill:demo]"));
            assert!(text.contains("Follow the steps."));
            assert!(text.ends_with("tidy the imports"));
        }
        other => panic!("expected a Submit, got {other:?}"),
    }

    // An unknown name must not be swallowed into a prompt.
    assert_eq!(app.command("/nope"), None);
    assert!(
        matches!(app.blocks.last(), Some(Block::Notice(text)) if text.contains("不认识的命令")),
    );
}
/// 造一个「已提交过两条问题」的 App：irst 先发、second 后发。
fn app_with_history(first: &str, second: &str) -> App {
    pin();
    let mut app = App::new("mock", "mock-1");
    for text in [first, second] {
        app.apply(&event(EventKind::UserMessage(UserMessage {
            starts_segment: false,
            queued_id: None,
            text: text.to_string(),
            attachments: Vec::new(),
            continuation: None,
            question_reply: None,
            scheduled: None,
            goal_round: None,
        })));
    }
    app
}

#[test]
fn prompt_history_returns_submitted_questions_newest_first() {
    let app = app_with_history("first question", "second question");
    assert_eq!(
        app.prompt_history(),
        vec!["second question", "first question"]
    );
}

#[test]
fn prompt_history_skips_scheduled_and_question_replies() {
    let mut app = App::new("mock", "mock-1");
    // 一条普通问题。
    app.apply(&event(EventKind::UserMessage(UserMessage {
        starts_segment: false,
        queued_id: None,
        text: "a real question".to_string(),
        attachments: Vec::new(),
        continuation: None,
        question_reply: None,
        scheduled: None,
        goal_round: None,
    })));
    // 一条定时任务投递（scheduled 有值）——不应进历史。
    app.apply(&event(EventKind::UserMessage(UserMessage {
        starts_segment: false,
        queued_id: None,
        text: "scheduled delivery".to_string(),
        attachments: Vec::new(),
        continuation: None,
        question_reply: None,
        scheduled: Some(qcode_core::schedule::ScheduledMessage {
            task_id: "t1".to_string(),
            title: "T".to_string(),
            prompt: "p".to_string(),
            at: "2025-01-01T00:00:00".to_string(),
        }),
        goal_round: None,
    })));
    assert_eq!(app.prompt_history(), vec!["a real question"]);
}

#[test]
fn empty_draft_up_down_walks_history_and_clamps() {
    let mut app = app_with_history("first", "second");
    // 草稿为空：Up 回显最新一条（带历史标记，可继续翻阅）。
    assert_eq!(press(&mut app, "up"), None);
    assert_eq!(app.composer.text(), "second");
    // 再 Up：更旧一条。
    press(&mut app, "up");
    assert_eq!(app.composer.text(), "first");
    // 再 Up：到底 clamp，仍是 first。
    press(&mut app, "up");
    assert_eq!(app.composer.text(), "first");
    // Down：前进回最新。
    press(&mut app, "down");
    assert_eq!(app.composer.text(), "second");
    // 再 Down：回到空输入框。
    press(&mut app, "down");
    assert!(app.composer.is_empty());
    // 再 Down：clamp 在空输入框。
    press(&mut app, "down");
    assert!(app.composer.is_empty());
}

#[test]
fn nonempty_single_line_draft_up_down_does_not_scroll() {
    // 无历史时：非空单行草稿 Up/Down 不滚动 transcript、不动内容
    // （翻历史只在空草稿时发生，见 nonempty_draft_up_down_does_not_walk_history）。
    let mut app = App::new("mock", "mock-1");
    app.composer
        .apply(InputEvent::InsertStr("draft".to_string()));
    app.scroll = 5;
    press(&mut app, "up");
    press(&mut app, "down");
    assert_eq!(app.scroll, 5, "非空单行草稿不滚动 transcript");
    assert_eq!(app.composer.text(), "draft", "非空单行草稿不动内容");
}

#[test]
fn nonempty_draft_up_down_does_not_walk_history() {
    // 回归（用户设计）：草稿非空时上下键只在输入框内移动光标，不翻阅历史；
    // 只有空草稿才翻历史。单行草稿 move_vertical 无效果，草稿必须保持原样。
    let mut app = app_with_history("first", "second");
    app.composer
        .apply(InputEvent::InsertStr("draft".to_string()));
    press(&mut app, "up");
    assert_eq!(app.composer.text(), "draft", "非空草稿不被历史条目覆盖");
    press(&mut app, "down");
    assert_eq!(app.composer.text(), "draft");
    // 清空后再 Up：才回到翻历史（回显最新一条）。
    app.composer.apply(InputEvent::Clear);
    press(&mut app, "up");
    assert_eq!(app.composer.text(), "second");
}

#[test]
fn nonempty_multi_line_draft_up_down_moves_cursor() {
    let mut app = app_with_history("first", "second");
    app.composer
        .apply(InputEvent::InsertStr("line1\nline2".to_string()));
    // 光标初始在末尾（line2）。Up 应移到 line1，而不是翻历史/滚动。
    press(&mut app, "up");
    assert_eq!(app.composer.cursor(), (1, 6), "光标应到第一行末尾");
    assert_eq!(app.composer.text(), "line1\nline2");
    // Down 回到 line2。
    press(&mut app, "down");
    assert_eq!(app.composer.cursor(), (2, 6));
}

#[test]
fn typing_after_walking_history_resets_cursor() {
    let mut app = app_with_history("first", "second");
    // 空草稿 Up 回显最新，再 Up 更旧（回显内容带标记，可连续翻）。
    press(&mut app, "up");
    assert_eq!(app.composer.text(), "second");
    press(&mut app, "up");
    assert_eq!(app.composer.text(), "first");
    // 开始打字：历史标记清除，草稿视为用户输入——再 Up 只移光标、不翻历史。
    press(&mut app, "x");
    press(&mut app, "up");
    assert_eq!(app.composer.text(), "firstx", "打字后 Up 不再翻历史");
    // 清空后再 Up：从最新一条开始翻阅。
    app.composer.apply(InputEvent::Clear);
    press(&mut app, "up");
    assert_eq!(app.composer.text(), "second", "重新翻历史从最新开始");
}

#[test]
fn editing_a_recalled_history_entry_stops_the_walk() {
    // 用户明确要求：调出历史后只要编辑过它，就视为用户输入，上下键不再翻历史。
    let mut app = app_with_history("first", "second");
    press(&mut app, "up"); // 回显 "second"（带标记）
    press(&mut app, "up"); // 连续翻到 "first"（带标记）
    assert_eq!(app.composer.text(), "first");
    // 编辑回显内容：标记清除，再 Up/Down 只在输入框内动。
    press(&mut app, "x");
    press(&mut app, "up");
    assert_eq!(app.composer.text(), "firstx", "编辑过的历史不再被覆盖");
    press(&mut app, "down");
    assert_eq!(app.composer.text(), "firstx");
}

#[test]
fn cursor_movement_keeps_the_history_walk() {
    // 仅移动光标不算编辑，不打断翻阅（PROMPT-HISTORY：编辑才清除标记）。
    let mut app = app_with_history("first", "second");
    press(&mut app, "up"); // 回显 "second"（带标记）
    app.handle_input(InputEvent::MoveLeft); // 只移动光标
    press(&mut app, "up"); // 仍继续翻历史
    assert_eq!(app.composer.text(), "first");
    press(&mut app, "down");
    assert_eq!(app.composer.text(), "second");
}

#[test]
fn steered_turn_reasoning_does_not_overwrite_the_parent_turns_reasoning_block() {
    // 回归：steer（排队追加 B）发生在 A 的 thinking 还在流式时。split_turn
    // 必须重置流式状态，否则 B 的第一个 reasoning delta 会复用 streaming_reasoning_block
    // 仍指向的 A 的块，把 B 的思考写进 A 的卡片（GUI 里出现两份）。
    pin();
    let mut app = App::new("mock", "mock-1");
    // Turn A 开始并思考（流式中，未定稿）。
    app.apply(&event(EventKind::TurnStarted(TurnStarted {
        input: "A".to_string(),
    })));
    app.apply_delta(&Delta::Reasoning("A thinking ".to_string()));
    app.apply_delta(&Delta::Reasoning("part one".to_string()));
    let a_reasoning_block = app
        .streaming_reasoning_block
        .expect("A has a live reasoning block");
    assert_eq!(app.reasoning_streaming, "A thinking part one");

    // A 思考流式中，排队追加 B（steer）：split_turn，A 保持 running。
    app.apply(&Event::new(
        3,
        "s1",
        1,
        EventKind::UserMessage(UserMessage {
            starts_segment: true,
            queued_id: Some("q1".to_string()),
            text: "B".to_string(),
            attachments: Vec::new(),
            continuation: None,
            question_reply: None,
            scheduled: None,
            goal_round: None,
        }),
    ));
    let b_turn = app.current_turn.expect("B is the current turn");
    assert_ne!(b_turn, 0, "B splits into its own turn");

    // B 开始思考：必须新建自己的块，不能复用 A 的块。
    app.apply_delta(&Delta::Reasoning("B thinking ".to_string()));
    app.apply_delta(&Delta::Reasoning("part two".to_string()));
    assert_eq!(app.reasoning_streaming, "B thinking part two");

    let b_reasoning_block = app
        .streaming_reasoning_block
        .expect("B has a live reasoning block");
    assert_ne!(
        b_reasoning_block, a_reasoning_block,
        "B's reasoning must get its own block, not reuse A's"
    );
    // A 的块文本保持 A 的思考，未被 B 覆盖。
    assert!(
        matches!(
            &app.blocks[a_reasoning_block],
            Block::Reasoning(entry) if entry.text == "A thinking part one"
        ),
        "A's reasoning block must keep A's text"
    );
    assert!(
        matches!(
            &app.blocks[b_reasoning_block],
            Block::Reasoning(entry) if entry.text == "B thinking part two"
        ),
        "B's reasoning block holds B's text"
    );
    // B 的块属于 B turn 的 process。
    assert!(app.turns[b_turn].process.contains(&b_reasoning_block));
    // A 的块仍在 A turn 的 process（未被挪走）。
    assert!(app.turns[0].process.contains(&a_reasoning_block));
}
