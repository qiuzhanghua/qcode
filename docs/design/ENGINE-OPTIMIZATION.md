# qcode 代码逻辑优化方案

> 范围：仅针对 qcode 引擎、provider 协议层、工具层的代码逻辑问题与优化设计，不涉及前端交互与模型能力本身。本文档只做方案与验收标准，不直接修改代码。

## 1. 背景与基线

以一次多轮代码定位会话（共 41 步、66 次工具调用）为基线，从会话事件日志统计得到以下数据：

| 指标 | 基线值 | 说明 |
|---|---:|---|
| 墙钟耗时 | 501.2s | 从 turn 开始到结束 |
| LLM 耗时 | 437.6s | 41 次模型请求累计 |
| 工具执行耗时 | 26.2s | 工具本体执行累计 |
| 工具调用前间隙 | 27.4s | assistant_message 输出完毕到 tool_call 发出之间的停顿，主要是同步快照 |
| 输出 token | 61,253 | 41 步累计 |
| reasoning 字符数 | 222,742 | 41 步累计，单步中位约 1,411 token |
| 工具调用分布 | 66 次 | read_file 28、grep 23、run_shell 15 |
| 平均每步调用数 | 1.6 | 66 / 41 |
| 吞吐 | 140.7 tok/s | 输出 token / LLM 耗时 |

从会话行为中可以观察到四类典型症状：

1. 单步推理很长，且后续步反复从零重新分析问题（如连续多步以 "Now let me understand..." 开头）。
2. 步数显著偏多，大量步骤只发一个工具调用，独立操作没有合并。
3. 每个包含 `run_shell` 的步骤都有 1.0–6.25s 的固定停顿，与命令实际执行时间无关。
4. 搜索零命中后，模型持续微调参数重复探测（例如 locale 文件连续 6 步），始终没有换用更合适的检索策略。

下面按影响排序，逐项给出代码定位、成因、优化方案、风险与验收标准。

---

## 2. 问题总览

| 编号 | 优先级 | 问题 | 核心代码位置 | 基线影响 |
|---|---|---|---|---|
| P0-1 | P0 | Reasoning 不回放，且 thinking signature 未保留 | `qcode-core/src/engine/stream.rs`、`qcode-providers/src/anthropic.rs`、`qcode-providers/src/openai_compat.rs`、`qcode-core/src/event.rs` | 每步重复推理，输出 token 与步数膨胀 |
| P0-2 | P0 | 提示词鼓励最小步骤，缺少批处理引导；调度仅并行相邻只读调用 | `qcode-core/src/engine/mod.rs`、`qcode-core/src/engine/tools.rs` | 41 步、1.6 调用/步 |
| P1-1 | P1 | 每个含 `run_shell` 的 turn 同步全树快照 | `qcode-core/src/engine/turn.rs`、`qcode-core/src/snapshot.rs`、`qcode-kernel/src/config/mod.rs` | 14 个 shell step 共 27.28s 额外停顿 |
| P1-2 | P1 | 无进展保护仅识别“10 轮完全相同参数” | `qcode-core/src/engine/turn.rs` | 近重复探测循环不被拦截 |
| P1-3 | P1 | grep 零匹配无诊断、命中上限无提示、同步阻塞 IO | `qcode-tools/src/search.rs` | 搜索试错轮次增加 |
| P2-1 | P2 | `run_shell` 描述未声明平台与 shell 方言 | `qcode-tools/src/shell.rs` | Unix 命令在 Windows 上失败一轮 |
| P2-2 | P2 | 启动阶段同步采样 shell 环境 | shell 环境采样链路（turn 启动前） | 约 0.675s 同步阻塞 |

---

## 3. 详细问题与优化方案

### 3.1 P0-1：Reasoning 上下文回放链路缺失

#### 3.1.1 现状

Reasoning 内容在会话事件中被完整保存，但发往模型的下一次请求里被全部丢弃。

代码链路如下：

1. **事件模型已有 signature 字段**  
   `crates/qcode-core/src/event.rs` L313-317：

   ```rust
   Reasoning {
       text: String,
       #[serde(default, skip_serializing_if = "Option::is_none")]
       signature: Option<String>,
   }
   ```

   说明数据模型设计时已经预留了 signature，但后续链路没有使用。

2. **流式收集硬编码 `signature: None`**  
   `crates/qcode-core/src/engine/stream.rs` L212-218：

   ```rust
   if !reasoning.is_empty() {
       blocks.push(ContentBlock::Reasoning {
           text: reasoning,
           signature: None,
       });
   }
   ```

   同时 `StreamEvent::ReasoningDelta` 只承载 `String`（见 `anthropic.rs` L466、L489），协议层没有把 Anthropic 流中的 `signature_delta` 或其他协议的推理元数据传出来。

