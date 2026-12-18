# 输入框上下键翻历史（PROMPT-HISTORY）

日期：2025-06-09（设计定稿）；2026-12-18 实施并修订触发矩阵
状态：**已实施**（0.27.0，`395ed9b` 实现 / `aec8d4d` 修订）。决策记录见
[DECISIONS.md](./DECISIONS.md) ADR-0115。

## 背景

对话流里经常要重复提问相近的问题（改个措辞、换几个字再问一次）。目前没有
机制把本会话已经提交的问题捞回来：用户要么往上翻 transcript 复制，要么重打。
本设计给 TUI 与 GUI 的聊天输入框加上「上下键翻阅本会话已提交问题」的能力，
行为与 shell 历史一致。

## 目标与非目标

**目标**

- 在聊天输入框（composer）里按 Up/Down 翻阅**本会话已提交的问题**。
- 覆盖 TUI（ratatui）与 GUI（gpui）。
- 只覆盖聊天输入框，不影响其它输入框（设置窗口、搜索框等）的 Up/Down。

**非目标**

- 不跨会话持久化历史（退出程序即忘）。
- 不做模糊匹配 / 前缀搜索（那是 zsh 的 `Ctrl-R` 交互式搜索，另立项目）。
- 不改「滚动 transcript」快捷键：Ctrl-U / Ctrl-D 继续承担滚动职责。
- 不记录 slash 命令（`/help` 等）。

## 触发规则（用户明确要求）

> 只要草稿不为空，则不能滚动翻阅历史问题，也就是只能在输入框中动，
> 保证上下键优先处理的是输入框中的内容；当输入框中没有内容时才能翻阅历史。
>
> 补充（2026-12-18）：调出历史后，只要用户编辑过这条历史，也视为用户输入
> 而不是历史——此时上下键回到「只在输入框内移动光标」；未编辑的回显条目
> 带「标记」，上下键继续翻阅历史。

据此，Up/Down 的行为矩阵：

| 草稿 | Up / Down 行为 |
| --- | --- |
| 空 | 翻历史（Up 上一条，Down 下一条；越界 clamp） |
| 未编辑的历史回显（带标记） | 继续翻历史 |
| 用户输入（新输入或编辑过的回显） | 输入框内移光标（多行跨行；单行无效果） |

> 标记 = 历史游标（`history_cursor > 0`）。任何「改动文本」的编辑清除标记
> （TUI 在 `handle_input` 中按 `InputEvent::changes_text()` 判定；GUI 在输入框
> 的 `Change` 事件里比对当前值是否仍是回显条目）。仅移动光标不清标记。

## 数据层（`crates/qcode-ui-state`）

**历史来源**：`App::blocks` 中每个 `Block::User { text, .. }` 就是一个已提交的
问题。重放（`app.apply`）会重建这些 block，因此无需新增持久化字段，`App` 保持
纯状态机。

新增方法：

```rust
/// 本会话已提交的问题，新→旧（TUI/GUI 翻历史用）。
pub fn prompt_history(&self) -> Vec<&str>;
```

- 遍历 `self.blocks`，收集 `Block::User` 且满足以下条件的 `text`：
  - `scheduled` 为 `None`（定时任务投递不是用户手打的）；
  - `question_reply` 为 `None`（ask_user 的迟到回答不是问题）；
  - 文本非空。
- 返回顺序：**新→旧**（`blocks` 是旧→新，收集后 `rev()`）。
- 纯函数，无状态变更，无副作用。

## TUI（`crates/qcode-tui` + `qcode-ui-state`）

改动点：`crates/qcode-ui-state/src/app.rs` 的 `handle_action`（`AppAction::Up` /
`AppAction::Down` 分支，当前约 267–282 行）。

**新逻辑**（2026-12-18 定稿：回显条目带标记，编辑后清除）：

