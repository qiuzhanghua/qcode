# 分步展示与 goal 长任务机制

> 本文档是给实现者直接照着写的实施规格：每个改动的目标、现有代码锚点、要新增的完整类型/函数、边界情况与测试要求都已列全。两个部分相互独立，可分别实施、分别提交。

---

## Part 1：step 事件字段 + 分步展示

### 1.1 目标

把「一次模型调用 + 它请求的工具执行」变成事件日志里的一等坐标，让对话流能按「步」渲染：每一步一个折叠区（思考 + 工具调用），最终答案单列在步骤之外。

当前缺陷：`Event` 只有 `turn`（加 `seq`），没有 `step`；引擎循环里的轮数计时器 `turns` 是局部变量，不落盘。因此 GUI 只能在 turn 卡片内平铺 reasoning 行 + tool 行，用一个大折叠收起。

### 1.2 精确改动

#### 1.2.1 事件模型加 `step` 字段

文件：`crates/qcode-core/src/event.rs`

现有 `Event`（第 54–77 行）：

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub v: u32,
    pub seq: u64,
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
    pub session: String,
    pub turn: u32,
    #[serde(flatten)]
    pub kind: EventKind,
}
```

改动 1：在 `turn` 之后加字段：

```rust
    pub turn: u32,
    /// 该事件归属的步骤编号（一次模型调用 = 一步）。`0` 表示 turn/会话级事件
    /// （如 session_started / turn_started / turn_ended / compaction 等）。
    #[serde(default)]
    pub step: u32,
```

改动 2：`Event::new`（第 67 行）保持 4 参签名不变，`step` 恒填 0：

```rust
    pub fn new(seq: u64, session: impl Into<String>, turn: u32, kind: EventKind) -> Self {
        Self {
            v: EVENT_SCHEMA_VERSION,
            seq,
            ts: OffsetDateTime::now_utc(),
            session: session.into(),
            turn,
            step: 0, // 由 SessionWriter 在需要时覆盖
            kind,
        }
    }
```

改动 3：把 schema 版本号升到 14（第 52 行）：

```rust
pub const EVENT_SCHEMA_VERSION: u32 = 14;
```

> 说明：`#[serde(default)]` 使老日志缺省该字段时回读为 0，回放语义与现在一致。`0 = 非 process 事件` 的约定避免用 `Option<u32>` 带来的空值判断噪音。

#### 1.2.2 `SessionWriter` 携带 step

文件：`crates/qcode-core/src/engine/writer.rs`

现有 `SessionWriter`（第 4–11 行）：

```rust
pub struct SessionWriter<'a> {
    pub(crate) store: &'a SessionStore,
    pub(crate) session_id: String,
    pub(crate) seq: u64,
    pub(crate) turn: u32,
    pub(crate) _lock: SessionLock,
}
```

改动 1：加字段与方法：

```rust
    pub(crate) step: u32,

    /// 设置「当前这一轮」的步骤号，随后 `append` 写入的事件都继承它。
    pub fn set_step(&mut self, step: u32) {
        self.step = step;
    }
```

改动 2：`append`（第 51–62 行）构造事件后写入 step：

```rust
    pub fn append(
        &mut self,
        kind: EventKind,
        sink: &mut dyn FnMut(&Event),
    ) -> Result<Event, StoreError> {
        let seq = self.seq + 1;
        let mut event = Event::new(seq, &self.session_id, self.turn, kind);
        event.step = self.step;
        self.store.append(&event)?;
        self.seq = seq;
        sink(&event);
        Ok(event)
    }
```

#### 1.2.3 引擎循环每轮设置 step

文件：`crates/qcode-core/src/engine/turn.rs`

现有循环（第 240–264 行附近）：

```rust
    let mut turns = 0;
    ...
    loop {
        ...
        turns += 1;
        if turns > options.max_turns {
```

改动：在 `turns += 1;` 之后、本轮第一次 `writer.append(...)` 之前，调用 `writer.set_step(turns)`。最稳妥的位置是紧跟 `turns += 1;` 之后：

```rust
        turns += 1;
        writer.set_step(turns);
        if turns > options.max_turns {
```

此后本轮内所有经 `writer.append` 写出的 `assistant_message`（`turn.rs:612`）、`tool_call`（`tools.rs:231`）、`tool_result`（`tools.rs:439`）自动继承当前 step，无需逐处修改。