3. **历史组装保留 reasoning，但请求转换丢弃**  
   `crates/qcode-core/src/history.rs` L147-151 原样保留 assistant 的 `blocks`；但：
   - `crates/qcode-providers/src/anthropic.rs` L340、L364-367：
     - user 消息中 `ContentBlock::Reasoning` 被忽略；
     - assistant 消息中 `ContentBlock::Reasoning { .. } => {}`，注释说明“normalized history does not carry signature，不回放半成品 thinking block”。
   - `crates/qcode-providers/src/openai_compat.rs` L354-364：
     - `convert_message` 遍历 `message.blocks`，`ContentBlock::Reasoning { .. } => {}`；
     - 注释称 reasoning 会通过 `provider_raw` 在 M1 回放，但函数签名只接收 `&Message`，`provider_raw` 并不在 `Message` 中，当前路径实际无法回放。

4. **没有推理预算/强度的请求配置**  
   请求构造中没有显式发送 thinking / reasoning effort 参数，provider 能力声明中虽然有 `reasoning: true`，但仅用于前端展示和流式解析，没有回放与调节环节。

#### 3.1.2 影响机制

模型每一轮只能看到之前的文本与工具结果，看不到自己上一轮的思考过程。为了保持逻辑连续，模型只能在每一轮根据“问题 + 工具结果摘要”重新推导，表现为：

- 单步 reasoning 很长（中位约 1,411 token）；
- 后续步骤再次从头分析同一问题；
- 输出 token 增加，LLM 耗时随之放大。

由于每个 reasoning token 都进入计费与等待时间，这是墙钟耗时最大的单一来源。

#### 3.1.3 优化方案

分四层改造，保证协议正确性与向后兼容。

**（1）扩展流式事件与 block 模型**

- 将 `StreamEvent::ReasoningDelta(String)` 扩展为能承载签名与块边界的形式，例如：
  - 新增 `ReasoningStart { index }`、`ReasoningDelta { index, text }`、`ReasoningSignature { index, signature }`、`ReasoningEnd { index }`；
  - 或引入 `ReasoningDelta { text, signature: Option<String> }` 并在流结束时汇总。
- 在 `engine/stream.rs` 中按 provider 顺序聚合 reasoning 块与其 signature，去掉 L216 的硬编码 `None`。
- Anthropic 流解析：
  - 处理 `content_block_start`（type=`thinking`）、`content_block_delta`（`thinking_delta`、`signature_delta`）、`content_block_stop`；
  - 确保多段 thinking 的顺序与原文一致。
- OpenAI 兼容流解析：
  - `reasoning_content` / `reasoning` 继续映射为 ReasoningDelta；
  - 若响应带 `reasoning_details` 等可回放元数据，保存到 `provider_replay`，否则仅保留文本。

**（2）在请求转换层安全回放**

- Anthropic 协议（`anthropic.rs`）：
  - 当 assistant 历史 block 为 `Reasoning { text, signature: Some(sig) }` 时，转换为 `{"type":"thinking","thinking": text,"signature": sig}`，并放在该 assistant 消息的 `tool_use` block 之前（符合该协议对 thinking + tool_use 的顺序要求）。
  - 仅当 reasoning block 属于当前请求同一模型/同一 provider 且 signature 完整时回放；对旧会话或缺失 signature 的块直接跳过，避免 400。
  - 若未来存在“前缀变化”场景（如 system prompt 变更、历史压缩、模型切换），在请求前做一次前缀一致性检查，不一致则整段放弃回放，而非发送失效 signature。
  - 请求体显式携带 thinking 配置（若目标端点支持），否则至少保证协议允许返回的 thinking 块可以被接收与回放。
- OpenAI 兼容协议（`openai_compat.rs`）：
  - 在 `Message` 上增加可选 `provider_replay` 字段（或让 `convert_message` 能访问 `AssistantMessage.provider_raw`），把上一轮 reasoning 按端点支持的字段（如 `reasoning_content`）回传；
  - 端点不支持时静默跳过，保持纯文本兼容。

**（3）会话日志兼容**

- `ContentBlock::Reasoning` 已有 `signature: Option<String>`，无需破坏性 schema 变更；
- 新增字段全部 `#[serde(default, skip_serializing_if = "Option::is_none")]`；
- 读取旧会话时 signature 为空，自动走跳过回放路径，行为与当前一致。

**（4）配置与灰度**

