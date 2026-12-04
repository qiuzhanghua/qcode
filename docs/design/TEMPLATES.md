# Provider / MCP / Skill 模板化设计（Templates）

> 状态：草稿，待评审
> 范围：统一模板格式 + 全量 Provider 覆盖 + 模板导入/导出 + 外部模板覆盖内置
> 关联：修订 ADR-0104（§1/§3/§5）、SETTINGS-MODELS-V2、SKILLS-MCP-TASKS、PROVIDER-PACKAGES-TJ-AUTH

---

## 1. 背景与目标

当前「模板」只在 ADR-0104 里以「配置脚手架」的形态存在：`qc config init --template <id>`
读一份内嵌的 `template/*.toml`，写出一个 `config.toml`；之后就再不参与加载。它有两处能力缺口：

1. **覆盖不全**：`template/llm/` 只有 6 份文件（deepseek/openai/anthropic/minimax/ollama/
   `_oauth2-example`），而内置 provider 实际有 `CATALOG`（23 条）+ `PACKAGES`（13 条）共
   30+ 条 route。`qc config init --template xiaomi` 直接报「no such template」——尽管 xiaomi
   完全能用。
2. **不可搬运**：没有 `export` / `import`，没有「用户模板目录」，也没有「外部模板覆盖内置」
   的优先级。用户既不能把自己配好的 provider 导出成模板，也不能导入一份外部模板。

本设计把「模板」从「少数内置脚手架的读写口」升级为 **Provider / MCP / Skill 三类对象的统一
管理面**：三类对象都通过模板定义；模板可内置、可导入、可导出；内置模板与外部模板冲突时，
外部/文件为准。

三个硬性要求（来自需求方）：

- **R1** Provider、MCP、Skill 都通过 template 管理，且设置界面可导入符合系统格式的外部模板。
- **R2** 是否需要一份「格式模板」（用于解析内部/外部模板的 schema）——见 §4 的结论。
- **R3** 内置模板/功能与外部导入或文件的模板不一致时，以外部/文件为准。

---

## 2. 现状盘点

### 2.1 模板（ADR-0104 / `qcode-kernel::template`）

- 定位：**脚手架，不是叠加层**（[`template.rs`](../crates/qcode-kernel/src/template.rs) 模块头）。
- 种类：`Kind::Llm`（一条 provider 路由）/ `Kind::Security`（`[sandbox]`+`[network]` 组合）。
- 清单：`template/llm/` 6 份、`template/security/` 5 份，`rust-embed` 内嵌（debug 读盘、release 入二进制）。
- 命令：`qc config init --template <id>`（单值）、`qc template list`。
- `[template]` 自带 `catalog = "..."`（引用式），但**只认得 `CATALOG`、不认得 `PACKAGES`**。

### 2.2 内置 Provider 的两张表

- [`config/catalog.rs`](../crates/qcode-kernel/src/config/catalog.rs) —— `CATALOG`：23 条
  `CatalogEntry`（route/display_name/protocol/base_url/api_key_env/default_model/models/
  images/reasoning_split/security）。
- [`config/packages.rs`](../crates/qcode-kernel/src/config/packages.rs) —— `PACKAGES`：13 条
  `PackageEntry`，同一厂商多个套餐各是一条 route（如 xiaomi = `xiaomi` 按量 + `xiaomi-coding`
  Coding Plan）。约定：route 同时出现在两表时以套餐表为准（`xiaomi`、`zai`）。

> 关键事实：**CATALOG / PACKAGES 才是「非常多个 Provider」真正的家**；模板只是少数几个的
> 脚手架，二者目前不共享一个入口。

### 2.3 MCP

- [`qcode-mcp/src/config.rs`](../crates/qcode-mcp/src/config.rs) —— `McpServerConfig`（name/
  command|url/args/env/headers/bearer_token_env_var/timeout/read_paths/writable_paths/
  credentials/sandbox/skills）。无内置服务器目录；只有 `qc mcp add|remove` 直接改配置。

### 2.4 Skill