> 注意：`context_overflow` 分支里 `turns -= 1; continue;`（`turn.rs:544`）会在下一圈重新 `turns += 1` 并再次 `set_step`，因此压缩重试不会产生重复的 step 号——这符合「一次真正送出的模型调用 = 一步」的语义。被 provider 拒掉的请求不产事件，也就没有对应 step。

#### 1.2.4 展示层按 step 分组

文件：`crates/qcode-ui-state/src/lib.rs`、`src/app.rs`、`src/apply.rs`

现有 `Turn`（`lib.rs:87–111`）：

```rust
pub struct Turn {
    pub id: u64,
    pub number: u32,
    pub started_at: OffsetDateTime,
    pub ended_at: Option<OffsetDateTime>,
    pub status: Option<TurnStatus>,
    pub input_block: Option<usize>,
    pub process: Vec<usize>,       // 所有 process 块索引（保持不动）
    pub answer_block: Option<usize>,
    pub usage: Usage,
    pub cost_usd: f64,
    pub pause: Option<PauseInfo>,
    pub budget: Option<BudgetHint>,
    pub continuation: Option<Continuation>,
}
```

改动 1（`lib.rs`）：新增 `Step` 结构，并给 `Turn` 加 `steps` 字段：

```rust
/// 一个 step（一次模型调用）归属的 process 块，用于分步折叠渲染。
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub step: u32,
    /// 该 step 内的 reasoning / tool / notice 等块索引（相对 `App.blocks`）。
    pub blocks: Vec<usize>,
}

pub struct Turn {
    ...
    pub process: Vec<usize>,
    /// 按 step 分组的 process 块；`blocks` 保持不变，此字段只为渲染提供分组视图。
    pub steps: Vec<Step>,
    ...
}
```

改动 2（`app.rs`）：`App::new` 无需初始化 `steps`（它是 `Turn` 的字段）；但 `Turn` 需要在 `start_turn` / `split_turn` 两处构造时补 `steps: Vec::new()`（`apply.rs:411–463` 两段 `Turn { ... }` 字面量各加一行）。

改动 3（`apply.rs`）：给 `App` 加一个瞬时字段 `current_step: u32`，`apply` 开头记录 `event.step`，`push_process` 按它归组：

- `App` 结构体加 `current_step: u32`。
- `apply(&mut self, event: &Event)` 开头（第 6 行 `self.last_ts = ...` 之后）加：

```rust
        self.current_step = event.step;
```

- `push_process`（第 481–488 行）改为：

```rust
    pub(crate) fn push_process(&mut self, block: Block) -> usize {
        let index = self.append_block(block);
        match self.current_turn {
            Some(turn) => {
                self.turns[turn].process.push(index);
                // 按 step 归组：0（无 step）并入第一组，或忽略
                let step = self.current_step;
                let steps = &mut self.turns[turn].steps;
                if let Some(group) = steps.iter_mut().find(|g| g.step == step) {
                    group.blocks.push(index);
                } else {
                    steps.push(Step { step, blocks: vec![index] });
                }
            }
            None => self.loose_blocks.push(index),
        }
        index
    }
```

- `apply_child`（第 276 行）也需要在开头记录 `self.current_step = event.step;`，使子代理块同样按 step 归组（子代理块 `child: true`，渲染时可按需忽略 step 分组）。

> 保留 `Turn.process` 不删：`transcript.rs` 里 `process_label`、process 计数等仍在用它；`steps` 是补充视图。

#### 1.2.5 渲染层分步折叠

文件：`crates/qcode-gui/src/render/transcript.rs`、`src/shell/task_ui.rs`

现状：`turn_row`（`transcript.rs:482`）把 `turn.process` 的块平铺进一个 `process` 容器（一个 header + 折叠后的全部块）。

改动要点：

1. 若 `turn.steps` 空（老日志），退回现状（一个大容器）。
2. 若 `turn.steps` 非空，把 process 区域改为「每个 step 一个子折叠单元」：
   - 每个 step 一个 header（`第 N 步 · {process_label}` + 状态 + 耗时 + 折叠箭头）。
   - header 点击切换该 step 的折叠；折叠体渲染 `step.blocks` 里的 reasoning/tool 行。
3. 最终答案区（`turn.answer_block` / streaming）保持原样，仍在所有 step 之外。
4. `task_ui.rs` 新增 per-step 折叠状态：