- 增加开关（建议 `[agent] replay_reasoning = true` 或 provider 级能力配置），先默认关闭观察一轮，再默认开启；
- 支持按 provider 声明能力，避免对未知兼容端点发送不识别字段；
- 压缩摘要仍只取正文（`turn.rs` L419 附近已有“只取正文块”的注释），不要把推理内容写进压缩摘要，避免污染上下文。

#### 3.1.4 测试与验收

- 单元测试：
  - Anthropic 流解析能保留 thinking 文本与 signature，顺序正确；
  - 含 signature 的 assistant 历史转换为 `thinking + tool_use`；
  - 缺失 signature 时不生成 `thinking` 字段；
  - OpenAI 兼容路径在有/无 `provider_replay` 两种情况下请求体正确。
- 集成测试：
  - 用固定会话 fixture 构造两轮请求，断言第二轮请求包含第一轮 reasoning；
  - 模拟签名失效端点返回 400，确认回退逻辑能去掉 thinking 后重试或直接降级。
- 指标验收：
  - 新会话中 assistant reasoning block 的 signature 持久化率 ≥ 99%（协议支持时）；
  - 多轮任务单步 reasoning 中位 token 明显下降，总输出 token 与总步数下降；
  - 不出现因 thinking block 导致的协议错误率上升。

---

### 3.2 P0-2：步数控制与批处理执行

#### 3.2.1 现状

**提示词层**：`crates/qcode-core/src/engine/mod.rs` L87-117。

- L96：`Do the smallest useful step, verify it, then move on.` 直接鼓励拆成最小步骤。
- L110-114 的 Efficiency 段只包含：
  - 优先 grep/glob；
  - 不要重复相同调用；
  - 控制输出量。
- 没有提到“多个独立调用应放在同一 step 并行发起”，也没有提到遇到零结果时如何调整策略（这一点与 P1-2、P1-3 叠加）。

**调度层**：`crates/qcode-core/src/engine/tools.rs`。

- L6-9：`MAX_PARALLEL_READS = 10`，仅连续且 `ApprovalClass::Read` 的调用并行；写、shell、MCP 调用保持原位单独执行，并切断并行段。
- L52-55：先对所有调用完成 plan（含审批），再执行，执行顺序与结果回填顺序保持一致（L57-125）。
- 该实现本身保证了一调用一结果与顺序不变，但并行范围受 `Read` 类限制；同一 step 中只要出现 `run_shell`，它就会独占执行并阻断前后只读调用的合并。

结果：模型习惯性每步只发一个调用，41 步只完成 66 次调用；大量独立的读文件/搜索可以合并但没有合并。

#### 3.2.2 优化方案

**（1）修改系统提示中的工作流描述**

保留“先理解再行动”的原则，但替换最小步骤表述，明确批处理与策略切换：

```text
Workflow
- Understand the request before acting. Read the relevant files first; do not guess from filenames or grep alone.
- For multi-step work, break it into a sequence and keep it visible with `todo_write`.
- When a round needs several independent lookups (reading multiple files, searching multiple patterns, listing directories), issue them together in the same assistant turn so they can run in parallel. Do not split independent lookups into one-call rounds.
- Do the smallest complete batch that answers the next question, verify it, then move on. When a step needs a decision the user should make, ask with `ask_user` instead of guessing.
- If a search returns no matches or a command fails, change strategy instead of tweaking the same call: simplify the pattern, broaden or narrow the path, use `glob` for filenames, or read the enclosing file/directory before retrying.
```

**（2）Efficiency 段补充**

- 明确工具选择顺序：文件名/目录结构用 `glob`，内容用 `grep`，读文件用 `read_file`，shell 用于构建/测试/git/包管理等真正需要命令的场景；
- 明确批量原则：“independent calls belong in one batch”；
- 保留不重复相同调用的约束，并补充零命中处理策略。

**（3）调度层改进**

- 在 `execute_calls` 中，把只读调用从“被相邻限制”改为“可取出的并行集合”，但保持结果顺序不变：
  - 现有实现中，只读段必须连续；如果序列为 `[read, shell, read]`，后一个 read 无法与前一个并行。
  - 可在满足依赖前提下（同一 provider batch 内无写/未知副作用的插入），允许前后只读调用并行执行，shell 保持在原位串行；结果仍按 provider 顺序写入 `outputs`。
  - 需要严格遵守“read 不能越过可能改变其可见结果的写操作”，因此仅跨越 `run_shell` 时是否可并行需要保守判断：若 shell 可能是写命令，则不应让后面的 read 越过它。折中方案是：
    - 对 `run_shell` 之前的只读段照常并行；
    - 对 `run_shell` 之后的只读段单独并行；
    - 关键收益实际来自“模型把多个只读调用放进同一批”，而不是跨越 shell 并行，因此优先做提示词与工具描述引导。
