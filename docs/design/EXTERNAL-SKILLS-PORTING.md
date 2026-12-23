# 外部 Agent 技能引入 qcode 的可行性分析

> 状态：**已实施**（2026-12-22，`8cb8125`）。决策记录见 [DECISIONS.md](./DECISIONS.md) ADR-0116。
> 落地的 20 项在 `crates/qcode-kernel/template/skill/`（连原有 3 项共 23 个内置技能包），
> 发现与物化见 [SKILLS.md](./SKILLS.md) §2。
> 范围：两类外部技能——一类面向软件交付流程的**流程技能集**，一类面向工程质量学科的**检查类技能**
> 关联：SKILLS.md、TEMPLATES.md §5.3（内置技能包）

---

## 1. 背景与目标

qcode 的 skill 机制（agentskills.io 规范）已支持从多个根发现技能、通过 `skill` 工具按需加载正文与捆绑文件，并支持内置技能包随二进制分发。本次评估一批外部技能，回答三个问题：

1. **哪些能用** —— 哪些技能在格式上兼容、内容上可脱离原宿主独立生效；
2. **怎么用** —— 以何种来源（内置/用户根/项目根/导入）接入 qcode；
3. **怎么改** —— 每项技能的正文需要做哪些去宿主化改写，改写成本多大。

结论先行：**格式零障碍**（所有技能均符合 agentskills.io 规范）；真正的成本差异在**内容去宿主化**——一部分只需改工具名映射，一部分则深度绑定源仓库的技术栈与记录体系、需要近乎重写。

---

## 2. 结论速览

| 技能 | 类别 | 可移植性 | 改写成本 |
|---|---|---|---|
| brainstorming | 流程 | ✅ 格式即用 | 低（visual companion 平台依赖需标注） |
| writing-plans | 流程 | ✅ 格式即用 | 极低 |
| executing-plans | 流程 | ✅ 格式即用 | 低 |
| subagent-driven-development | 流程 | ✅ 格式即用 | 低（工具名） |
| dispatching-parallel-agents | 流程 | ✅ 格式即用 | 低（工具名） |
| requesting-code-review | 流程 | ✅ 格式即用 | 低（工具名） |
| receiving-code-review | 流程 | ✅ 格式即用 | 极低 |
| systematic-debugging | 流程 | ✅ 格式即用 | 极低 |
| test-driven-development | 流程 | ✅ 格式即用 | 极低 |
| using-git-worktrees | 流程 | ✅ 格式即用 | 极低 |
| verification-before-completion | 流程 | ✅ 格式即用 | 极低 |
| finishing-a-development-branch | 流程 | ✅ 格式即用 | 极低 |
| using-superpowers | 流程 | ✅ 格式即用，机制需降级 | 低（元技能语义） |
| writing-skills | 流程 | ✅ 格式即用 | 低（工具名/路径） |
| ci-test-reliability | 学科 | ✅ 高（正文九成通用） | 低（仅替换框架名） |
| error-handling | 学科 | ⚠️ 中（核心通用，半宿主化） | 中 |
| prose-standard | 学科 | ⚠️ 中（核心通用，夹双语机制） | 中 |
| trim-cot-leakage | 学科 | ⚠️ 中（taxonomy 通用） | 中 |
| find-simplifications | 学科 | ⚠️ 高（七成绑定目录/记录体系） | 高 |
| agent-experience | 学科 | ⚠️ 需重写（正文是转发壳） | 需补内容 |

不可移植项见 §6。

---

## 3. qcode 的技能架构约束（改写依据）

以下为 qcode 加载技能的硬约束（`qcode-tools::skills`），任何外部技能接入都必须满足：

| 约束 | 值/规则 |
|---|---|
| 载体 | 目录 + `SKILL.md`（YAML frontmatter `name`/`description` + Markdown 正文） |
| 目录名 | 必须等于 frontmatter `name`（否则 `NameMismatch` 硬错误） |
| `name` | 小写字母/数字/连字符，≤64 字符，不含连续/首尾连字符 |
| `description` | ≤1024 字符；**其余 frontmatter 字段被忽略**（如 `user-invocable`/`disable-model-invocation` 不生效） |
| `SKILL.md` | ≤64 KiB |
| 捆绑文件 | 读取 ≤256 KiB、文件列表 ≤200、拒绝符号链接、最多 8 层嵌套 |
| 发现根优先级 | global < user < config < imported < project |