```rust
    /// 按 (turn index, step) 展开的步骤；未包含 = 折叠。
    pub(crate) step_open: std::collections::HashSet<(usize, u32)>,
```

   - 复用现有 `process_open_turns: HashSet<usize>`（`task_ui.rs:43`）的模式。
   - `collapse_all` / `collapse_to_list`（`task_ui.rs:47–49`）语义同时作用于 step 粒度。

5. 流式：`reasoning_streaming` / `streaming` 归属「当前 step」（等于引擎刚写入的 `event.step`）；流式推理行仍插在对应 step 的折叠体内。

#### 1.2.6 界面展示交互规格（thinking 流式/折叠 + step 折叠时机）

明确的交互目标（与现状的差异一并写明，实现者据此改 UI 即可，不用再猜）：

**thinking（思考）行——默认折叠，流式只更摘要，不展开正文**

1. 默认折叠，折叠态只显示一行摘要：settled 时取「首行」，流式时取「最新完成的段落首行」（可带 shimmer 动效）。
2. 流式（`running`）时**不强制展开完整正文**。这是对 qcode 现状的一处行为改变：
   - 现状 `reasoning_row`（`transcript.rs:372-374`）`expanded = streaming || shell.reasoning_expanded(block)`，流式强制展开；
   - `live_reasoning_row`（`transcript.rs:299-302`）`expanded = true`。
   - 目标：去掉这两个「流式强制展开」，改为折叠态摘要实时更新。
3. 用户点击 header 展开完整 markdown 正文（保留现有 `toggle_reasoning`）。
4. settled 后保持折叠态（除非用户曾手动展开）。

**step（步骤）折叠——当前步展开，完成步按时折叠**

1. 每个 step 一个 header（`第 N 步 · 工具名/标签` + 状态 + 耗时 + 折叠箭头）+ 折叠体（该 step 的 thinking/tool 行）。
2. 默认：**当前 running 的 step 展开**（能看到正在发生什么），**已完成的 step 在 turn 结束时自动折叠**（对齐「完成即折叠」）。
3. 用户点 step header 切换该 step 展开/折叠，per-step 状态存 `HashSet<(usize, u32)>`（turn 序号, step 号）。
4. 最终 answer 始终在 step 之外、折叠时也可见（保留 qcode 现状「answer 单列在 process 外」，等价于 `foldedReplies='final'`）。

**明确不在本期做（避免过度设计）**

- 多档 `transcriptView`（compact/standard/detailed/verbose）与 `foldedReplies=all`、`collapseTiming=next-input` 等细分：本期只做「默认折叠 + 手动展开 + 完成即折叠」，这些作为后续可选项，不阻塞本期。

### 1.3 测试与验证

- `crates/qcode-core/src/event.rs` tests：加一条 `step` 字段的 serde roundtrip；验证缺省 `step` 的 JSON 反序列化为 0。
- `crates/qcode-core/tests/event_schema.rs` 及 golden：schema 版本 13 → 14，更新 golden。
- `crates/qcode-core/src/engine/turn.rs` 相关 loop 测试：断言同一步内的 `assistant_message` / `tool_call` / `tool_result` 携带相同且递增的 `step`，`turn_started` / `turn_ended` 携带 `step == 0`。
- `qcode-ui-state/src/tests.rs`：构造带不同 step 的事件序列，断言 `Turn.steps` 分组正确；老日志（无 step）不产生分组、退回 `process`。

命令：

```sh
cargo test -p qcode-core event_schema
cargo test -p qcode-core engine::turn
cargo test -p qcode-ui-state
cargo build --workspace
```

---

## Part 2：goal 长任务自动续跑机制

### 2.1 目标与设计取舍

目标：让一个「长任务目标」在未完成时自动续跑多个轮次，并在达到 `max_goal_rounds` 上限时给出明确提示（「已达到轮次上限」），而不是被底层的 `max_turns`（单条消息内的模型调用数）提示抢先打断。

**关键取舍：goal 状态不新增事件类型，采用「投影重放」模式，完全复用现有 `todo` 的成熟机制。**

理由：

- `todo_write` 已经是普通工具 + 投影重放的先例：工具只返回文本，状态的持久化靠引擎把工具调用写成 `tool_call` 事件，投影层 `todo::current(&events)` 扫描这些事件重放（`turn.rs:199`、`todo.rs`）。goal 完全同理，不需要让工具去「写事件」。
- 工具 `execute` 拿到的 `ToolContext` 没有 session 事件访问能力（`tool.rs`），若用显式 `GoalCreated/GoalChanged` 事件，就得为工具额外打通「写事件」通道，反而复杂。
- qcode 的 turn 是串行、日志 append-only，按 `seq` 顺序重放 goal 工具调用即可得到一致状态，无需 CAS/乐观锁。