- 不影响审批逻辑：`plan_call` 先于执行完成，审批事件顺序保持不变。
- 可选：为并行执行增加每批上限与取消传播测试，避免单个慢搜索拖住整批。

**（4）运行时轻量提示**

- 在 turn 内记录连续单调用轮次数；当模型连续多轮只发一个可并行只读调用时，可在下一轮的工具结果后附加一条简短提示（例如 "Next time, batch independent reads/searches in one turn."）。
- 提示必须克制、确定性、可测试，避免干扰正常多轮思考；建议只在连续 N 轮单调用且存在可合并类型时触发。

#### 3.2.3 验收

- 平均每步工具调用数从 1.6 提升；
- 完成同一任务的总步数与总工具调用轮次下降；
- 不增加重复读取或越权读写的比例；
- 并行执行的结果顺序、取消状态、工具错误回填与现有一致。

---

### 3.3 P1-1：每个含 `run_shell` 的 turn 同步全树快照

#### 3.3.1 现状与实测

`crates/qcode-core/src/engine/turn.rs` L879-947：

- 在 `execute_calls` 之前遍历本 step 的全部调用；
- 只要存在 `call.name == "run_shell" && snapshots.shell_enabled()`，同步调用 `snapshots.snapshot_tree(options.session_id, turns, snapshot_root)`；
- 注释说明“shell 可以写任何地方，无法从命令行猜路径，所以整树复制”；
- 该逻辑对只读 shell 探查命令同样生效，并且阻塞同一步所有工具调用。

配置与实现：

- `crates/qcode-kernel/src/config/mod.rs` L606-615：`snapshot_shell` 默认 `true`；
- `crates/qcode-core/src/snapshot.rs` L297-391：每次 `snapshot_tree` 从主根递归 `read_dir`，对当前 turn manifest 中不存在的文件逐个 `std::fs::read` + `sha256`，写 blob，再写入当前 turn 的 manifest；
- manifest 按 turn 存储，因此每个新 turn 首次遇到 `run_shell` 都会重新遍历并哈希整棵工作树；只有 blob 内容去重减少磁盘写入，不减少读取与哈希开销。

基线量化：

- 14 个含 `run_shell` 的 step，assistant_message → tool_call 间隙合计 27.28s；
- 首次快照（step 1）约 6.25s，其余每步约 1.0–2.8s；
- 不含 `run_shell` 的 step 间隙接近 0；
- 该开销发生在工具计时之外，且阻塞同批只读工具。

#### 3.3.2 优化方案

按风险从低到高给出三层改造，可逐步落地。

**（1）解耦快照与只读工具（低风险）**

- 调整 `turn.rs` L898-949 的执行顺序与等待关系：
  - 同一批中，若同时有 `run_shell` 和只读调用，只读调用立即并发执行；
  - 快照与只读调用同时进行；
  - 只有当 `run_shell` 即将真正启动时，才等待快照完成。
- 这样不改变快照语义（shell 执行前仍有完整 pre-image），只消除只读工具被快照阻塞的延迟。
- 需保持事件顺序：`tool_call` 事件仍按 provider 顺序先全部写入；结果按原顺序回填；快照只作为内部准备步骤，不产生额外协议事件。

**（2）增量快照索引（核心优化）**

目标：避免每个 turn 对未变化文件重复读取与 SHA-256。

- 在 session 目录维护一份快照索引 `snapshot-index.json`（或按 root 分片），记录上一次快照时的：
  - 相对路径；
  - 文件大小；
  - mtime（纳秒精度或平台可用精度）；
  - 对应 blob sha；
- `snapshot_tree` 遍历时对每个文件先 `metadata`：
  - 若路径、大小、mtime 与索引一致且 blob 存在，则直接把 `sha` 写入当前 turn manifest，不读文件、不重算哈希；
  - 否则读取内容、计算 sha、写 blob，并更新索引。
- 正确性说明：
  - 快照的用途是回滚 pre-image；当前实现按字节哈希保证绝对正确。增量索引依赖 stat 不变性，属于常规快速路径，存在“同大小同 mtime 但内容变化”的理论风险；
  - 可通过配置提供 `snapshot_fast_path = true/false`，默认开启快速路径；对回滚要求极高的场景可强制全量哈希；
  - 文件被删除、重命名、大小变化、mtime 变化都会触发重算；turn 内修改文件也会在第一次快照时被捕获。
- 索引更新失败不应导致 turn 失败，回退为全量哈希并记录告警。
- 索引本身不跨 root 混用，session 内按 root 标识隔离。

