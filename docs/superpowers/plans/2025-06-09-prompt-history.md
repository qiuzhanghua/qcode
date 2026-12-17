# 输入框上下键翻历史（Prompt History）实现计划

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在 TUI 与 GUI 的聊天输入框中，当草稿为空时按 Up/Down 翻阅本会话已提交的问题；草稿非空时 Up/Down 只在输入框内移光标（不再滚动 transcript）。

**Architecture:** 数据层在 `qcode-ui-state` 的 `App` 上新增 `prompt_history()`（遍历 `blocks` 过滤 `Block::User`，新→旧）与 `history_cursor`（TUI 用）。GUI 在 gpui 的 `"Input"` key context 覆盖 `up/down` binding 指向新 action `HistoryUp/HistoryDown`，handler 判断「焦点在聊天 composer 且草稿空」时翻历史，否则 `window.dispatch_action(&MoveUp/MoveDown)` 转发给当前焦点元素（保持其他输入框与多行草稿的光标移动）。

**Tech Stack:** Rust, ratatui (TUI), gpui/gpui-kit 0.13 (GUI), qcode-ui-state (共享状态机)。

---

## 任务总览

| 任务 | 内容 | 产出 |
| --- | --- | --- |
| 1 | 数据层：`prompt_history()` + `history_cursor` + `handle_action` Up/Down 分支 + `handle_input` 重置 | TUI 可测试 |
| 2 | TUI 单元测试（TDD） | 测试通过 |
| 3 | GUI：actions + bind_keys + on_action handler + TaskUi cursor + send_prompt 重置 | GUI 可编译 |

任务 1 和 2 其实是同一批改动的测试先写后实现，按 TDD 合在任务 1 里。任务 3 是 GUI 独立改动。

---

## Task 1: 数据层 — `prompt_history()` 与 TUI 翻历史逻辑

**Files:**
- Modify: `crates/qcode-ui-state/src/app.rs`（`App::new` 加字段、`handle_action` Up/Down 分支、`handle_input` 重置）
- Modify: `crates/qcode-ui-state/src/lib.rs`（`App::prompt_history()` 方法）
- Test: `crates/qcode-ui-state/src/tests.rs`

### Step 1: 写失败测试（TDD）

在 `crates/qcode-ui-state/src/tests.rs` 末尾追加以下测试。构造「有两条已提交问题」的 `App`：`app.apply(&event(EventKind::UserMessage(...)))` 两次（`UserMessage` 结构见 `tests.rs:1760-1770` 的现成样例）。

```rust
/// 造一个「已提交过两条问题」的 App：`first` 先发、`second` 后发。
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
        scheduled: Some(qcode_core::schedule::ScheduledMessage::default()),
        goal_round: None,
    })));
    assert_eq!(app.prompt_history(), vec!["a real question"]);
}

#[test]
fn empty_draft_up_down_walks_history_and_clamps() {
    let mut app = app_with_history("first", "second");
    // 草稿为空：Up 回显最新一条。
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
    let mut app = app_with_history("first", "second");
    app.composer.apply(InputEvent::InsertStr("draft".to_string()));
    app.scroll = 5;
    press(&mut app, "up");
    press(&mut app, "down");
    assert_eq!(app.scroll, 5, "非空单行草稿不滚动 transcript");
    assert_eq!(app.composer.text(), "draft", "非空单行草稿不翻历史、不动内容");
}

#[test]
fn nonempty_multi_line_draft_up_down_moves_cursor() {
    let mut app = app_with_history("first", "second");
    app.composer.apply(InputEvent::InsertStr("line1\nline2".to_string()));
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
    press(&mut app, "up"); // 回显 "second"
    press(&mut app, "up"); // 回显 "first"
    assert_eq!(app.composer.text(), "first");
    // 开始打字：历史游标重置（再 Up 应从最新开始，而不是停在 first 的上一格）。
    press(&mut app, "x");
    press(&mut app, "up");
    assert_eq!(app.composer.text(), "second", "打字后 Up 回到最新一条");
}
```

运行测试（先看它们失败——`prompt_history` 不存在、`history_cursor` 不存在）：

```bash
cargo test -p qcode-ui-state prompt_history
cargo test -p qcode-ui-state empty_draft_up_down
cargo test -p qcode-ui-state nonempty_single_line
cargo test -p qcode-ui-state nonempty_multi_line
cargo test -p qcode-ui-state typing_after_walking
```

