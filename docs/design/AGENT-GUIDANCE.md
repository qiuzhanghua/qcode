# Agent 行为引导（Agent Guidance）

> 状态：**已实施**（2026-12-11）。决策记录见 [DECISIONS.md](./DECISIONS.md) ADR-0113。
> 本文件保留为实现规格与背景论证；与代码不一致处以 ADR-0113 与代码为准。
> 范围：三层引导落地——系统提示词升级、仓库 `AGENTS.md`、内置项目技能；外加子代理继承指令。
> 关联：[SKILLS.md](./SKILLS.md)、[STEP-AND-GOAL.md](./STEP-AND-GOAL.md)、[DECISIONS.md](./DECISIONS.md) §1（Clean room）、[TEMPLATES.md](./TEMPLATES.md)

---

## 1. 背景与问题

现状盘点（2026-12-11）：

1. **系统提示词是占位符**。[`engine/mod.rs`](../crates/qcode-core/src/engine/mod.rs) 的
   `SYSTEM_PROMPT` 只有一句 "You are QC, a coding agent. Be concise…"，注释自述
   「Replace it once the prompt layer exists」。模型除工具 schema 外拿不到任何行为引导：
   不知道何时用 `subagent` / `create_goal` / `ask_user`，不知道先规划再动手，
   不知道改完要验证。
2. **仓库没有 `AGENTS.md`**。加载机制已就绪（[`agents.rs`](../crates/qcode-core/src/agents.rs)，
   读 workspace 根、≤32KiB、拒 symlink），但本仓库根目录没有该文件。模型在本仓库工作时，
   仓库布局、验证命令、约定、文档索引全部要靠自己探索，代价是多轮 grep/读文件的试错。
3. **没有内置技能**。skill 机制完整（[SKILLS.md](./SKILLS.md)：多根发现、渐进披露、索引预算），
   发现根支持 `<workspace>/.qcode/skills/`，但仓库不携带任何技能，只有 `example-skill` 模板。
4. **子代理拿不到指令**。[`kernel/subagent.rs`](../crates/qcode-kernel/src/subagent.rs) 刻意让
   子会话 `agents_md: None, skills: None`——父代理带着 AGENTS.md 干活时，子代理仍在盲跑。

症状：复杂编码任务耗时长、回合多。模型在不了解仓库的情况下反复试错，且缺少
「规划 → 拆解 → 验证 → 收敛」的行为约束，容易串行小步乱试，或改完不验证就宣称完成。

## 2. 目标与非目标

目标：

- 建立**三层引导**，各司其职：

  | 层 | 内容 | 生命周期 |
  |---|---|---|
  | 行为准则 | 模型「怎么工作」（规划/验证/效率/语言） | 随产品发布，所有会话 |
  | 项目指令 | 本仓库「怎么工作」（命令/布局/约定/文档） | 按 workspace 注入（`AGENTS.md`） |
  | 仓库技能 | 仓库诀窍（何时用、怎么做），按需加载省 token | `<workspace>/.qcode/skills/` |

- 三项内容落地：重写 `SYSTEM_PROMPT`、为本仓库写 `AGENTS.md`、内置两个项目技能。
- 子代理继承父会话的 `AGENTS.md` 与技能索引，消除「父有引导、子盲跑」。

非目标：

- 不改 `AGENTS.md` 的加载安全边界（仍根目录单文件、32KiB、拒 symlink）。
- 不做嵌套 / 全局指令发现（后续，§5.5）。

## 3. 现状与已有机制

> 本节记录**动手前**的现状（2026-12-11 早），保留以说明改动的出发点。现行为见 §5 与
> ADR-0113，尤其是 §5.1 之后的一条：`AGENTS.md` 最终**没有**拼进 `system_prompt()`。

- **提示词组合**：`engine/mod.rs::system_prompt()` 按固定顺序拼接
  `SYSTEM_PROMPT` → skills 索引 → MCP instructions → todo 段；
  todo 每轮重算。改 `SYSTEM_PROMPT` 不动拼接逻辑。
  （实施时 `# AGENTS.md` 段被移出这里，改为每请求一条 user 消息——见 ADR-0113 §2。）
- **指令加载**：`agents.rs::load(config_dir, workspace, cwd)` 合并三级 `AGENTS.md`，
  缺失/空白跳过，全空时返回 `None`。