- [`qcode-tools/src/skills.rs`](../crates/qcode-tools/src/skills.rs) —— Skill = 目录 + `SKILL.md`
  （YAML frontmatter + Markdown，agentskills.io 规范）；从多根扫描，`SkillSource` =
  Global/User/Config/Project/Mcp。**无内置技能集合**，也无「打包/导入单个技能」的入口。

---

## 3. 关键概念：模板 vs 实例

| 概念 | 含义 | 例子 |
|---|---|---|
| **模板 Template** | 可复用、可导入的**定义**，不含明文密钥 | `llm/xiaomi.toml`、`mcp/github.toml`、`my-skill.zip` |
| **实例 Instance** | 真正在跑的、用户可改的条目 | `config.toml` 的 `[providers.*]` / `[[mcp.servers]]`、skills 根下的目录 |

- Provider：模板是「可选路由定义」，实例是 `config.toml` 里的覆盖项。
- MCP：模板是「可添加服务器」的调色板，实例是加进 `config.toml` 的 `[[mcp.servers]]`。
- Skill：模板是打包目录/归档，实例是解包后落进 skills 根、被扫描到的技能。

---

## 4. 格式规范与「格式模板」问题（R2 的结论）

**统一用 TOML 作为标准格式，导入时同时接受 JSON。** 理由：与现有 `config.toml` 一致、可注释、
`toml_edit` 能保留注释；跨工具用 JSON 也兼容（serde 一套结构体双格式解析，成本极低）。性能上
两者都只解析一次、体量极小，不是选择依据。真正的「格式权威」是 **Rust serde 结构体 +
`schema_version` 版本号 + `validate()`**，序列化格式只是外壳，所以「未来扩展」靠 schema 增量加
字段，而不是换格式。

**R2 的答案**：**需要「格式规范 + 版本号 + 校验」，但不需要一份「描述模板的模板」运行时文件。**

| 层 | 作用 | 落地 |
|---|---|---|
| `schema_version: u32` | 拒绝「比当前新」的模板，旧版可迁移 | 每份模板/技能包必带；`> 当前` 报错（对齐 `CONFIG_VERSION`） |
| Rust serde 结构体 | 解析 + 校验的唯一事实源 | `ProviderTemplate` / `McpTemplate` / 技能包读取器 |
| `validate()` | 语义约束（transport 二选一、危险写根、敏感 header…） | 复用 `McpConfig::validate`、`SandboxConfig::validate` 等 |
| 未知键 | 向前兼容 | 沿用 `warn_unknown_keys`（告警不致命），新增字段 `serde(default)` |
| JSON Schema / 规范文档 | 给外部作者与导入页 lint/报错用 | 由结构体生成或同仓库维护 |

为什么不引入「描述模板的模板」：版本号 + serde + `validate` 已经覆盖「如何解析/校验内部与外部
模板」，再加一层自指的 meta-template 只会带来复杂度而不增加能力。

---

## 5. 统一模板格式（单对象）

一个文件 = 一个 Provider / 一个 MCP Server / 一个 Skill。顶层统一「信封」，`kind` 区分类型，
`schema_version` 管版本。

```toml
schema_version = 1
kind = "llm"               # llm | security | mcp | skill
id = "xiaomi"              # 唯一 id；provider 即 route，mcp 即 server name，skill 即 name
```

### 5.1 Provider 模板

`payload` 是 `CatalogEntry`（声明式）+ `ProviderConfig` 的并集，字段为 owned：

```toml
schema_version = 1
kind = "llm"
id = "xiaomi"

display_name = "小米 (按量计费)"   # 产品名/套餐名，不翻译
protocol = "openai"               # openai | anthropic | mock
security = "safe"                 # safest | safe | unsafe
base_url = "https://api.xiaomimimo.com/v1"
api_key_env = "XIAOMI_API_KEY"    # 或 api_key_command = [...]
default_model = ""                # 套餐/探测类留空
images = false
reasoning_split = false

[[models]]                        # 可选；缺省=探测/沿用内置
id = "..."
name = "..."
context_window = 128000
max_tokens = 8192
```