Expected: 全部编译失败（`prompt_history` 未定义 / `history_cursor` 字段不存在）。

### Step 2: 实现 `prompt_history()`（`crates/qcode-ui-state/src/lib.rs`）

`lib.rs` 里 `App` 的方法大多在 `app.rs`，但 `prompt_history` 只读 `blocks`，放哪都行。按现有惯例（`app.rs` 放 `impl App`），加在 `app.rs` 的 `impl App` 块内（`handle_action` 附近）：

```rust
/// 本会话已提交的问题，新→旧（TUI/GUI 翻历史用）。
///
/// 从 `blocks` 反推而非提交时记录：`blocks` 是重放/回滚后唯一事实源，
/// 回滚掉的 turn 自动从历史消失（spec PROMPT-HISTORY §数据层）。
pub fn prompt_history(&self) -> Vec<&str> {
    self.blocks
        .iter()
        .rev()
        .filter_map(|block| match block {
            Block::User {
                text,
                scheduled: None,
                question_reply: None,
                ..
            } if !text.trim().is_empty() => Some(text.as_str()),
            _ => None,
        })
        .collect()
}
```

注意：
- `scheduled: None` 和 `question_reply: None` 是**模式守卫**：`Block::User` 的 `scheduled`/`question_reply` 字段直接匹配 `None`，其它 `Block` 变体走 `_ => None`。
- 顺序：`blocks` 旧→新，`iter().rev()` 得新→旧。
- `text.trim().is_empty()` 过滤纯空白/空问题（与 `submit()` 的判空口径一致，见 `actions.rs:17`）。

### Step 3: 实现 `history_cursor` 字段与 `handle_action` 分支（`crates/qcode-ui-state/src/app.rs`）

1. **加字段**（`App` struct，`scroll` 之后）：

```rust
    /// Rows scrolled up from the bottom of the transcript (0 = follow tail).
    pub scroll: usize,
    /// 翻历史游标：`prompt_history()[cursor]` 是当前回显的条目；
    /// `== prompt_history().len()` 表示回到空输入框。TUI 用；GUI 用
    /// `TaskUi::prompt_history_cursor`（随任务 park/install 交换）。
    pub history_cursor: usize,
```

2. **`App::new` 初始化**（`scroll: 0,` 之后加）：

```rust
            scroll: 0,
            history_cursor: 0,
```

3. **`handle_action` 的 `Up`/`Down` 分支替换**（`app.rs:267-282` 现有代码）：

```rust
            // 草稿为空：翻历史（Up 上一条，Down 下一条；越界 clamp）。
            // 草稿非空且多行：输入框内移光标。
            // 草稿非空且单行：无操作（不再滚动 transcript，滚动用 Ctrl-U/Ctrl-D）。
            AppAction::Up => {
                if self.composer.is_empty() {
                    self.history_step(-1);
                } else if self.composer.line_count() > 1 {
                    self.composer.apply(InputEvent::MoveUp);
                }
                None
            }
            AppAction::Down => {
                if self.composer.is_empty() {
                    self.history_step(1);
                } else if self.composer.line_count() > 1 {
                    self.composer.apply(InputEvent::MoveDown);
                }
                None
            }
```

4. **`handle_input` 里重置游标**（`app.rs:213-215` 现有 `self.scroll = 0; self.composer.apply(event);` 处）：

```rust
        // Typing while scrolled up returns to the live tail.
        self.scroll = 0;
        // 开始输入：历史游标回到「最新之后」（空输入框），避免翻阅中打字错乱。
        self.history_cursor = self.prompt_history().len();
        self.composer.apply(event);
        None
```

5. **新增 `history_step` 方法**（`impl App` 内）：

```rust
    /// 翻历史：`dir` 为 -1 回退（更旧）、+1 前进（更新）。草稿会被整段替换，
    /// 光标置于末尾；游标越界 clamp；`cursor == len` 时清空输入框。
    fn history_step(&mut self, dir: isize) {
        let len = self.prompt_history().len();
        if len == 0 {
            return; // 无历史，无操作。
        }
        let target = if dir < 0 {
            (self.history_cursor + 1).min(len)
        } else {
            self.history_cursor.saturating_sub(1)
        };
        self.history_cursor = target;
        if target == len {
            self.clear_composer();
        } else if let Some(text) = self.prompt_history().get(target) {
            self.composer = Composer::new();
            self.composer.apply(InputEvent::InsertStr((*text).to_string()));
        }
        self.scroll = 0; // 回填草稿时回到 transcript 底部，避免视线错位。
    }
```