**（3）减少不必要的全树快照触发（可选）**

- 快照的必要性来自“shell 可能有副作用”，但当前对所有 shell 一视同仁；
- 可增加可选的命令分类：仅对确实需要写权限的 shell 或 sandbox 判定可能写工作区时触发全树快照；只读探查命令可只记录轻量 checkpoint 或跳过全树复制；
- 由于命令解析与别名、管道、脚本调用容易误判，**不建议作为默认策略**，只能作为高级配置，且必须有明确的副作用保守回退。

**（4）其他细节**

- 快照遍历可减少 `PathBuf` 克隆与重复排序，但收益有限，优先级低于增量索引；
- 首次冷快照（约 6.25s）可通过增量索引未来会话无法避免首次全量，但可考虑并行哈希（需评估磁盘 IO 争用，不建议先做）。

#### 3.3.3 验收

- 含 shell 的 turn 中，assistant_message → tool_call 间隙显著下降：连续 turn 目标从 1–2.8s/步 降至百毫秒级；
- 首次快照仍可接受，且总快照耗时占比明显降低；
- 回滚测试：修改、删除、重命名、同 turn 多次 shell 写文件后恢复，结果与当前一致；
- 快照失败时 turn 仍继续执行，不清空已有 manifest。

---

### 3.4 P1-2：无进展保护过于宽松

#### 3.4.1 现状

`crates/qcode-core/src/engine/turn.rs`：

- L15：`MAX_IDENTICAL_ROUNDS = 10`；
- L79-108：`ProgressGuard` 只保存上一轮的 `call_signature`（工具名 + JSON 参数），连续完全相同才累加；
- L111-121：`call_signature` 直接拼接每个调用名与参数；
- L709-713：每轮用 `progress.observe`；
- L847-877：只有达到阈值才报错并结束 turn。

实际行为：

- 模型只要每次换一个 grep pattern、路径或 PowerShell 探查命令，签名就完全不同，计数器立即清零；
- 连续 6 个 step 的 locale 路径探测未被视为低效循环；
- 即使完全重复同一调用，也要连续 10 轮才会停止，期间消耗 10 次完整 LLM 往返；
- 没有利用工具结果的语义信号（如零匹配、命令失败、空输出）。

#### 3.4.2 优化方案

将单一签名比较扩展为多维进度跟踪器，先生成提醒，再在明确停滞时停止。

**（1）扩展观察信号**

每轮记录：

- 调用签名（保留现有逻辑，但阈值可从 10 降到可配置的 3–4，避免真死循环消耗过多轮次）；
- 每个调用的结果状态：成功 / 零匹配 / 错误 / 空输出；
- 工具类别与目标路径（规范化路径，忽略临时目录差异）；
- 连续同类失败次数（例如 grep 连续零匹配、run_shell 连续非零退出、read 连续不存在）。

**（2）轻量提醒机制**

在以下情况下不立即终止，而是在下一轮请求前注入简短系统/工具侧提醒（不改变用户可见文本）：

- 同一工具连续 3 轮零匹配或失败，但参数各不相同；
- 连续 2 轮仅重复同类探查且均无新文件命中；
- 读取路径反复不存在（可能是路径解析层级或工作目录假设错误）。

提醒内容示例：

```text
The last several grep calls returned no matches with different patterns. Before retrying, verify the search root and ignore rules, simplify to a shorter literal, or inspect the enclosing file/directory directly.
```

**（3）硬停止条件**

同时满足以下条件才终止，避免误杀合理探索：

- 同一调用签名连续重复达到阈值（建议 4，可由配置覆盖）；
- 或同一工具连续多次（如 8 次）返回零匹配/失败且期间没有任何成功读取或新信息；
- 或整轮所有工具目标与结果状态完全重复。

**（4）实现要点**

- 将 `ProgressGuard` 扩展为 `ProgressTracker`，保留 `observe(calls)` 与结果回填后的 `observe_results(outputs)`；
- 先执行工具拿到结果再决定是否终止下一轮，不要在结果未产生前误判；
- 提醒只追加在内部上下文（例如最后一个工具结果之后的提示块），不写入持久化用户消息，避免污染会话历史；
- 增加测试覆盖：参数变化但持续零匹配的序列应触发提醒；正常交替 read/grep 不应触发；真重复调用应在更低阈值停止。

#### 3.4.3 验收

- 构造“连续 6 轮不同参数零匹配”的 fixture，能触发提醒并在合理轮次内终止或迫使切换策略；
- 正常多轮定位任务不被误停；
- 现有 `no_progress` 错误事件语义保持，事件类型与字段兼容。

---