- 密钥一律 `*_env` / `*_command` 引用，明文拒绝（与现有 `ProviderConfig` 的安全规则一致）。
- 引用式模板（内置 route）**只写 `api_key_env`**，`base_url`/`default_model`/`protocol`/模型
  来自 `CATALOG`/`PACKAGES`（延续 ADR-0104 §5「不复制字段」）。

### 5.2 MCP 模板

`payload` ≈ `McpServerConfig`（`name` 提升为顶层 `id`）：

```toml
schema_version = 1
kind = "mcp"
id = "github"

command = "npx"
args = ["-y", "@modelcontextprotocol/server-github"]
env = { GITHUB_TOKEN = "${GITHUB_TOKEN}" }   # ${NAME} 从 qcode 环境透传，不写明文
timeout_secs = 120
sandbox = "confine"                          # confine | off
skills = false
# url = "https://…"                          # streamable-http 时用它，与 command 二选一
```

复用 `McpConfig::validate()`（transport 二选一、敏感 header、header 注入、相对路径、危险写根）。

### 5.3 Skill 模板（目录/归档）

不是单个文本文件，而是一个技能包：

```text
my-skill/            （或 my-skill.zip / my-skill.tar.gz）
├── SKILL.md         # YAML frontmatter（name + description + …）+ Markdown 正文
├── scripts/…
└── references/…
```

可选 `qcode-skill.toml` 侧车承载 `schema_version` / `fingerprint` / `min_qcode_version`；缺省用
frontmatter 兜底（沿用 agentskills.io 规范，兼容现有 skill 根）。

### 5.4 目录结构

所有内置模板统一放在 `crates/qcode-kernel/template/`（与现有 `llm/`、`security/` 同级），
新增 `mcp/` 与 `skill/` 两个子目录：

```text
crates/qcode-kernel/template/
├── llm/        # Provider 模板（现有；全量覆盖后 = CATALOG ∪ PACKAGES）
├── security/   # [sandbox]+[network] 模板（现有 5 份）
├── mcp/        # MCP 服务器模板（新增）：mcp/<name>.toml
└── skill/      # Skill 模板（新增）：skill/<name>/SKILL.md + 附件
```

- `Kind` 枚举由 `Llm | Security` 扩展为 `Llm | Security | Mcp | Skill`；`kind` 字段值分别为
  `llm | security | mcp | skill`，与目录名一一对应。
- `mcp/*.toml` 与 `llm/*.toml` 同构（单对象文本模板）；`skill/<name>/` 是目录/包，`SKILL.md`
  frontmatter 提供 `name`/`description`。
- 四类模板都随 `rust-embed` 打包：debug 读盘、release 入二进制，与现有行为一致。
- 内置技能包用 `qc config init --template skill/<name>` 物化到用户技能根
  （`~/.config/qcode/skills/<name>/`，`SkillSource::User`）；`qc template list` 会列出它们。

---

## 6. 全量 Provider 覆盖（修订 ADR-0104 §3/§5）

### 6.1 目标

让 `CATALOG ∪ PACKAGES` 的**每一个 route** 都有物理模板文件，从而：

```text
qc config init --template xiaomi          ✅
qc config init --template xiaomi-coding   ✅
qc config init --template volcano-coding  ✅
qc template list                          → 列出全部内置 provider
```

### 6.2 做法：每个 route 一份「引用式」模板文件（正确 B）

- 每个 route 在 `template/llm/<route>.toml` 有真实文件，内容与 openai.toml 同构（只写
  `api_key_env` + 指向目录/套餐），**不复制** `base_url`/模型。
- `template/llm/` 的文件集合必须等于 `CATALOG ∪ PACKAGES` 的全部 route（CI 钉死）。

示例 `llm/xiaomi.toml`：

```toml
[template]
kind = "llm"
id = "xiaomi"
catalog = "xiaomi"                 # 指向 CATALOG
title = "小米 (按量计费)"
summary = "OpenAI 兼容端点；只需要一个 API key。"

[[prompt]]
key = "api_key"
label = "XIAOMI_API_KEY"
kind = "secret"
env = "XIAOMI_API_KEY"

[config.providers.xiaomi]
api_key_env = "XIAOMI_API_KEY"
```