### 2.2 领域模型（`crates/qcode-core/src/goal.rs`，新文件）

```rust
//! goal 投影：从事件日志重放当前长任务目标（同 todo::current 的模式）。

use crate::event::{Event, EventKind};

/// goal 的生命周期阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoalPhase {
    Active,
    Paused,
    Blocked,
    Complete,
}

/// 当前 goal 的投影快照。
#[derive(Debug, Clone, PartialEq)]
pub struct Goal {
    pub objective: String,
    pub phase: GoalPhase,
    pub max_goal_rounds: u32,
    /// 已续跑的轮数（见 `rounds_started`）。
    pub rounds_started: u32,
}

/// 续跑消息里对某轮 goal 的标记（见 `UserMessage::goal_round`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GoalRound {
    pub round: u32,
}

/// 从日志重放当前 goal。无 `create_goal` 调用时返回 `None`。
pub fn projection(events: &[Event]) -> Option<Goal> {
    let mut goal: Option<Goal> = None;
    for event in events {
        let EventKind::ToolCall(call) = &event.kind else { continue };
        match call.name.as_str() {
            "create_goal" => {
                let objective = call.arguments.get("objective")
                    .and_then(|v| v.as_str()).unwrap_or_default().to_string();
                let max_goal_rounds = call.arguments.get("max_goal_rounds")
                    .and_then(|v| v.as_u64()).unwrap_or(default_max_goal_rounds() as u64) as u32;
                goal = Some(Goal {
                    objective,
                    phase: GoalPhase::Active,
                    max_goal_rounds,
                    rounds_started: 0,
                });
            }
            "goal_update" => {
                let Some(ref mut g) = goal else { continue };
                let action = call.arguments.get("action").and_then(|v| v.as_str());
                match action {
                    Some("edit") => {
                        if let Some(o) = call.arguments.get("objective").and_then(|v| v.as_str()) {
                            g.objective = o.to_string();
                        }
                        if let Some(n) = call.arguments.get("max_goal_rounds").and_then(|v| v.as_u64()) {
                            g.max_goal_rounds = n as u32;
                        }
                        // 提高上限可解除 blocked；这里保持 phase 不变，续跑决策里统一判。
                    }
                    Some("pause") => g.phase = GoalPhase::Paused,
                    Some("resume") => g.phase = GoalPhase::Active,
                    Some("complete") => g.phase = GoalPhase::Complete,
                    Some("blocked") => g.phase = GoalPhase::Blocked,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    goal.map(|mut g| {
        g.rounds_started = rounds_started(events);
        g
    })
}

/// 已续跑的轮数 = 日志中 `goal_round` 标记的最大 round。
pub fn rounds_started(events: &[Event]) -> u32 {
    events.iter()
        .filter_map(|e| match &e.kind {
            EventKind::UserMessage(m) => m.goal_round.as_ref().map(|r| r.round),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

/// 是否应自动续跑下一轮。返回 `Some(round)` 表示下一轮号，`None` 表示停止。
pub fn should_continue(events: &[Event]) -> Option<u32> {
    let goal = projection(events)?;
    if goal.phase != GoalPhase::Active {
        return None; // paused / blocked / complete 都不续
    }
    if goal.rounds_started >= goal.max_goal_rounds {
        return None; // 达到轮次上限 → 停止（UI 提示「达到轮次上限」）
    }
    Some(goal.rounds_started + 1)
}

/// `[goal] max_goal_rounds` 的默认值。
pub fn default_max_goal_rounds() -> u32 { 8 }
```

### 2.3 `UserMessage` 加续跑标记（唯一事件模型改动）

文件：`crates/qcode-core/src/event.rs`

`UserMessage`（第 204–234 行）加一个 optional 字段（additive）：

```rust
pub struct UserMessage {
    pub text: String,
    ...
    /// goal 自动续跑注入的消息：标记这是第几轮（`round > 0`）。
    /// 既能作为持久化事实，也用于投影统计 `rounds_started`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal_round: Option<crate::goal::GoalRound>,
}
```

> `UserMessage` 构造点（`writer.rs:80–89`、`turn.rs` steering 注入、`run.rs` 等）都需要在结构体字面量里补 `goal_round: None`（或 `Some(...)`）。编译器会强制穷举，逐处补即可。