注意：
- `clear_composer()` 是 `actions.rs:61` 的现有方法。
- `Composer::new()` + `InsertStr` 回填：`Composer::apply(InputEvent::InsertStr)` 把整段文本插入，光标在末尾（`composer.rs` 的 `apply` 行为，测试 `tests.rs:1758` 已用 `InsertStr("hi".to_string())`）。
- **为什么用 `InsertStr` 而不是直接构造**：`Composer` 没有公开的「整段替换」方法，`InsertStr` 是最小侵入的现有路径。

### Step 4: 跑测试验证通过

```bash
cargo test -p qcode-ui-state
```

Expected: 全部通过（含新增 5 个测试 + 既有测试）。特别确认：
- `empty_draft_up_down_walks_history_and_clamps` 通过（游标语义：Up 从 0→1→2...，Down 1→0）。
- `nonempty_single_line_draft_up_down_does_not_scroll` 通过（`scroll` 不变）。

### Step 5: 运行 qcode-ui-state 全部测试 + fmt + clippy

```bash
cargo fmt -p qcode-ui-state
cargo clippy -p qcode-ui-state --all-targets
cargo test -p qcode-ui-state
```

Expected: 全绿、无 clippy warning。

### Step 6: Commit

```bash
git add crates/qcode-ui-state/src/app.rs crates/qcode-ui-state/src/lib.rs crates/qcode-ui-state/src/tests.rs
git commit -m "feat(ui-state): up/down recall submitted questions when the draft is empty"
```

---

## Task 2: TUI 冒烟（qcode 二进制编译）

数据层改动后，TUI 主循环（`crates/qcode/src/tui.rs:621-622`）无需改动——`handle_action` 已在 `App` 内处理。验证编译：

**Files:**
- 无改动（只验证）

### Step 1: 编译 qcode 二进制

```bash
cargo build -p qcode
```

Expected: 编译通过（`App::history_cursor` 字段新增，无未用警告——`App` 是 `pub struct`，新字段 pub，无 dead_code 警告）。

### Step 2: 跑 TUI 相关测试（若有）

```bash
cargo test -p qcode-tui
```

Expected: 通过（keys.rs 的 `translate` 测试不变——Up/Down 仍映射 `AppAction::Up/Down`，行为在 `App` 内改变）。

### Step 3: Commit（无需单独 commit，并入 Task 1 的 commit）

无额外改动，跳过。

---

## Task 3: GUI — actions + bindings + handler + TaskUi cursor

**Files:**
- Modify: `crates/qcode-gui/src/lib.rs`（actions 宏加 `HistoryUp`、`HistoryDown`）
- Modify: `crates/qcode-gui/src/run.rs`（`bind_keys` 加 `up/down → HistoryUp/HistoryDown`，`Some("Input")`）
- Modify: `crates/qcode-gui/src/render/mod.rs`（根视图 `.on_action` 注册 handler）
- Modify: `crates/qcode-gui/src/shell/task_ui.rs`（`TaskUi` 加 `prompt_history_cursor` 字段 + `fresh` 初始化 + 方法）
- Modify: `crates/qcode-gui/src/shell/session.rs`（`send_prompt` 清空输入框后重置 cursor）

### Step 1: actions 宏加 `HistoryUp`/`HistoryDown`

`crates/qcode-gui/src/lib.rs:56-83` 的 `gpui_kit::actions!(qcode_gui, [...])` 列表，在 `SendMessage` 后加：

```rust
        SendMessage,
        HistoryUp,
        HistoryDown,
        OpenTerminalShortcut,
```

（保持字母序大致一致：H 在 O 前，插在 `SendMessage` 后、`OpenTerminalShortcut` 前。）

### Step 2: `bind_keys` 加 binding（`crates/qcode-gui/src/run.rs`）

在 `run.rs:281-284` 的 `cmd-enter → SendMessage` binding 之后（同一 `cx.bind_keys` 块内，`Some("Input")` 的旁边）加：

```rust
                KeyBinding::new("cmd-enter", SendMessage, Some("Chat")),
                KeyBinding::new("cmd-enter", SendMessage, Some("Input")),
                // 上下键翻历史：覆盖 gpui 的 up/down → MoveUp/MoveDown。
                // 后注册优先；焦点在聊天输入框且草稿为空时翻历史，否则 handler
                // 转发回 MoveUp/MoveDown（见 render/mod.rs 的 HistoryUp 注册）。
                KeyBinding::new("up", HistoryUp, Some("Input")),
                KeyBinding::new("down", HistoryDown, Some("Input")),
```

