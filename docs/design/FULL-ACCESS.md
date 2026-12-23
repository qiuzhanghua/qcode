# 任务级「完全访问」权限设计

> 状态：已实施（2026-12-23），决策记录见 [ADR-0117](./DECISIONS.md)。
> 关联：`docs/design/SANDBOX-MODE.md`（写范围阶梯）、既有 `ApprovalClass` /
> `Policy` / `Approver` 链路、任务聚合（`Task` + 事件投影）。

## 1. 现状

任务级权限目前有三个可见状态，但它们不是三个平级选项，而是**两个旋钮的派生值**：

- 每个 root 的 `access`（`RootAccess::ReadOnly` / `ReadWrite`）；
- 任务级 `ApprovalMode`（`Manual` / `AutoJudge`，见 `crates/qcode-core/src/approval.rs:21`）。

GUI 在 `crates/qcode-gui/src/render/main.rs:444-602` 把两者算成三态菜单：
「仅可读取」（全 RO）、「工作区可写」（全 RW + Manual）、「自动审批」（全 RW +
AutoJudge）。切换时由 `set_task_approval_mode` /
`set_task_all_roots_access`（`crates/qcode-gui/src/shell/tasks.rs:491-550`）把
roots 整体覆写。

缺的是第四个状态：**完全访问**——既不受目录边界约束，也不再逐个问询。

三处具体缺口：

1. **没有任务级写范围**。`crates/qcode-core/src/write_scope.rs` 已定义
   `WriteScope{ReadOnly, WorkspaceWrite, FullAccess}` 与严格加宽阶梯，但它目前
   只是 `run_shell` 的参数词汇（`crates/qcode-tools/src/shell.rs:195-297`）；
   `docs/design/SANDBOX-MODE.md §2.2` 设计的会话级模式事件从未实现。
2. **文件工具越出 roots 是物理上做不到，不只是没人批准**：
   `crates/qcode-tools/src/path.rs:188-190` 的 `resolve_in_root` 在目标不在任何
   root 内时返回 `ToolError::PathEscape`；`ApprovalClass::WriteOutside` 只决定
   「要不要问」，问了 `execute()` 照样失败。
3. **切换状态会销毁用户配置**：三态切换把每个 root 的 `access` 整体覆写，
   用户逐个 root 设的只读标记无法保留。

## 2. 目标与非目标

### 目标

- 新增一个可切换的任务级状态「完全访问」，语义是**拆掉围栏**：
  文件工具可写任意路径，`run_shell` 不受 OS 沙箱约束，所有 Ask 静默放行。
- 状态持久化，replay / 跨重启后仍在；模型可见（系统提示说明当前状态）。
- 旧日志与旧读取方不受影响（纯 additive）。
- 切到完全访问有显式风险确认，且状态在界面上始终可见。

### 非目标

- **不改 MCP server 授权**（`[mcp] confine`、`read_paths` / `writable_paths`）。
  完全访问是宿主侧任务状态，不改变第三方 server 的授权。
- **不改网络出口**：`[network]` / 出口代理的 allowlist 照旧生效。完全访问只
  解除文件系统边界与审批，不放开网络。
- **不改 `[sandbox] mode` 的语义与默认值**。
- **不改 `--yes`（`AutoApprove`）语义**；在完全访问下它是空操作。
- **定时任务不默认继承完全访问**（与 `SANDBOX-MODE.md §2.5` 的 fail-closed
  一致）。
- TUI / CLI 暂不加切换入口。

## 3. 设计

### 3.1 权限状态收敛为一个任务级预设

新增 `AccessPreset`（`qcode-core::task`）：

```rust
pub enum AccessPreset {
    ReadOnly,       // 仅可读取
    WorkspaceWrite, // 工作区可写（默认）
    AutoJudge,      // 自动审批
    FullAccess,     // 完全访问
}
```

`Task` 加字段 `preset: AccessPreset`（`#[serde(default)]`，缺省
`WorkspaceWrite`），并新增回合外事件 `AccessPresetChanged { preset }`
（`EVENT_SCHEMA_VERSION` 15 → 16，additive；replay 位置与
`ApprovalModeChanged` 并列，见 `crates/qcode-core/src/store.rs:613-618`）。

`Task.approval_mode` 保留，由预设**写穿**：切换预设时同时写
`approval_mode`（`AutoJudge` → `AutoJudge`，其余 → `Manual`）与 roots 的
`access`（仅可读取 → 全 RO，工作区可写 / 自动审批 → 全 RW，完全访问 →
不覆写）。这样旧日志、旧读取方、`Task` 的序列化形状都不变，预设只是新增的
权威来源。

四个状态的语义：

| 预设 | 文件工具写边界 | `run_shell` 沙箱 | Ask 决策 | roots RO/RW |
|---|---|---|---|---|
| 仅可读取 | 全 RO（同现状） | 按配置 | 弹窗 | 全 RO |
| 工作区可写（默认） | 仅 roots 内 | 按配置 | 弹窗 | 全 RW |
| 自动审批 | 仅 roots 内 | 按配置 | LLM 预审 | 全 RW |
| **完全访问** | **不限路径** | **不包沙箱** | **静默放行**（`deny` 仍优先） | 不覆写、也不再约束写 |

### 3.2 执行侧：一个字段 + 三处改动

`ToolContext` 加 `preset: AccessPreset`（`with_preset`），引擎在回合开始时从
`task.preset` 注入（与现有 `with_approval_mode` 同处，
`crates/qcode-core/src/engine/turn.rs:239-243`）。三处执行点：