```rust
AppAction::Up => {
    if self.composer.is_empty() || self.history_cursor > 0 {
        self.history_step(-1);           // 上一条
    } else {
        self.composer.apply(InputEvent::MoveUp);   // 用户输入：只移光标
    }
    None
}
AppAction::Down => {
    if self.composer.is_empty() || self.history_cursor > 0 {
        self.history_step(1);            // 下一条
    } else {
        self.composer.apply(InputEvent::MoveDown); // 用户输入：只移光标
    }
    None
}
```

**历史游标**：`App` 新增 `history_cursor: usize`（语义：`0` = 空输入框；
`k > 0` 显示 `prompt_history()[k - 1]`；`== len()` = 翻到最深一条，再 Up clamp）。
TUI 只有一个输入框，游标放 `App` 即可，GUI 每任务一个 `App` 实例天然隔离。

- `history_step(dir)`：`cursor = (cursor + dir).min(len)` / `saturating_sub(1)`，
  然后把 `composer` 设为 `prompt_history()[cursor - 1]`（`cursor == 0` 时清空
  输入框）。
- **回显条目带标记（`cursor > 0`），上下键继续翻历史，直到用户改动文本或提交**。
  改动文本（`InputEvent::changes_text()` 的事件：输入/删除/粘贴/换行）重置
  `history_cursor = 0`——编辑过的回显视为用户输入；仅移动光标不清标记。
  `handle_input` 里 `self.composer.apply(event)` 前判定。

**TUI 滚动**：保留 `AppAction::PageUp / PageDown`（`scroll ±= SCROLL_STEP`）与
`ScrollToTail`；Ctrl-U/Ctrl-D 若映射到 PageUp/PageDown 则行为不变（keys.rs 需
核对，若无映射则补上——见实现计划）。

**TUI 测试**：`crates/qcode-ui-state/src/tests.rs` 已有 `handle_action` 的测试
辅助（`"up" / "down"`），补充：

- 空草稿 + 历史 2 条：Up → 最新；Up → 更旧；Up → clamp；Down → 回到最新；
  Down → 空输入框；再 Down → 保持空（clamp）。
- 非空单行：Up/Down 不滚动（`scroll` 不变）、不动内容。
- 非空多行：Up/Down 移光标（`composer` 光标变化）。
- 回显历史后插入字符：标记清除，再 Up/Down 只移光标、不覆盖草稿。
- 编辑回显内容后：不再翻历史（回归用例）。
- 翻阅中仅移动光标：标记保留，继续翻历史。

## GUI（`crates/qcode-gui`）

### 拦截点（已调研确认）

- gpui-base 0.13.0 把 `up/down` 绑到 `MoveUp/MoveDown`，context 是硬编码的
  `"Input"`（`src/input/base/state.rs:169` 的 `CONTEXT: &str = "Input"`），
  元素 `key_context(CONTEXT)` 无 builder 可改——**无法给聊天输入框单独的
  key context**。
- qcode 根视图已有 `key_context("Chat")`（`render/mod.rs:156-160`），且
  `cmd-enter → SendMessage` 绑在 `"Chat"`。但焦点在输入框时 context 叠加为
  `["Chat", "Input"]`，`"Input"` 更深，gpui 的 `up/down` binding 先命中。
- qcode 在窗口创建时 `cx.bind_keys`（`run.rs:247` 起）注册 binding，**后注册
  优先**——因此可以在 `"Input"` context 注册 qcode 自己的 `up/down`，覆盖
  gpui 的 `MoveUp/MoveDown`。

### 方案 A（采纳）：覆盖 `"Input"` binding + 手动转发

1. `run.rs` 的 `bind_keys` 增加：

   ```rust
   KeyBinding::new("up", HistoryUp, Some("Input")),
   KeyBinding::new("down", HistoryDown, Some("Input")),
   ```

   后注册优先，覆盖 gpui 的 `up → MoveUp`。

2. `lib.rs`（actions 宏）新增 `HistoryUp` / `HistoryDown`。