### 2.4 goal 工具（`crates/qcode-tools/src/goal.rs`，新文件）

仿 `SubagentTool`（`crates/qcode-tools/src/subagent.rs:60–120`）实现 `Tool` trait。`Tool` 签名见 `crates/qcode-core/src/tool.rs:339–348`：

```rust
pub trait Tool: Send + Sync {
    fn name(&self) -> &str;
    fn spec(&self) -> ToolSpec;
    fn approval(&self, ctx: &ToolContext, args: &Value) -> ApprovalClass;
    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, ToolError>;
}
```

两个工具（都不需要读历史，只返回确认文本；真实状态由引擎写 `tool_call` 事件 + 投影重放）：

```rust
// create_goal
pub struct CreateGoalTool;
impl Tool for CreateGoalTool {
    fn name(&self) -> &str { "create_goal" }
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "create_goal".into(),
            description: concat!(
                "Declare a long-running goal for this session. The session will keep ",
                "working across automatic continuation rounds until the goal is complete, ",
                "blocked, or the round limit is reached."
            ).into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "objective": { "type": "string", "description": "The immutable completion objective." },
                    "max_goal_rounds": { "type": "integer", "minimum": 1, "description": "Optional round cap." }
                },
                "required": ["objective"],
                "additionalProperties": false
            }),
        }
    }
    // approval: 只读声明，无需提权 —— ApprovalClass::None 或按现有惯例
    fn approval(&self, _ctx: &ToolContext, _args: &Value) -> ApprovalClass { ApprovalClass::None }
    async fn execute(&self, _ctx: &ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let obj = args.get("objective").and_then(|v| v.as_str()).unwrap_or_default();
        Ok(ToolOutput::ok(format!("goal recorded: {obj}")))
    }
}

// goal_update
pub struct GoalUpdateTool;
impl Tool for GoalUpdateTool {
    fn name(&self) -> &str { "goal_update" }
    fn spec(&self) -> ToolSpec { /* description + parameters: action ∈ edit|pause|resume|complete|blocked */ }
    fn approval(&self, _ctx: &ToolContext, _args: &Value) -> ApprovalClass { ApprovalClass::None }
    async fn execute(&self, _ctx: &ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let action = args.get("action").and_then(|v| v.as_str()).unwrap_or_default();
        Ok(ToolOutput::ok(format!("goal updated: {action}")))
    }
}
```

注册：`crates/qcode-tools/src/lib.rs` 的 `builtin_registry()`（第 55 行的 `ToolRegistry::new(vec![...])`）里加入这两个工具。并从子代理注册表中剔除它们（`ToolRegistry::without(&["create_goal", "goal_update"])`，同 `schedule` 工具的做法），防止子代理再造 goal。

### 2.5 系统提示注入 goal 状态

文件：`crates/qcode-core/src/engine/turn.rs`（第 490–495 行附近）

现有：

```rust
let mut system = system_prompt(
    options.agents_md.as_deref(),
    options.skills.as_deref(),
    &mcp_prompts,
    todos.as_deref().unwrap_or(&[]),
);
```

改动：在 `run_turn` 顶部（`events` 已加载后）计算 `let goal = crate::goal::projection(&events);`，并把 goal 状态追加进 system prompt（复用 `todos` 的注入方式，或单独 push 一段文本）。这样模型始终知道当前 goal 的 objective / phase / round 进度，无需 `goal_read` 工具。

例如在 `system` 构造后：

```rust
if let Some(goal) = &goal {
    system.push_str(&format!(
        "\n\n# Current goal\nobjective: {}\nphase: {:?}\nrounds: {}/{}\n",
        goal.objective, goal.phase, goal.rounds_started, goal.max_goal_rounds
    ));
}
```

### 2.6 自动续跑驱动

在每次 `run_turn` 返回后，判断是否继续。契约：

```rust
// qcode-core/src/goal.rs
pub fn should_continue(events: &[Event]) -> Option<u32>;
```

各前端接入点：

- **CLI** `crates/qcode/src/commands/run.rs`：`run_turn` 调用（约第 345 行）改为 `loop`，每轮结束后 `let events = store.load(id)?; if let Some(round) = goal::should_continue(&events) { /* 以 goal 续跑消息再次 run_turn */ } else { break; }`。续跑消息的 `UserMessage.goal_round = Some(GoalRound{ round })`。
- **GUI** `crates/qcode-gui/src/runtime.rs`：turn 结束的处理处，若 `should_continue` 返回 `Some`，复用现有 follow-up 队列注入一条续跑消息，走既有 `run_turn` 循环。
- **TUI** `crates/qcode-tui` / `qcode/src/tui.rs`：同上。