### 3.5 P1-3：grep/glob 实现与结果反馈不足

#### 3.5.1 现状

`crates/qcode-tools/src/search.rs`：

1. **grep 零匹配无任何上下文**  
   L285-289：

   ```rust
   if results.is_empty() {
       return Ok(ToolOutput::ok(
           qcode_i18n::tr("tool.search.no_matches").to_string(),
       ));
   }
   ```

   模型看不到搜索的 pattern、根目录、glob 过滤、扫描文件数、跳过原因，也没有下一步建议。

2. **命中上限静默截断**  
   L22-25：`MAX_GREP_MATCHES = 200`，`MAX_GLOB_RESULTS = 1000`，`OUTPUT_LIMIT = 32KB`。  
   L275-277：达到 200 条立即 `break 'walk`，但输出里没有“已截断/仅显示前 200 条”的提示；`ToolMetadata` 也没有 limit 标志。模型可能误以为已经看到全部结果。

3. **同步阻塞 IO 运行在 async 函数中**  
   L218：`WalkBuilder::new(...).build()` 串行遍历；L245：`std::fs::read(path)` 同步读文件；整个过程在 `async fn execute` 中直接执行，会占用异步执行线程较长时间。大型仓库下会拖慢同批并行任务与运行时调度。

4. **能力与描述有限**  
   - grep 仅支持按行正则匹配，不支持仅列出文件名、字面量搜索等常用模式；
   - glob 描述（L98-111）仅写“Respects .gitignore and skips hidden/build directories. Results are sorted.”，没有提示何时该用 glob 替代 shell 目录探测；
   - grep 描述（L184-200）同样未强调默认根目录与忽略规则。

5. **目录探测转用 shell**  
   基线会话中 0 次 `glob` 调用，模型使用 PowerShell 多次探测文件位置，进一步增加每步延迟与失败面。

#### 3.5.2 优化方案

**（1）结构化零匹配反馈**

grep 无命中时返回：

- 原始 pattern、搜索根目录、glob 过滤（若有）；
- 实际扫描的文件数、因二进制/超限/读取失败跳过的数量；
- 忽略规则说明（受 `.gitignore`、隐藏文件影响）；
- 简短建议：尝试更短字面量、检查搜索根目录、用 `glob` 定位文件名、直接读取可能包含该配置的目录。

示例：

```text
No matches for pattern `gui.transcript.retry` under @repo (glob: none).
Scanned 1842 files; skipped 0 binary, 3 larger than 4 MiB, 0 unreadable.
Note: .gitignore, hidden files and build directories are excluded.
Try a shorter literal (e.g. `retry`), narrow the path, or use glob to locate files first.
```

实现上需要在遍历循环中增加计数器，并在零匹配分支输出；不需要改变调用方对 `ToolStatus::Ok` 的判断。注意扫描计数必须在 `MAX_FILE_BYTES`、二进制检测、metadata 失败等分支分别累加，避免给出误导数字。

**（2）上限显式告知**

- grep 达到 `MAX_GREP_MATCHES` 时，在输出末尾追加明确提示行，例如：
  `... results truncated at 200 matches (narrow path/glob to see more)`；
- glob 达到 `MAX_GLOB_RESULTS` 同样追加提示；
- 在 `ToolMetadata` 中新增 `limit_reached: bool` 或对应字段，便于前端和测试观测；保持 `truncated` 语义不变（它表示输出字节截断）。

**（3）异步友好与并行扫描**

- 将文件遍历与读取放入 `tokio::task::spawn_blocking`，或使用 ignore crate 的并行遍历能力配合有界并发（如固定上限的任务池）；
- 保持最终结果排序与去重逻辑不变（L281-283），保证输出确定性；
- 对单个大文件可提前按行流式匹配，避免整文件读入；但需权衡复杂度，优先做 `spawn_blocking` 与并发读取；
- 上下文行、二进制检测、glob 过滤语义保持不变。

**（4）工具能力与描述补齐**

- grep 增加可选参数 `files_only` / `literal`（可选，不强制影响现有调用）：
  - `files_only` 只返回命中的文件列表，适合先定位范围；
  - `literal` 关闭正则语义，减少转义错误。
- 描述更新：
  - grep：明确默认搜索工作区根目录、忽略规则、200 条上限、输出格式；
  - glob：明确用于文件名/路径定位，支持 `**`，结果上限 1000，建议目录探索优先于 `run_shell`。
- 在系统提示 Efficiency 段中同步强调：先 `glob` 定位文件，再 `grep` 搜内容，避免用 shell 做目录遍历。

#### 3.5.3 验收