3. 根视图（`render/mod.rs`）`.on_action` 注册两个 handler，统一走
   `Shell::prompt_history_step`（`session.rs`，2026-12-18 定稿）：

   ```rust
   .on_action(cx.listener(|this, _: &HistoryUp, window, cx| {
       this.prompt_history_step(-1, window, cx);
   }))
   ```

   `prompt_history_step` 判定：焦点在聊天 composer 且（草稿为空或当前内容仍是
   未编辑的回显条目、`prompt_history_cursor > 0`）→ 翻历史；否则把
   `MoveUp/MoveDown` 派发给焦点元素（用户输入移光标、设置/搜索输入框保持原
   行为）。非聊天输入框（设置/搜索）焦点不在此，走转发分支，行为不变。

4. **转发**：草稿是用户输入时 `window.dispatch_action(Box::new(MoveUp/MoveDown), cx)`
   手动派发 gpui 的原始 action，保持光标移动。`dispatch_action` 按 action 类型
   派发到 `on_action` 处理器，不重新走 keystroke 绑定，**无递归**。

5. `Shell` 新增 `prompt_history_cursor: usize`（语义同 TUI：`0` = 空输入框；
   `k > 0` 显示 `prompt_history()[k - 1]`）。翻历史回填 composer：
   `shell.ui.input.update(cx, |input, cx| input.set_value(text, window, cx))`；
   越界 clamp；`cursor == 0` 清空。**提交成功（`send_prompt`）后重置 cursor**。
   标记清除：composer 输入框的 `Change` 事件里比对当前值是否仍是回显条目
   （`task_ui.rs` 的 `input_subscription`），不是则 `prompt_history_cursor = 0`——编辑过
   的回显视为用户输入。

6. **Ctrl-U/Ctrl-D 滚动**：GUI 若无滚动 transcript 的快捷键，本设计补上
   （`PageUp/PageDown` 或 `ctrl-u/ctrl-d` 绑到现有滚动 action，见实现计划核对）。

### 备选（已否决）

- **方案 B：单独 key context**——gpui 硬编码 `"Input"`，不可行。
- **方案 C：`"Chat"` context 绑 `up/down`**——焦点在输入框时 `"Input"` 更深，
  覆盖不了。

## 边界与行为细节

- 空历史时 Up/Down 无操作。
- 定时任务投递（`scheduled`）与 `ask_user` 迟到回答（`question_reply`）不进
  历史。
- `/rollback` 回滚掉的 turn：`blocks` 已被回滚剔除，自然不进历史。
- 多任务（GUI）：每个任务的 `TaskUi.app` 独立，各翻各的历史。TUI 单会话。
- 翻阅中的回填会替换整个草稿，光标置于末尾。
- 回填的历史条目带「标记」（`history_cursor > 0`），Up/Down 继续翻历史直到
  编辑或提交；与 shell 的「回填后 Up 继续翻更旧」一致。一旦用户改动文本
  （输入、删除、粘贴等），标记清除，内容视为用户输入，上下键只移光标。

## 测试

- TUI：`qcode-ui-state` 单元测试（见 TUI 节）。
- GUI：无现成 UI 测试框架（gpui 无 headless 测试套件），以编译 + clippy 为准；
  手工验证路径：启动 GUI → 发两条问题 → 清空输入框 → Up 回显最新、再 Up 更旧、
  Down 回最新、再 Down 清空 → 设置窗口搜索框 Up/Down 仍是光标移动。
- 两端都跑 `cargo fmt` / `cargo clippy`（TUI 测试若被 `--no-default-features`
  或环境限制，按项目现状执行）。

## 文件清单（预估）

- `crates/qcode-ui-state/src/lib.rs`（或 app.rs）：`App::prompt_history()`、
  `history_cursor` 字段、`handle_action` Up/Down 分支、`handle_input` 重置。
- `crates/qcode-ui-state/src/tests.rs`：新测试。
- `crates/qcode-gui/src/run.rs`：`bind_keys` 增 binding。
- `crates/qcode-gui/src/lib.rs`：actions 宏增 `HistoryUp`/`HistoryDown`。
- `crates/qcode-gui/src/render/mod.rs`：`.on_action` handler。
- `crates/qcode-gui/src/shell/mod.rs`：`prompt_history_cursor` 字段 + 方法。
- `docs/design/PROMPT-HISTORY.md`：本文档。