续跑消息文本建议统一（供模型识别「这是 goal 续跑，别重做、接着完成目标」）：

```text
[goal] Continue the goal above. Do not redo finished work; keep working toward the objective. If achieved, call goal_update(complete); if blocked, call goal_update(blocked, ...).
```

### 2.7 轮次上限与提示

- 上限判定在投影里完成：`rounds_started >= max_goal_rounds && phase == Active` 时 `should_continue` 返回 `None`。
- UI 层：goal 卡片显示 `rounds_started / max_goal_rounds`；当 `phase == Blocked` 或「达上限但未 complete」时显示「已达到轮次上限」提示，替代/补充现有 pause 卡片（`crates/qcode-gui/src/render/*`）。

### 2.8 前端 UI

- goal 卡片 / 进度条：`objective`、`rounds_started / max_goal_rounds`、`phase`。
- 达到上限时给出明确提示并允许用户通过 `goal_update`（提高 `max_goal_rounds` 或 `pause`/`complete`）处理。
- goal 状态作为 `App` 的一个投影字段（类似 `budget_hint`），在 `apply` 处理 `tool_call` 事件时刷新。

### 2.9 测试与验证

- `qcode-core` goal 单元测试：`projection` 从 `create_goal` / `goal_update` 重放正确；`rounds_started` 从 `goal_round` 消息统计正确；`should_continue` 覆盖 active/达上限/paused/complete 四种分支。
- goal 工具 spec 与 `execute` 返回断言。
- 投影 + 续跑 `UserMessage` 的 serde roundtrip（`goal_round` 缺省为 `None`）。

命令：

```sh
cargo test -p qcode-core goal
cargo test -p qcode-tools goal
cargo build --workspace
```

### 2.10 涉及文件

| 文件 | 改动 |
|---|---|
| `crates/qcode-core/src/goal.rs`（新） | `Goal`/`GoalPhase`/`GoalRound`/`projection`/`should_continue`/默认值 |
| `crates/qcode-core/src/event.rs` | `UserMessage.goal_round` 字段（additive） |
| `crates/qcode-core/src/engine/turn.rs` | 续跑后重算 goal + system prompt 注入 |
| `crates/qcode-tools/src/goal.rs`（新） | `create_goal` / `goal_update` 工具 |
| `crates/qcode-tools/src/lib.rs` | 注册 goal 工具 + 子代理剔除 |
| `crates/qcode/src/commands/run.rs` | CLI 续跑 loop |
| `crates/qcode-gui/src/runtime.rs`、`render/*`、`shell/task_ui.rs` | 续跑驱动点 + goal 卡片 + 上限提示 |
| `crates/qcode-kernel/src/config` | `[goal] max_goal_rounds` 默认 |
| `crates/qcode-i18n/locales/app.yml` | 文案 |

---

## 兼容性与风险

- **事件 schema**：两处均为 additive（`Event.step`、`UserMessage.goal_round` 皆 `serde(default)`），老日志回放一致；`KNOWN_EVENT_TYPES` 机制保证旧 reader 跳过新事件（本设计未新增事件类型，仅加字段，风险更低）。
- **分步展示**：流式过程中 step 边界动态增长，需在重排与滚动上谨慎；per-step 折叠状态沿用 per-turn `HashSet` 的成熟模式。
- **goal 失控/成本**：自动续跑有失控与 token 成本风险，`max_goal_rounds` 默认应保守（本设计默认 8），并与 `max_cost_usd` 预算联动（到成本上限同样停下）。
- **续跑与调度**：goal 续跑是无交互自动执行，与 `scheduled` 无人值守语义相近，需复用「无人值守」提示（`SCHEDULED_HEADLESS_NOTICE` 的同类语义）。

## 建议实施顺序

1. Part 1 内核 step 字段（`event.rs` / `writer.rs` / `turn.rs`），先行落地。
2. Part 1 展示层分步渲染（`ui-state` / `gui`）。
3. Part 2 goal 领域模型 + 投影（`goal.rs`）+ `UserMessage.goal_round`。
4. Part 2 goal 工具 + 注册。
5. Part 2 system prompt 注入 + 自动续跑驱动 + 轮次上限。
6. Part 2 前端 goal 卡片与上限提示。