### Step 3: 根视图 `.on_action` 注册 handler（`crates/qcode-gui/src/render/mod.rs`）

在 `SendMessage` 的 `.on_action`（`render/mod.rs:299-301`）之后加：

```rust
            .on_action(
                cx.listener(|this, _: &SendMessage, window, cx| this.send_prompt(window, cx)),
            )
            .on_action(cx.listener(|this, _: &HistoryUp, window, cx| {
                this.prompt_history_step(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &HistoryDown, window, cx| {
                this.prompt_history_step(1, window, cx);
            }))
```

`prompt_history_step` 方法（见 Step 5）内部做焦点判断 + 翻历史 / 转发。

### Step 4: `TaskUi` 加 `prompt_history_cursor` 字段与初始化（`crates/qcode-gui/src/shell/task_ui.rs`）

1. **字段**（`input` 字段附近，`scroller` 之前）：

```rust
    /// The composer: a real text input, so IME and CJK go through the platform.
    /// Per task, so a switch keeps the draft the user was typing.
    pub(crate) input: Entity<TextareaState>,
    /// 翻历史游标：`app.prompt_history()[cursor]` 是当前回显的条目；
    /// `== prompt_history().len()` 表示回到空输入框。随任务 park/install 交换。
    pub(crate) prompt_history_cursor: usize,
```

2. **`TaskUi::fresh` 初始化**（`task_ui.rs` 里构造 `TaskUi { ... }` 的地方，`input: ...` 之后加）：

```rust
            input: TextareaState::new(window, cx).into(),
            prompt_history_cursor: 0,
```

先确认 `fresh` 里 `input` 字段的实际初始化写法（`task_ui.rs:152` 附近 `TextareaState::new(window, cx)`），按实际写法对齐——见 Step 4 注。

> 注：`TaskUi` 的构造点有 `fresh`（`task_ui.rs:410` 附近）与 `install`（`task_ui.rs:259-282`，`mem::replace` 字段交换）。`install` 是字段级 `mem::replace`，`prompt_history_cursor` 必须加入 `TaskUi { ... }` 字面量。**实现时逐个构造点核对**，确保新字段在 `fresh`、`install`、`capture` 等所有 `TaskUi { .. }` 字面量里初始化/交换。

### Step 5: `Shell` 方法 `prompt_history_step`（`crates/qcode-gui/src/shell/session.rs` 或新位置）

加在 `send_prompt` 附近的 `impl Shell`：

```rust
    /// Up/Down 翻历史或转发光标移动（HistoryUp/HistoryDown 的 handler）。
    ///
    /// 焦点在聊天输入框且草稿为空 → 翻历史（回填整个输入框，光标末尾）。
    /// 否则 → 把 MoveUp/MoveDown 派发给当前焦点元素（聊天输入框多行草稿
    /// 移光标、设置/搜索输入框保持原行为）。
    pub(crate) fn prompt_history_step(
        &mut self,
        dir: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.ui.input.read(cx);
        let focused = input.focus_handle(cx).is_focused(window);
        let draft_empty = input.value().trim().is_empty();
        if focused && draft_empty {
            let history = self.ui.app.prompt_history();
            if history.is_empty() {
                return;
            }
            let len = history.len();
            let cursor = &mut self.ui.prompt_history_cursor;
            let target = if dir < 0 {
                (*cursor + 1).min(len)
            } else {
                cursor.saturating_sub(1)
            };
            *cursor = target;
            let text = if target == len {
                String::new()
            } else {
                history[target].to_string()
            };
            self.ui.input.update(cx, |input, cx| {
                input.set_value(text, window, cx);
                cx.notify();
            });
            // 回填草稿后回到 transcript 底部，避免视线错位。
            self.ui.scroller.update(cx, |state, cx| state.scroll_to_end(cx));
            cx.notify();
        } else {
            // 转发：派发给当前焦点元素。聊天输入框多行草稿 → 移光标；
            // 其它输入框（设置/搜索）→ 保持各自的光标移动。
            let action: &dyn gpui::Action = if dir < 0 {
                &gpui_kit::base::input::MoveUp
            } else {
                &gpui_kit::base::input::MoveDown
            };
            window.dispatch_action(action, window, cx);
        }
    }
```