发现根（低→高）：`~/.agents/skills`、`~/.config/agents/skills`（global）→ `~/.config/qcode/skills`（user）→ 配置 roots → `<data>/skills/imported` → `<ws>/.agents/skills`、`<ws>/.qcode/skills`（project）。

qcode 已具备的工具面，用于技能正文的工具名对齐：

| 宿主概念（原文常写） | qcode 对应工具 |
|---|---|
| `Skill` / Read skill file | `skill`（按 name 读正文或捆绑文件） |
| `Task tool` / subagent / implementer/reviewer | `subagent`（同工作区、独立会话、**不可嵌套**、默认 20 turns） |
| `TodoWrite` | `todo_write` |
| `Read` / `Bash` / `Edit` | `read_file` / `run_shell` / `apply_patch` 等文件与外壳工具 |
| `AskUserQuestion` | `ask_user` |
| `WebSearch` / `WebFetch` | `web_search` / `web_fetch` |
| `EnterPlanMode` | **无等价物**（qcode 无 plan mode，需改写或删除相关分支） |

内置技能包机制（TEMPLATES.md §5.3）：目录置于 `crates/qcode-kernel/template/skill/<name>/`，由 `rust-embed`（`#[folder = "template/"]`）自动收录，`builtin_skill_names()` 扫描 `skill/<name>/`，无需注册；用户经 `qc config init --template skill/<name>` 物化到用户技能根。

---

## 4. 流程技能集（14 项）

一套公开的软件交付流程技能集，覆盖「设计 → 计划 → 执行 → 评审 → 收尾」闭环。全部符合规范、目录名==name。

### 4.1 共性改写（对所有项）

1. **description 中文化**：进系统提示索引后对中文界面友好；正文保持英文（与生态一致）。
2. **工具名映射**：按 §3 表对齐；正文中反复出现的 `TodoWrite`→`todo_write`、`Task tool`→`subagent`、`Read`→`read_file`、`AskUserQuestion`→`ask_user`。
3. **新增映射表**：为 `using-superpowers` 增加一份 `references/qcode-tools.md`，作为整套技能的权威工具名映射（原文仅含其他平台映射）。
4. **宿主说明文件**：正文里 `CLAUDE.md`/`GEMINI.md` 等宿主说明文件名，一律映射为 qcode 的 `AGENTS.md` / 项目文档。
5. **`EnterPlanMode` 分支**：原文流程图中「进入 plan mode」节点，改写为「写实现计划前」，去掉不存在的 plan-mode 工具名。

### 4.2 分项要点

| 技能 | 功能 | 专属改写点 |
|---|---|---|
| brainstorming | 设计先行：逐个提问→方案→展示设计→写 spec 文档→转 planning | ① visual companion 依赖 node + bash 启动脚本 + 浏览器，**功能整体保留**但需在段内标注「依赖 bash+node，Windows 端不可用」；② 设计文档默认路径 `docs/superpowers/specs/` 可保留或改 `docs/design/`；③ 段尾 `invoke writing-plans` 保留（技能间按 name 引用原生支持） |
| writing-plans | 把 spec 写成带 checkbox 的分步实现计划 | 工具名映射；计划落盘路径对齐 qcode 文档约定 |
| executing-plans | 独立会话按计划分步执行 | 子代理提示改为指向 qcode 能力；`TodoWrite`→`todo_write` |
| subagent-driven-development | 每任务派发全新子代理 + 两阶段评审 | 3 个子提示词头部 `Task tool (general-purpose)`→`subagent tool`；标注 qcode 子代理不可嵌套、默认 20 turns |
| dispatching-parallel-agents | 并行分发独立子代理 | 示例中的 `Task(...)` 伪 API→`subagent` |
| requesting-code-review | 派发 code reviewer 子代理 | `code-reviewer.md` 头部工具名；`Task tool`→`subagent` |
| receiving-code-review | 收到评审意见先验证再改 | `CLAUDE.md`→`AGENTS.md` |
| systematic-debugging | 系统化调试闭环 | 删除/改写正文中来源记录文件（引用宿主配置路径） |
| test-driven-development | 先写失败测试再实现 | 极低；测试命令示例改为 qcode 的 `cargo test` |
| using-git-worktrees | worktree 隔离特性分支 | 极低 |
| verification-before-completion | 完成前必须跑验证命令 | 验证命令示例对齐 qcode |
| finishing-a-development-branch | 集成决策 merge/PR/cleanup | 极低 |
| using-superpowers | 元技能：1% 规则，先查技能再行动 | ① qcode 无「会话开始强制加载」钩子，**降级为按 description 触发**；②「技能覆盖系统提示」优先级声明需弱化为「用户指令 > 技能 > 默认」；③ 新增 `references/qcode-tools.md` 替代原平台映射表 |
| writing-skills | 编写/测试/部署技能本身 | ① 技能目录追加 qcode 路径（`~/.config/qcode/skills`、`<ws>/.qcode/skills`、内置 `template/skill/`）；② 删除指向其他宿主白皮书的纯平台示例文件；③ `TodoWrite`→`todo_write` |