示例 `llm/xiaomi-coding.toml`（纯套餐 route）：

```toml
[template]
kind = "llm"
id = "xiaomi-coding"
package = "xiaomi-coding"          # 新增字段：指向 PACKAGES
title = "小米 (Coding Plan)"
summary = "…"

[[prompt]]
key = "api_key"
label = "XIAOMI_CODING_API_KEY"
kind = "secret"
env = "XIAOMI_CODING_API_KEY"

[config.providers.xiaomi-coding]
api_key_env = "XIAOMI_CODING_API_KEY"
```

### 6.3 需要一起做的改动

1. **`[template]` 引用扩展**：新增 `package = "..."` 字段（或以 `route = "..."` 统一指向
   目录/套餐）。现有 `template.config()` 只查 `catalog_entry()`，套餐 route 会报「not a
   built-in route」。
2. **CI 校验从「钉 6 个」改为「钉全覆盖」**：`template/llm/` 集合 == `CATALOG ∪ PACKAGES`
   的 route 集合，一个不能少、不能多；每份都能解析 + 校验。
3. **安全/平台/字段复制约束不变**：置顶测试继续保证「引用式模板不复制 base_url 等字段」。

---

## 7. 模板存储与优先级（R3）

新增 `TemplateStore`（`qcode-kernel::config::templates`），统一持有两种来源：

```text
来源（低 → 高）
  内置模板  built-in（CATALOG ∪ PACKAGES 的引用式模板 + 手写 security 模板）
  导入模板  <data_dir>/templates/<kind>/<id>.toml|.json
  技能模板  <data_dir>/skills/imported/<name>/       （复用现有 skill 扫描）
```

**解析优先级（以 Provider 为例，最具体者胜）：**

```text
CLI/环境 (--provider/--base-url/QCODE_*)
  > config.toml 的 providers.<route>          # 用户实例，仍可压过一切
  > 导入模板 providers/<route>.toml           # 外部/文件 —— 压过内置（R3）
  > 内置 catalog/package
```

等价地，在 `resolve.rs` 的回退链 `config → catalog/package` 中间插入一层
`TemplateStore::get("provider", route)`。`first_usable_provider`、`security_level`、
`provider_display_label` 等所有读「路由元数据」处走同一 store，避免口径漂移。

- **MCP**：导入同名模板时，内置同名被遮蔽；启用仍需「添加为实例」落进 `config.toml`（config
  仍是「什么在跑」的唯一事实源）。
- **Skill**：新增 `SkillSource::Imported`，插入 roots 优先级链
  `global < user < config < imported < project`；导入技能因此覆盖同名的其它来源。

---

## 8. 导入 / 导出 / 命令

新增与扩展的命令：

| 命令 | 方向 | 说明 |
|---|---|---|
| `qc template list` | — | **扩展**：列出全部内置（catalog∪packages）与已导入模板 |
| `qc config init --template <route>` | 模板→配置 | **扩展**：任意 route 均可，不再只 6 个 |
| `qc template export <route>` | 配置/内置→模板 | **新增**：把某 provider 序列化为模板文件 |
| `qc template import <file>` | 文件→模板仓 | **新增**：校验后落盘到用户模板目录 |

设置页：Provider 目录、MCP、Skills 三页各加「导入模板」入口（或统一入口 + 类型自动识别）。

**界面导入是硬性要求（R1 的界面侧）**：设置页的三个子设置（Provider / MCP / Skill）**每一个都必须有
「导入模板」功能**，不是可选项——用户能在 GUI 里导入外部模板，而不只靠 CLI `qc template import`。
三条子设置各自的导入入口：

| 子设置 | 导入入口 | 接受的格式 |
|---|---|---|
| Provider | 「添加 Provider」页 / Provider 目录页新增「导入模板」按钮 | `.toml` / `.json` |
| MCP | MCP 页新增「导入模板」按钮 | `.toml` / `.json` |
| Skill | Skills 页新增「导入模板」按钮 | `.zip` / `.tar.gz` / 目录 |

三条入口共用同一套导入流程（见 §8.1）与校验规则（见 §9）。CLI `qc template import` 与 GUI 导入
行为一致、互为等价。