**实现注意**：
- `input.focus_handle(cx)` 返回 `FocusHandle`，`.is_focused(window)` 签名见 gpui `window.rs:514`。
- `input.value()` 对 `Entity<TextareaState>` 可用（`render/main.rs:846` 先例）。
- `input.set_value(text, window, cx)` 对 `Entity<TextareaState>` 可用（gpui-base `state.rs:1385`，`impl Into<InputContent>`，`String` 满足）。
- `window.dispatch_action(action, window, cx)` 签名见 gpui `window.rs:653`（`&self, action: &dyn Action, window: &mut Window, cx: &mut App`）——但这里 handler 里 `window` 已是 `&mut Window`，`dispatch_action(&self, ...)` 的 `&self` 与 `window: &mut Window` 参数会**冲突**（借用）。**改用 `FocusHandle::dispatch_action`**（现成先例 `render/mod.rs:918`：`handle.dispatch_action(&Undo, window, cx)`）：
  - 焦点在聊天输入框 → `self.ui.input.read(cx).focus_handle(cx).dispatch_action(&MoveUp, window, cx)`。
  - 焦点不在聊天输入框（设置/搜索）→ 需要「当前焦点」的 handle。gpui 有 `window.focused(cx)` 拿 `Option<FocusHandle>`（`window.rs:3142` 内部用了 `self.focused(cx)`）。用 `window.focused(cx)`：

  ```rust
  } else {
      let action: &dyn gpui::Action = if dir < 0 {
          &gpui_kit::base::input::MoveUp
      } else {
          &gpui_kit::base::input::MoveDown
      };
      if let Some(handle) = window.focused(cx) {
          handle.dispatch_action(action, window, cx);
      }
  }
  ```

  > **注意**：`window.dispatch_action` 与 `window.focused` 在 gpui 0.13 的签名需在实现时确认（`window.rs:653` 的 `&self` + `window: &mut Window` 可能无法在同一作用域调用）。**优先用 `FocusHandle::dispatch_action` + `window.focused(cx)`**，与 `render/mod.rs:918` 的现成模式一致。若 `window.focused(cx)` 返回类型不是 `Option<FocusHandle>`，改用 `cx.focused()` 或直接 `self.ui.input.read(cx).focus_handle(cx)`（此时焦点必在聊天输入框，因为非聊天输入框时 binding 不会到达——见 Step 6 讨论）。

### Step 6: 处理「非聊天输入框」的 Up/Down

**关键**：`"Input"` context 覆盖后，设置窗口/搜索框的 Up/Down 也被劫持到 `HistoryUp/HistoryDown`。handler 的 else 分支转发到 `window.focused(cx)` 的 handle——设置/搜索输入框正是焦点，`MoveUp/MoveDown` 派发给它们，行为不变。

但若焦点在**非输入框**（侧栏、空白区、菜单），`window.focused(cx)` 可能返回 `None` 或非输入框 handle——转发 `MoveUp` 无 handler，no-op。**这符合预期**：这些区域 Up/Down 本来也没输入框语义（gpui 的 `"Input"` binding 只在输入框焦点时生效——**等等，这不对**）。

**重新审视**：gpui 的 key binding 匹配是「焦点元素的 key context 链」。`"Input"` binding 只在焦点元素的 context 含 `"Input"` 时触发。侧栏/空白区焦点时 context 是 `["Chat"]`（根），不含 `"Input"`，所以 `up/down` 不会被 qcode 的 `"Input"` binding 劫持——会落到 gpui 默认处理（无 `"Input"` context 时 up/down 无 binding，no-op）。

**结论**：qcode 的 `"Input"` binding 只在焦点在某个输入框（context 含 `"Input"`）时触发。触发时：
- 焦点在聊天 composer（`ui.input`）→ `focused && draft_empty` 翻历史，否则转发到 `ui.input`（多行移光标）。
- 焦点在设置/搜索输入框 → `focused` 为 false（不是 `ui.input`），走 else 转发到 `window.focused(cx)` 的 handle = 设置/搜索输入框本身 → 原光标行为。

**handler 无需区分「哪个输入框」**：else 分支统一 `window.focused(cx)` 转发即可。若 `window.focused(cx)` 不可用或返回 None（理论不会，因为能触发 `"Input"` binding 说明焦点必在某输入框），fallback 到 `ui.input` 的 handle。

### Step 7: `send_prompt` 重置 cursor（`crates/qcode-gui/src/shell/session.rs`）