**整体依赖**：14 项构成技能链，任一缺失会导致「调用不存在的技能名」。建议整套内置，避免断链。

---

## 5. 学科技能（6 项）

来自同一批外源，命名带仓库前缀，需**去前缀改名**并**去宿主化正文**。以下以去前缀后的通用名呈现。

### 5.1 ci-test-reliability（改写成本：低）

- **保留**：正文九成是通用测试可靠性原则——执行拓扑建模、原子资源分配、进程全局状态容纳、平台所有语义、超时预算、状态同步、运行日期无关、teardown-to-quiescence、flake-masking 反模式、回归证明。其中 Windows/POSIX 差异段（NTFS mtime 精度、环境变量大小写、文件句柄异步释放）对 qcode 跑 Windows 同样有价值，**原文保留**。
- **改写**：`Vitest`→`cargo test`/`#[test]`/`rstest`；`GitHub Actions`→qcode 的 CI；`pnpm`→`cargo`/`make`；交叉引用去掉（测试策略→`docs/DEVELOPMENT.md` 或测试约定）。

### 5.2 error-handling（改写成本：中）

- **保留**：通用核心——typed/structured failures、错误类 vs 显示文本分离、不按消息解析处理、catch/recover/stop 三态、empty-catch 三规则（try 单语句、绑定命名、注释说明理由）、本地化可操作报告、Meyer/Sutter/Armstrong 理论基础。
- **改写**：删除整套宿主错误类体系（`HarnessError` 及其下位类、`dsh-error`/`dsh-llm`/`dsh-tools`）、两份校验脚本（`verify-typed-errors.ts`/`verify-empty-catch.ts`）及其 `pnpm` 调用；错误码/编码表替换为 qcode 的 i18n err key 与 `ToolError`/`ApprovalClass` 体系；工具失败映射段改为 qcode 的 `ToolSpec`/policy 路径。

### 5.3 prose-standard（改写成本：中）

- **保留**：通用写作标准——complete-proposition（完整命题）规则、contract/boundary 术语观、按位置所需覆盖（模块注释/README/测试/诊断）的散文标准、`scope`/`mode` 输入约定、borderline 决策与交互模式。
- **改写**：`JSDoc`→Rust `///` 文档注释；宿主记录体系（Agent Notes）→qcode 的 ADR/design 文档；删除双语对齐门禁（`verify-type-equiv`/`verify-translation-pairing`）与 `pnpm exec tsx` 脚本；文案术语类型从 TypeScript/英文调整为 Rust/qcode 文案。

### 5.4 trim-cot-leakage（改写成本：中）

- **保留**：8 类 CoT 泄类 taxonomy（死引用、stack/PR 视角、变更叙事、评审编排、评审者视角论证、推导转录、hedge/规划残留、语言串味）——纯通用，几乎原样保留。
- **改写**：工作流中的 hosts 门禁（`oxlint-disable`、`recall-batteries` 脚本、`verify-type-equiv`、`doc-sync`）替换为 qcode 的检索/`fmt`/`clippy`；「Agent Notes」→qcode 文档体系；前导「REQUIRED BACKGROUND」引用改为指向去前缀后的 `prose-standard`。

### 5.5 find-simplifications（改写成本：高）