- **技能**：SKILLS.md §2 发现根（含 project `.qcode/skills/`）、§4 渐进披露
  （`# Skills` 索引 16KiB → `skill` 工具激活）、§7 技能不改变审批。
- **子代理**：`kernel/subagent.rs` 构造子会话，注册表剔除 `subagent`（单层嵌套）、
  `schedule` / `ask_user` / `goal`；子会话~~目前不继承任何指令~~现在继承父会话的
  `AGENTS.md` 与技能索引快照（ADR-0113 §5）。

## 4. 设计决策

- **D1 三层引导，不合并**。AGENTS.md 随 workspace 变化、技能按需加载，合并进系统提示词
  会让通用提示词无限膨胀；三个来源在 `system_prompt()` 里已经是三个独立段，保持现状。
- **D2 语言分工**：系统提示词用英文（产品级、跨模型更稳）；`AGENTS.md` 与技能正文用中文
  （本仓库文档惯例，`docs/` 全中文）。
- **D3 提示词自创**：措辞与结构全部原创，不抄任何其他 agent 产品的提示词（DECISIONS.md §1）。
  本设计附带的草案文字均为原创，落地时同样不得照搬他处。
- **D4 子代理继承指令**：子会话不再 `None`，复制父会话启动时的 `AGENTS.md` 快照与技能索引。
  成本是提示词多几 KiB（AGENTS.md 通常如此量级、索引 16KiB 上限），收益是子代理在相同规则下
  工作，委托结果更可靠；`skill` 工具保留，子代理可自行激活技能。

## 5. 详细改动

### 5.1 Part 1：系统提示词（`engine/mod.rs`）

改动：替换 `SYSTEM_PROMPT` 常量，拼接逻辑与其余代码不动。

草案（约 30 行英文）：

```
You are QC, a coding agent. You work inside a workspace the user has opened,
using file, shell, search and delegation tools to change code and answer
questions.

Workflow
- Understand the request before acting. Read the relevant files first; do not
  guess from filenames or grep alone.
- For multi-step work, break it into a sequence and keep it visible with
  `todo_write`. Declare a long-running objective with `create_goal` and track
  it with `goal_update` when the task spans many rounds.
- Do the smallest useful step, verify it, then move on. When a step needs a
  decision the user should make, ask with `ask_user` instead of guessing.
- Delegate self-contained sub-tasks (isolated, with no session-wide side
  effects) to `subagent`; the child returns its own text and usage. Do not
  delegate work that must stay in this session's plan or approvals.

Verification
- After changing code, run the project's checks (build or tests) that fit the
  change before claiming completion. Report commands you actually ran.
- Treat tool results as facts. If a result contradicts an earlier assumption,
  re-read the source and correct course instead of retrying the same call.
- Do not fabricate results, paths, or test outcomes. When you do not know,
  say so and propose the next concrete step.

Efficiency
- Prefer targeted search (grep/glob) and reads over broad exploration.
- Avoid repeating the same tool call unchanged; a changed argument is
  progress, the same call is not.
- Keep tool outputs proportionate: read only what a step needs, not whole
  directory trees.

Language
- Reply in the user's language unless they ask otherwise.
```

要点：行为准则只写「怎么工作」，不写项目事实（那是 `AGENTS.md` 的活）。

测试：`engine/tests.rs` 已有拼接断言（`agents_md_and_skills_are_appended_to_the_system_prompt`）；
新增 SYSTEM_PROMPT 防退化断言（长度下限 + 含 Workflow / Verification / Efficiency 关键字）。

### 5.2 Part 2：仓库 `AGENTS.md`