`send_prompt` 清空输入框处（`session.rs:379-382`）加重置：

```rust
        self.ui.input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            cx.notify();
        });
        // 新问题已提交，历史游标回到「最新之后」（空输入框）。
        self.ui.prompt_history_cursor = self.ui.app.prompt_history().len();
        self.focus_composer(window, cx);
```

### Step 8: 编译 + fmt + clippy

```bash
cargo fmt -p qcode-gui
cargo clippy -p qcode-gui --all-targets
cargo build -p qcode-gui
```

Expected: 全绿、无 clippy warning。

> 注：GUI 无 headless 测试框架，以编译 + clippy 为准（spec §测试）。

### Step 9: 手工验证清单（无法自动化，留给实现者/用户）

启动 `qc gui`（或 `cargo run -p qcode-gui`）后：
1. 发两条问题「q1」「q2」→ 清空输入框 → Up 回显「q2」→ 再 Up 回显「q1」→ Down 回「q2」→ Down 清空。
2. 草稿非空单行（如「abc」）→ Up/Down 无操作（输入框内容与 transcript 滚动都不变）。
3. 草稿非空多行（粘贴两行）→ Up/Down 光标在行间移动。
4. 设置窗口（Cmd+,）搜索框 → Up/Down 仍是光标移动（不被劫持）。
5. 标题栏搜索框 → 同上。
6. 翻历史后直接打字 → 再 Up 从最新开始。
7. Ctrl-U/Ctrl-D（若 GUI 有）滚动 transcript。

### Step 10: Commit

```bash
git add crates/qcode-gui/src/lib.rs crates/qcode-gui/src/run.rs crates/qcode-gui/src/render/mod.rs crates/qcode-gui/src/shell/task_ui.rs crates/qcode-gui/src/shell/session.rs
git commit -m "feat(gui): up/down recall submitted questions in the composer when the draft is empty"
```

---

## 自审

**Spec 覆盖**：
- 触发矩阵（空→翻历史 / 非空多行→移光标 / 非空单行→无操作）→ Task 1（TUI）、Task 3（GUI）。
- 历史来源（`blocks` 反推 + 过滤 scheduled/question_reply）→ Task 1 Step 2。
- 每任务独立历史（GUI）→ Task 3 Step 4（cursor 放 `TaskUi`）。
- 提交后重置 cursor → Task 3 Step 7。
- 键入重置 cursor → Task 1 Step 3 第 4 点。
- 空历史无操作 → Task 1 Step 3 `history_step` 的 `len == 0` 守卫。
- 非聊天输入框不受影响 → Task 3 Step 6（转发机制）。
- Ctrl-U/Ctrl-D 滚动保留 → TUI keys.rs:35-36 已有映射（`ctrl-u → PageUp`），未改动；GUI 滚动快捷键不在本计划范围（spec 已标注为待核对，若 GUI 无则补——**计划内不补**，避免扩大范围；若手工验证发现 GUI 无 Ctrl-U/Ctrl-D 滚动，作为后续项）。

**占位符扫描**：无 TBD/TODO。「实现时确认 window.focused 签名」是明确的 fallback 说明，不是占位符——主路径 `FocusHandle::dispatch_action` + `window.focused(cx)` 有现成先例。

**类型一致性**：
- `prompt_history()` 返回 `Vec<&str>`：Task 1 Step 2 定义，Task 3 Step 5 用 `history[target].to_string()`。
- `history_cursor: usize`（App）vs `prompt_history_cursor: usize`（TaskUi）：命名区分，语义一致（`== len()` 表示空输入框）。
- `history_step(dir: isize)`（App，TUI）vs `prompt_history_step(dir: isize, ...)`（Shell，GUI）：命名区分，语义一致。
- `HistoryUp`/`HistoryDown` action：Task 3 Step 1 定义，Step 2 binding、Step 3 handler 一致。

**遗留风险**（实现时处理）：
1. `window.focused(cx)` 的签名/返回类型（gpui 0.13）——若与预期不符，fallback 到「`focused` 必为 true 时的 `ui.input` handle」或 `cx.focused()`。
2. `TaskUi` 的 `install`/`capture`/`fresh` 三处构造点都要加 `prompt_history_cursor` 字段（`mem::replace` 逐字段交换）。
3. `Block::User` 模式守卫写法（`scheduled: None, question_reply: None, ..`）在 Rust 版本下可编译——若借用检查器报错，改用 `if block.scheduled.is_none() && block.question_reply.is_none()`。