**① Ask 静默放行** — `crates/qcode-core/src/engine/tools.rs:264-374` 的
`plan_call`：`preset == FullAccess` 时把 `Action::Ask` 视为 allow，不弹窗、
不做 LLM 预审；`Action::Deny` 一行不改，`[[rules]]` 的 deny 仍然优先。
`ApprovalDecided` 事件照常落盘（审计链不断），另记一条「完全访问放行」事件
供状态栏计数（与 `ApprovalAutoAllowed` 同形）。

**② 文件工具放开 roots 之外** — `crates/qcode-tools/src/path.rs`：
`resolve_ctx` 在 `FullAccess` 下不再要求目标落在某个 root 内（读与写都放开），
`Resolved.root` 由 `&Root` 变为 `Option<&Root>`，display 退化为绝对路径。
这是本设计唯一的重构，波及 `fs.rs`（`write_file` / `edit_file` / `read_file` /
`list_dir`）、`patch.rs`、`search.rs`（`display_in`）与 `path::diff_path`。
`ToolError::PathEscape` 与 `ToolError::ReadOnly` 在完全访问下不再产生。

**③ `run_shell` 不包沙箱** — `crates/qcode-tools/src/shell.rs:312-327`：
`FullAccess` 下不走 `with_roots`，直接 spawn 原始 argv；`describe` 与日志注明
「完全访问：未启用沙箱」。

三处都只读 `ToolContext.preset`，不改任何公共签名；`ToolContext` 是 crate 内
契约，加字段属于 additive。

### 3.3 模型可见

系统提示的 `roots_prompt`（`crates/qcode-core/src/engine/mod.rs:221-261`）在
完全访问下追加一段固定文案：当前是「完全访问」，文件可写任意路径、命令不受
沙箱约束、不会弹审批，但 `deny` 规则仍然生效；写工作区外时仍应说明意图。
模型能预判边界，才不会把「完全访问」当成「不需要谨慎」。

### 3.4 GUI

- 菜单由三项改为四项，工作区可写排第一（默认预设），其后按「窄 → 宽」：
  工作区可写 / 仅可读取 / 自动审批 / 完全访问；当前状态由 `task.preset` 直接读，
  不再靠 `all_ro` 与 `approval_mode` 推导。
- **切到完全访问先弹确认对话框**：标题「启用完全访问？」+ 正文风险说明 +
  「我已了解风险」勾选，勾选后确认按钮才可用；取消不改任何状态
  （`render_full_access_dialog`，与 `render_task_delete_dialog` 同一套对话框形态）。
- 状态栏按钮与提示在完全访问下显式标注（不只换文字，换图标）。
- `ai_allowed` 计数只服务自动审批；完全访问放行用独立计数（`preset_allowed`），
  两个数在状态栏分开显示，避免混淆。
- 运行中切换沿用现有 `pending_*` 的「回合结束再落盘」节奏（`pending_presets`）。
- i18n 新键全部进 `crates/qcode-i18n/locales/app.yml`：菜单两项（名称 + 一行
  说明）、确认框五条（标题 / 正文 / 勾选 / 确认 / 取消）、状态栏计数与两条通知。

### 3.5 数据流

```
用户在菜单选「完全访问」
  → 确认对话框（勾选风险）
  → AccessPresetChanged{preset: FullAccess} 落盘（回合外写）
  → 回合开始：task.preset → ToolContext.preset
  → plan_call: Ask → allow（deny 不变）
  → path::resolve_ctx: 不要求 root 内
  → run_shell: 不包沙箱
  → 系统提示注入当前状态
```

## 4. 迁移与兼容

- 旧日志没有 `AccessPresetChanged`：`approval_mode == AutoJudge` → 自动审批；
  roots 全 RO → 仅可读取；否则工作区可写。**完全访问绝不从旧数据推断出来**
  ——它只能由用户显式切换产生。
- 事件 schema 15 → 16，additive：旧读取方跳过未知类型，仍按
  `approval_mode` + roots 还原三态。
- `[[rules]]` 的 deny / ask 优先级不变；`--yes` 语义不变。
- 子代理继承父预设：子任务创建时把 `preset` 一并带入（今天子任务
  `approval_mode` 会落回默认，顺带补齐）。

## 5. 测试要点

- 预设持久化与 replay：写 `AccessPresetChanged{FullAccess}` → 重启后
  `task.preset` 仍为完全访问；旧日志迁移到三态。
  已落地：`store.rs::access_preset_survives_replay_and_writes_through_to_roots`、
  `inherit_access_preset_leaves_the_roots_alone`；
  `task.rs` 的 `from_legacy` 表（绝不再现完全访问）。
- `plan_call`：完全访问下 `Ask` 类（`WriteOutside` / `Escalation` / `Execute` /
  `External`）全部静默放行并落 `ApprovalDecided`；`deny` 规则仍然拒绝。
- `path::resolve_ctx`：完全访问下绝对路径在 roots 外可读写；非完全访问下仍是
  `PathEscape`。
- `run_shell`：完全访问下不调用沙箱；其余预设保持现状。
- GUI：四态互斥、确认对话框必须勾选才能确认、运行中切换延后落盘。
- 系统提示在完全访问下包含对应文案。

## 6. 已知风险

- `Resolved.root: Option<&Root>` 的波及面是本设计唯一的重构成本，需要一次
  单独的编译修复循环；`search.rs` 的 `@label/` 展示在 roots 外退化为绝对路径。
- 「完全访问 + 只读 root」：完全访问下 root 的 RO 标记被忽略（围栏整体拆掉），
  roots 仍作 cwd 与 `@label` 别名存在；这一点必须写进文案，避免用户以为
  「标了只读的目录在完全访问下仍被保护」。
- 完全访问是用户显式拆边界，不是新增授权点；但它确实取消了审批闸门，因此
  界面上必须始终可见（按钮 + 确认框 + 状态栏），不能只靠日志。