- 零匹配结果包含 pattern、根路径、扫描统计与建议；
- 达到上限时模型可见提示，`ToolMetadata` 能反映截断类型；
- 大仓库下 grep 不再阻塞异步执行器；同批并发搜索耗时无异常放大；
- 基线类任务中 `glob` 使用率提升、目录探测 shell 调用下降。

---

### 3.6 P2-1：`run_shell` 描述未声明平台与 shell 方言

#### 3.6.1 现状

`crates/qcode-tools/src/shell.rs`：

- L96-124：shell 解析顺序为 `pwsh.exe` → `powershell.exe` → `cmd.exe`；
- L212-255：`RunShell::spec` 描述只说明用途、超时转后台、禁止扫描磁盘，并提醒不要用 `Get-ChildItem -Recurse` 扫描用户目录；
- 描述中没有明确告诉模型当前平台是 Windows、默认 shell 是 PowerShell、Unix 命令（`grep`、`sed`、`find`、`rg` 等）不保证存在；
- 基线会话中出现直接执行 `grep -rn ...` 失败的情况，浪费一轮请求；
- L399 附近先 `command.env_clear()` 再重建环境，说明命令运行在受控环境中，描述也值得提示环境差异。

#### 3.6.2 优化方案

- 将 `spec()` 的描述改为按当前平台动态生成：
  - Windows：
    - 明确“默认使用 PowerShell（pwsh/powershell）；请使用 PowerShell 语法，例如 `Select-String`、`Get-ChildItem`、`$env:VAR`”；
    - 明确“Unix 工具如 `grep`、`sed`、`find`、`rg` 不保证可用；搜索优先使用内置 `grep`/`glob` 工具”；
    - 说明每次调用是新进程、默认工作目录为 workspace root、可通过 `cwd` 覆盖；
    - 说明超时未结束会转后台并返回 job handle（保留现有描述）。
  - Unix：
    - 明确默认 `/bin/sh` 或当前 shell，避免 PowerShell 语法。
- `ToolSpec` 的生成若受限于静态结构，可在注册工具时根据 `cfg!(windows)` 或运行环境选择 description 常量；描述长度保持精简，不增加大量示例。
- 评估在 `Tool` 层对明显不可用的命令做前置提示是否必要：优先通过描述解决，避免误拦截合法命令（如通过 `wsl` 或自定义路径运行外部工具）。

#### 3.6.3 验收

- 新会话中不再出现 Windows 下直接调用 `grep`/`find` 的回合；
- 工具描述与实际解析的 shell 一致；
- 不改变命令执行、超时转后台、沙箱升级审批行为。

---

### 3.7 P2-2：启动阶段同步采样 shell 环境

#### 3.7.1 现状

会话事件时间线显示：

- `session_started` 到 `roots_changed` 约 3.64s；
- 到 `shell_env_sampled` / `turn_started` 约 9.83s；
- 其中 shell 环境采样本身约 675ms，且同步发生在 turn 开始前。

需要注意：9.8s 的大部分发生在会话创建、根目录选择、用户输入与前端路径上，**不应全部归因于引擎代码**；引擎侧可明确优化的只有采样阻塞这一小段。

#### 3.7.2 优化方案

- 将 shell 环境采样移出 turn 关键路径：
  - 会话创建后异步预热，缓存结果；
  - 若首个工具调用不是 shell，无需等待采样完成；
  - 首个 shell 调用前若采样尚未完成再等待（或在工具执行层等待）；
- 对采样结果做进程级/会话级缓存，避免重复子进程启动；
- 采样超时或失败时使用最小环境回退，不阻塞 turn。

#### 3.7.3 验收

- `turn_started` 不再等待 shell 环境采样；
- 首个 shell 调用行为与当前一致（环境变量完整）；
- 启动时间点的 p50/p95 下降。

---

## 4. 实施顺序与依赖

建议按以下顺序推进，每一步都能独立验证收益：

1. **P0-1 Reasoning 回放**  
   先做流式 signature 保留与数据模型补全，再做协议转换回放与配置开关；这是降低总 token 与步数的关键前置。
2. **P0-2 提示词与批处理引导**  
   与 P0-1 同期或随后落地；先改提示词与工具描述，观察模型批量行为；再决定是否调整调度器跨越 shell 的并行限制。
3. **P1-1 快照优化**  
   先做只读调用与快照解耦，落地成本低、语义不变；随后实现增量索引与配置开关，补齐回滚正确性测试。
4. **P1-3 search 工具反馈与异步化**  
   结构化零匹配、上限提示实现简单，可先上；异步化与 `files_only`/`literal` 随后。
5. **P1-2 无进展保护增强**  
   依赖工具结果的统一状态提取（零匹配/错误/空输出），在 search 改动后可准确接入。