- **保留**：通用简化方法论内核——完整效应路径、消费者行动区分、配置 vs 策略、权威值读取、维护成本归属、可达性证明、所有权与失败语义、净减少才换基础设施。
- **改写**：源仓库目录布局（`packages/*/*/src`、`apps/`）→qcode 的 `crates/`；记录体系（Agent Notes、`notes/`）→ADR/design；四叉技能引用（`prose-standard`/`archive-agent-notes`/`pre-push-checks` 等）去掉或映射到 qcode 已有技能；门禁脚本改 `cargo`/`make`；「LLM 双适配器」等源仓库特有约束整体删除。

### 5.6 agent-experience（改写成本：需补内容）

- **现状**：正文仅为转发壳，指向宿主内置文档包的 `tool-design.md`，自身无实质内容。
- **改写**：从被指向文档中提取「面向模型的工具定义/skill 设计/上下文加载/多步工作流」原则，重写为自包含正文；与 qcode 的 `ToolSpec`/system-prompt 上下文管理直接对口，价值最高但需一次性补写。

---

## 6. 不可移植清单（不引入）

以下技能深度绑定源宿主的技术栈、产品体系或仓库约定，脱离宿主无意义，**不属于引入范围**：

- **产品内置类**：文档自描述（Cordis API 与插件系统）、插件升级（`plugin_manager`）、各连接器（飞书/企微/钉钉/腾讯会议，绑定宿主连接器）、Office 文档（依赖宿主专有渲染工具）、性能 Inspector trace（宿主 CPU 采集）。
- **仓库专属类**：宿主 PR 规范（含 `AI-DECLARATION` 徽章机制）、推送前检查矩阵、文档写作与双语翻译（绑定宿主 i18n.yaml 对齐机制）、Cordis 生命周期审计、Agent Note 归档、升级指南生成、macOS CUA 签名、官方插件插画、session 投影、公开内容合规。
- **部分适用但暂不引入**：前端响应式/UI 评审（qcode 为 GPUI 桌面，非 Web 响应式）、性能基准（半绑定宿主 benchmark 体系）、GitHub 官方 stacked-PR 落地（仅适用于 GitHub 托管，通用性低）。
- **思路可借鉴但需另写 qcode 版**：Windows ACL 沙箱诊断（qcode 有 windows-acl 沙箱后端，可仿其思路单独编写 qcode 版本，而非照搬）。

---

## 7. 落地方案

推荐 **内置技能包** 路径（随二进制分发、CI 覆盖、跨新装机可用）：

```
crates/qcode-kernel/template/skill/<name>/
├── SKILL.md            # frontmatter name 去前缀、description 英文
└── references/…        # 捆绑文件（映射表、子提示词等）
```

- 流程技能集 14 项 + 学科技能 6 项（`agent-experience` 需先补写正文）共 20 项置于上述目录；
- `builtin_skill_names()` 自动发现，现有测试 `builtin_skill_packages_materialise` 自动覆盖（不钉死列表）；
- 用户经 `qc config init --template skill/<name>` 物化，或经 `qc template import` / GUI 导入。

替代路径（本机零成本）：直接放 `~/.config/qcode/skills/`（user）或 `<ws>/.qcode/skills/`（project），不做内置分发。

### 7.1 命名与痕迹清理原则

- 所有带仓库前缀的技能名**去前缀**（目录名与 frontmatter `name` 同步改，满足 name==目录名约束）；
- 正文中出现的源宿主品牌词、目录约定、记录体系、专有命令（`pnpm`/`Vitest`/`oxlint`/`Agent Notes` 等）一律替换为 qcode 等价物或删除；工具链映射为 `cargo`/`make`；
- 交叉技能引用改为去前缀后的真实技能名，保证链内可解析。

### 7.2 注意事项

1. **元技能降级**：`using-superpowers` 的「会话开始强制加载」在 qcode 下无钩子，需接受「按 description 触发」，不为此改核心代码。
2. **技能链完整性**：流程技能集内部强依赖，整套引入，避免断链。
3. **维护债**：静态引入无上游更新通道；内置后需周期性比对上游、同步改动。
4. **frontmatter 开关不生效**：外部技能若含 `user-invocable`/`disable-model-invocation` 等字段，qcode 忽略它们，技能仍进索引，需在改写时据此调整（或接受其始终可被模型调用）。
5. **验证**：物化后跑 `qc skills list` 确认入列、会话内 `skill` 工具激活读正文与捆绑文件，作为引入验收。