### 8.1 导入流程

1. 选文件：Provider/MCP 接 `.toml`/`.json`；Skill 接 `.zip`/`.tar.gz`/目录。
2. 解析 + 校验：`schema_version` → serde → `validate()` → 未知键告警。
3. 预览/差异：显示将新增/覆盖什么；**同名遮蔽哪个内置模板要显式提示**。
4. 确认落盘：写 `templates/` 或解包到 `skills/imported/`；触发重建/重扫描。
5. 失败回显：文件名 + 字段/行号 + 原因。

### 8.2 导出（`export`）

`qc config init` 与 `qc template export` 方向相反：

| | `init` | `export` |
|---|---|---|
| 数据流 | 模板 → config.toml | provider → 模板文件 |
| 输入 | 一个内置模板 | 一个 route（内置/或当前 `providers.<route>`） |
| 输出 | 用户 `config.toml` | 可移植/可分享的 `.toml` 模板 |

`export xiaomi` 产出 `xiaomi.toml`；`export` 也是「生成物理模板文件」的按需入口（用于外部分发/
编辑，而不在仓库里维护会漂移的副本）。

---

## 9. 安全约束（沿用现行铁律）

- 模板**不含明文密钥**：拒绝字面 `api_key`/`token`/`client_secret`，只留 `*_env`/`*_command`。
- 技能归档：路径穿越防护（拒绝 `..`、绝对路径、符号链接逃逸）、大小/文件数上限（复用
  `MAX_SKILL_BYTES` 等）。
- 导入即跑 `validate()`：危险写根、敏感 header、header 注入、相对路径等与 `config.toml` 同规。

---

## 10. 落地步骤（阶段拆分）

| 阶段 | 内容 | 验证 |
|---|---|---|
| **M0 全量覆盖** | `template::all()` 合成 `CATALOG ∪ PACKAGES`；`package` 引用扩展；`template/llm/` 补齐物理引用式模板文件；CI 改「钉全覆盖」 | `init --template xiaomi(-coding)` 等全绿；覆盖测试通过 |
| **M1 模板仓** | `TemplateStore` + `schema_version` 校验 + resolve 插入导入层（外部压过内置） | 现有 resolve/catalog 测试全绿；新增「导入压过内置」测试 |
| **M2 导入/导出** | `qc template import/export` + Provider 设置页导入入口 | 导入文件后 resolve 生效；导出文件可再导入 |
| **M3 MCP 模板** | MCP 模板 + 「添加服务器」调色板 + 导入 | 导入→添加→`qc doctor` 通过 |
| **M4 Skill 包** | `SkillSource::Imported` + 归档解包 + 技能导入入口 | 导入 zip 后技能出现在列表、可激活 |
| **M5 CLI/打磨** | `qc template list` 扩展、导出内置模板为文件、错误回显 | 手工回归 |

---

## 11. 明确不做 / 取舍

- **不引入「元模板」运行时文件**（R2 结论）。
- **不换配置格式**：运行实例仍只落 `config.toml`；模板是「来源/调色板」，不是第二份运行态。
- **不做模板网店/在线同步**：只做本地文件导入，不做远端拉取（可留 `base_url` 字段供未来扩展）。
- **Skill 模板不做单文件文本**：保持 `SKILL.md` 目录规范，归档打包。
- **模板不成为「叠加层」**：维持 ADR-0104 §1「脚手架，不参与加载」的定位；优先级只作用于
  「模板仓内部的 内置 vs 导入」，不改 config 的解析/生效规则。
- **`security` 不纳入 import/export/覆盖**：保持内置 5 个 `[sandbox]`+`[network]` 已验证组合 +
  `config init` 脚手架不变；它属于权限边界，不套用 R3「外部/文件覆盖内置」。本设计**不改沙箱/
  网络功能代码**（沙箱后端、`SandboxConfig`/`NetworkConfig`、resolve 的沙箱分支），也不改
  `template/security/*.toml` 的内容与语义。

---

## 12. 关键决策摘要