6. **P2-1 shell 描述动态化** 与 **P2-2 环境采样异步化**  
   低风险小改动，可并行完成。

---

## 5. 指标体系与回归验证

除单测/集成测试外，建议建立固定的会话级回归指标：

| 指标 | 采集方式 | 目标 |
|---|---|---|
| 总步数、总工具调用数 | 会话事件统计 | 同任务明显下降 |
| 输出 token、reasoning token 中位数 | usage 与 reasoning 字符/token 估算 | 明显下降且无质量回退 |
| 平均每步调用数 | 工具调用数 / step 数 | 提升 |
| 含 shell 的 turn 快照停顿 | assistant_message → tool_call 间隙 | 连续 turn 降至百毫秒级 |
| 零匹配后的平均重试轮次 | 按工具结果状态串联 | 下降，且能触发策略提醒 |
| 无效命令失败率 | run_shell 非零退出/命令不存在 | 下降 |
| 回滚正确性 | 修改/删除/重命名后的快照恢复测试 | 100% 通过 |

回归验证应覆盖：

- 旧会话重放与继续对话（无 signature 兼容）；
- 多 provider（Anthropic 协议、OpenAI 兼容）请求体快照测试；
- 审批、取消、超时转后台、工具错误结果顺序不变；
- 快照快速路径开启/关闭两种模式；
- grep/glob 的忽略规则、二进制跳过、上限提示与排序稳定性。

---

## 6. 风险与注意事项

1. **Thinking signature 的平台差异**：部分兼容端点可能返回 thinking 内容但不提供可回放 signature，或对 thinking 顺序敏感。回放必须带降级策略，出现协议错误时自动去掉 thinking 重试并记录，不得让会话卡死。
2. **上下文长度与缓存**：回放 reasoning 会增加每轮输入 token；需观测上下文长度与缓存命中情况，必要时通过压缩策略或仅回放最近若干步的 reasoning 来控制输入体积。该策略需可配置。
3. **快照增量索引的一致性**：mtime/size 快速路径存在理论误判，应提供强制全量哈希配置；任何索引读写异常都必须回退到当前全量逻辑，不能影响 turn 与回滚。
4. **无进展提醒的误报**：提醒不应打断正常探索，阈值先保守再收紧；只做建议，不强制换工具，硬停止仅在明确重复或长时间无新信息时触发。
5. **调度并行边界**：只读调用不能越过可能修改文件的写/shell 调用；任何并行优化都必须保持该不变量与结果回填顺序。
6. **不改变外部协议兼容性**：新增字段全部可选、向后兼容；旧会话/旧前端/旧日志格式不能因 schema 变化失效。

---

## 7. 附：主要代码位置索引

| 模块 | 文件 | 关键位置 |
|---|---|---|
| 系统提示 | `crates/qcode-core/src/engine/mod.rs` | L87-117（L96 最小步骤，L110-114 Efficiency） |
| turn 主循环 | `crates/qcode-core/src/engine/turn.rs` | L15、L79-121（ProgressGuard），L709-713、L847-877（no-progress），L879-949（快照），L419 附近（压缩摘要只取正文） |
| 工具调度 | `crates/qcode-core/src/engine/tools.rs` | L6-9（MAX_PARALLEL_READS），L52-125（规划与并行只读） |
| 快照 | `crates/qcode-core/src/snapshot.rs` | L297-391（snapshot_tree） |
| 配置默认值 | `crates/qcode-kernel/src/config/mod.rs` | L606-615（snapshot_shell 默认 true） |
| 事件模型 | `crates/qcode-core/src/event.rs` | L307-326（ContentBlock，含 Reasoning.signature） |
| 流式收集 | `crates/qcode-core/src/engine/stream.rs` | L212-218（signature: None） |
| 历史组装 | `crates/qcode-core/src/history.rs` | L147-151（保留 blocks） |
| Anthropic provider | `crates/qcode-providers/src/anthropic.rs` | L340、L364-367（丢弃 reasoning），L466/L489（ReasoningDelta） |
| OpenAI 兼容 provider | `crates/qcode-providers/src/openai_compat.rs` | L354-364（丢弃 reasoning），L469-474（解析 reasoning） |
| grep/glob | `crates/qcode-tools/src/search.rs` | L22-25（上限），L98-111（glob 描述），L184-200（grep 描述与参数），L218/L245（同步遍历读取），L275-289（命中上限与零匹配） |
| run_shell | `crates/qcode-tools/src/shell.rs` | L96-124（shell 解析顺序），L212-255（工具描述），L399 附近（环境重建） |