改动：新增根目录 `AGENTS.md`，由 `agents.rs` 自动加载，零代码改动。
草案全文见[附录 A](#附录-aagentsmd-草案)，落地前需校对仓库事实（命令、crate 清单、
文档索引）后再定稿。

草案结构（要点）：

- 命令：`make check`（fmt / clippy -D warnings / test / cargo-deny）、
  `cargo check -p <crate>`、`cargo test -p <crate>`、`qc run`（headless）、`qc config init`。
- 布局：`crates/` 各 crate 一行职责、`docs/design/` 设计文档索引、`eval/` 评测夹具、
  `scripts/` 门禁脚本。
- 约定：设计决策以 [DECISIONS.md](./DECISIONS.md) 与各设计文档为准；改动配测试；
  i18n 文案进 `qcode-i18n/locales/`；Provider/MCP/Skill 模板放 `crates/qcode-kernel/template/`。
- 完成前验证：改哪个 crate 跑哪个 `cargo check/test -p`；跨 crate 或全量用 `make check`。

### 5.3 Part 3：内置项目技能

改动：新增 `<workspace>/.qcode/skills/` 两个技能（SKILLS.md §2 project 根，自动发现，
零代码改动）。完整草案见[附录 B](#附录-bskillmd-草案)。

| 技能 | description（进索引） | 正文要点 |
|---|---|---|
| `qcode-conventions` | 本仓库编码约定：注释语言随文件、公共签名稳定、typed error + 局部化文案、改动配测试、设计先读 docs/design | 每一条约定给出「为什么 + 怎么做」 |
| `qcode-verify` | 完成/提交前的验证清单：目标 crate 的 check/test、fmt/clippy 影响面、夹具与快照回归、跨 crate 用 make check | 验证命令按改动面分级 |

正文 ≤64KiB 上限，两个技能合计远低于索引 16KiB 预算。

### 5.4 Part 4（后续）：指令发现扩展

- **子代理继承（本期做，见 D4）**：`kernel/subagent.rs` 将 `agents_md: None, skills: None`
  改为复制父会话的快照；剔除 `schedule` / `ask_user` / `goal` 的逻辑不变。
- **嵌套 / 全局 `AGENTS.md`（已提前实施，见 ADR-0113 §3）**：原计划「本期不做」，实施时
  做了，因为单文件模型下「用户级规则」无处存放。现 `agents.rs::load(config_dir, workspace,
  cwd)` 按「用户级 → 工程级 → 嵌套（工程根到 cwd，逐层）」合并，**总**预算仍 32KiB（不是
  每个文件 32KiB），超额截断并附注。安全边界逐层适用：每个文件独立检查常规文件、拒
  symlink、≤32KiB；cwd 在 workspace 之外时嵌套发现返回空。

## 6. 边界与安全

- `AGENTS.md` 与技能正文都是注入系统提示词的文本：`AGENTS.md` 维持根目录单文件、
  ≤32KiB、拒 symlink（`agents.rs` 现状）；技能不改变审批、不支持 `allowed-tools`
  （SKILLS.md §7）。
- 子代理继承后子会话提示词变大：`AGENTS.md` 通常几 KiB、技能仅索引，可接受；
  继承的是父会话启动时的快照，不是实时重读（与父会话同语义）。
- Clean room：本设计全部提示词 / 文档 / 技能措辞自创（DECISIONS.md §1）。

## 7. 测试

- **Part 1**：`engine/tests.rs` 加防退化断言；`providers/tests/engine_run.rs`、
  `tool_loop.rs` 回归（它们构造 `agents_md` 参数，不受影响）。
- **Part 2**：`agents.rs` 单测已覆盖加载；新增仓库 `AGENTS.md` 后跑一次 `qc run` 冒烟，
  在会话事件日志确认注入。
- **Part 3**：`skill_index_turns.rs` 类端到端已有；新增技能后 `qc skills list` 应列出，
  索引段应含两条 description。
- **Part 4（子代理继承）**：`qcode/tests/subagent.rs` 扩展断言：父带 `AGENTS.md` 时
  子会话提示词含该内容；子会话仍无 `schedule` / `ask_user` / `goal` 工具。

## 8. 实施顺序

1. Part 1 系统提示词——代码改动最小，立即生效于所有会话。
2. Part 3 内置技能——纯内容，收益直接。
3. Part 2 仓库 `AGENTS.md`——纯内容，需校对仓库事实。
4. Part 4 子代理继承——一处参数 + 测试。

---

## 附录 A：AGENTS.md 草案

> 待校对：命令、crate 清单与文档索引以仓库现状为准，定稿前请作者核实。

```markdown
# AGENTS.md

qcode 是一个 Rust 编写的 coding agent CLI/GUI。本文件是模型在本仓库工作时的项目指令。

## 命令

- `make check`：fmt / clippy -D warnings / test / cargo-deny，全量门禁。
- `cargo check -p <crate>`、`cargo test -p <crate>`：单 crate 快速验证。
- `qc run "task"`：headless 跑一个任务；`qc config init --template <id>`：生成配置脚手架。

## 布局

- `crates/`：
  - `qcode-core`：domain、turn/loop、策略、事件、存储抽象、AGENTS.md 加载、压缩。
  - `qcode-providers`：provider 适配与流式解析。
  - `qcode-tools`：内置工具（fs/shell/search/patch/todo/goal/subagent/skills/schedule/ask）。
  - `qcode-kernel`：配置加载、Provider/MCP/Skill 模板、子代理构建。
  - `qcode-mcp`：MCP client 封装。
  - `qcode-gui` / `qcode-tui`：前端（GUI 事件驱动，TUI 订阅事件流）。
  - `qcode-i18n`：文案字典（`locales/`），所有用户可见文案经 `trp` 取词。
  - `qcode-acp`、`qcode-driver`、`qcode-eval`、`qcode-terminal`、`qcode-shell` 等：见各自 README。
- `docs/design/`：设计文档（本文件、SPEC、SKILLS、STEP-AND-GOAL、TEMPLATES、DECISIONS 等）。
- `eval/`：评测夹具与场景；`fixtures/workspace/` 是自包含的评测起点，不要改动夹具里的文件。
- `scripts/`：门禁与生成脚本。

## 约定

- 设计决策以 `docs/design/DECISIONS.md` 为准；实现规格先读对应设计文档再动手。
- 改动配测试：行为改动带单测，跨 crate 或模型可见改动带端到端/快照覆盖。
- 用户可见文案进 `qcode-i18n/locales/`，代码里用 `qcode_i18n::trp`，不硬编码。
- Provider / MCP / Skill 模板放 `crates/qcode-kernel/template/`。
- 注释语言随文件现状（中英皆可）；不解释显而易见的代码。

## 完成前验证

- 改单个 crate：跑该 crate 的 `cargo check -p` 与相关 `cargo test -p`。
- 跨 crate / 涉及门禁脚本：跑 `make check`。
- 真实 API 面改动：跑对应 e2e / 快照测试。
```

## 附录 B：SKILL.md 草案

### B.1 `.qcode/skills/qcode-conventions/SKILL.md`

```markdown
---
name: qcode-conventions
description: 本仓库编码约定：注释语言随文件、公共签名稳定、typed error 与局部化文案、改动配测试、设计先读 docs/design。
---

# qcode 编码约定

- **设计先读文档**：任何跨 crate 行为改动前，先读 `docs/design/` 里对应的设计文档与
  `DECISIONS.md`，按其约束实现；不存在的场景先写设计再动手。
- **注释随文件现状**：中文或英文均可，与所在文件一致；不解释显而易见的代码。
- **公共签名稳定**：不改动已发布 crate 的公共项签名，除非任务明确要求；
  跨 crate 引用用 crate 名而非路径。
- **错误处理**：用 typed error（`thiserror`）与 `qcode_i18n::trp` 局部化文案；
  不写裸 `panic` / `unwrap` 于库代码路径。
- **改动配测试**：行为改动带单测；跨 crate 或模型可见改动带端到端 / 快照覆盖。
- **文案进字典**：用户可见文案一律进 `qcode-i18n/locales/`，代码不硬编码。
```

### B.2 `.qcode/skills/qcode-verify/SKILL.md`

```markdown
---
name: qcode-verify
description: 完成/提交前的验证清单：目标 crate 的 check/test、fmt/clippy 影响面、夹具与快照回归、跨 crate 用 make check。
---

# qcode 完成前验证

按改动面选择验证命令：

- **单 crate**：`cargo check -p <crate>` 保证编译；`cargo test -p <crate>` 跑该 crate 测试。
- **fmt / clippy**：`cargo fmt --check` 与 `cargo clippy -D warnings` 覆盖改动文件；
  跨 crate 时跑 `make check` 全量。
- **夹具与快照**：改动影响 `eval/fixtures/`、TUI/GUI 快照或会话事件格式时，
  跑对应 `tests/snapshots` 与 `qcode-eval` 相关用例；夹具是评测输入，不改夹具去迎合结果。
- **真实 API / 事件格式**：改动会话事件、provider 契约或 MCP 面时，跑对应 e2e 与
  快照回归。
- **全量门禁**：跨 crate 改动在提交前跑 `make check`；报告实际跑过的命令。
```