1. 三类对象统一用「模板」管理：单对象模板，TOML 标准 + JSON 导入。
2. 全量 Provider 覆盖采用「每个 route 一份物理引用式模板文件」（正确 B），不复制字段。
3. `[template]` 引用扩展 `package`，使模板同时覆盖 `CATALOG` 与 `PACKAGES`。
4. `TemplateStore` 统一模板来源；内置 < 导入（外部/文件为准，R3）。
5. `export` 提供「provider → 模板文件」反向；`import` 提供外部模板入库与设置页入口。
6. R2：需要 schema（版本号 + serde + 校验 + JSON Schema），不需要「描述模板的模板」。
7. **设置页的三个子设置（Provider / MCP / Skill）每个都必须有「导入模板」功能**（R1 界面侧），
   与 CLI `qc template import` 等价。

---

## 13. 变更模块清单

- 新增：`qcode-kernel/src/template.rs` 内新增 `TemplateStore` 能力（`import_template` / `export_provider` / `merge_imported_providers` / `import_skill_dir`）
- 改：`qcode-kernel/src/template.rs`（`Kind` 扩展 mcp/skill；`package` 引用；`template::all()` 跳过非 TOML；`config_region` 支持 `[[config…]]`）
- 改：`qcode-kernel/template/llm/*`（补齐全量引用式模板文件）
- 新增：`qcode-kernel/template/mcp/*`（filesystem、context7 内置 MCP 模板）
- 改：`qcode-kernel/src/lib.rs`（`load_config` 合并导入的 provider 模板；`skill_roots` 插入 imported 根）
- 改：`qcode-tools/src/skills.rs`（`SkillSource::Imported`）
- 改：`qcode/src/commands/settings.rs`、`qcode/src/cli.rs`（`qc template import/export`、`config init --template mcp/X` 追加服务器、`init --template` 全量）
- 改：`qcode-gui/src/setup/render.rs`、`qcode-gui/src/setup/skills.rs`（Provider/MCP/Skills 三页「导入模板」按钮）
- 改：`crates/qcode-i18n/locales/app.yml`（新增 CLI/GUI/i18n key）

## 14. 实现注记（与设计初稿的差异）

1. **存储位置**：模板仓逻辑并入 `crate::template`（未另建 `config/templates.rs`），避免两个同名模板模块。
2. **导入格式**：沿用现有 `[template]`+`[config]` 系统格式（无需顶层 `schema_version`）；JSON 导入在落盘前归一化为 TOML，下游只见到一种格式。
3. **R3 的实现方式**：导入的 provider 模板在 `load_config` 时合并进 `config.providers`（用户 config 压过导入、导入压过 catalog），而不是给 `resolve` 加一层 store——改动面更小、效果等价。
4. **Skill**：目录导入（`import_skill_dir`，按 frontmatter `name` 命名目标目录）、**内置技能包**
   （`template/skill/<name>/`，`qc config init --template skill/<name>` 物化到用户技能根）、以及
   **zip / tar.gz 归档导入**（`import_skill_archive`：先解压到临时目录校验、拒绝路径穿越与链接，
   再复用目录导入）均已实现。
5. **security 不变**：未纳入 import/export/覆盖（§11 约定），沙箱/网络代码与 5 份 security 模板原样保留。

---

## 15. 已决与待办

以下开放问题在实现中已定案；无未完成待办（原 zip/tar 待办已在本轮完成）：

1. ~~Skill 的 `imported` root 优先级~~ **已定**：`global < user < config < imported < project`（已实现）。
2. ~~CLI 还是设置页导入~~ **已定**：两者都提供（`qc template import/export` + 设置页三页按钮，均已实现）。
3. ~~`template/llm/` 文件提交 vs 构建生成~~ **已定**：提交进仓库 + CI 全覆盖校验（已实现）。
4. ~~Skill `.zip` / `.tar.gz` 归档导入~~ **已做**：`zip`/`tar`/`flate2` 依赖 + `import_skill_archive`
   （临时目录解压 → 校验 → 复用目录导入），路径穿越与链接一律拒绝。
5. **可选增强**：GUI 导入「预览/差异」面板（当前为文件选择 + 成功/失败提示）。