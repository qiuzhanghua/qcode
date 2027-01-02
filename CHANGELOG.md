# Changelog

## 0.30.7 — 2027-01-02

**gpui-kit 升到 1.2.0**（自身 src 与 1.1.0 一字不差，是 gpui-base / gpui-component /
gpui-fast 的版本推进），并修掉通告库当天新发的两条：**zbus 的服务端死锁**
（RUSTSEC-2026-0752）与 **zgvariant 的反序列化爆内存 / 爆栈**（RUSTSEC-2026-0751）。
协议零变更：`EVENT_SCHEMA_VERSION` 仍是 16，`CONFIG_VERSION` 仍是 2。

### 为什么是 patch

- 两条通告都是同一个依赖的版本抬升（同一个 API、同一种行为，只是不再落在受影响区间）；
- gpui-kit 1.2.0 没有移除我们用到的任何 API，也没有新能力落到配置格式或日志形状。

### 依赖：gpui-kit 1.1.0 → 1.2.0

`gpui-kit` 自身的 `src` 与 1.1.0 **完全一致** —— 这次是版本推进：`gpui-base`、
`gpui-component`、`gpui-component-macros`、`gpui-kit-assets` 1.1.0 → 1.2.0，
`gpui-fast*` 全家 0.1.24 → 0.1.25，lock 里还少了一个 `ordered-float`。公开 API 只少
两处，我们都不碰（gpui-base 一处 `pub fn new` 换签名、gpui-component 内部
`DialogId` 不再导出）。声明同步：`gpui-kit = "1.2.0"`、`gpui-component = "1.2.0"`。

### vendor/zed-xim-ctext：复核后仍需保留

升级没有动到中文输入法那条链：

```
gpui-kit 1.2.0 → gpui_platform =0.3.0 → gpui_platform_linux 0.3.0
                → zed-xim =0.3.0 → zed-xim-ctext =0.3.0   （= vendor 那份）
```

- crates.io 的 `zed-xim-ctext` **仍然只有那个裁剪版 0.3.0**（完整的 0.5.1 解码器只在
  `xim-ctext` 名下），ADR-0051 那两个 `Err` 契约点没人修；
- 我们没开 `gpui-fast` 特性，未打补丁的 `xim-ctext` 不在树里；
- CI 的 `zed-xim-ctext patch is in effect` 在新 lock 下依旧 success。

结论写进了 `[patch.crates-io]` 的注释（含复核日期与版本），下次不必重新推一遍。

### 通告：RUSTSEC-2026-0752（zbus 服务端接口树死锁）

zbus 的服务端在等某接口时锁着对象树；期间有方法注册 / 注销对象就会互相死等，服务
从此答不上话，只能重启。要求 `^5.19.3` **或** `>=6.12.0` —— 而 0.30.6 的两条
（5.19.2 与 6.10.0）**都**落在受影响区间：

| 包 | 0.30.6 | 现在 | 通告要求 |
|---|---|---|---|
| zbus（5.x 链） | 5.19.2 | **5.19.3** | `^5.19.3` |
| zbus（6.x 链） | 6.10.0 | **6.12.0** | `>=6.12.0` |

连带 `zbus_macros` 5.19.3 / 6.12.0、`zbus_utils` 6.3.0、`zoter` 0.3.1，并少了
`zocket` 0.2.1。

### 通告：RUSTSEC-2026-0751（zgvariant 反序列化）

`zgvariant` 2.0.0 反序列化时每个容器都存一份签名，于是 10 kB 的嵌套数据能占 200 MB；
深度嵌套的 maybe 或字符串里的转义还会爆栈、某些转换直接 panic。要求 `>=2.1.0`。
它在 `oo7 0.7.3`（`zgvariant ^2.0`）→ `gpui_platform_linux 0.3.0` 那条链上：

| 包 | 0.30.6 | 现在 | 通告要求 |
|---|---|---|---|
| zgvariant | 2.0.0 | **2.1.0** | `>=2.1.0` |

连带 `zgvariant_derive` 2.1.0。

### 验证

- `cargo deny check` 四项（licenses / bans / sources / advisories）全过
- workspace 全量：**1877** 项通过（与 0.30.6 持平）
- `cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all --check`
- CI（`e80c7f2`）：6 个 job 全绿，含 Linux 上的 `zed-xim-ctext patch is in effect`

## 0.30.6 — 2026-12-31

**两处真 bug**：Windows 上 `canonicalize()` 的 `\\?\` 前缀被原样印进技能 / MCP 的
展示路径与**子进程环境**；`[mcp] sandbox` 的全局默认值只在写盘与 `qc doctor` 两处
被读到，运行时却固定 confine（doctor 说 unconfined、实际仍被关着）。**设置页收尾**：
外观页的 Shell 从手填改成可选、计价表的模型选择器改成去重后的模型 id 扁平列表、
审批与计价的表头 / 「＋ 添加」位置 / 按表编辑互斥 / 数字列只收数字。
协议零变更：`EVENT_SCHEMA_VERSION` 仍是 16，`CONFIG_VERSION` 仍是 2。

### 为什么是 patch

- 两个修复都是「同一份配置运行时没读到」「路径显示 / 传给子进程的字符串不对」，没有
  新能力落到配置格式，也没有新的日志事件形状。
- 设置页那几条是同一页的排布与输入约束（同一个 `[terminal] shell`、同一个
  `[pricing]` 表），改的是交互不是数据模型。

### 修：Windows 路径不再带 `\\?\` 前缀

Windows 的 `canonicalize()` 返回 `\\?\D:\…`，而它被原样印了出来：设置页「已发现的
技能」每行目录、`qc skills list`、喂给模型的 `Source: user (…)` 一行，以及
`qc doctor` 的 MCP grant 行与启动日志。

- `SkillDir::location()` 走 `strip_verbatim` —— 技能目录、详情弹框、CLI 列表、模型
  上下文里的来源行都从这一个出口拿路径。
- `qcode-mcp`：`describe()` 的 runtime / write / home、三个 `GrantError` 文案里的
  `.path`、`mcp.err.private_home` 提示统一经 `shown()`；`GrantSet::base_env()` 的
  `HOME` / `XDG_*` / `TMP*` 也改成普通写法（这个值会被服务器拼进 URL 或 shell 命令）。
- 沙箱 roots 仍用 canonical 形式，`GrantSet` 内部的路径比较一处没动 —— 只有**展示
  与传给子进程**的字符串变了。
- `strip_verbatim` 下沉到 `qcode-core::paths`（`qcode-mcp` 不许依赖 `qcode-tools`，
  ADR-0066 §1），`qcode-tools::path` 保留 `pub(crate) use` 转发，调用点一行不改。

### 修：`[mcp] sandbox` 的全局默认值没进 spawn 路径

`connect_server` 用 `server.sandbox.unwrap_or_default()` 决定 confined，`inherit`
（None）因此固定落到 `Confine`；`[mcp] sandbox` 只在写盘与 `qc doctor` 两处被读到。
设置页那个下拉框改的是运行时不看一眼的值，doctor 还会打印「unconfined」而实际仍被
confine。

- `ConnectOptions` 新增 `sandbox_default: McpSandboxMode`（默认 `Confine`，忘了传
  只会更严不会更松）+ builder `with_sandbox_default`。
- `connect_server` 改成 `server.sandbox_mode(options.sandbox_default)`：`inherit`
  跟随全局，显式 `confine` / `off` 仍然优先。
- 两个 spawn 入口各传一次 —— 会话（`qcode-kernel`）与 `--probe`（`qc doctor`），
  探测与被探测的运行必须用同一套沙箱。

### 设置页（GUI）

- **外观页的 Shell 改成选择器**：候选只列本机真装了的（自动探测 + `zsh` / `bash` /
  `fish` / `sh` / `pwsh` / `powershell` / `cmd` 里解析得到的）；选项上只写名字，完整
  路径放 hint、悬停才显示；「自动探测」的 hint 是它此刻会用到哪个 shell。配置里原有
  的自定义值（本机探测不到）仍追加进列表，否则进一次这一页配置就被悄悄改掉；选
  「自动探测」写空串，落盘时删掉那一行而不是写 `shell = ""`。
- **计价表的模型选择器**：键就是模型 id（`[pricing."<model>"]`），与 provider 无关，
  所以同一个 id 不再按 provider 出现两次，也不再逼用户先分清「这家套餐配没配这个
  模型」；压平后排序去重，12px 灰色，列表宽度按最长 id 估（120–280px）、敲搜索词时
  不跳。
- **审批 / 计价两张表**：末列表头写「操作」；「＋ 添加」移到标题行右侧（与 MCP 页同一
  套排法）；编辑互斥按表算（同一张表只允许一行在编辑态，两张表互不影响）；表标题加
  粗、「（美元 / 百万 token）」拆成小字；数字列只收数字（`Float` 收数字 + 一个小数
  点、`Integer` 只收数字，按键与粘贴同一道校验），计价表四列费率敲不进字母。

### i18n / 文档

- MCP 页简介不再只说 stdio：「本地（stdio）与远程（HTTP）」——远程服务器就摆在同一
  张表里。
- `gui.setup.spec.mcp.sandbox.help` 补一句：沙箱只对本地（stdio）服务器生效（远程
  没有子进程）。

### 工程：CI 与 mock

- **macOS 两个 darwin 目标并回一行串行**：0.30.3–0.30.5 连续三次发版都有 macOS job
  没拿到 runner（`The job was not acquired by Runner of type hosted`，容量问题），
  「取消」不发通知、`publish` 跟着 skipped，GitHub Release 一个产物都没有。一行串行
  只占一个 macOS runner，代价是墙钟约 31m（19m + 11.5m），job timeout 60 → 90；
  artifact 名改用 `matrix.label`（`targets` 现在可能是两个词）。设计记录 ADR-0120。
- **新增 `rerun-failed.yml`**：`workflow_run` 兜底，结论 `failure` + `event=push` +
  `run_attempt < 4` 时 `gh run rerun --failed`（最多自动重试 3 次）；`cancelled` 不算
  ——那是人手动取消的。已实测生效：ci `52857213794` 失败后被自动重跑。
- **`--provider mock` 每次模型调用都有回复**（`MockProvider::text_always`）：一次
  `qc run` 会调两次模型（回合 + 并行的标题生成），而 mock 的脚本是**调用序列**、只放了
  一份 —— 谁先问谁拿走。标题抢先时回合**没有任何回复**；回合抢先时多落一条
  `assistant_message`，源会话从 6 条变 7 条，`resume_fork.rs:109` 的
  `assert_eq!(…, 6)` 就是这么在 0.30.5 的 CI 上红的。

### 验证

- workspace 全量：**1877** 项通过（0.30.5 时 1871）
- `cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all --check`
- i18n 门禁 92 项

## 0.30.5 — 2026-12-30

**设置页三张表（MCP / 审批规则 / 计价）改成行级「编辑 → 保存」**，保存前先跑配置
校验；**MCP 改成一行一台服务器的列表 + 浮窗编辑**，传输方式显式选、按传输只显示
只写对应的那组字段；Provider 编辑弹框的「取消」按打开时的快照回滚。
协议零变更：`EVENT_SCHEMA_VERSION` 仍是 16，`CONFIG_VERSION` 仍是 2。

### 为什么是 patch

- 设置页交互改造（同一份配置、换一种编辑方式）+ 一条门禁 key 归位；没有新能力
  落地到配置格式，没有协议变更。

### 这一版也带上了 v0.30.4 的全部内容

v0.30.4 的 CI 绿了，但 release 里 `build (macos-26, darwin-amd64)` 被 GitHub 取消
—— 注释写得很清楚是**容量**问题，不是编译失败：

```
failure: The job was not acquired by Runner of type hosted even after multiple attempts
notice: Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times.
```

于是 v0.30.4 一个产物都没发出去（Latest 当时还是 v0.30.2）。这一版把它一起带上：
zbus 的安全通告修复（RUSTSEC-2026-0724 → 5.19.2 / 6.10.0）、v0.30.3 之后那 11 个
提交（审批与计价表表格化、成本上限校验、刻度条、换行保留、技能分页、配置防抖重建）,
见 0.30.4 那一节。

### 依赖：RUSTSEC-2026-0740（zbus，又一条 D-Bus 通告）

0.30.4 把 zbus 升到 5.19.2 / 6.9.0 之后，通告库在 12-30 又发了一条
（`RUSTSEC-2026-0740`，「One message can cut a program off from …」），要求
`^5.19.2` **或** `>=6.10.0` —— 5.19.2 已在安全范围，`6.9.0` 又落回受影响区间：

| 包 | 0.30.4 | 现在 | 通告要求 |
|---|---|---|---|
| zbus | 6.9.0 | **6.10.0** | `>=6.10.0`（或 `^5.19.2`，我们那条已经是 5.19.2） |

连带 `zbus_macros` 6.11.1、`zbus_utils` 6.2.2、`zruntime` 0.3.1，并新增 `zocket`
0.3.0。zbus 6.10.0 的 `rust-version` 是 1.89，工作区 MSRV 是 1.100，够。

### 设置页三张表：行级「编辑 → 保存」

- MCP / 审批规则 / 计价（设置模式）不再逐字段写盘：**查看态只读**（空值显示 —）、
  点「编辑」进编辑态、「保存」走加载路径校验后整份写盘、「取消」回滚、关窗丢弃
  编辑态；**同一时刻只允许一行在编辑态**，别的行的「编辑」与「添加」置灰。
- 新增 `qcode_kernel::config::validate_config`：保存前跑 `load` 的那套校验
  （`mcp.validate` / `sandbox.validate` / 规则 glob）——半成品 `[[mcp.servers]]` 行
  不会再写进 `config.toml` 把整份配置读挂。
- **MCP 改成列表**：一行一台服务器（表头：名称 / 传输 / 命令·地址 / 启用），新增
  与编辑都走浮窗；「＋ 添加」移到标题行，末尾空行不叠加（`row_is_blank`）。
- **传输方式显式选择**（本地 stdio / 远程 HTTP）：`url`、令牌环境变量、请求头各有
  列，按传输只显示、只写对应那一组（删掉按 `http://` 前缀猜的 `split_target`）。
- Provider 编辑弹框的「取消」按打开时的快照回滚（输入框、开关、下拉、模型目录），
  不再只是关弹框。
- MCP 列表行字号降到 12px。
- 设计记录：`docs/design/SETTINGS-UI-V2.md` §4.5 补了修订记录。

### 这批提交的修复（QC）

- **门禁 8 红**：`gui.setup.spec.mcp.servers.col.target` 是 MCP 列表里「命令 / 地址」
  那一列的表头，由 `render.rs` 手写 —— 而门禁 8 是**从数据表反查** `gui.setup.spec.*`
  的，数据表里没有这一列（表里 `command` 与 `url` 各自独立，只有列表把两者并成一列），
  于是它被判成孤儿。把 key 移出 `spec` 命名空间：`gui.setup.mcp.col_target`
  （与 `gui.setup.mcp.transport.local` 那些列表专用 key 放一起），渲染处同步改。

### 验证

- workspace 全量：**1871** 项通过（0.30.4 时 1867）
- `cargo clippy --workspace --all-targets -D warnings`（rustc 1.101.0）、`cargo fmt --all --check`
- i18n 门禁（7 + 12 项）、门禁 8（`tests/spec_i18n.rs` 4 项）、CLI golden 92 项、
  `cargo deny check` licenses / bans / sources

## 0.30.4 — 2026-12-29

**补上 zbus 的安全通告（RUSTSEC-2026-0724）**，并把 v0.30.3 之后堆在 main 上的 11 个
提交（设置页两张表表格化、成本上限校验、刻度条、换行保留、技能分页…）一起发出去。
协议零变更：`EVENT_SCHEMA_VERSION` 仍是 16，`CONFIG_VERSION` 仍是 2。

### 为什么是 patch

- 依赖修版（zbus 两条都落在受影响范围）+ 一揽子 GUI/核心修正；没有协议变更，没有
  新配置键。

### 依赖：RUSTSEC-2026-0724（zbus，D-Bus 头字段导致 DoS）

通告 2026-12-27 发布，`cargo deny check advisories` 因此把 v0.30.3 的 CI 判红
（bans / licenses / sources 三项仍 ok）。受影响的是 `zbus` 5.19.0 与 6.8.0 ——
锁文件里两条都在，都来自 Linux GUI 那条链（`gpui_platform_linux` → `oo7` → `zbus`）：

| 包 | 之前 | 现在 | 通告要求 |
|---|---|---|---|
| zbus | 5.19.0 | **5.19.2** | `^5.19.1` |
| zbus | 6.8.0 | **6.9.0** | `>=6.9.0` |

连带 `zbus_macros` 5.19.2 / 6.9.0、`zvariant` 5.15.2、`zvariant_utils` 4.2.1。
只在 Linux 上编译得到，macOS / Windows 的产物不受影响。

### v0.30.3 之后并入的 11 个提交

- **审批与计价两张表改成表格样式**（`TableSpec.grid`）：表头灰底、每条记录一行、
  行尾删除按钮、表下「添加」；「添加」不再叠空行。计价表的「模型」列改成选择器
  （Popover + 搜索 + 按 provider 分组）——价格表的 key 就是模型 id，手填必然对不上。
  审批规则去掉 ID 列，ID 取「现有最大数字 +1」，手写的非数字 ID 原样保留；没有任何
  谓词的规则行按空行跳过（否则它会变成对任何工具都成立的规则）。计价表缓存读/写留空
  按 0；表下补一行单位说明（`gui.setup.spec.pricing.help`）。
- **成本上限缺该模型的计价条目时，保存与开局就拦住**：设置页落盘前查、开局前查、
  切到没费率的模型时给 notice；`EngineError::MissingPricing` 现在点名是哪个模型，
  并写清两条出路（补 `[pricing."<model>"]` 或清空 `agent.max_cost_usd`）。
- **刻度条改为固定间距 + 溢出滚动**：每轮一根刻度、间距固定 10px，可见高度封顶
  `min(可视带−64px, 420px)`，放不下的靠刻度条自身滚动（滚轮、无可见滚动条、两端
  渐变提示）；当前轮离开 24px 安全带才自动滚到居中（ADR-0119）。
- **对话区保留用户输入的换行**：新增 `markdown_text::hard_line_breaks`（段内单换行补成
  Markdown 硬换行，空行/已有硬换行/围栏代码块不动）；`ask_user` 的工具结果不再原样
  显示 JSON，改成「问题 → 答案」并还原换行，解析不出来时回退原文。
- **设置页**： 「管理模板」弹框样式（「手动导入」→「用户导入」、标题放大加粗、小标题
  去粗、条目加浅灰底与描边）；开关点击区按内容取宽（点轨道右边不再误切换）；改
  `[ui] language` 后提示「重启后生效」；「自动保存 · 修改即时写入」改成「自动保存」；
  已发现技能改成分页列表（一页 5 个，页码条最多列 10 个、超出滑动，规则抽成
  `skill_page_window`）。
- **配置改动防抖重建**：只有 `rebuild_relevant_change` 认为内核会读的键才重建
  （`[ui].*`、`agent.max_messages`、`log.level`、版本号不再触发全量 assemble）；
  改动后等 300ms 静默窗口；设置窗开着时不重建；退出前先把设置窗未落盘的那笔写掉。
- 侧栏徽标产品名 `AI 工具` / `AI tools` → 「编码智能体」 / 「Coding Agent」，徽标上下
  内边距 2px → 1px；提问卡答案输入框改成 `sp(14.0)`（与选项同号、随全局字号缩放）。

### 这批提交的修复（QC）

- **门禁 8（`tests/spec_i18n.rs`）红**：`gui.setup.spec.pricing.help` 被 `render.rs`
  硬写 `tr("…")` 调用，而门禁 8 是**从数据表反查译文**的，看不见渲染处的硬写 ——
  于是那条译文被判成孤儿。把说明收进数据表：`TableSpec` 新增
  `help: Option<&'static str>`（四张表里只有 pricing 有），渲染处改成
  `if let Some(help) = table.help`，门禁的 `keys_in_tables()` 一并收 `table.help`。
  这也顺带把「表下说明」从 `if table.path == ["pricing"]` 的硬编码里解出来。

### 验证

- workspace 全量：1867 项通过（0.30.2 时 1847）
- `cargo clippy --workspace --all-targets -D warnings`（rustc 1.101.0）、`cargo fmt --all --check`
- `cargo deny check`：licenses / bans / sources ok；advisories 在本地拉不到通告库
  （GitHub 连接超时），按通告给出的修复版本核过（5.19.2 / 6.9.0）
- 双语 golden 92 项

## 0.30.3 — 2026-12-28

**设置页帮助改用悬停字段标签触发**：去掉标签旁的行内问号圆圈，鼠标移到标签文字本身
就弹出原来的帮助气泡，气泡在标签**下方偏右**展开。协议零变更：
`EVENT_SCHEMA_VERSION` 仍是 16，`CONFIG_VERSION` 仍是 2。

### 为什么是 patch

- 交互修正（同一份帮助文案、换一个触发位置），没有新能力、没有协议变更。

### 改了什么

- 删掉 `<qc-help/>` 的行内 Markdown 插件（`HelpInlinePlugin` / `HelpInlineData` /
  `is_help_marker`）与它注册的 `markdown_extensions` —— 标签文案里不再拼一个问号
  圆圈标记，`TextView` 只渲染标签文字本身。
- `HelpCircle` → `HelpTrigger`：标签文字所在的 `div` 就是 popover 的 trigger，
  `on_hover` 照旧写 `hover_help`（受控开关：移开 / Esc / 点外部关闭）。
- 气泡锚点 `Anchor::BottomLeft` → `Anchor::TopLeft`：左上角贴在 trigger 左下角，
  气泡出现在标签下方并向右铺开（宽 420px），不遮住右侧的字段控件。
- 删掉只测 `<qc-help/>` 标记识别的 `help_marker_matches_only_the_qc_marker`。

### 验证

- `cargo test -p qcode-gui` 全量通过（139 passed, 0 failed）
- `cargo clippy -p qcode-gui --tests -- -D warnings`、`cargo fmt --all --check`
- `cargo build --release -p qcode -p qcd`

## 0.30.2 — 2026-12-26

**模型把工具参数写坏时不再整轮失败**：能救的救（字符串里的裸换行转义），救不回来
的（截断、漏出模型自己的标记）变成一条**工具错误回给模型**，模型照着自己的错重发
一次，会话不断。协议零变更：`EVENT_SCHEMA_VERSION` 仍是 16，`CONFIG_VERSION` 仍是 2。

### 为什么是 patch

- 行为修正（把「整轮 turn failed」换成「回一条工具错误、继续这一轮」），没有新能力、
  没有协议变更。

### 现场

2026-12-26 有两次回合当场失败（`qc.log`），都是 `deepseek-flash` 发来的 `run_shell`
参数不是合法 JSON：

```
WARN qcode_providers::diagnose: tool arguments are not valid JSON tool="run_shell"
  raw_len=1024 … snippet=…print(p.read_text()[-700:])\nPY", "timeout_secs": 300, "full_access</｜｜DSML｜｜ parameter>
WARN qcode_gui::runtime: turn failed error=协议错误：tool arguments for run_shell are
  not valid JSON: control character (\u0000-\u001F) found while parsing a string at line 2 column 0
```

两种坏法：**字符串里是裸换行**（多行脚本原样塞进 JSON）与**参数截断**（写到
`"full_access` 就断了，尾部还漏出模型自己的 `<｜｜DSML｜｜ parameter>` 标记）。原先
这两种都走 `ProviderError::Protocol`，而 `is_retryable` 只认 RateLimit / Server /
Network、错误又发生在流末尾（`started = true`），于是直接 `turn failed` —— 用户看到
的就是会话「异常中断」，得自己重发。

### 改了什么

- **能救的救（内容不变，只换写法）**：`diagnose::parse_tool_arguments` 在解析失败后，
  把 JSON 字符串字面量里的裸控制字符转义成 `\n` / `\t` / `\u00XX` 再试一次。换行
  不是内容，所以修出来的参数就是模型想写的那个。
- **不补结构**：没闭合的字符串/括号**一律不补**。把 `{"command": "mv /tmp/a /tmp/b`
  补成 `{"command": "mv /tmp/a /tmp/b"}` 等于执行了半条命令 —— 截断的 `command` 就是
  另一个意思。这条是刻意的取舍，注释与测试都钉着。
- **救不回来的不再结束回合**：新增 `StreamEvent::ToolCallMalformed { call_id, name,
  detail }`（`qcode-core::provider`），`openai_compat` 与 `anthropic` 的解析失败改成发
  这个事件；引擎把它记成一次调用（参数是占位 `{"__qcode_invalid_arguments": detail}`），
  `plan_call` 见到占位就直接回一条工具错误：`tool.err.malformed_arguments` ——
  「这次调用的参数不是合法 JSON（…）；请用合法的 JSON 重新发起这次调用」。**不审批、
  不执行**：一份连语法都解析不出来的参数无从判断它要干什么。
- 占位而不是丢弃，是因为「assistant 的 `tool_calls` 必须各有一条 tool 结果跟着」——
  少一条，provider 会在之后每次请求都拒收这段历史。
- `tool_arguments_error` 降级为 `#[cfg(test)]` 辅助（它的诊断现在走 `detail` 字段）。

### 测试

- `qcode-providers`：裸换行的参数被转义后照常 `ToolCallDone`（断言 `command` 内容
  一字不差）；截断 + 漏出 DSML 标记的变成 `ToolCallMalformed`（且**没有** `ToolCallDone`）
- `diagnose`：转义只动裸控制字符（已转义的 `\n` 不会被二次转义）、截断的不补全、
  转义后仍不合法时错误仍指向原文
- `qcode-providers/tests/tool_loop.rs`：脚本化 provider 发 `ToolCallMalformed` →
  回合 `Completed`、`turns == 2`（模型确实被给了重发机会）、工具结果是 `Error` 且带上
  「not valid JSON」、**没有任何审批决定**（坏参数不进审批）

### 验证

- workspace 全量：1847 项通过（0.30.1 时 1840）
- `cargo clippy --workspace --all-targets -D warnings`（rustc 1.101.0）、`cargo fmt --all --check`
- `cargo deny check` 四项、双语 golden 92 项

## 0.30.1 — 2026-12-26

**读钥匙串不再弹「security 想要使用你储存在钥匙串的 qcode 中的机密信息」**：macOS 上
`api_key_command` 的 canonical 形态改走**进程内**读取（`SecKeychainFindGenericPassword`），
不 spawn `security`、不弹系统授权框、也不再有 60 秒超时等待。**`cargo test` 不再碰真实的
登录钥匙串**。协议零变更：`EVENT_SCHEMA_VERSION` 仍是 16，`CONFIG_VERSION` 仍是 2。

### 为什么是 patch

- 行为修正 + 测试卫生，没有新能力、没有协议变更。

### 修复：运行期读钥匙串不再弹系统授权框

- `config::key_from_command` 先认 canonical 的
  `security find-generic-password -w -s <svc> -a <acct>`（设置页「存入钥匙串」与
  `qc doctor` 写进 `api_key_command` 的形态，`-s` / `-a` 顺序不限）。命中就在**本进程**
  读：读回方就是创建条目的 `qc`，条目 ACL 直接放行 —— 不弹框、不 spawn、不等超时。
  别的命令形态（用户自己写的 `op read …` 之类）照旧 spawn。
- 之前这不是小概率事件：`config::resolve` 每次装配都会跑一遍 `api_key_command`（启动、
  配置文件变更、切模型、设置页探测），所以存过钥匙串的机器**每次启动都弹一次**，
  没人点就等 60 秒（`KEY_COMMAND_TIMEOUT` 在 macOS/Linux 放宽到 60s 就是为它留的）。
- Security framework 封装从 `qcode-gui/src/setup/credentials.rs` 挪进
  `qcode-kernel/src/keychain.rs`（新 `keychain` 模块）；GUI 侧改成
  `pub(crate) use qcode_kernel::keychain::macos`。
- 新增 3 条 kernel 测试：canonical 形态被认出（两种参数顺序）、其余形态一律交回 spawn
  （别的程序 / 别的子命令 / 少 `-w` / 少选择器 / 多带选择器）、macOS 真钥匙串的进程内
  往返（opt-in，见下）。

### 修复：`cargo test` 不再动真实登录钥匙串

- `qcode-gui` 的 `macos_keychain_store_keeps_the_secret_out_of_argv` 与 kernel 的往返
  测试现在都要 **`QCODE_TEST_KEYCHAIN=1`** 才跑；其中会弹系统框的
  `/usr/bin/security` 那一段还要再加 `QCODE_TEST_KEYCHAIN_PROMPT=1`。
- 抽 `keychain_read_argv(provider)`（纯拼串，供「存入」与「存在性恢复」共用），并加一条
  **不碰钥匙串**的形状测试 —— kernel 认的就是这个形态，改了那边就读不到。
- `cargo test -p qcode-gui --lib`：**30.1s → 0.19s**。之前的 30 秒全是那条 `security`
  子进程在等授权框（`KEYCHAIN_READ_TIMEOUT` 一到就跳过），每跑一次测试就往屏幕上丢
  一个系统弹窗；被中断时还会把探针条目留在用户的钥匙串里。顺手清掉历史残留的几条
  （`service=qcode` / `acct=test-<pid>`）。

### 给撞上的人：那个窗口怎么关

- 弹窗由 `SecurityAgent` 渲染，请求方 `security` 子进程被超时杀掉后窗口会挂着不消失：
  `pkill -9 SecurityAgent`（或 `kill -9 <pid>`）即可，系统会按需重新拉起它。
- 与 `[sandbox] mode = "sandbox-exec"` **无关**：沙箱只作用于 `run_shell` 的子进程，
  读钥匙串发生在 `qc` 自己进程里。

### 验证

- workspace 全量：1840 项通过（0.30.0 时 1836）
- `cargo clippy --workspace --all-targets -D warnings`（rustc 1.101.0）、`cargo fmt --all --check`
- `cargo deny check` 四项、双语 golden 92 项

## 0.30.0 — 2026-12-25

**自动审批改由 AI 预判并让一次性授权真正生效**（越界写 / 沙箱提权批准后，那次调用
真的越过围栏）、**审批卡片显示任务真实目录与 AI 预判结果**、**对话中切换权限模式
在下一个 step 边界生效**、**文件写操作按文件互斥、不同文件并行**、三处对话流
体验修复（插队消息立即宏观折叠、重试指示行移到正文末端、向上滚动不再乱跳），
外加**终端支持 Windows 风格快捷键 / 标签编号 / 右键菜单**、**卡片内容限高 12 行
并按需降字号滚动**、**过程摘要文案规范化并按次数统计联网搜索**、**设置界面留白
加倍 + 打开配置文件按钮**。
**协议零变更**：`EVENT_SCHEMA_VERSION` 仍是 16，`CONFIG_VERSION` 仍是 2。

### 为什么是 minor 而不是 patch

- 新能力：自动审批的 AI 预判（含「一次性授权」在执行层真的生效）、对话中切换权限
  模式在 step 边界生效、文件写操作跨文件并行（10 并发，同文件互斥）、终端 Windows
  风格快捷键 / 标签编号 / 右键菜单、设置界面的「打开配置文件」。
- 行为变化：审批卡片改为展示任务真实目录 + AI 预判结果；运行中切权限不再等
  回合结束；重试指示行位置与清除时机；`Ctrl+V` 变成终端粘贴（此前是程序自己的
  字节）；终端标签上限 8 → 15；卡片内容限高 12 行；过程摘要文案与计数口径。

### 自动审批：AI 预判 + 一次性授权真正生效

- `ApprovalMode::AutoJudge` 的语义收窄为「介于工作区可写与完全访问之间」：Ask 决策
  先由 LLM 预审，不危害系统的操作（含普通工作区外写入与常规命令）由 AI 直接放行，
  只有可能破坏系统或销毁数据的操作、以及预审失败时才询问用户
- 预审输入新增 `workspace_roots`（任务授权的根目录），让判断器能区分「工作区外
  普通写入」与「系统目录」（`core.judge.line_workspace`）
- **一次性授权（`ApprovalGrant`）真的起作用了**：审批通过后只给**本次调用**发一张
  授权（`allow_outside` / `shell_scope`），不写回任务预设；`run_shell` 据此拆沙箱或
  把只读 roots 临时改成可写，写工具据此越过 roots 围栏
- `ApprovalClass::Execute`：AutoJudge 下被 AI 退回人工的 shell 命令，**人工明确批准**
  后授予本次 `full_access`，批准后的命令真的能跑
- 审批卡片：显示**该次调用自己的 cwd / 任务根目录**（不再是 GUI 启动目录），并展示
  AI 预判结果；只有「越界写入 / 沙箱提权」才说成「无法写入目录」（`explain_confirm`）

### 对话中切换权限模式：在 step 边界生效

- 运行中切换不再排队到回合结束：后端转成 `SetAccessPreset` 命令，引擎在下一个
  step 边界生效并落盘；按钮即时回显（`pending_presets`），回合结束清乐观值、以
  日志为准
- 撤掉旧的那句「权限模式变更将在该 Turn 结束后应用」notice（key 已删）

### 文件写操作按文件互斥，不同文件并行

- 新增 `qcode-tools/src/file_lock.rs`：进程级、按路径的 `tokio::sync::Mutex`
  （`write_file` / `edit_file` / `apply_patch` 在读写全程持有；`apply_patch` 多目标
  按序加锁防死锁）
- 调度器把相邻的同类调用成批并行：读与读一批、文件写与文件写一批（上限 10），
  shell / MCP 仍单独按原位执行，**读不越过写**；结果按 provider 顺序回填
- `MAX_PARALLEL_READS` 更名 `MAX_PARALLEL_TOOL_CALLS`（不再是只读专用）

### 对话流

- **新消息插队（steer）时旧轮立即宏观折叠**：`split_turn` 把还开着的 turn 封口并
  标记 `superseded`，状态行显示「已接收用户新消息」，耗时算到新消息插入那一刻；
  `turn_ended` 仍把整次 run 的最终状态与用量补写到拆出的各轮上
- **重试指示行移到正文末端**：新增 `Delta::RetryCleared`，被重试的调用产出首个输出
  （哪怕只有工具调用、没有正文/思考增量）即清除重试行，不再撑出空的过程折叠条
- **向上滚动不再乱跳**：对话流富文本状态跨行卸载保留（`render/transcript.rs`
  重写状态保留路径；`shell/task_ui.rs` 新增）

### 终端：Windows 风格快捷键、标签编号、右键菜单

- **快捷键按 Windows 习惯统一到所有平台**：`Ctrl+C` 有选区就复制并清选区、没选区
  才中断；`Ctrl+V` 粘贴（此前被当成程序自己的字节，readline 的「引用下一字符」
  让位给粘贴）；右键菜单按选区复制/粘贴
- **复制修掉中文宽字符的占位格**：选区文本不再混进宽字符留下的空格
- **终端标签加编号**（最多 15 个，超限弹窗提示；此前上限 8），等量压缩、字号调小、
  竖线分隔；新建按钮改为灰底白加号
- **标签右键菜单**：关闭右侧 / 左侧 / 其他 / 当前标签，菜单对齐鼠标位置，修正
  「关一个却关了一片」

### 对话流：卡片限高与过程摘要

- **卡片内容限高 12 行**：按估算行数（全角 1em、其余 0.55em 折行）先降一号字号，
  仍超 12 行再由纵向滚动容器展示，避免提问、报错、权限问询卡片被超长内容撑出窗口
- **修掉滚轮穿透**（卡片内滚动不再带动整条对话流）与**提问卡的多余留白**
- **过程摘要文案规范化**：中文整句在开头补一个「已」字，分句不再重复「已」、不带
  「了」（`did.summary` + 分句文案）；**联网搜索 / 网站查找按次数统计**（`did.web`
  与新增的 `did.sites` 各自计数，此前是布尔值只显示一次）

### 设置界面

- 整体留白加倍、标题栏加高，新增**「打开配置文件」**按钮（`setup.open_config_file`）

### 状态栏

- **切任务 / 新建任务后保留沙箱后端**：不再因为新任务的 session 还没有后端信息
  而显示「无沙箱」

### 这批提交的修复（QC）

**第二批（推到 gitee 后 CI 红）—— rustc 1.101.0 的新 lint：**

- **`attachments.rs` 的 `items after a test module`**（rustc 1.101 把
  `items_after_test_module` 判成错误）：`#[cfg(test)] mod tests` 后面还挂着
  `PendingFile` 与 `attach_file`。CI 用的是 `@stable`，12-22 从 1.100.1 跳到 1.101.0，
  于是 3 个 job（ubuntu ×2、windows）和 release 的 6 个 build job 全部死在这一处；
  v0.29.0 那次 CI（12-23）还是 1.100.1 所以是绿的。把这两个条目挪到 `mod tests`
  之前，函数体一字未动
- **挪完暴露的裸中文**：`format!("{}: 不是有效的文件名", …)` 原本在 `mod tests`
  之后 —— 门禁 2 的扫描器只扫「第一个 `#[cfg(test)]` 模块之前」，所以一直没被看见。
  挪到前面后门禁报「新增 1 条裸中文」。它确实是给用户看的错误串（调用方当 notice
  显示），补 key `gui.attachment.bad_file_name` 走 `trp()`
- **`gui.transcript.did.prefix` 的 `en: ""`**：门禁 5 不接受空译文。改成整句包一层
  的 `did.summary`（`en: "%{0}"` / `zh-CN: "已%{0}"`），代码用 `trp()` 拼整句

**第一批（7 个提交）—— 本地 `cargo test --workspace` 有 3 条红：**

- **`shell_follows_the_root_matrix`**：e9ca91c 的写范围放宽判断写成
  `effective_scope == WorkspaceWrite`，而任务级 WorkspaceWrite / AutoJudge 预设的
  `write_scope()` 也是它 —— 没有任何提权时只读 root 也被放宽了。改成只有
  `is_escalation` 通过（真的一次性提权）才放宽；补一条反向测试
  （只读预设 + workspace_write 授权 → 该次调用写得进；没授权的那次照旧被拒）
- **`spike::hundred_thousand_events_project_within_budget`**：a738e49 让
  `split_turn` 扫全部 `turns` 找未封口的，重放时（v3 启发式每来一条用户消息都走
  这里）变成平方级，100k 事件基准从 <5s 涨到 7~8.8s。改成从后往前扫、碰到已封口的
  就停（还开着的一定是末尾那一段），基准回到 0.08s
- **`every_declared_key_is_referenced`**：4b5052a 撤掉那句 notice 后
  `gui.task.preset_pending` 成了孤儿 key，删除

### 验证

- workspace 全量：**1836** 项通过（0.29.0 时 1823）
- `cargo clippy --workspace --all-targets -D warnings`（**rustc 1.101.0**，与 CI 同一
  把尺子）、`cargo fmt --all --check`
- `cargo deny check`：licenses / bans / sources / advisories 四项全过
- 双语 golden 92 项通过
- 备注：`qcode-gui::runtime::probe_tests::run_now_admission_reads_the_session_lock`
  在全量并行、机器 load ≈ 6 时偶发（drop 掉 `SessionLock` 后仍读到 `Locked`）；低负载
  连跑 10 次全绿、`--test-threads=1` 全绿。与这批改动无关，未动它

## 0.29.0 — 2026-12-23

**任务级「完全访问」第四权限预设**（拆围栏、`deny` 仍优先）、**打开 / 切 provider /
切对话三处检查凭证并弹卡片**（缺密钥红卡、缺 token 黄卡）、**引擎与搜索一批性能
优化**（reasoning 回放、批处理引导、整树快照增量索引）、流式更新不再抖、引擎内部
已处理的错误不再弹到桌面端。**协议变更全部 additive**：`EVENT_SCHEMA_VERSION`
14 → 16（v15：`ApprovalModeChanged` / `ApprovalAutoAllowed`；v16：
`AccessPresetChanged` / `AccessPresetAllowed`，另加两个只在 `true` 时才写的
`ToolMetadata` 标志），`CONFIG_VERSION` 仍是 2。

### 为什么是 minor 而不是 patch

- **新能力**：任务级「完全访问」是第四个权限预设（ADR-0117）、主界面凭证检查卡片
  （ADR-0118）、`[providers.<route>] replay_reasoning` 新配置键。
- `EVENT_SCHEMA_VERSION` 从 14 前进到 16（两批 additive 事件）。

### 任务级「完全访问」——第四个权限预设（ADR-0117）

原权限是三态菜单（仅可读取 / 工作区可写 / 自动审批），由「每个 root 的 access」
与「任务级 ApprovalMode」两个旋钮派生；缺「既不受目录边界约束、也不再逐个问询」
那一态。

- core：`AccessPreset{ReadOnly, WorkspaceWrite, AutoJudge, FullAccess}` 与
  `Task.preset`；事件 `AccessPresetChanged` / `AccessPresetAllowed`（schema 15→16，
  additive）；`store::set_access_preset` 写穿 `approval_mode` 与 roots（**完全访问
  不覆写 roots**）；旧日志走 `from_legacy` 还原三态，**绝不**从旧日志推断出完全访问
- 执行侧：`ToolContext.preset`；`plan_call` 在完全访问下静默放行 Ask 并落
  `AccessPresetAllowed`（`deny` 仍优先）；`roots_prompt_for` 注入当前预设说明；
  `path::Resolved.root` 变 `Option<&Root>`，越界路径可解析、只读根的写拒绝被越过；
  `run_shell` 不包沙箱
- gui：菜单四项（工作区可写排第一），当前状态读 `task.preset`；新增
  `render_full_access_dialog` 风险确认框（勾选后才可确认）；运行中切换延后落盘
- ui-state：`preset_allowed` 独立放行计数，与 `ai_allowed` 分开显示
- kernel：子代理继承父预设（`inherit_access_preset`），不覆写逐字继承的 roots
- 文档：`docs/design/FULL-ACCESS.md`

### 主界面凭证检查（ADR-0118）

打开 qcode、`switch_model`、`resume`、`apply_rebuild` 四处检查当前 provider 的凭证：

- 判定集中在新 `auth.rs`：认证方式对齐 `config::resolve` 的 `auth_mode`，密钥有无走
  `provider_registry::route_credential_state`（env 可注入），token 读与 `config.toml`
  同目录的 `tj_auth.json` / `oauth2_auth.json`
- 缺 API 密钥 → 红标题卡片（配置 API KEY / 关闭）；太极内网与 OAuth2 的 token 缺失
  或刷新失败 → 黄标题卡片（两个登录按钮文案各自不同 / 关闭）
- token 过期先在 worker 线程刷新（`tj::refresh` / `oauth2::refresh`：只换
  refresh_token 并落盘，不打开登录页、不落到授权码流程），刷新失败才弹卡片
- 「配置 API KEY」弹窗与设置页 provider 编辑框同一条路径：密钥进系统钥匙串，
  `config.toml` 只落 `api_key_command`
- `qcode-providers`：新增 `TjProvider::refresh` / `OAuth2Provider::refresh`，
  `TjTokens::is_valid` 放开为 `pub`；i18n 新增 `gui.auth.*` 六条（en + zh-CN）

### 引擎与搜索的性能优化

- **reasoning 回放**：`[providers.<route>] replay_reasoning`（默认开；端点用 400
  拒绝回放字段时按 provider 生命周期关闭）。Anthropic 与 OpenAI 兼容两侧都做了流式
  signature 保留与请求体回放
- **批处理引导**：系统提示改写（独立查找放同一轮发起、零命中后换策略而不是微调
  同一调用），连续 3 轮单只读调用后追加一条上下文提示（`BATCH_HINT`，不进事件日志）
- **并行读上限 4 → 10**（`MAX_PARALLEL_READS`）
- **无进展保护加强**：同参数重复 10 轮 → 4 轮（`MAX_IDENTICAL_ROUNDS`）；新增
  「零命中 / 空输出 / 失败」停滞计数——3 轮注入策略提醒，8 轮停止
  （`MAX_STALLED_ROUNDS`）
- **整树快照**：含 `run_shell` 的 turn 不再同步阻塞整条工具链——预映像在后台
  `spawn_blocking` 里跑，`run_shell` 开跑前才 `wait()`（`run_shell` 永不进并行只读
  批）；新增 cross-turn `tree-index.json`（size + mtime 命中就复用记录的 sha，
  同一会话后续 turn 不再重复读盘哈希）
- **grep / glob**：遍历与读文件搬到 `spawn_blocking`；新增 `files_only` 与
  `literal` 参数；零命中时给出「搜了什么、扫了多少、跳过多少、下一步试什么」的
  诊断（`metadata.no_matches`），撞上限时给出截断说明（`metadata.limit_reached`）；
  工具描述重写以引导 glob 先定位文件
- **shell 环境采样**串行化：后台预热与首个 shell 调用不再各起一个采样进程

### 界面

- **流式更新只重测当前回合那一行**，不再整表重排导致的滚动跳动（`3da16ee`）
- **引擎内部已处理的错误不再弹到桌面端**（`ab21a5f`）：compaction 摘要失败 / 为空 /
  压缩不足这些「引擎自己已经消化掉」的情况改走 `tracing::warn!`，不再作为
  `EventKind::Error` 推到界面上

### Schema 与配置

- `EVENT_SCHEMA_VERSION` 14 → 16（additive）：v15 加 `ApprovalModeChanged` /
  `ApprovalAutoAllowed`；v16 加 `AccessPresetChanged` / `AccessPresetAllowed`
- `ToolMetadata` 新增 `no_matches` / `limit_reached`，**只在 `true` 时落盘** ——
  没发生就一个字节都不变，旧日志照读
- `CONFIG_VERSION` 不变（仍 2）；新键 `[providers.<route>] replay_reasoning`（有默认值）

### 这批提交的测试修复

这 7 个提交先只推了 gitee（gh 上没跑 CI），补推前本地 `cargo test --workspace`
有 11 条红，逐条修掉：

- **event_schema ×2**：`ToolMetadata` 的两个新 bool 不带 `skip_serializing_if`，每个
  tool_result 都多两个 `false`，金标快照当场红 → 改成 `skip_serializing_if = Not::not`
- **i18n 门禁 ×3**：新搜索诊断是硬编码英文（门禁 2），旧的 `tool.search.no_matches`
  成了孤儿 key，`ui.judge.*` 与代码里的 `core.judge.*` 对不上 → 七条新 key 接进
  `tool.search.*`（en 文案与原文逐字相同）、删掉孤儿 key、`judge` 块从 `ui:` 挪到
  `core:`
- **qcode-providers ×3**：`MAX_PARALLEL_READS` 4→10 与 `MAX_IDENTICAL_ROUNDS` 10→4
  的测试跟上新常量；`run_shell` 不再落进并行只读批（整树预映像没落盘就不能开跑）
- **qcode-tools ×3**：`path::tests::full_access_resolves_outside_every_root` 的布局
  写错（两个平级 tempdir，`../secret` 到不了 `outside/secret`）+ 期望值没
  canonicalize；grep 显示路径用非 canonical 根去 `strip_prefix`，macOS 上打成
  `@workspace//private/var/…`；`grep_literal_matches_dots_verbatim` 把第 1 行断言成
  第 2 行

### 验证

- workspace 全量：**1823** 项通过（0.28.0 时 1796）
- `cargo clippy --workspace --all-targets -D warnings`、`cargo fmt --all --check`
- `cargo deny check`：licenses / bans / sources / advisories 四项全过
- 双语 golden 92 项通过

## 0.28.0 — 2026-12-22

**内置技能包随二进制分发**（20 个外部技能包 + 原有 3 项，最低优先级自动发现）、
**超限提示拆成三张独立的卡**（成本 / 轮数墙 / 长对话，忽略状态各自持久化）、
**用户消息数上限独立成 `[agent] max_messages`**（默认 100，与单问题最大轮次解耦）、
**会话标题设置收敛为两项**、**界面语言移到外观页**、主窗口原生标题改回 QCode。
**没有破坏性变更**：`CONFIG_VERSION` 仍是 2，`EVENT_SCHEMA_VERSION` 仍是 14。

### 为什么是 minor 而不是 patch

- **新增内置技能包**：23 个技能（20 个新引入 + `example-skill` / `qcode-conventions` /
  `qcode-verify`）随二进制分发，新装机即可用；新来源 `builtin` 进发现链。
- **新增配置项** `[agent] max_messages`（默认 100），并把「长对话提醒」的触发口径
  从 `max_turns` 拆出来——行为变化，配置 schema 的键变多（仍是 v2，老文件照读）。
- 其余为界面调整与修复。

### 内置技能包（ADR-0116）

`crates/qcode-kernel/template/skill/` 下的技能包经 `rust-embed` 打进二进制，
**首次发现时幂等物化**到 `<data_dir>/skills/builtin/`（已存在的目录不覆盖：用户改过的
副本、上次跑过的结果都保留），作为发现链**最低优先级**来源——同名的外部技能
（global / user / config / imported / project）覆盖它。`SkillSource` 新增 `Builtin`
（`origin_label` = `builtin`）。

- 20 个新包做了去宿主化改写：工具名映射（→ `cargo` / `make` 等）、删除平台专属材料、
  技能间交叉引用改裸名、`docs/design` 路径本地化。逐项记录见
  [docs/design/EXTERNAL-SKILLS-PORTING.md](docs/design/EXTERNAL-SKILLS-PORTING.md)
- `builtin` 根与 global / user 根一样跟着家目录走：解不出家目录时不入列
- 内置技能不特殊：仍按 description 触发，`user-invocable` /
  `disable-model-invocation` 之类字段被忽略（不为 `using-superpowers` 的「会话开始强制
  加载」改核心代码）

### 超限提示：拆成三张卡，忽略状态各自持久化

原「已达上限」单卡被三个来源共用（轮次暂停 / 成本暂停 / 长对话），文案无法各说各的。
现在拆成三张独立卡片，忽略状态写进 `sessions/<id>/state.json` 的三个互不耦合的字段：

| 卡 | 触发 | 忽略 / 操作 |
|---|---|---|
| 成本卡 | 撞成本预算暂停 | 新建任务 / 忽略 |
| 轮数墙卡 | 撞 `max_turns` 暂停 | 暂停会话 / 忽略（豁免并立即继续当前回合） |
| 长对话卡 | 会话累计用户消息数 ≥ `[agent] max_messages` | 新建会话 / 忽略 |

- 旧的 `dismissed_round_hint` 删除（老数据由 serde 忽略，各卡重新弹一次）
- **卡片 A（轮数墙）的「忽略」**：引擎重置计数并继续当前回合（会话级豁免，持久化在
  `state.json`）；`no_progress`（连续同参调用）与 `max_cost_usd` 仍是兜底，不受影响
- **自动化回合豁免轮数墙**：定时任务投递的回合（无人值守）跳过 `max_turns` 暂停——
  用户没法过来点按钮；手动回合照常受限，与会话归属无关

### `[agent] max_messages`（默认 100）

用户消息数上限从 `max_turns` 中拆出来，与「单条消息内的模型调用次数上限」解耦；
设置页「执行者与上下文」新增整数项，GUI 的长对话提醒读它。

### 界面

- **会话标题设置收敛**：设置页 `[session_title]` 只留 `enabled` 与 `max_title_bytes`
  两个控件，其余 9 项不再展示、走内置默认值（键仍可解析、手改文件仍生效）。顺带补上
  这两个保留项的读写分支——此前整组字段在设置页读不到也写不进去。
- **界面语言移到外观页**并置首位（原在「执行者与上下文」页）；仍是 `config.toml` 字段，
  保存路径不变。
- **主窗口原生标题改回 `QCode`**：`a528381` 加自绘标题栏时把主窗口原生标题（任务栏缩略图
  / Alt-Tab 用）误写成设置窗口的 `gui.setup.window_title`，悬浮任务栏图标时缩略图显示
  「设置」。新增 `gui.main.window_title`；设置窗口保持「设置」。

### 这批提交的测试修复

7 个提交只推了 gitee，CI 没跑；补推前本地验证发现 2 条用例红——`8cb8125` 起内置技能
总是被发现，`crates/qcode/tests/skills_list.rs` 还按「只有用户技能」写的：

- `lists_global_configured_and_project_roots`：断言「6 个技能」→ 现在列出 6 个自定义 +
  23 个内置；改成「自定义在列 + `[builtin]` 在 + 总数 = 6 + 内置个数」（内置个数从输出
  数，加/删技能包不红）
- `reports_disabled_and_empty_discovery`：「没有发现技能」那一支现在只在解不出家目录时
  可达（内置根与 global/user 根都跟着家目录走）；新增 `list_without_home` 覆盖该分支，
  并断言有家目录时不再出现该文案

### 验证

- workspace 全量：**1796** 项通过（0.27.0 时 1790）
- `cargo clippy --workspace --all-targets -D warnings`、`cargo fmt --all --check`
- `cargo deny check`：licenses / bans / sources / advisories 四项全过
- 双语 golden 92 项通过
- 真机（Linux）已验：`qc skills list` 列出内置技能、会话内可激活

## 0.27.0 — 2026-12-18

**输入框能上下键翻历史了**（TUI + GUI，本会话已提交的问题）、**默认上下文窗口
128k → 512k**、**写盘统一行尾**（新文件 LF、已有文件保持原风格）、**tool 参数解析
失败的诊断带原文片段**、**会话标题生成后实时预览**、**任务切换不再全量读日志**
（590ms → 24ms）。另有一批折叠/滚动/子代理的界面修复。**没有破坏性变更**：
`CONFIG_VERSION` 仍是 2，`EVENT_SCHEMA_VERSION` 仍是 14（`event.rs` 这批零改动）。

### 为什么是 minor 而不是 patch

- **新增用户可见功能**：聊天输入框 Up/Down 翻阅本会话已提交的问题（`395ed9b`，
  配套设计文档 `docs/design/PROMPT-HISTORY.md`）——新能力，不是修错。
- **默认上下文窗口 128k → 512k**（`2108575`）：未显式配置 `[context] window_tokens`、
  模型也没声明 `context_window` 时，落到的默认值变了。这是行为变化（虽然配置键
  schema 没动）。
- 另有两处新能力：子代理展开态的正文框滚动上限 + 收起按钮、tool 参数解析失败的
  原文片段诊断。

### 输入框上下键翻历史（TUI + GUI）

本会话已提交的问题可以像 shell 历史那样捞回来，改个措辞再问一次不用重打。

- **TUI**（`qcode-ui-state`）：`App::prompt_history()` 从 blocks 反推已提交问题
  （新→旧，跳过 scheduled / question_reply）；`history_cursor` 0 = 空输入框，
  k>0 显示 `history[k-1]`。
- **GUI**（`qcode-gui`）：`HistoryUp` / `HistoryDown` 仅绑在聊天输入框；焦点不在
  那里或草稿非空时，把 `MoveUp` / `MoveDown` 派给焦点元素（多行草稿照样移光标，
  设置/搜索框行为不变）。游标随任务 park/install 交换，发送后归零。
- **触发矩阵**（`aec8d4d` 修）：Up/Down 只在「草稿为空」或「当前是未编辑的回显」
  时翻阅；用户在编辑回显或新输入时，只移光标。仅改动文本的事件清除历史标记，
  移光标不清。

### 默认上下文窗口 128k → 512k

`[context] window_tokens` 未配置时取模型声明的 `context_window`（硬上限）；两者
都缺才落到默认值，这个默认值现在是 **512000**（原 128000）。老配置里显式写了
`window_tokens` 的完全不受影响。

### 写盘统一行尾

`WriteFile` / `EditFile` / `patch` 落盘前做 `normalize_line_endings`：**新文件用
LF，已有文件保持它现有的风格**，替换文本自带的 CRLF 不会把整个文件的行尾翻一遍。
diff 按规范化后的内容计算。补了 3 条行尾归一测试。

### tool 参数解析失败：诊断带原文片段

流式 tool arguments 在流末一次性解析，失败时 serde 只告诉你停在哪、不说现场是
什么。新增 `diagnose::tool_arguments_error`：在错误与 `warn` 日志里嵌入错误位置
前后各 200 字符的窗口（按字符边界切，不会切碎多字节字符），区分两种失败形态——
`EOF while parsing`（流被截断）与 `trailing characters`（网关重放完整参数 /
模型收尾后继续说话）。`openai_compat` 与 `anthropic` 都改用它。

### 会话标题生成后实时预览 + 侧栏刷新

- 标题生成器在模型调用完成后、等锁落盘之前先把标题推给 UI（新增
  `UiEvent::TitlePreview` + `generate_title` 的 `on_title` 回调），侧栏立即显示；
  落盘后由 `TasksChanged` 权威刷新。CLI 无 UI 传 `None`。
- store 索引的 `last_seq` 覆盖 `TitleGenerated` / `RootsChanged` / `TaskRenamed`：
  `575a915` 的 `(id, last_seq)` 缓存依赖「日志增长即失效」，而索引此前只随
  `SessionStarted` / `TurnEnded` 更新，于是添加文件夹、改名、标题落盘后缓存命中
  旧条目、侧栏不刷新。只推进 `last_seq`、不动 `last_active`，不引起侧栏重排。
- 路径选择器不再静默吞掉对话框错误：记录日志并提示，区分「没选上」与「没显示」。

### 任务切换 / 列表刷新不再全量读日志

任务列表每次刷新（含每次切换任务）都曾对每个任务做整日志 `store.load()`。三个
结果按 `(id, last_seq)` 缓存（`last_seq` 来自 SQLite 索引，日志没增长就复用）：

- `store.task()` 的 roots/标题重建
- `has_scheduled_message` 扫描
- 无持久化标题时的 `title()`

实测 `refresh_tasks` 590ms → 24ms。

### 界面修复

- **折叠摘要按显示列宽截断**：CJK 全角计 2 列，统一 76 列后中英文摘要视觉长度
  一致（≈76 拉丁字符 / ≈38 汉字）。
- **中断回合全部收进宏观折叠**：最终答案的判定抽成 `final_answer_block`——只有
  正常收口（`Completed`，或老日志无 status）的回合才有最终答案；运行中 / `Cancelled`
  / `Failed` / `Paused` 的最后一个 answer block 是中途结果，必须跟宏观折叠收起。
- **折叠预览行补 `min_w_0`**：flex 子项不再用内容宽度把行撑出对话框，省略号正常触发。
- **子代理展开态正文框加滚动上限与收起按钮**：摘要 / 运行细节只在折叠态显示。
- **右侧内容区任意处滚轮滚动 transcript**（`d1a1553`）。

### steer 的两处修复

- `job_read` 现在也观察 steer 的中断 token：模型在轮询一个 detached 后台命令时
  收到 steer，会按同一条 SIGTERM/SIGKILL 阶梯杀掉它并报 `ToolStatus::Interrupted`，
  回合继续在下一步边界回答新指令，而不是等命令跑完。手动 `job_kill` 语义不变
  （`ToolStatus::Ok`）。
- 流式文本归属到它自己的 turn（`streaming_turn`）：steer 会同时打开两个 turn
  （A 与被插入的 B），每张卡片只渲染自己那份 live 文本，B 的回答不再重复写进 A
  的卡片。GUI 渲染侧用 `streaming_turn == Some(index)` 门控标题/折叠/live 行。

### 这批提交又只推了 gitee（第五次）

`3bc9851`…`d1a1553` 这 14 个提交只推了 gitee，GitHub 的 `main` 停在 `cde242c`
（0.26.0），CI 一次没跑过——两处 clippy（`cloned_ref_to_slice_refs`，`-D warnings`
直接红）和两条 `diagnose` 测试一直红着：

- `title.rs` / `platform.rs` 的 `&[x.clone()]` → `std::slice::from_ref(x)`
- `diagnose.rs::long_payload_is_clipped_with_ellipses`：载荷以 `"a"` 开头，serde
  不会报它断言的 `trailing characters`
- `diagnose.rs::byte_offset_reproduces_serde_columns`：断言 `contains("{{}}")` 是
  把 format-string 转义写进了字面量（真实载荷只有 `{}`）

已在 `da90605` 修。0.24.1、0.25.0、0.26.0 之后这是第五次——「只推 gitee 等于没跑
CI」这条账还在涨，**tag 之前确认两端 `main` 指同一 commit**。

### 验证

- workspace 全量：**1790** 项通过（0.26.0 时 1755）
- `cargo clippy --workspace --all-targets -D warnings`、`cargo fmt --all --check`
- `cargo deny check`：licenses / bans / sources / advisories 四项全过
- 双语 golden 92 项通过

## 0.26.0 — 2026-12-16

**消息可以打断正在跑的命令了**（steer：`run_shell` 立刻杀掉进程组、回合不结束、下一步
认领新指令），**模型能力终于生效**（`context_window` 当硬上限、`max_tokens` 当输出上限、
被截断自动续跑），**成本预算有两套提醒**（75% 预告卡 + 满值弹窗/暂停框），**同一厂商可以
装多个套餐**。另有一批执行过程与复制按钮的界面改动。**没有破坏性变更**：
`CONFIG_VERSION` 仍是 2，`EVENT_SCHEMA_VERSION` 仍是 14（`event.rs` 这批只改了注释），
会话存储换成每会话目录但老平文件惰性自动迁移。

### 为什么是 minor 而不是 patch

- **`steer` 是引擎新能力**：`ToolContext` 新增一次性的 interrupt token，`run_shell`
  观察它、杀进程组、报 `ToolStatus::Interrupted`，回合继续往下走。这不是修错，是加了
  一条以前不存在的控制流。
- **模型能力接线**：`[context] window_tokens` 从必填常量变成 `Option`——没配就取模型
  自己声明的 `context_window`（声明值是硬上限，超了会被 provider 拒收），两者都缺才
  落回 128000；`max_tokens` 同理，并新增「被 `MaxTokens` 截断且无产出时注入继续指令，
  连续 3 轮无产出才收口」。
- **成本预算两套提醒**：`budget_hint` 事件重新启用（只针对成本），GUI 加「预算接近
  上限」卡，撞成本预算时「已达上限」卡与对话流暂停框同时出现。
- 同厂商多套餐、复制按钮、目标状态卡、过程折叠等也都是新增行为。

### steer：打断正在执行的命令，回合不结束

以前用户想改主意只能点停止——整轮结束，之前的进度全废。现在有了「插话」：

- `ToolContext.interrupt`：一次性 token，由 inbox 在 steer 提交时触发；引擎在每个 step
  边界重新武装它。
- `run_shell` 观察它 → **立即杀进程组** → 报 `ToolStatus::Interrupted`；回合**不结束**，
  引擎在下一步边界认领新指令。
- 对话流末尾的 pending 单元**只投影已推送（steering）的消息**；排队消息交给输入框
  上方的队列 dock，去掉重复的「排队中」卡片。

`ToolStatus::Interrupted` 在 0.25.0 就存在（中断/取消渲染路径早有它），这批只是第一次
由 `run_shell` 真正产出——所以事件 schema 不用动。

### 模型能力生效

- `[context] window_tokens` 变 `Option<u64>`：显式配置优先且**不超模型能力**，未配置
  取模型声明的 `context_window`，两者都缺落回 128000（`effective_context_window`）。
  老配置里写了值仍然照用。
- 模型 `max_tokens` 作为请求输出上限的默认值；`anthropic` / `openai_compat` 的兜底从
  8192 提到 **393216**，避免网关默认值把长回答截断。
- `MaxTokens` 截断且本轮无产出时注入继续指令续跑，连续 3 轮无产出才收口。

### 成本预算的两套提醒

- **75% 预告**：`budget_hint` 事件恢复（**只针对成本**，轮次不再参与——轮次由前端的
  「已达上限」卡覆盖），GUI 新增「预算接近上限」卡，样式与已达上限卡一致。
- **满值**：撞成本预算时「已达上限」卡与对话流暂停框同时出现；撞轮次上限只弹「已达
  上限」卡。
- 「已达上限」卡的**触发口径改对**：`[agent] max_turns` 的原语义是「单条消息内的模型
  调用数」，普通问答永远到不了上限、卡片从不出现；现在按**对话轮数**（用户消息条数）
  超过配置 `max_turns` 触发。提示值两个来源（暂停 / 长对话）共用一张卡。

### 会话存储：每会话一个目录（老文件自动迁移）

`sessions/<id>.jsonl` → `sessions/<id>/session.jsonl`，外加 `sessions/<id>/state.json`
持久化会话级 GUI 状态（「忽略超限提示」重启不再弹，删会话时随目录一起清）。

旧平文件**第一次触碰时惰性迁移**（`rename`，原子），枚举 / 删除 / 列表两种形态都兼容。
迁移是原子的，不会出现「半迁移」的中间态。

### 同一厂商多个套餐共存

Provider 添加改成「Provider + 套餐」粒度（一个套餐 = 一个 route）：同厂商多套餐行全部
写入配置，切换套餐不再删掉同组其他行；添加选择框过滤已添加的套餐，厂商行在全部套餐
加完后隐藏。

顺带修了火山 Coding 套餐切协议时不联动 `base_url` 的 401（Anthropic 端点不带 `/v3`）。

### 执行过程界面

- **最外层折叠收拢中间结果**：非最终答案的中间结果块跟着最外层折叠收起 / 展开，最终
  答案始终展示（分步模式与老日志分支一致）。
- **展开时滚动锚点不跳**：先脱离列表尾部跟随、把锚点固定在当前视口行再重测，内容向下
  展开、折叠条保持原位。
- **15 行上限纵向滚动**：thinking / 工具输出 / 命令输出超过 15 行（或单行超长）时框内
  滚动（不显示滚动条），框底挂「收起」按钮。内层滚动区用 `ScrollBounce` 参与滚轮认领
  ——外层 `MessageScroller` 会在 capture 阶段截走滚轮。
- **终态默认整段折叠**：任务结束 / 中断 / 停止后执行过程默认折叠，终态状态行挂折叠
  箭头；`TurnFailed` 与 Stop 同步收口。
- **目标状态卡**：最新一轮 turn 内挂目标状态卡（可折叠 / 展开），显示轮次与阶段。
- **静默等待提示**：首 token 前显示「正在分析请求…」。
- **复制按钮**：挂在每轮最终结果底部——最近一轮显式展示、历史轮次悬浮浮现，支持
  纯文本 / Markdown / 整轮复制（`d5d3338` 把 0.25.0 删掉的 `copy_text` 模块加了回来）。
- **迟到回答**渲染成问答配对卡片（GUI / TUI），不再把 `reply_text` 原始 JSON 当用户
  消息展示。

### 其它修复

- 持续回复尾部分隔线与上方内容的间距（32px 底部间距用负上边距抵消，分隔线在出现执行
  过程文字后才显示）。
- `run_shell` 描述明确禁止递归扫描用户主目录 / 整盘。

### 这批提交又只推了 gitee（第四次）

`38bfb9e`…`c5109d8` 这 12 个提交只推了 gitee，GitHub 的 `main` 停在 `825bb62`
（0.25.0），CI 一次没跑过。补推后 `budget_pause` 的两条用例红——`6ed667c` 把会话日志
改成每会话目录，`resume_fork` / `sessions_delete` 的 helper 都跟着改了，只有
`budget_pause.rs` 的 `events()` 还在按平文件扫（新布局下 `extension()` 是 `None`，
一个事件都读不到）：

- `a_budget_pause_exits_75_and_continues_in_a_new_window`：`turn_ended` 数量 0 ≠ 1
- `raise_persist_writes_the_limit_back_to_the_config`：`session_started` 索引越界

已在 `f5a7eed` 修（两种形态都认）。同一批「只推 gitee」的账这是第四次了——0.24.1、
0.25.0、再就是这次。**tag 之前先确认两端 `main` 指同一个 commit**。

另外顺手把 0.25.0 记下的覆盖空洞补上了一半：`copy_text` 的纯函数随 `d5d3338` 回来了，
实现与删除前逐字节一致，`feb0d34` 用 `git show df48fff^:…/tests/copy_text.rs` 把 12 条
用例照原样复原。**选中 + 右键 + 菜单点击**那条新路径仍无自动化覆盖（多窗口交互测不了）。

### CI：删掉 ubuntu 上的 22 分钟交叉检查，release 加秒级版本闸门（ADR-0114）

不是产品行为，但每次 push 和每次发版都付这个成本，顺手一起改。

**`ci.yml` 的 `cross-target type-check`（只跑 `ubuntu-latest`）实测 21.1 分钟，其中一半
是重复、一半是空转。** 日志里它实际只做了三件事：

| 它想查的 | 真相 |
|---|---|
| `aarch64-apple-darwin` | 与 `test (macos-latest)` 的 clippy + 全套测试**完全重叠**，而且还只有 15/17 个 crate |
| `x86_64-apple-darwin` | 唯一独有的覆盖，同样 15/17 |
| 两个 `windows-gnullvm` | 装了 std 就被预检报 `not checked`（CI 没有 llvm-mingw），**每次都被跳过** |

被 `--exclude` 掉的 `qcode-gui` / `qcode`，正好占着全树 45 条 `cfg(target_os = "macos")`
里的 **27 条**——「cover 了」和「该 cover 的地方」错位。而且全树没有 `cfg(target_arch)`
分叉，两个 darwin triple 的差别只是 std 与 SDK slice。

改法：`x86_64-apple-darwin` 的 `cargo check --workspace --all-targets --target` 挪到
`test (macos-latest)`（宿主是 Apple，build script 走真分支，SDK 自带 x86_64 slice——
release.yml 就在同一台镜像上编 `darwin-amd64`），不需要 zig，覆盖面 **15/17 → 17/17**；
ubuntu 上删掉 `cache zig` 与 `cross-target type-check` 两步。实测 ubuntu job 47.7m →
约 27m（timeout 90 → 50），macos 40 → 60（多了跨 target 那一步）。

**`release.yml`**：

- 新增 `verify` job：tag 与 `Cargo.toml` 版本一致性检查原本在 `publish` 的 release notes
  步骤里——要等四个平台全编完才报错。挪到最前面，几秒就红。
- matrix **一行一个 target**：windows / macos 原先各在一行里串行编两个 target（0.25.0
  实测 windows 36m、macos 28m），拆开并行墙钟各减半；artifact 名带 target（两行 os 会
  重名）；job timeout 90 → 60。

### 验证

- workspace 全量：**1755** 项通过（0.25.0 时 1735，差额主要来自复原的 `copy_text` 12 条）
- `cargo clippy --workspace --all-targets -D warnings`、`cargo fmt --all --check`
- `cargo deny check`：licenses / bans / sources / advisories 四项全过
- 双语 golden 92 项通过
- 两个 workflow 用 ruby 的 YAML 解析过（矩阵行、needs、timeout），`bash -n` 过
- 空洞：复制菜单的交互路径无自动化测试（见上）

## 0.25.0 — 2026-12-11

**引导层从占位符变成三层**：系统提示词重写成行为准则、`AGENTS.md` 扩成三级发现并改为按
请求注入、子代理继承父会话指令、附两个内置技能模板。另有三处界面改动（执行过程顶部按终态
显示状态、答案复制改选中右键菜单、任务列表按活跃度排序）。**没有破坏性变更**：
`CONFIG_VERSION` 仍是 2，事件 schema 仍是 14，工具契约与配置键都没动。

### 为什么是 minor 而不是 patch

- **重写了 `SYSTEM_PROMPT`**：从一句占位符（"You are QC, a coding agent. Be concise…"）
  换成约 30 行的行为准则，分 Workflow / Verification / Efficiency / Language 四段。
  这改变**每一次会话**的模型行为——0.23.0 把「新增系统级能力」定为 minor，判据就是它。
- **`AGENTS.md` 从「只读工程根单文件」扩成三级发现**：用户级 → 工程级 → 嵌套，总预算
  仍是 32KiB。这是新增的用户可见入口，不是修错。
- 新增两个内置技能模板、子代理指令继承、GUI 子代理折叠——都是新能力而非修缺陷。
- 决策记录：[ADR-0113](./docs/design/DECISIONS.md)。

### 系统提示词：从占位符到行为准则

原文只有一句，注释自述「Replace it once the prompt layer exists」。模型除工具 schema 外
拿不到任何引导：不知道何时用 `subagent` / `create_goal` / `ask_user`，不知道先读文件再
动手，不知道改完要验证。症状不是「答得不好」而是**耗时长**——在不了解仓库的情况下反复
grep / 读文件试错。

新提示词只写「怎么工作」，不写项目事实（那是 `AGENTS.md` 的活）：

| 段 | 约束 |
|---|---|
| Workflow | 先读文件再动手；多步任务用 `todo_write` 摆出来；长任务用 `create_goal`；要人决策时 `ask_user` 而不是猜 |
| Verification | 改完跑对应检查再宣称完成；报告真正跑过的命令；工具结果与假设冲突时重读源码而不是重试同一调用 |
| Efficiency | 定向搜索优于广扫；不要重复同一个未变的调用；输出量与步骤相称 |
| Language | 用用户的语言回复 |

### `AGENTS.md`：三级发现，且**不进**系统提示词

`agents::load(config_dir, workspace, cwd)` 按顺序合并三级，总预算 32KiB（不是每级各 32KiB）：

1. `<config_dir>/AGENTS.md` —— 用户的个人规则，跨所有仓库
2. `<workspace>/AGENTS.md` —— 工程规则
3. `<workspace>/…/<cwd>/AGENTS.md` —— 工程根到当前目录之间每一层的子工程规则

两个关键决定（ADR-0113 §2 / §4）：

- **按请求注入一条 user 消息，而不是拼进 system prompt。** 拼进 system prompt 时仓库
  文件与产品准则同级，就有机会覆盖「不要伪造结果」这类准则；作为 user 消息则**低于**
  系统提示词。附带好处是稳定前缀（`SYSTEM_PROMPT` + 技能索引）不随 workspace 变，
  换仓库不失效。
- **安全边界逐层适用**：每个文件独立检查常规文件、**拒 symlink**、≤32KiB；cwd 在
  workspace 之外时嵌套发现返回空（不让 `../` 把工程外的文件拉进来）。超额时从头截断
  并附一条 `core.err.agents.truncated` 说明，**不静默**——静默截断会让人以为规则生效了。

### 子代理继承父会话的指令

`kernel/subagent.rs::build()` 新增 `agents_md` / `skills` 两个参数，`EngineSubagent` 把父
会话 turn 开始时的快照拷进子会话。委托的前提是子代理在**同一套规则**下工作：父代理带着
「本仓库用 `make check` 验证」干活、子代理却拿 `cargo build` 当验证，产出的结果还得再检查
一遍，省下的上下文又赔回去了。

继承的是**快照**不是实时重读（与父会话同语义）。子代理仍没有 `subagent` / `schedule` /
`ask_user` / `goal` 工具；`skill` 保留——读技能正文是纯增量。

### 两个内置技能

`qcode-conventions`（本仓库编码约定）与 `qcode-verify`（完成前验证清单），用 `rust-embed`
打进二进制（`qcode-kernel/template/skill/<name>/SKILL.md`），与 Provider / MCP 模板同一套
机制。**不放** `.qcode/skills/`：那是用户放自己技能的地方，产品升级不该往里写文件。

### 执行过程顶部按终态显示状态与用时

运行中隐藏（避免抖动），结束后固定显示：运行完成 / 已停止 / 异常中断 / 预算暂停，各带
总用时与无时长的兜底文案（`gui.transcript.stopped*` / `failed*` / `paused*`）。

### 答案复制改选中右键菜单

以前是「复制整轮答案（markdown 转纯文本）」，但用户实际想复制的是**选中那一句**。改为：
执行过程与执行结果构成窗口唯一的可选面，右键只在有文本选中时弹菜单（复制选中 / 全选），
无选中则不误弹。菜单放最后、跟随鼠标位置、靠右缘回收。

**这删掉了 `copy_text` 模块的两个纯函数**（`plain_text_from_markdown`、`turn_copy_text`），
原本由 `tests/copy_text.rs` 覆盖。新路径依赖 `TextSelection` + 真实窗口，而 `qcode-gui`
的测试拉不起窗口（`spike.rs` 的注释记着 gpui-kit 会撑爆 rustc 栈），所以这块**现在没有
自动化覆盖**，靠 `docs/design/DECISIONS.md` 里的手工清单。记在这里是为了记下这个空洞。

### 任务列表按活跃度排序

侧栏任务列表从「按 id」改成「最近活跃在前」：索引表加 `last_active` 列（RFC 3339，来自
日志尾事件），`ORDER BY last_active DESC, id DESC`。老索引带 `ALTER TABLE … DEFAULT ''`
迁移照用，缺列的历史行排序时靠后，直到索引从日志重建。另外「新建任务」直接跳到空白任务、
侧栏滚动条可见。

### 这批提交又只推了 gitee（第三次）

这 5 个提交（`c1bbb8a` / `3663717` / `df48fff` / `3c97ee3` / `d8fab4e`）有一段时间只推了
gitee，GitHub 的 `main` 停在 `22a6e61`（0.24.1），CI 一次没跑过——结果三处破损，两处
**直接编译不过**：

- `qcode-kernel/src/subagent.rs` 两个单测没跟 `build()` 的新签名（加了 `agents_md` /
  `skills`）：12 个参数传给要 14 个的函数（E0061），其中一处还把 `Some(sink)` 塞进了
  `agents_md` 的位置（E0308）
- `tests/subagent_inherits.rs` 的 `SubagentRunner` 是未使用 import，`-D warnings` 直接红
- `tests/copy_text.rs` 整条失效（模块已删，函数不存在）
- `qcode-tui` 的 `child_agent_progress_is_rendered_nested` 按旧行为写的：语义反转了
  （`collapsed_children` → `expanded_children`，子代理改为**默认折叠**、状态栏 `child
  folded` → `child shown`）

0.24.1 刚为同一件事写过一次，这是第三次。已经推两端让 CI 补跑。要根治得靠流程而不是
记性：**tag 之前确认两端 `main` 指同一 commit**，别只看 gitee。

### 验证

- workspace 全量：**1735** 项通过
- `cargo clippy --workspace --all-targets -D warnings`、`cargo fmt --all --check`
- `cargo deny check`：licenses / bans / sources / advisories 四项全过
- 双语 golden 92 项通过
- **空洞**：`copy_text` 的纯函数覆盖随模块一起消失，新复制路径无自动化测试（见上）

## 0.24.1 — 2026-12-10

五处 `fix` 加一处界面新增：**点「停止」不再崩溃**、**上下文压缩不再原地打转到把回合
搞失败**、提醒卡片改为排队仲裁（六类一次只显示一张）、执行过程折叠按「一个结果」分段
并让运行态摘要带细节、流式思考改按段落滚动；另外过程区顶部显示 LLM 重试进度。
**没有破坏性变更**：`CONFIG_VERSION` 仍是 2，事件 schema 仍是 14，`Delta` 的新变体
是进程内流式类型、不序列化。

### 为什么是 patch 而不是 minor

- 没有新能力、没有新配置键、没有改工具契约，事件 schema 也没动
- 一条 `feat` 是「把引擎本来就在做的重试显示出来」——行为集合不变，只是可见了；
  与 0.23.2 把「中断标记」挪到结果位置同一类
- 其余五条都是修已发布版本里的错，其中两条是**崩溃 / 卡死**级：
  点停止直接 panic、压缩循环到「上下文窗口已经超出」整轮失败

### 点「停止」崩溃

`mark_stopped` 对仲裁器调用 `clear(Question)`，而 `Question` 是**队列型**槽——`clear`
对队列型槽直接 `panic!`。于是每次点停止都是一次进程级崩溃。整队清空本来就由上一行的
`clear_questions()` 做完了，那行调用是多余的，删掉即可。

`arbiter.rs` 里这两条 panic 文案同时改成英文：它们是内部不变量（读者是开发者），按
`state.rs` 的 `invalid transition` 先例保持英文——而且门禁 2 用词法器扫全部字符串
字面量，**不认 `// i18n:keep`**，标注豁免这条在这里不成立。

### 上下文压缩原地打转（会话 `01M8AKRC…`）

现场（2026-12-10 03:30，会话 `01M8AKRC189KZPQ8EAQA8ZTX8Y`，quickjs-rs）：

```text
03:21:37  compaction  context_78_percent  before=219127  after=220491
03:30:11  compaction  context_78_percent  before=238980  after=240556
03:30:12  error       context_overflow    "compacting and retrying once"
03:30:33  compaction  context_overflow    before=240556  after=241797
03:30:34  WARN        turn failed         error=上下文窗口已经超出
```

三轮问题叠在一起。第一轮 176 / 177 各 130 次工具调用，两轮就是 20 万 token，而窗口
只有 128k。`keep_from(events, 2)` 的边界因此钉死在同一个 seq：**压缩变成了拿「区间
5..64779 的摘要」换掉「同一区间的旧摘要」**，上下文只增不减。一轮里压了 64 次，`before`
从 20 万一路涨到 24 万。

第二处是回放：`messages_from_events` 用 `is_replaced(seq)` 判断摘要是否被后来的压缩
覆盖，而 compaction **事件自己的 seq 在区间之后**，于是同一区间的 64 份摘要**全部**进了
上下文——每份都是「上次摘要 + 本轮进展」，越压越大。

第三处没有出错，只是没有兜底：压缩后仍超阈值时，引擎下一轮会再压一次，无限重复。

修法：

- `compact::plan` 按预算选档，`KEEP_LADDER = [2, 1, 0]`：两轮放不下留一轮，一轮放不下
  就只留最后一步（`step`，schema v14 才有；老日志退化成「最后一个 turn」）。摘要本身的
  预留 token 也计入预算。选档结果带 `over_budget`，最小档位仍放不下时如实说出来。
- `history` 增加「被后来的压缩覆盖」判定（按区间包含，不只看 seq），同一区间反复压缩时
  只有最新那份摘要进上下文。
- `turn` 在压缩后仍超阈值时记一条 `compaction_insufficient` 并关掉本轮剩余压缩，不再
  每轮白花一次模型调用；provider 的 `context_overflow` 强制压缩 + 重试仍是兜底。

测试：`compact::tests::plan_gives_up_kept_turns_until_the_estimate_fits`（选档）、
`the_smallest_rung_keeps_only_the_newest_step` / `…_without_steps`（最小档位）、
`history::tests::a_later_compaction_of_the_same_range_supersedes_the_earlier_summary`
（重复摘要）、`qcode-providers/tests/compaction.rs` 的
`a_long_turn_is_compacted_towards_a_smaller_kept_window_instead_of_looping`（端到端：
一轮里只压一次、边界真的往后走、上下文里只有一份摘要）。后两条都做了先红后绿验证。


`mark_stopped` 对仲裁器调用 `clear(Question)`，而 `Question` 是**队列型**槽——`clear`
对队列型槽直接 `panic!("队列型槽请用 clear_questions")`。于是每次点停止都是一次
进程级崩溃。整队清空本来就由上一行的 `clear_questions()` 做完了，那行调用是多余的，
删掉即可。

`arbiter.rs` 里这两条 panic 文案同时改成英文：它们是内部不变量（读者是开发者），
按 `state.rs` 的 `invalid transition` 先例保持英文——而且门禁 2 用词法器扫全部字符串
字面量，**不认 `// i18n:keep`**，标注豁免这条在这里不成立。

### 提醒卡片排队仲裁（`AlertArbiter`）

权限 / 提问 / 报错 / 预算 / 命令输出 / restoring 六类卡片以前各自抢位置，同时到达时
叠在一起、底部被遮住。现在统一进一个仲裁器：一次只显示一张，其余按到达顺序排队，
关掉最前面那张后自然露出下一张。Esc 只关闭最前那张（移除 `output_focus` 这个独立
焦点概念）。

### 执行过程折叠改按「一个结果」分段

以前按 step 拆折叠单元，于是「思考 + 三个工具调用」被切成四段，读起来像四次独立
动作。现在按**一个 content 结果**分段：结果之间的 thinking / tool 全部合并成一个
折叠组，封口后定型为宏观摘要。运行中的折叠条显示细节（「正在运行命令 · 参数」
「正在思考 · 最新段落」），完成后回落宏观摘要；展开后内层 thinking / tool 行默认
再折叠一层，需要单独点开。摘要阈值统一收到 76 字符。

### 流式思考按段落滚动

0.24.0 的滚动窗口是「写满一行停 1s，从末尾往前找最近标点续追加」——遇到长句没有
标点时窗口卡住不动。改成按段落滚动摘要：以段落为最小滚动单位，去掉标点回跳的
滚动窗口状态。

### LLM 重试进度可见

引擎从 0.23.2 起就在做「5 次、1s 起步、封顶 8s」的重试，但界面上完全看不出来——
用户只看到转圈。现在过程区顶部（与总用时行同层）显示已尝试 / 剩余次数与倒计时：

- `Delta::Retry { attempt, max_attempts, delay_ms }`，`stream.rs` 在退避等待**之前**
  emit
- `App.retry: Option<RetryInfo>`（含 deadline），首个 token / 回合收口时清理
- 倒计时由 deadline 现算，不存 tick

### 这批提交一度只推了 gitee

上面五条 `fix` 加上 0.24.0 之后的 `c976d75`，有一段时间只推了 gitee，GitHub 上的
`main` 还停在 `1847204`——于是 CI 一次都没跑过，三条门禁问题一直没被发现，其中
一条是**测试直接编译不过**：

- `qcode-ui-state/src/tests.rs`：`app.retry.expect(...)` 把 `Option<RetryInfo>`
  move 走，后面又 `app.retry.is_none()` 借用 → `E0382`
- 门禁 2（裸中文）：`arbiter.rs` 的两条 panic 文案（见上）
- 门禁「声明了但没人引用」：`4c8ae66` 把 `app.elapsed.took` / `app.elapsed.step`
  的用法换成了 `task_running` / `task_done`，旧 key 留在 `app.yml` 里没人删

这就是 README 那段「只推一个远端等于没跑 CI」第二次咬人。教训照旧：**tag 之前先
确认两端 `main` 指同一个 commit**，别只看 gitee。

### 验证

- workspace 全量：**1742** 项通过（0.24.0 时 1725）
- `cargo clippy --workspace --all-targets -D warnings`、`cargo fmt --all --check`
- `cargo deny check`：licenses / bans / sources / advisories 四项全过
- 双语 golden 92 项通过

## 0.24.0 — 2026-12-10

分步展示与 goal 长任务：事件 schema `13 → 14`，一次模型调用成为日志里的一等坐标，
GUI 按步折叠、每步各显示自己的耗时；`create_goal` / `goal_update` 让一条消息能跨自动
续跑轮次跑完长任务，默认 8 轮、新增 `[goal] max_goal_rounds` 配置键。另有两处 `fix`：
Windows 文件 / 目录选择器被主窗口遮挡且会卡死 UI、中文输入法补丁换基座到上游 0.5.1。
**没有破坏性变更**：`CONFIG_VERSION` 仍是 2（`[goal]` 整段可选），事件 v14 的两个新
字段都是 `#[serde(default)]` 的加性字段，老日志与老配置照读。

### 为什么是 minor 而不是 patch

- 新增系统级能力：goal 长任务的跨轮自动续跑（`qcode_core::goal` 的投影重放与
  `should_continue`）、`step` 事件坐标（ADR-0111 / ADR-0112）
- 新增用户可见入口：GUI 分步折叠与每步耗时、goal 卡片与轮次上限提示、thinking 单行
  实时滚动
- 新增模型可见工具：`create_goal` / `goal_update`——工具契约变了，这是 patch 装不下的
- 新增配置键：`[goal] max_goal_rounds`
- 事件 schema `13 → 14`（加性，但版本号动了）

### 分步展示：`step` 成为事件坐标（ADR-0111）

一次用户消息里可能有十几次模型调用，每次带自己的 thinking 与若干工具调用。以前事件
只有 `turn`（一条消息）和 `seq`（一个事件）两个坐标，中间那层「这是第几次模型调用」
没有落盘——引擎里的循环计数器 `turns` 只是个局部变量。于是 GUI 只能把过程行平铺，用
一个大折叠收起全部，用户看到「执行过程 · 23 项」却分不清哪些属于同一步。

`Event` 加 `step: u32`（`#[serde(default)]`，`0` = turn / 会话级事件），`SessionWriter`
持有当前步号、`append` 时继承；引擎在 `turns += 1` 之后立刻 `set_step`。压缩重试会
`turns -= 1` 再重来，因此不会产生重复的步号或悬空的边界事件。

`qcode_ui_state::Step { step, blocks, started_at, ended_at }` 按步归组，`blocks` 仍是指向
`App.blocks` 的下标（不复制内容），耗时取自该步首末事件的时间戳。GUI 每步一个折叠区，
默认收起，手动展开过的步在本轮内保持展开。

### goal 长任务：`create_goal` / `goal_update` + 自动续跑（ADR-0112）

`[agent] max_turns` 限的是一次 `run_turn`，而真长任务需要几十轮、每轮还要重读现场。
ADR-0106 解决了「超时不杀」，ADR-0059 解决了「到点开跑」，都没解决「跑着什么」——
缺的是跨 turn 的目标。

- **目标是会话状态，不是文件**。唯一的持久副本就是 `create_goal` / `goal_update` 的
  `tool_call` 事件，`goal::projection(events)` 重放一遍就回来了。恢复会话、压缩、审计
  全都天然正确，不需要新表、不需要迁移。
- **只有成功的调用生效**：被拒绝或失败的 `goal_update` 什么都不改（与 `todo_write`
  同一套推理）。
- **续跑是注入一条带标记的用户消息**：`UserMessage.goal_round: Option<GoalRound>`
  （加性），内容是 `CONTINUE_PROMPT`——明确告诉模型「这是自动续跑，不是新的提问」。
  `rounds_started` 由日志里最高的 `goal_round` 推出，因此续跑次数与事件日志永远一致。
- **三端各自驱动**：CLI / TUI / GUI 在 turn 结束后问一次 `should_continue`，有值就以
  新一轮再开。paused / blocked / complete / 达上限四种情况都不续。
- **goal 进 system prompt**，所以没有 `goal_read` 工具：模型始终知道 objective、phase
  与进度。空 goal 返回空串，无 goal 的会话 system prompt 逐字节不变。
- **子代理不许建 goal**：`GOAL_TOOL_NAMES` 与 `schedule` / `ask_user` 一起从子代理注册表
  剔除——子代理不驱动续跑，声明了也没人执行。

### `[goal] max_goal_rounds`（默认 8）

自动续跑是无人看着的烧钱行为（每轮 = 一整个 turn 的模型调用加工具执行），所以默认保守
取 8。三处闸门：`[goal] max_goal_rounds`（用户）、`create_goal(max_goal_rounds)`
（模型，**优先于配置值**）、`[agent] max_cost_usd`（整体上限）。

配置值是**默认值不是天花板**，这是有意的：工具契约告诉模型可以提高上限让 blocked 的
goal 继续（`goal_update(edit, max_goal_rounds)`），若配置是天花板那句话就是假的。达上限
时停下来问人，不静默结束——GUI 文案直接指出两条出路。

### thinking 默认折叠 + 实时滚动

流式思考以前强制展开，长思考会把对话流顶下去。现在默认折叠成一行，内容随流式更新；
写满约一行（48 字）后停留 1 秒，再从末尾往前找最近标点、把窗口起点挪到标点之后，
于是新内容继续追加而单行不换行、超长宽度以省略号截断。用户手动展开过则保持展开。

### Windows 文件 / 目录选择器改用 GPUI 进程内原生对话框

以前是 PowerShell 子进程 + WinForms 弹模态框，两个问题：Alt+Tab 切回来时对话框被
qcode 主窗口压在下面找不着；主线程同步等待子进程退出，UI 直接卡死。

改用 GPUI 自带的 `prompt_for_paths`（进程内 `IFileOpenDialog`，后台线程 + `DialogOwner`）：
对话框从属 qcode，Alt+Tab 只在 qcode 与其他程序之间切换，切回时对话框必在最上层；同时
绕开了模态循环里窗口消息对 `App` 的双重借用崩溃。`platform.rs` 移除自研 `IFileDialog`
与 owner 参数，新增统一的异步入口 `pick_path_into`（Windows 走 GPUI，mac / linux 保留
`osascript` / `zenity`），六个调用点改为 `cx.prompt_for_paths` + `cx.spawn` 回传。

### 中文输入法补丁换基座到上游 0.5.1

`vendor/xim-ctext` 之前是在上游 0.3.0 上重写解码器（+400 行）。上游 0.5.0/0.5.1 已经把
那次崩溃修掉了——GL/GR 分开跟踪，GB 2312 / JIS X 0208/0212 / KS C 5601 / JIS X 0201
片假名 / ISO 8859-1…16 全部支持，ADR-0051 记的那几串 Xlib 真实输出不补丁也能解对。
自研解码器因此作废。

但 fork 还不能删：0.5.1 把两个 `Err` 写进了文档契约（坏 UTF-8 段、未知多字节字符集置到
GL），而 `zed-xim` 那三处 `.expect()` 在事件循环上。穷举 4864 组 1–4 字节含 `0x1B` 的输入，
0.5.1 有 6 组返回 `Err`；补丁后 0 组。所以改成「0.5.1 源码 + 那两处改有损」，补丁面积
从「重写解码器」缩到两行，上游后续的解码改进自动拿到。

`version` 仍写 `0.3.0`，这是个必须维持的谎：`zed-xim` 要求 `^0.3.0`，patch 版本落在
区间外时 cargo 只 warn 一句就静默回落，构建成功而崩溃回归。CI 那条
`xim-ctext patch is in effect` 就是为这个模式准备的。

`cargo test -p xim-ctext`：20 条全过（上游 18 + 固化 ADR-0051 那四串字节的
`qcode_adr_0051_xlib_bytes` + 穷举的 `qcode_never_fails`）。

### 门禁第一次跑到这次改动上，翻出三件事

这批提交一直只推了 gitee，GitHub 上的 `main` 还停在 `2ebc0fa`（0.23.1），
所以「CI 绿」从来没在这批代码上验证过——README 里那段「只推一个远端等于没跑
CI」说的正是这个。补推之后三条一起红：

- **一条测试依赖开发机的环境变量。** `gui::backend::tests::a_route_reports_whether_it_takes_pictures`
  直接用 `std::env::var` 判断 `DEEPSEEK_API_KEY` 在不在：开发机上导出了，绿；
  CI runner 上没有，`resolve` 报 `MissingKey`，用例拿到 `None` 而不是 `Some(false)`。
  改法不是「让 CI 也导出个 key」——那样只是把依赖藏起来：`route_images` 拆出
  `route_images_with_env(config_path, route, model, env)`，生产路径喂
  `std::env::var`，用例喂一个只认 `DEEPSEEK_API_KEY` 的假环境（`config::resolve`
  本来就把 `env` 当参数，这里只是把同一道缝露出来）。顺带补一条用例钉住
  「解析不出来时返回 `None`」——调用方据此保留上一次的答案，而不是猜一个。
  踩到的坑记在用例注释里：假环境不能对**任何**变量名都答 `Some`，`resolve` 还会
  问 `QCODE_BASE_URL`，全域答 `Some` 会把 `test-key` 当成 base_url。
- **`cargo deny` 的 licenses 红在 `BSL-1.0`。** gpui 0.13 带来 `notify 9` →
  `xxhash-rust 0.8.21`，Boost 1.0 没在白名单里。BSL 是 OSI 认可、只看署名的宽松
  许可，加进 `deny.toml` 并注明来源。
- **两个 job 撞上超时被「取消」，而不是失败。** gpui 0.13 把构建时间抬了一档：
  `ci` 的 macOS test job 从 28m 涨到 30m+（上限 30），`ci` 的 windows-build 与
  `release` 的 windows build 都跑到 40m04s（上限 40）——release 那次 x86_64 单独
  编了 20m50s，aarch64 还没编完就被掐，publish 因此 skipped，**一个产物都没发
  出来**。而「取消」不发失败通知，从外面看只是「还没发出来」，正是 `release.yml`
  里 v0.8.7 那段注释预警过的情形。
- **撞一次不够，第二次才看清真正的分布。** 先按「取 1.4–2 倍」把 `ci` 的 test
  job 整体抬到 50m；重发之后 `release` 全绿（Windows 38m44s，publish 产出 24 个
  资产），但 `ci` 的 `test (ubuntu-latest)` 又在 50m17s 被掐——这次掐在第 15 步
  `cross-target type-check`，而不是测试本身。对比两次实测：

  | 步骤 | 12-04（gpui 0.10） | 12-08（gpui 0.13） |
  | --- | --- | --- |
  | clippy | 3.0m | 8.4m |
  | test | 9.4m | 17.0m |
  | cross-target type-check | 12.6m | >17.7m（未跑完） |
  | job 总计 | 30m | >50m |

  上一次它只跑 22m 就红，是因为在第 10 步 `test` 就失败了、根本没走到交叉检查——
  「短」成了故障的副产品。三行的耗时差一个步骤而非噪声：只有 `ubuntu-latest` 跑
  那 7 个非宿主 target 的类型检查。所以不再用一个数字盖整个矩阵，改成按行取
  `matrix.timeout`：macos 40m / ubuntu-latest 90m / ubuntu-24.04-arm 30m，
  `ci` 的 windows-build 70m、`release` 的 build 90m。


### `qc run` 偶发「会话已经以写入方式打开」

会话标题生成在回合开始**之前**就启动（设计如此：让标题的模型调用与回合重叠，回合结束
即可落盘）。它落盘时要拿会话锁，只占几毫秒；可那几毫秒正好可能落在回合抢锁的窗口里，
回合就把「标题写了个标题」当成「另一个进程在跑这个会话」，直接
`error: 会话已经以写入方式打开：<id>` 退出。并行跑测试时尤其明显
（`sessions_delete` 里那几条 `new_session` 约 1/10 概率整条挂掉）。

修在容忍的一侧：`SessionWriter::resume` 给 `Locked` 一个 300ms 宽限（10ms 一探）。
真正的并发 turn 会一直占着锁，宽限过后照旧报 `Locked`，行为不变只是晚了 300ms；
标题那种毫秒级占用则被让过去。两条相反方向的测试各钉一边：
`a_brief_foreign_lock_holder_does_not_kill_the_turn`（50ms 占用者不挡回合）与
`a_turn_that_never_lets_go_is_still_reported`（一直占着仍然拒绝）。

### 依赖与安全

`serde` / `serde_core` / `serde_derive` `1.0.229` 在 12-09 被 crates.io yank，`cargo-deny`
的 advisories 一项因此变红（`error[yanked]: detected yanked crate`）。与本次改动无关，
是上游漂移；`cargo update -p serde` 升到 `1.0.230` 后四项恢复通过。

### 验证

- `cargo test -p xim-ctext`：20 条全过（上游 18 + 固化 ADR-0051 那四串字节的
  `qcode_adr_0051_xlib_bytes` + 穷举 4864 组的 `qcode_never_fails`）
- workspace 全量：**1725** 项通过（0.23.2 时 1708；+8 来自 xim-ctext 12→20，
  +9 是本期新增的 goal / config / writer / i18n 用例）
- `cargo clippy --workspace --all-targets -D warnings`、`cargo fmt --all --check`
- `cargo deny check`：licenses / bans / sources / advisories 四项全过
- 双语 golden 92 项通过
- i18n 两条棘轮门禁：`[goal]` 与 `[shell]` 进已知键表后不再自报未知键，`[shell]`
  那条是 ADR-0064 起就存在的假告警（合法段落被当成拼写错误），一并修掉

## 0.23.2 — 2026-12-08

三处 `fix` 加两处界面重排：网络抖动先被重试吸收、窗口不再每启动一次就往上爬、
命令输出不再被当 Markdown 渲染，提问面板与定时任务详情浮窗重新排版，中断改在结果
位置标注。另外 `[agent] max_turns` 默认值 64 → 100，并修掉 gpui 0.13 升级在门禁上
翻出的三件事（一条依赖环境变量的测试、一条 license 白名单、两个被超时掐掉的 job）。
**没有破坏性变更**：`CONFIG_VERSION` 仍是 2，事件 schema 仍是 13，新增的只有
i18n 文案。

### 为什么是 patch 而不是 minor

没有新能力、没有新配置键、没有改工具契约与事件格式。两条 `feat` 都是 GUI 外观重排
（提问面板的排布、中断标记的位置），行为集合不变；`max_turns` 只是默认值上调，
`--max-turns` 与 `[agent] max_turns` 照旧可覆盖，防跑飞兜底不变。

### 网络重试：3 次 250ms → 5 次 1s 起步

引擎只在第一个 token 之前重试，过去是 3 次、退避 250ms 起步。桌面端因此经常先弹
网络失败横幅，而实际上再等一两秒请求就通了。

现在 5 次、1s 起步、指数增长封顶 8s（总窗口约 23s），短暂的网络抖动先被重试吸收，
横幅只在全部尝试都失败之后出现。服务端给了 `Retry-After` 时仍以它为准，测试照旧
用零延迟保持快速。

### 窗口每次启动都往上爬

Windows 上 `window.bounds()` 返回的是「外框原点 + 客户区尺寸」的混搭。存进 `gui.json`
之后又按客户区换算回外框恢复，每次启动都把窗口上移半个隐形边框的高度；反复启动
就一路往上爬，直到工具栏跑到桌面之外。

- 保存侧改存 `window_bounds().get_bounds()`，与恢复路径读的 placement 矩形对称，
  不再做混搭换算。
- 恢复侧新增 `clamp_into_visible`：把原点钳进 `primary_display()` 的可见区域
  （放不下时从原点对齐），换显示器或历史漂移都不会再把工具栏顶出屏幕。

### 命令输出不再走 Markdown

工具输出（尤其 `run_shell` 的命令输出）被当成 Markdown 渲染：`git diff` 的 `-` / `+`
行变成列表圆点、`#` 行变成标题且字号变大、`**` 变成加粗、整体还被灰框框住。现在
统一以 mono 纯文本原样展示，同时移除不再使用的 `looks_like_list`。

### 提问面板重排

- 四个卡片（提问 / 报错 / 提示 / 权限）统一宽度 0.9；跳过 / 提交等按钮在右下角，
  题号 / 进度在左下角且从 1 起算
- 不再显示模型填的 header / detail 客套话（「开场问题」「随便选一项…」）
- 选项改成左对齐无边框行，悬浮整行变灰；单选 / 多选标记改用固定尺寸图形
  （方框 / 圆点，选中为黑色），不再用 `☑` / `☐` 字符以免把行高撑高
- 「其他」与它下面的输入框同一行、常驻显示；所有手动输入统一只保留下边框
- 题目文字前标注（单选）/（多选）（新增 `gui.question.single` / `multi`）
- 题目与选项超长时在剩余宽度内换行；周期题的手动输入字段（interval / monthly / cron）
  同样改用下边框样式

### 定时任务执行详情浮窗

信息行的 value 字号从 `BODY_SIZE`(15) 降到 `SECONDARY_SIZE`(13)；任务内容盒不再固定
`relative(0.60)` 高度，改为 `flex_grow` + `min_h_0` 撑满剩余高度——字数少时留白在盒内，
盒外不再有底部留白，内容多时照常滚动。

### 手动中断改在结果位置标注

回合以 `Cancelled` 结束时，在结果位置（答案区 / 空白处）显示一行带中断图标的灰字
「手动中断」（新增 `gui.transcript.tool_aborted`），过程容器头部与工具行头部不再
出现裸英文 `cancelled` 标签（`done` / `failed` / `running` 照旧）。工具输出仍按纯文本
原样展示。

### `max_turns` 默认 64 → 100

单条消息内允许的模型调用次数上限提高，给勘察 / 技能类长任务留更多余量。
`--max-turns` 与 `[agent] max_turns` 仍可覆盖，同工具同参数连续 3 轮的跑飞兜底不变。
`config/tests.rs` 里的默认值断言与用例名（原名还写着 eight）同步更新。

### 验证

`fmt --all --check`、`clippy --workspace --all-targets -D warnings`、workspace 全量
测试、双语 golden（92 项）通过；`cargo deny check` 的 bans / licenses / sources 三项
通过（advisories 一项因本机取不到 `RustSec/advisory-db` 无法离线复核，不是本期引入
的告警）。GUI 那条用例另外用 `env -u DEEPSEEK_API_KEY` 单跑过，确认它不再依赖开发机
环境。

第一次全量测试是「假绿」：本机 `DEEPSEEK_API_KEY` 有值，隐藏了上面那条依赖。之后
按 CI 的环境（无 key）复跑才暴露，修法与上面一致。

## 0.23.1 — 2026-12-08

四处「明明配置对了，行为却不对」的修复：中文会话的上下文压缩从不触发、provider
拒了上下文就整轮失败、界面挂着一个几天前的旧预算提示、以及从预设添加的 provider
被悄悄冻成「不支持图片」。**没有破坏性变更**：`CONFIG_VERSION` 仍是 2，事件 schema
仍是 13，`compaction` 事件只多了一个新的 `trigger` 取值（旧值照旧写、照旧读）。

### 为什么是 patch 而不是 minor

全是 `fix`：没有新能力、没有新配置项、没有改工具契约。新读的字段本来就是加性的
（`trigger` 的取值是字符串，读者从没穷举过它）。

### 中文会话的压缩从不触发（ADR-0060 估算口径）

`estimate_tokens` 一律按「字符数 / 4」算。拉丁文本差不多是这个比例，汉字不是：一个
汉字约一个 token。40 万字的会话估出来 10 万，在 128k 窗口下永远够不到 78% 的阈值，
于是压缩一次都不跑，一直发到 provider 直接回 `context_overflow`。

现场（2026-12-08 07:14，会话 `01M8AKRC189KZPQ8EAQA8ZTX8Y`）：

```
23:14:13  error compaction_empty  "summarizer returned no text"
23:14:16  WARN  turn failed error=上下文窗口已经超出
```

现在按字符类分别算：CJK 一字符一 token，其余四字符一 token（宽字符区间取东亚宽度
表那一组：汉字 / 假名 / 谚文 / 全角标点及其扩展区）。

### `context_overflow` 不再终结整轮

`ProviderError::ContextOverflow` 在 provider 层分得好好的，引擎却从没读过——直接让
整轮失败，连同用户的下一条消息一起没了。估算靠不住的时候，provider 的这一声拒绝是
唯一可信的信号，它不该等于「这一轮失败了」，而该等于「该压缩了」。

现在捕获它、强制压缩一次（跳过阈值判断、`trigger = "context_overflow"`）再重发；被
拒的请求不产生 token，所以那一圈不计入 `max_turns`。只给一次机会：压缩完还被拒说明
这会话确实放不下了，如实报错。

摘要本身拿不到时也分两种：主动（阈值）压缩失败就本轮放弃压缩，免得每圈白花一次
调用；被拒之后的强制压缩没有退路，退化成确定性省略
（`compact::ELIDED_SUMMARY`）——丢的是旧上下文，不是这一轮。

### 摘要预算 1024 → 4096

推理型模型先花预算推理，正文没写就以 `MaxTokens` 收尾，`blocks_text` 取到空串，看
起来像压缩器坏了。过去 12 天这条路径命中 78 次（成功压缩 236 次），约四分之一概率。

同一个毛病 12-07 刚在会话标题那边修过（`c4519d9`：64 → 256 并接受 `MaxTokens` 截
断），但那次只改了 `title.rs`，压缩这条没跟上。

### 预算提示不再跨轮残留

界面上一直挂着「预算接近上限 已用 48/64 轮」，而 `[agent] max_turns` 早已改成 1024、
当天那一轮一次工具都没调过。

`budget_hint` 被存成了会话级常驻字段，写进去之后再没任何地方清它：`turn_started` 只
建 Turn，`turn_ended` 只关 Turn，GUI 的渲染条件也只判断「没有 paused_turn」和「没被
叉掉」。于是回放一个几天前跨过 75% 的会话，最后一条 `budget_hint` 就永久挂在状态上，
指向一个当天根本没生效过的上限。

实测（回放会话 `01M85VREFFEYZ9S5V2SEV24MVN.jsonl`，3396 条事件）：修复前
`Some(BudgetHint { turns: 48, max_turns: 64, … })`，修复后 `None`。

改动：`TurnStarted` 分支清 `budget_hint`（清除点选在这里而不是 `turn_ended`，因为
TUI 的暂停状态行要在回合结束后仍读它显示「已用 N/M 轮」），GUI 渲染加
`status.running` 条件。

### 从预设添加的 provider 丢掉图片能力

`add_provider_preset` 建行时只给了 `stream_usage` 这一列，而保存路径把**缺失的
`images` 格读成 `false`**（`unwrap_or(false)`），于是「从预设加一个 DeepSeek」这一次
保存就往 `config.toml` 里冻进 `images = false`，覆盖掉 catalog 的 `true`。之后每张图
都被引擎换成「[image omitted: this model accepts text only]」，而配置文件里那一行看
起来像是用户自己关的。

DeepSeek 确实收图（2026-12-08 实测：一张 1×1 PNG 走 `/v1/chat/completions` 得到
`HTTP 200`，218 prompt tokens）。

- 新增 `images_from_row(name, Option<bool>)`：行里没有这一列 = 继承 catalog，不是关
- 预设行补上 `images` 列，开关显示的就是 catalog 的答案
- 输入框贴图/选图时，若当前路由收不了图，当场提示一句（`gui.session.image_not_seen`），
  而不是等模型开始念占位串才发现；切路由时按新路由重算（`Backend::images`）
- 修法针对的是**以后**的保存；已经被冻成 `images = false` 的配置要手工删掉那一行

### 依赖与安全

- **`serde_json` 1.0.154 → 1.0.157**：RUSTSEC-2026-0649，从 `Map<String, Value>`
  反序列化 `RawValue` 会跳过 JSON 校验，能让 `role:"user"` 反序列化出来变成
  `role:"admin"`。
- `deny.toml` 里 8 条豁免已失效（`paste` / `instant` / `rustls-pemfile` /
  `rustybuzz` / `ttf-parser` / `zvariant` / `zbus_names` / `zvariant_derive`）：crate
  还在依赖树里，但公告的修复区间已覆盖锁定版本，逐条都报 `no crate matched advisory
  criteria`。清掉，保留 chrono 那一条（全版本失去维护、无可升级版本）。

### 测试本身的修复

- **11 条 `qc` CLI 用例被标题调用打乱**：`c4519d9` 把 `[session_title] enabled` 的
  默认值改成 `true`，标题生成因此多花一次模型调用，而 mock provider 的脚本是按调用
  顺序发的。这些用例还没钉 `QCODE_CONFIG`，读的是开发者自己的配置——于是「本机绿、
  全量门禁红」。现在各自钉死临时配置。
- **locale 竞态**：`providers::loopback` 的两条用例在进程里 `pin_for_tests()` 钉中文，
  而同一进程的 `config::tests` 断言英文文案，谁先跑谁赢，随机变红。改成按当前语言取
  `tr()` 文案，不再钉。

### 验证

`fmt --all --check`、`clippy --workspace --all-targets -D warnings`、workspace 全量
测试、双语 golden（92 项）、`cargo deny check`（四项全过）、Windows 交叉 type-check
全绿。

其中两条测试先红后绿：把 `ContextOverflow` 捕获分支摘掉，压缩测试以
`run turn: Provider(ContextOverflow)` 失败（正是现场那条报错）；只回退
`apply.rs`，预算提示测试报
`the previous turn's hint leaked into the new one: Some(BudgetHint { turns: 48, … })`。

## 0.23.0 — 2026-12-04

模板化版：Provider / MCP / Skill 三类对象统一由模板管理，模板可导入可导出，外部模板
覆盖同名内置；Skill 支持 zip / tar.gz 归档导入。同时把 GUI 的骨架补上——自绘标题栏、
应用/编辑/查看菜单、全局搜索，设置页三处「管理模板」弹框。**没有破坏性变更**：
`CONFIG_VERSION` 仍是 2、事件 schema 仍是 13，`DeliveryReceipt` 的新字段是
`#[serde(default)]` 加性字段，旧的 `tasks.json` 与旧会话日志照常读。

### 为什么是 minor 而不是 patch

- 新增系统级能力：三类对象的模板管理、模板仓导入导出、归档导入
- 新增用户可见入口：自绘标题栏与菜单栏、全局搜索、管理模板弹框、提问面板的「其他」
- 没有删字段、没有改配置格式、没有改事件 schema

### 模板化：Provider / MCP / Skill 统一管理（TEMPLATES.md）

以前「模板」只是 `qc config init --template <id>` 的脚手架，写完就再不参与加载，且
`template/llm/` 只有 6 份文件却对应 30+ 条内置 route——`qc config init --template xiaomi`
会报「no such template」，尽管 xiaomi 完全可用。现在模板成为三类对象的统一管理面：

- **全量内置模板**：`llm` 35 份（覆盖 `CATALOG` + `PACKAGES` 全部 route）、`security` 5 份、
  `mcp` 2 份、`skill` 1 份；`[template] catalog = "..."` 现在同时认得套餐表
- **用户模板仓**：`$DATA_DIR/templates`，`qc template import <file>`（TOML 或 JSON）
  校验后落盘，`qc template export <route>` 把一条 provider 写成自包含模板
- **覆盖顺序**：外部/文件优先于内置（同名 id 时），即配置改一处就生效，不必重编
- **归档导入**：Skill 支持 zip 与 tar.gz——临时目录解压 → 校验 → 复用目录导入路径；
  拒绝路径穿越与符号链接
- **设置页三处「管理模板」弹框**（Provider / MCP / Skill 共用）：手动导入的列在上方、
  可删除；系统内置的列在下方、不可删；导入动作移到弹框顶部
- kernel 新增删除导入模板 / 列出导入技能名的接口

### 定时任务：投放失败不再静默（ADR-0093 延伸）

投递失败以前与「投递成功但还没跑」在列表里长得一样。现在：

- `DeliveryReceipt` 新增 `error` 字段（`#[serde(default)]`），存**原因 key** 而不是译文，
  持久化记录不随写入方语言变化；失败投递的 `message_id` 记 `failed:<id>`、
  `target_session_id` 为 `None`
- 驱动在四种情况下记失败回执：目标会话已删、会话忙被跳过、建会话失败、投递失败；
  「立即执行」被准入闸拦下也记
- GUI 列表失败条目红色边框 + 直接显示原因，点击弹出执行详情浮窗（时间 / 结果 /
  失败原因 / 会话 / 消息 / 内容）；CLI 详情同步显示失败行

### 无人值守与审批

- **定时回合不再弹授权/提问框**：没人看着的回合弹框等于挂住。`Ask` 改为 fail-closed
  拒绝并注入无人值守提示，模型知道「这里需要人」而不是卡死
- **`apply_patch` 按写路径判定审批级别**：只改工作区内自己写的文件不再提权，越界才提；
  shell 沙箱提权说明改为一次性重试

### GUI 骨架

- **自绘标题栏**：三端统一，去掉系统标题栏，右上角关闭按钮 + 中间拖拽区
- **工具栏菜单**：应用（关于 / 更新 / 退出）、编辑、查看（缩放），`Ctrl+0` 重置缩放；
  菜单项字号统一由常量控制
- **全局搜索**：会话与定时任务一个入口
- **提问面板**每题新增「其他」自由输入（GUI/TUI 共用）
- 侧边栏与对话排版一轮调整：状态标记槽固定宽度并按字形等比缩放（Ubuntu 回退字体
  不再溢出压住标题）、收起态 rail、行高与间距、表头图标悬浮变箭头
- 设置页左侧导航项随 `Ctrl+=` / `Ctrl+-` 缩放（`px` → `sp`）

### 修复

- **钥匙串解锁弹窗被超时打断（macOS / Linux）**：5 秒的密钥命令超时不够打完一个系统密码，
  `security` / `libsecret` 进程被杀、读不到密钥，于是探测和请求带着**空密钥**打出去，
  变成误导性的 401。修复：(1) 超时按平台放宽到 60 秒（Windows 的 `CredRead` 不提示，
  保持 5 秒兜住真正挂死的命令）；(2) 读到钥匙串失败时直接提示「读取 API 密钥失败」，
  不再吞错换一个 401 回来
- **Windows `run_shell` 没有输出**：`pwsh` 被 `DETACHED_PROCESS` 拉起后哑掉（无输出、
  退出码恒 0）。`parent_has_console` 改用 `GetConsoleCP` 补隐藏控制台判定；输出改为
  隐式解码（UTF-8 严格优先，失败回退 GBK）并剥掉 ANSI CSI 转义，`job_read` 同步
- **导入模板的 provider 点不开、重开后消失**：不在 catalog/套餐表里的 provider 建不出
  表格行、编辑框空白；现在增加 config 回退分支，且所有磁盘重载路径（窗口初始化、
  config ticker、auto-save 回调、关闭前同步保存）统一合入导入模板，与 kernel 一致
- **弹框遮罩点击穿透**：设置页七类弹框（Provider 选择/编辑、添加模型、自定义 Provider、
  探测候选、删除确认、沙箱说明、技能内容）统一补上遮罩监听 + 内部 `stop_propagation`。
  选择/确认类弹框遮罩点击 = 取消，编辑/说明类仅阻断穿透不误关
- **Linux 窗口控制按钮点击无效**：X11/Wayland 后端不消费 `window_control_area` 的
  hit-test，改用显式 `on_click` 兜底（最小化 / 最大化 / 关闭）
- 技能页头部去掉「项目根按 … 解析」一行（纯展示、深路径被截断价值有限），
  每行已有 source 标注来源

### 依赖与安全

发布门禁抓出两类问题，都在这版修掉：

- **`zip` 2.6.1 有 6 条 RUSTSEC**（`RUSTSEC-2026-0367/0368/0369` 等）：符号链接目标不受
  约束、SUID/SGID 位被保留、大尺寸链接条目会让进程 abort。它们都落在
  `ZipArchive::extract()` 的内部实现上，而归档导入（本版新功能）只用了 `by_index`
  逐条读并自己校验（`sanitize_archive_path` 拒路径穿越、显式拒绝 symlink、用
  `create` + `copy` 不写权限位），所以没有实际被利用的路径。但既然依赖本身有洞，
  就升到 `zip` 9 而不是留一条 ignore —— 代价只有 `name()` 从 `&str` 变成
  `Result<Cow<str>, _>`（编码错误改为上报而不是有损解码），解一次复用即可
- **`pin-project-lite` 0.2.17 被 yank**：`deny.toml` 明确 `yanked = "deny"`（yanked
  的版本随时可能从 registry 消失，不该发版），升到 0.2.19

`cargo deny check` 现在四项全过：`advisories ok, bans ok, licenses ok, sources ok`。

### 验证

`fmt --all --check`、`clippy --workspace --all-targets -D warnings`、workspace 全量测试
（144 个测试二进制 / 1693 个用例全过）、双语 golden（92 项）、`cargo deny check`、
跨平台 type-check（3 个目标）全绿；`qc --version` 与 `qcd --version` 都自报 0.23.0。

发布准备时还修了一个门禁抓出的真 bug：`qc template export <route>` 的正文用
`print!` 写到 stdout，而 `stdout_channels` 的约定是 stdout 只给产品、`print!`
（无 `ln`）一律视为「提问」必须走 stderr。改成 `println!` 并裁掉正文自带的结尾换行，
重定向到文件的字节数与原来完全一致（已实测 `export → import` 闭环）。

`docs/design/TEMPLATES.md` 随本版新增（436 行），记录模板格式、覆盖顺序与归档导入的
安全边界。

## 0.22.1 — 2026-11-28

`job_read` 的长轮询上限从 2 分钟放开到 **2 小时**，任务寿命随之加倍到 4 小时。修的是
一个具体的使用痛点：等 CI 跑完（25 分钟量级）和等一次完整构建，模型只能每 2 分钟回来
问一次，中间全是空转的回合。**没有破坏性变更**：两个数字都是内部预算，配置格式、
事件 schema、`CONFIG_VERSION` 全不动。

### 为什么是 patch 而不是 minor

只调整两个既有常量与它们的关系，没有新增工具、没有新增配置项、没有新的用户可见入口。

### `wait_secs` 上限：120 秒 → 7200 秒

`MAX_WAIT` 是 `job_read` 单次最多阻塞多久。原来的 120 秒对「读一个构建的进度」够用
（构建一直在打印），但对「等这个构建结束」不够——那种情况下模型每 2 分钟被叫醒一次，
每次只能说「还在跑」，一次 25 分钟的 CI 要花掉十几个回合。

长轮询本身不受影响：有新输出就立刻返回，所以变长的是**空转的上限**，不是常见路径的
延迟。`ToolContext::cancel`（Stop 按钮）仍然只打断等待，不杀任务。

### 任务寿命：120 分钟 → 240 分钟

这两条现在有必须维持的关系：**等待必须在任务死之前有机会超时**。如果两者相等（都设成
2 小时），长轮询唯一能产出的状态「还没输出、还活着、再问一次」就不可达——每次都只能
等到 `Expired`，那正是本次要修的东西。

所以代码里改成 `MAX_LIFETIME = MAX_WAIT * 2`，不再各写一个字面量；并加了一条测试
（`a_wait_can_time_out_while_the_job_is_still_running`）守住这个严格不等式，防止将来
有人把某个字面量改回去。

代价如实记：`job_read` 在**完全没有输出**的任务上会以 20ms 的间隔醒来，2 小时约 36 万次。
每次只是一个锁、一次空判断和一次睡眠——摊到整个等待是几十毫秒的 CPU，且只发生在任务
一声不吭的情况下。真有输出就立刻返回。若将来这变成真问题，解法是长等待时放大轮询间隔，
不是换成 `Notify`。

### 验证

`fmt` / `clippy --workspace --all-targets -D warnings` / workspace 全量测试 / 双语
golden / `cargo deny` / Windows 交叉 type-check 全绿；`qc --version` 与
`qcd --version` 都自报 0.22.1。`crates/qcode-tools/tests/jobs.rs` 11 项通过（含新增的
不变量）。

## 0.22.0 — 2026-11-28

技能的可见与可控版：设置页的「技能」页现在列出**实际发现了哪些技能**，每行一个开关，
关掉它模型就不知道有这个技能——这让「我装了 45 个技能，哪些进了 prompt」从读日志变成
看一眼。点开一行可以读正文、复制原文。**没有破坏性变更**：`CONFIG_VERSION` 仍是 2，
新配置项 `[skills] disabled` 默认空（等于 0.21.0 的行为），事件 schema 不动，旧配置
逐字节照读。

### 为什么是 minor 而不是 patch

- 新增用户可见能力：设置页技能列表、逐个启停、内容面板、`qc skills list` 的禁用计数
- 新增配置项：`[skills] disabled`（默认空，不改既有语义）
- 没有改配置格式、没有删字段、没有改事件 schema

与 0.21.0 同日发布是这个功能原本就排在 0.21.0 的 skills 线里：0.21.0 让 MCP 服务器
**能贡献**技能，这一版让用户**能管住**收到的技能。分开发是为了让「MCP skills」那一版
可回退——它引入了新的 prompt 输入通道，而这一版只增加可见性与过滤。

### 设置页的技能列表（ADR-0110）

- **列表**：Skills 页三个开关（启用、额外根目录、MCP 供技能）下面一张卡片，列出每个技能
  的名字、来源徽章（`user` / `global` / `config` / `project` / `mcp:<server>`）、附件数、
  描述与路径；超过 8 行自己滚，不挤压上面的表单
- **逐个启停**：开关写 `[skills] disabled`，同时推给运行中的索引，下一回合的 system
  prompt 就没它了；正在跑的回合不受影响
- **禁用是索引的读时视图，不是发现阶段的删除**：MCP 服务器的 `ttlMs` 刷新会重新列一遍
  服务端技能，若在发现时删掉，一次刷新就把它们塞回来。这条是本 ADR 的核心决定
- **禁用键**：名字唯一时写裸名（`pdf`），重名时写 `来源:名字`
  （`mcp:github:playwright-cli`）。用**末个**冒号分隔——技能名按规格不许含冒号，而来源
  可以（`mcp:github`），所以分隔符不会歧义
- **内容面板**：正文按 Markdown 渲染、可滚，复制拿的是 `SKILL.md` **原文**（不是压平成
  纯文本——技能的价值就在结构）；Esc 关面板而不是关窗口
- **服务端技能没有正文**：SEP-2640 不允许提前取文件，所以面板显示描述 + 一行说明「正文由
  `mcp:<server>` 在用到时提供」，而不是假装能读
- **发现报告**：被跳过的目录（缺 `SKILL.md`、名字与目录不符、超限、symlink）现在会列在
  卡片底部并带原因，回答「我放了个技能进去，怎么没出现」
- **脏禁用项**：配置里匹配不到任何技能的名字（拼错、服务器改名、目录被删）会提示并给
  「清理」，而不是静默忽略

### 一致性

- `qc skills list` 少列被关掉的技能，并多打一行「另有 N 个已在设置里关掉」
- 项目级 `.qcode/config.toml` **不能**设置 `[skills] disabled`，整体忽略并 WARN——
  与 `[skills] mcp` 同一条理由：可见性是用户自己的决定，仓库不能替他做，也不能替他撤回
- `[skills] disabled` 进了已知键表，拼错（`disabledd`）会像其他键一样被报出来

### 验证

`fmt --all --check`、`clippy --workspace --all-targets`、workspace 全量测试
（144 个 target）、双语 golden、`cargo deny`、Windows 交叉 type-check 全绿；
`qc --version` 与 `qcd --version` 都自报 0.22.0。

本版新增 15 条测试，覆盖禁用键解析、读时过滤、TTL 刷新不复活、重名只禁一个来源、弹窗
三种正文状态、开关写什么、哪些算脏禁用项、`set_scalar` 的数组往返。其中两条**先红后
绿**：`stale_disabled` 第一版用裸名比较，导致 `mcp:github:report` 因为本地有个 `report`
而显得有效，服务器删掉技能后那条禁用项永远清不掉。

`render_skill_list` 的布局、Esc 与复制按钮本身**没有自动化测试**——`gpui-kit` /
`gpui-base` 的 `test-support` 都拉可选的 `gpui-fast` 引擎，其 `proptest ^1.12` 不在
本机镜像源里，headless 窗口装不上。理由与补救写在 ADR-0110 的「测试」段。

## 0.21.0 — 2026-11-28

Skills over MCP 落地版：声明了 SEP-2640 Skills 扩展的 MCP 服务器，可以把它的 skill 并进
system prompt 索引；正文按需取，且必须与清单逐项吻合。同一版里有**会话日志的自愈**
（磁盘满曾让一个 214 轮的会话彻底打不开）与一条把安全模型写死的 ADR（边界由能力负责，
不加逐次审批闸门）。**没有破坏性变更**：`CONFIG_VERSION` 仍是 2，新配置项全部默认关，
schema v13 是加性字段，旧日志照常读。

### 为什么是 minor 而不是 patch

- 新增用户可见能力：MCP 服务器贡献 skill 索引（默认关）、按 TTL 刷新索引、按 URI 加载、
  工具行的来源徽章、设置页的 `skills` 开关与 `qc skills list` 的提示
- 行为修复：会话日志写坏一行不再锁死整个会话
- 没有改配置格式，没有删任何既有字段

### Skills over MCP（ADR-0108，P0 与大部分 P1）

- **配置双闸门**：`[skills] mcp`（默认 `false`）与 `[[mcp.servers]] skills`
  （`Option<bool>`，缺省继承）；项目级配置不能把它打开
- **索引**：`skills/list` 并入 prompt，来源标成 `mcp:<server>`；同名不遮蔽，改成报歧义
  并列出候选来源；默认配置下 prompt 一个字节都不变（不发 `skills/list`）
- **正文**：`skills/get`（或清单条目）→ `resources/read` → size + SHA-256 + frontmatter
  逐字段比对；未列在清单里的文件**不发请求**；512 个 resource / 16 MiB 在索引时就拒
- **按 URI 加载**：`skill(uri=…, source=…)`——清单允许是部分的，服务器也可以在
  `instructions` 里直接点名 URI，这条是规格要求的入口
- **热更新**：SEP-2640 **没有** `list_changed` 通知（规格草案与 rmcp 3.9.0 都没有），
  所以按 `ttlMs` 重列；`SkillIndex` + revision 让下一回合看到新 skill，失败保留旧条目
- **来源徽章**：schema v13 给工具结果加 `metadata.source`，TUI 与 GUI 的工具行显示
- `resources: "dynamic"` 的 skill 不索引（没有摘要，加载必然失败）
- `qc doctor --probe` 报告「声明了 skills / 列了 N 个 skill」

### 会话日志自愈

磁盘满时 `serde_json::to_writer` 会在 append 的文件里留下半行，重试把两个事件粘成一条
解析不了的行；旧 loader 只丢「末尾半行」，于是该会话每一轮都失败（现场：第 38325 行，
报 `the 'year' component could not be parsed`）。现在写入先序列化到内存再一次写完、
失败回滚文件长度；读取跳过坏行与重复行并 WARN，seq 断档一并容忍。

### 安全模型定稿（ADR-0109）

执行面的边界由四层配置负责：MCP server 沙箱（默认 `confine`）与每服务器的
`read_paths` / `writable_paths` / `credentials`、宿主 `[sandbox]`、网络 `[network] allow`、
以及 skill 的来源/摘要/frontmatter 绑定。**不加逐次审批闸门**——那会让无人值守的回合不可用。
`qc doctor` 在无沙箱时的提示改成如实的一句话（`run_shell` 能做你本人能做的一切）。
不声称 SEP-2640 host 合规：两条 MUST 依赖「按 skill 的显式批准」，与本项目的模型相反。

### OAuth2 设置页收口

密钥来源只留密钥本身（移除 env / command 两种间接来源）、回调地址只留端口（完整地址由
端口推导）、默认 PKCE。既有配置文件仍可读，配置格式不变。

### 验证

`fmt --all --check`、`clippy --workspace --all-targets -D warnings`、workspace 全量测试
（144 个 target）、双语 golden 88 项、`cargo deny`、Windows 交叉 type-check 全绿；
`qc --version` 与 `qcd --version` 自报 0.21.0。

## 0.20.0 — 2026-11-26

OAuth2 版：provider 多了一种认证形状——可配置的统一认证（授权码 / PKCE 两种登录模式），
端点、客户端标识、密钥全部写在 `config.toml` 里，token 的获取、刷新与 401 恢复都关在
provider 内部。顺带把「这个 provider 的数据去哪」做成了内生标识，并在界面上可见。
**没有破坏性变更**：`CONFIG_VERSION` 仍是 2，旧配置逐字节照读；翻译表只增键
（1350 → 1386）。

### 为什么是 minor 而不是 patch

`v0.19.0` 之后有三个 `feat`：OAuth2 统一认证、provider 安全级别、模型列表框滚动。
第一个是**用户可见的新能力**（能接一类此前接不了的服务，且登录流程与 401 恢复是新的
交互），后两个也都改动了界面能看见的东西。没有任何既有配置格式、工具契约或协议被推翻
——新字段进的是 `Option` 且带 `serde(default)`——所以是 minor，不是 major。

### OAuth2 统一认证（ADR-0107）

**这一条推翻了 ADR-0104 §6**（原话是「本 ADR 不实现 oauth2 授权流程」，理由是
`api_key_command` 已经把 token 交给外部工具管）。推翻的理由写在新 ADR 里：前提是
「已经有专门的工具在管 token」，而统一认证那条链路是授权码 + 浏览器 + loopback 回调 +
refresh 轮转，用 `api_key_command` 表达等于让用户自己写一个 OAuth 客户端。

- **配置形状**：`providers.<route>.oauth2` 子表，七个字段（`mode` / `client_id` /
  `client_secret` / `auth_url` / `token_url` / `scope` / `redirect_uri`）；没有
  `well-known` 自动发现——统一认证的端点通常不是标准 OIDC 布局，猜一次错一次
- **两种模式**：`authorization_code`（confidential，换 token 带 `client_secret`）与
  `pkce`（public，带 S256 `code_verifier`）；差别只在授权 URL 带不带 challenge、换
  token 带 secret 还是 verifier；PKCE 的 S256 / `state` 复用太极那份已实测的实现
- **判定优先级**：`oauth2` 子表 > 太极路由名 > `api_key`。显式配置压过路由名约定，
  避免「配置里写了却静默不生效」
- **token 生命周期在 provider 内**：请求前 `ensure`（本地有效→用；过期→refresh→失败
  再登录）、401 → `refresh_or_reauth`（refresh → 登录 → 重试一次）、手动登录走
  `refresh_or_login`（无条件先 refresh）。**不往引擎的 `is_retryable` 里加 `Auth`**
  ——那会改掉所有 provider 的重试语义
- **凭据分文件**：`oauth2_auth.json`（与 `config.toml` 同目录，原子写 + `0600`），
  与太极的 `tj_auth.json` 分开，删一个不影响另一个
- **`base_url` 不默认成任何网关**：catalog 留空，缺了就报错，让用户填一次
- **太极内网改走共享实现**：`qcode-kernel/src/providers/tj.rs` 412 → 164 行，只剩端点
  常量（硬编码的需求不变）；通用部分进 `qcode-providers/src/oauth2.rs`
- **loopback 回调**：`127.0.0.1:43782/oauth2/callback`，与太极共用同一个 listener 实现；
  `redirect_uri` 可覆盖，因为不同认证服务器白名单里的地址不一样
- **主窗口 401 横幅**：OAuth2 route 的「未登录」也带一键登录按钮，与太极那条同形

**已知取舍**：`client_secret` 可以明文存 `config.toml`，但那只保留给向后兼容。客户端
密钥现在有三个来源，优先级 **`client_secret_env` > `client_secret_command` > 明文**
（ADR-0107 补记）：

- `client_secret_env = "CORP_OAUTH_SECRET"`：只存变量名，不存值
- `client_secret_command = ["security", "find-generic-password", "-w", "-s", "corp"]`：
  从 Keychain / libsecret / 凭据管理器的 stdout 取，与 `api_key_command` 同一条路径
  （不经 shell、5 秒超时）
- 配了 env 却取不到 → 启动时报错点名那个变量，**不**静默退回明文
- 解析一次即存入 `Resolved`（密钥不轮转，不必每次 refresh 都 spawn），并一并进
  `redact`，日志脱敏这条缺口补上了
- 设置页三个框都在、不做互斥禁用（禁用会丢值），改为一句话写清优先级 + 冲突时警告；
  命令参数含空格时那个框不渲染、原值原样保留
- `qc doctor` 在来源是明文时 warn；`qc config show` 只报来源，从不报值

**仍未解决的那一半**：把密钥放进环境变量或钥匙串，保护的是「其他用户」与「磁盘被拷走」，
不是「同用户进程」。RFC 8252 的结论是 native app 该注册成 public client、**不该有**
client secret。若网关支持 PKCE，这个字段就是多余的。这条已作为**待验证项**写进 ADR-0107
补记（附查验方法与判定口径）——注册配置不在 qcode 侧，需要有网关管理员权限的人去确认。

### Provider 安全级别

- **内生标识**：每个 provider 在 catalog / 套餐表里带一档 `SecurityLevel`——`Safest`
  （太极内网，数据不出内网）/ `Safe`（国内平台）/ `Unsafe`（国外平台）；不是配置项，
  用户改不了，跟着数据去向走
- **界面上可见**：provider 编辑页用灰字展示级别，模型菜单按级别着色

### 太极内网

- **未登录不再挡路**：太极内网是 keyless provider（OAuth 运行时登录），未登录时也能设为
  默认、也能进模型菜单；真发请求时才报「太极内网未登录」，由 401 横幅上的按钮补救
- **跑任务不再自动弹浏览器**：引擎侧不挂授权回调时（`prompt = None`）直接报错交给横幅，
  而不是在任务运行中弹一个登录页打断用户
- **保存失败从 `.bak` 恢复**：`config.toml` 的替换是「写临时文件 → 备份成 `.bak` →
  改名」；改名这一步失败会让 config 整个消失（只剩 `.bak`）。现在失败时从备份恢复，
  保证磁盘上始终有一份可读配置

### 界面

- **模型列表框最高 4 行**：超过就纵向滚动，Provider 编辑、配置模型、自定义 Provider
  三个弹框一致——模型多的 provider 不再把弹框撑出屏幕

### 原生依赖

无新增。两处 HTTP 都走已有的 `reqwest`，PKCE 的 S256 走已有的 `sha2` / `base64`。

### 验证

`make check`（`build-for-release --check`）全绿：`fmt --all --check`、`clippy --workspace
--all-targets -D warnings`、workspace 全量测试、`cargo deny`（advisories / bans /
licenses / sources 四项 ok）、Windows 交叉 type-check、双语 golden。

本次补了 20 条测试，覆盖新增的几处行为：

- **密钥来源优先级**（`crates/qcode-kernel/src/config/tests.rs` 7 条）：env 压过明文、
  无其它来源时回退明文、配了 env 却缺变量时**报错并点名变量**、`client_secret_env = ""`
  关掉该来源、从命令取到 trim 后的值、来源判定与解析结果一致
- **写盘往返**（`config_edit.rs` 1 条）：两个新键保存后能读回，且不会凭空写出空的
  `client_secret`
- **授权 URL 与换 token 参数**（`crates/qcode-providers/src/oauth2.rs` 6 条，替换了原先
  两条名不符实的）：PKCE 带 S256 challenge、授权码模式不带、自定义 scope 生效、PKCE
  换 token 带 verifier 且**不带 secret**、授权码模式带 secret、refresh 两者都不带
- **密钥真的接进了运行期**（kernel 侧 3 条）：`oauth2_settings` 透传已解析的密钥；
  `install_secrets` 把 api_key **和** OAuth2 secret 都送进 `redact`
- **输出不泄漏**（新 e2e `crates/qcode/tests/oauth2_secret_output.rs` 4 条）：真实二进制
  跑 `qc config show` / `qc doctor`，断言输出里没有 secret 值、但**确实有那一行**
  （否则「没有值」只是因为没打印，断言会空过）
- **argv 往返**（`qcode-gui` 2 条）：参数含空格时拒绝表示而不是猜、空表单等于「不用这个
  来源」

后三组里有两组做过**变异验证**：故意删掉 `install_secrets` 里的 OAuth2 那一条、故意让
`config show` 打印 secret，对应的测试都确实变红——不是只在绿的时候绿。

顺带修掉两处**从 `9f8306d` 起就红着**的 i18n 门禁（那条提交没跑过门禁）：

- 门禁 2：`catalog.rs` 的 `display_name: "OAuth2 统一认证"` 是裸中文 UI 字面量。改成
  `"OAuth2"`（catalog 的 `display_name` 按约定是名字，不是句子；同表里 `智谱 Coding`
  之类是机构自己的名字，不进基线就只能是这种）
- 门禁 6：「声明了但没人引用」误报了 14 条——扫描器只认 `tr("…")` 的调用形状，而
  `CallbackKeys { success: "provider.oauth2.callback_success" }` 与设置页的
  `("gui.setup.editor.x_label", entity)` 数组是**当数据**把 key 传出去的。给扫描器补
  一趟「与声明 key 完全相等的字面量也算引用」，孤儿仍然抓得到，拼出来的 key 仍不在
  覆盖范围

**仍未做**：太极内网（登录→模型列表→跑一次会话）与 OAuth2 两种模式各登录一次的手动
冒烟。**授权服务器那一跳没有自动化**——它需要一个真账号。所以那两次冒烟是流程的
一部分，不是可选项。

## 0.19.0 — 2026-11-25

太极内网从「能登录」到「能日常用」，外加一轮界面刺：自定义模型发现、主界面一键登录、
设置页该拦的拦截、代码字体回退与侧栏悬浮按钮的排版问题。**没有破坏性变更**：
`CONFIG_VERSION` 仍是 2，翻译表只增键（1341 → 1350）。

### 为什么是 minor 而不是 patch

`v0.18.1` 之后有两个 `feat`：太极内网的**自定义模型发现**（模型列表不再依赖通用
`GET {base}/models`）与主界面**一键登录**。两者都新增了用户可见的能力，所以是 minor；
但没有改动任何既有配置格式或工具契约，所以不是 major。

### 太极内网

- **自定义模型发现**：模型列表要先拿登录用户名 POST 密钥服务（`Secret` 头 + JSON body）
  换 plugin key，再用这个 key 带 `X-App-ID` 请求；探测流程抽成共享的 `start_probe_with`
- **「已登录却提示未登录」**：token 响应里没有 `username`，登录时从 `id_token` 载荷解出
  `preferred_username`（退 `sub`）落盘；旧的 `tj_auth.json` 也经 `TjTokens::username()`
  兜底读取
- **主界面一键登录**：401「未登录」横幅旁新增按钮，先刷新 token、失败再走授权码流程
  （provider 新增 `refresh_or_login`，kernel 暴露同一入口）
- **删除即清凭证**：设置页删掉太极内网 provider 时一并删除 `tj_auth.json`
- **保存校验收紧**：provider 至少能推导出一个模型才能保存，且只校验正在编辑的那个，
  避免 ollama 之类的空模型行挡住别的 provider

### 设置页

- **web_search 的必填项**：已启用但没配齐（brave/tavily 缺密钥、searxng 缺 `base_url`）
  时，向导的「下一步」「保存并开始」在 Search 页直接拦住；设置模式在「搜索后端」下方
  实时红字提示还缺什么。校验与内核注册判定一致，但**不跑** `api_key_command`——设置页
  校验不该有副作用
- **补齐 `tr()`**：provider 编辑器的字段标签、输入框 placeholder、校验错误里的字段名
  都走 `tr()`，不再把原始 key 甩到界面上

### 界面

- **代码字体回退**（Windows 上常见）：默认 `JetBrains Mono` 没装时 GPUI 会静默回退到
  比例字体，而终端格子是按等宽算的、字形按比例排——于是颜色 run 与光标浮在文字右后方、
  shell 拿到的列数偏少使长行提前换行。现在 `apply` 时实测 `M`/`i` 的 advance 判定等宽
  性，不等宽就按 Cascadia Mono → Consolas → … 换第一个等宽的，所有代码面一起修
- **侧栏悬浮按钮**：窄侧栏时操作按钮叠在标题上，透明底让文字透出、两者糊成一团；按钮
  组改用与所在行一致但不透明的底色
- **Windows 关窗日志**：`HWND` 在 `WM_DESTROY` 之后才移除，VSync 线程与 `PostMessageW`
  会在这段时间命中已销毁句柄，以 ERROR 打 `0x80070578`。`post_message` 补 `IsWindow`
  守卫，VSync 的 `RedrawWindow` 残留竞态改为静默丢弃

### 验证

`fmt --all --check`、`clippy --workspace --all-targets -D warnings`、workspace 全量
测试、双语 golden 88 项、`cargo deny`、Windows 交叉 type-check 全绿；`acea446` 的 CI
六个 job 全绿。依赖宿主沙箱与钥匙串的四条用例在本机跳过（没有 `/dev/ptmx` 与钥匙串），
由 CI 覆盖。

## 0.18.1 — 2026-11-25

终端输入的一处竞态：往跑满的 pty 里灌大段文字时，写入线程可能因为一次「接受 0 字节」
或一次被信号打断的 `write` 而退出。线程一死，队列里剩下的按键就跟着丢，而
`Session::write` 早已返回过 `true`——界面上表现为「粘贴之后键盘看起来还在，但打什么都
没反应」。**没有破坏性变更**，也没有新配置项：`CONFIG_VERSION` 仍是 2，协议、文案、
产物名一字未动。

### 为什么是 patch 而不是 minor

0.18.0 之后只有一个提交，而且是一条 `fix`：修的是「大粘贴之后输入静默失效」这条既有
行为，没有新增能力、没有新参数。按 0.17.x 的口径，patch。

### 修的是什么

`write_all_waiting` 原来只把 `WouldBlock` 当「缓冲区满了，等一等」，其余一律当「pty
没了」并结束写入线程。现在：

- `Ok(0)`：接受 0 字节不等于对端走了（满缓冲在不同平台不一定回 `WouldBlock`），改成按
  满缓冲等待重试；会话关闭另有 `stopped` 标志兜底。
- `Interrupted`：被信号打断的 `write` 是「这次没写成」，不是「pty 坏了」，重试。
- 真正表示对端消失的错误（例如子进程关掉 pty 后的 `EIO`）仍然结束线程——那是会话结束。

### 为什么 CI 红、本地却是绿的

`input_backpressure` 的三条测试要真 PTY。开发机的沙箱里 `Session::spawn` 拿不到
`/dev/ptmx`，测试按设计**跳过并说出理由**（`require_pty`），`cargo test` 把它们记成
ok——所以「本地全绿」对这三条是空过的。macOS runner 上它们真的跑了，于是
`typing_still_works_after_the_input_buffer_fills_up` 在 `wait_for_file` 上超时。

### 测试本身的调整

`wait_for_file` 的等待从 10s 放到 30s。它测的性质是「1 MiB 粘贴之后，再打的 marker
最终会到」，不是「在共享 runner 上 10 秒内到」——1 MiB 要一小口一小口地过 pty 缓冲，
负载高时十秒太紧。

### 验证

`e9aa944` 的 CI 六个 job 全绿（含 `test (macos-latest)`）。本机：
`fmt --all --check`、`clippy --workspace --all-targets -D warnings`、workspace 全量
测试、双语 golden 88 项、`cargo deny`、Windows 交叉 type-check 全绿；依赖宿主沙箱与
钥匙串的四条用例在本机跳过（理由同 §「为什么 CI 红」），由 CI 覆盖。

## 0.18.0 — 2026-11-24

后台任务版：`run_shell` 的超时不再杀进程。到点（默认 **60 秒**）把命令交给后台继续跑，
返回一个 `job-N` 句柄；`job_read` 按游标读增量输出、可以长轮询，`job_list` 列出存活与
最近结束的，`job_kill` 整组收掉。**没有破坏性变更**：`timeout_secs` 的名字与取值范围
（1–600）不变，只是语义从「死刑判决」变成「前台等待预算」，旧调用一个都不用改。
`CONFIG_VERSION` 仍是 2，没有新配置项。

### 为什么是 minor 而不是 patch

`v0.17.1` 之后新增的是一条**用户可见的能力**：长任务在跑的时候，模型和人还能继续对话。
它带来三个新工具（工具表 15 → 18）、一个新参数 `background`，以及一套进程生命周期约定，
所以是 minor；但它不推翻任何既有契约——取消仍然杀整组、qcode 退出仍然全杀——所以不是
major。

### 后台任务（ADR-0106）

- `timeout_secs` 默认 60s：到点不杀，转后台并返回句柄 + 此刻已经产出的输出
- `background: true`：dev server / watcher / `tail -f` 立刻返回，不白等一分钟
- `job_read`：`stdout`/`stderr` 各 512 KiB 环形缓冲、各一个单调游标，每流单次 32 KiB；
  `wait_secs` 等到「有新输出 / 任务退出 / 预算用完」，取消只打断等待、不杀任务
- 上限三个：同时 16 个、单任务寿命 **120 分钟**、已结束留 8 个供查询
- 被冲掉的字节数如实上报；「转后台」那一刻不丢已经产出的字节
- qcode 退出时后台任务一起死：复用 ADR-0073 的 `child_groups`，没有第二张登记表

### 一个被测试撞出来的坑：杀任务 ≠ 结束回合

`Phase::Killed` 原本映射 `ToolStatus::Cancelled`，而引擎把任何 `Cancelled` 结果读作
「本回合被取消」——当场收尾、不再叫模型。于是模型一 `job_kill`，这一轮就断了。
现在映射 `Ok`；`crates/qcode-providers/tests/job_turn.rs` 用真 registry + `MockProvider`
把「杀任务之后模型还能说话」与「`Cancelled` 专属回合取消」两半都钉住。

同一轮还修了 `job_kill` 固定睡 4 秒的问题：现在等进程真的被 reap 再返回，合作进程毫秒
级返回，忽略 SIGTERM 的仍按 2 秒宽限升级 SIGKILL。

### Windows 目标编不过（已修）

`jobs.rs` 用到 `shell::SIGTERM`，而 non-unix 那份是私有的——`cargo check --target
x86_64-pc-windows-gnullvm` 直接 E0603，等于这个特性在 Windows 上根本编不出来。改成
`pub(crate)` 后，Windows 与交叉 type-check 都过。

### 太极内网登录回调页

- 回调页标题走 `tr()`（`provider.tj.callback_success` / `callback_rejected`），HTML
  骨架不翻；两条裸中文从 i18n 门禁里消失
- 修掉两个不稳的测试：成功页测试会**永久挂起**（写完响应没 drop 服务端 socket，
  `read_to_string` 一直等 EOF），`strict_requires_the_proxy` 断言英文 `"proxy"` 而错误
  已经本地化、结果还取决于同进程里谁先 pin 了 `zh-CN`

### 文档

ADR-0106 与 `docs/design/BACKGROUND-JOBS.md` 按实现就地校正：注册表挂在装配出的工具表
上（不是进程级 static）、每流 512 KiB、寿命 120 分钟、`Killed` 必须 `Ok`、`job_kill`
不许固定睡眠；§7 的验收清单改成指向三个真实测试文件。SPEC 工具表、README 能力清单、
I18N 位置表同步；删掉已无人引用的 `tool.shell.timed_out`。

### 验证

`cargo fmt --check`、`clippy --workspace --all-targets -D warnings`、全量测试套件、
双语 golden、`cargo deny` 全绿；`cargo check --target x86_64-pc-windows-gnullvm` 通过。
新增测试：`crates/qcode-tools/tests/jobs.rs`（10 条）、`jobs_exit.rs`（1 条）、
`crates/qcode-providers/tests/job_turn.rs`（3 条）。

## 0.17.1 — 2026-11-23

错误串补完版：0.17.0 亲口记下的那条**已知边界**——`Err(format!("…"))` 这类走返回值的
错误串还出英文——在本版还完。**没有破坏性变更**，也没有新配置项：`CONFIG_VERSION`
仍是 2，`[ui] language` 的取值与优先级一字未动，翻译表只增键。

### 为什么是 patch 而不是 minor

`v0.17.0` 之后 11 个提交全是 `fix` / `feat(i18n)` / `release`，没有一个新增用户可见的
**能力**：双语界面与 `[ui] language` 0.17.0 已经发了，这版只是把同一件事里「当时承认
没做完」的那一半做完——错误提示从英文变成跟随语言，是修 bug 不是加功能。

### 还掉的那笔账：英文基线 331 → 0

门禁按「位置」判，而位置表只认**输出调用**（`println!` / `ToolOutput::*` /
`push_notice`）。`Err(format!(…))` 是构造返回值，不是输出，于是整类落在门外——
`main.rs` 统一 `eprintln!("error: {err}")`，每一条都会原样打到用户眼前。

位置表新增四条（`Err(` / `.ok_or_else(` / `.map_err(|` / `#[error(`），基线一次涨到
331，分六批还完：

| 批次 | 范围 | 条数 |
|---|---|---|
| `qcode-core` | 会话/任务/定时/标题/单实例的 `thiserror` 与校验 | 93 |
| attachments / providers / ui-state / tui | 附件、模型列表探测、`/subagents`·`/skills` 列表、状态栏 | 30 |
| CLI | `qc logs` 的 `--grep`/`--since`、`config init`、`cannot read <path>` | 9 |
| `qcode-gui` | 凭据写入、文件选择框、设置回读校验、托盘 | 28 |
| `qcode-kernel` | 配置装载/编辑、`[schedules.*]` 校验、模板装载 | 34 |
| `qcode-mcp` | 服务器配置校验、授权推导、启动/握手/tools-list | 37 |
| `qcode-tools` | `SkillError`、bwrap/Landlock 装配、环境采样 | 37 |

翻译表 982 → 1298 键。

### 不翻的，都写成了豁免

`ToolError::*` 的技术诊断（63 条）与 `todo_write` 的参数诊断（11 条）按 ADR-0105 §5
保持英文：受众是模型，它要据此改参数重试。机制名（`sandbox-exec` / `windows-acl` /
`streamable-http`）、品牌名、环境变量名、`<edit>` 占位路径同样不翻——一律用
`// i18n:keep 理由` 或整文件豁免**点名**，共 43 处行级标记。

### `#[error]` 怎么翻

属性宏只收格式串字面量，所以写法是 `#[error("{}", trp(key, &[.0.as_str()]))]`；
占位符进翻译表，而不是把变量拼进英文句子再整句翻译。顺带把
`qcode_core::dangerous_write_root` 的返回值从 `Option<&'static str>`（`"your home
directory"` 这样的英文散文）改成 `Option<String>`，在**唯一的来源**处翻译。

### 顺带修掉的「门禁在撒谎」

- `check-i18n-golden.sh` 的颜色检查在 util-linux 上永远走不到回退：第一条 macOS 写法
  会先打一行 `invalid option`，旧判据 `[ -z "$out" ]` 因此永远为假，Linux（含 CI 的
  ubuntu 行）一直误报「en 路径丢了颜色」；
- 行级豁免补了「上一行也算」：`#[error(…)]` 超行宽时 rustfmt 会把行尾注释挪到下一行，
  两个 `ToolError` 变体因此被算回基线；
- 三处只有 Linux 才编到的代码在 mac 上是绿的（`tray/linux.rs` 的 `Cow` 借用、一个死
  变量、三处 `useless_format`）——换机器编译才炸，这版一并修掉。

### 测试跟着语言走

断言英文原文的测试在 zh 宿主上会红，那不是缺陷而是翻译生效的证据。处理方式是钉**值**
而不是钉英文：sandbox 的 `describe()` 断言被授的路径与端口、`approval_policy` 断言
那个策略文件的路径、`tools/schedule` 的「至少 60 秒」中英两种措辞都认。

### 已知边界（没在本版假装完成）

位置表还有两个洞：`let text = format!("…")` 与 `.set_notice("…")` 这两种写法整类扫
不到（`qcode-gui` 里 `"no usable provider"` 就是后者）。补上会再冒出一批新条目，留
给下一轮。

### 验证

`cargo fmt --check`、`clippy --workspace --all-targets -D warnings`、全量 137 个测试
套件、双语 golden 88 项全绿；英文基线 **0** 条，行级豁免 43 处。两语言冒烟：
`error: 没有这个会话：nope` / `error: no such session: nope`。

## 0.17.0 — 2026-11-21

界面双语化版：**整轮 i18n 落地**——CLI、TUI、GUI、工具结果共用一张 982 键的翻译表，
`[ui] language` 让双击启动的 GUI 也能选语言。**没有破坏性变更**：`CONFIG_VERSION` 仍是 2，
`[ui] language` 是可选新键，不写就是「跟随系统」；日志格式、配置解析规则一字未动。

### 为什么是 minor 而不是 patch

`v0.16.0` 之后 12 个提交里有 10 个 `feat`，且新增了用户可见的新能力：`[ui] language`
配置项（含 daemon 的反向优先级）、GUI 界面双语化。按本项目的既有分界（`0.13`/`0.14`/
`0.15.0`/`0.16.0` 是「新增能力或行为变更」，`0.15.1`–`.3` 只收修复），这是 minor。

### 语言怎么定：四个来源，一个优先级

`QCODE_LANG` > `[ui] language` > 系统首选 > `en`。`zh-Hans-CN` 这类真实返回值也认。
写错的值**静默下探**而不是报错——一个拼错的 `QCODE_LANG` 不该让程序起不来。

`qcd`（daemon）是唯一例外：**配置压过环境变量**。它的环境来自启动它的那个 shell，
不该决定用户明天早上看到的语言（ADR-0105）。

### 翻译表：一张表，四处共用

`crates/qcode-i18n/locales/app.yml`，1246 个键、中英双列。命名按归属分层：
`cli.cmd.*` / `cli.label.*` / `cli.doctor.*` / `gui.*` / `tool.*` / `core.*` / `tui.*`。

工具结果跟随**会话语言**而不是界面语言（ADR-0105 §5）：模型说的是它自己的话，工具结果
是给模型读的；界面换成中文不该让模型看到中文的 `exit code:`。

### 门禁：三道，按「位置」判而不是按「像不像文案」

「这段字符串是不是 UI 文案」没有可靠判据，所以判据一律是**位置**：

- **中文面**（`gates.rs`）：生产代码里不许出现中文字面量，豁免的必须点名。
- **英文面**（棘轮基线 `scripts/i18n-baseline-en.txt`）：只知道「不该有英文」会误伤
  数据列与机制名，所以维护一份**只许减少**的基线。
- **golden**（`scripts/i18n-golden/{en,zh-CN}/`，43×2 个文件）：CLI 帮助与报错的实际
  输出逐字钉住。改文案必须同时改 golden，避免「翻译了但没测过」。

这一轮最重要的收获是**门禁本身也会撒谎**，抓到三次：

1. `literal_after` 只取「标记后第一个字面量」→ `self.ok(label, "detail")` 的明细整批
   扫不到，`qc doctor` 的 22 个标签 + 约 60 条明细落在两条门禁之间。
2. 同一处修复的第一版（循环调用 `literal_after`）**静默失效**——门禁照样绿，靠反向
   验证（把一条明细换回英文看是否变红）才发现它一条都没取到。
3. `push_notice` / `write!` / `push_str!` 这族**拼接**写法被整族排除（理由是真的：
   `sandbox-exec` 的 profile DSL 用它拼，翻了就废），代价是 TUI 的斜杠命令回话、GUI 的
   notice、工具结果、`sessions` 的动作反馈共 61 条全在缝里（另有 `qcode-tools` /
   `qcode-mcp` 的 6 条不在基线里，一并做了）。

修法都是「收进来 + 点名豁免」，不是把整族写法排除掉：`sandbox/macos.rs` 单独豁免，
`Debug` 实现豁免（但 `Display` **不**豁免——`NotInstalled` 的正文是用户读的），
`键=值` 数据列豁免（`turns=3` 是数据，`deleted 3 session(s)` 是散文）。

### 拼出来的文案也要能用两种语言读

`push_notice(format!(…))` 换成 `trp("…", &[args])`：占位符进翻译表，而不是把变量
拼进英文句子再整句翻译。`gui.json`、`/diff`、`<n>`、`Esc`、`qc skills list` 这类
**用户要照着敲/按**的字面量不翻。

### 测试跟着语言走，而不是把断言改松

接线后 `qcode-ui-state` 红了 3 个、`qcode-tools` 红了 1 个——它们断言英文原文，
那正是翻译生效的证据。处理：`ui-state` 按既有惯例钉语言（`pin_for_tests()` → 中文）
并改 12 处断言，且**每个测试都显式钉**（`CURRENT_LOCALE` 是进程级的，不钉的话谁先跑
决定语言，断言会随机红）；`qcode-tools` 的截断测试改成断言「被截断了」这件事本身。

### 已知边界：错误串还没还

`Err(format!("no such session: {missing}"))` 这一类**走返回值**的错误串不在三道门禁的
覆盖里——位置表按「输出调用」判，而它们是构造错误值。`QCODE_LANG=zh-CN qc sessions
delete nope` 目前仍出英文。这是下一轮的活，不在本版假装完成。

### 验证

`fmt --check`、`clippy --all-targets -D warnings`、11 道 i18n 门禁、全量 137 个测试
套件全绿；英文基线 **0** 条、豁免表 7 个文件。两语言冒烟：`sessions gc` / `doctor` /
`sessions list` 输出双语正确。

## 0.16.0 — 2026-11-20

新能力版：**配置模板**（ADR-0104）——一条横跨 kernel / CLI / GUI 的新层。**没有破坏性
变更**：`CONFIG_VERSION` 仍是 2，配置解析与生效规则一字未动，模板只改变「配置怎么被写出
来」。

### 配置模板：`qc config init` 与 `qc template list`（ADR-0104）

新机器、新用户要从零手写一份 `config.toml`。两类内容最容易写错，而写错的代价不同：

- **`[sandbox]` / `[network]`**——四个后端的能力差异是实测出来的，不是文档能概括的：
  `sandbox-exec` 是唯一支持 network `strict`（硬出口）的后端；`windows-acl` 只限写、不限
  读与网络；`bwrap` 有网络隔离与私有 devpts；`landlock` **仅文件系统**、网络完全不限制。
  让用户凭名字猜，结果是「配了沙箱，以为安全了」。
- **`[providers.*]`**——`base_url` / `api_key_env` / `default_model` / `protocol` 四者
  必须互相自洽。填错一个，报错点是第一次发请求时的一个 400 或 401，而不是启动时。

```
qc config init --template security-landlock     # 写安全模板
qc config init --template deepseek              # 追加/合并一个 provider
qc template list                                # 列出模板（含来源：内置/用户）
```

**模板是脚手架，不是叠加层**（这是本 ADR 最重要的一条）。模板只在用户显式要求时被读
一次，产出一份普通的 `config.toml`，此后再也不参与加载。不做「模板作基础层、用户配置写
差异」——那意味着**升级 qcode 会改变用户正在跑的权限边界**：某次发版收紧了模板里的
`extra_read`，用户下次启动就换了边界，中间没有任何动作、没有任何提示。这正是 ADR-0103
花一整篇消灭的那种情况的反面版本（更糟：没人改配置，权限却变了）。

写盘的三条约束：

- 目标文件不存在 → 写出完整文件。
- 已存在 → **拒绝覆盖**，除非 `--force`；已存在时只允许追加一个 `[providers.*]`，且必须在
  打印 diff 之后询问确认。
- 任何情况下都不静默改动已有的 `[sandbox]` / `[network]`——那是安全边界，改它必须是用户
  看到 diff 并点头的动作。

`secret` 类型的答案**绝不落进 `config.toml`**：文件里只出现 `api_key_env = "..."`，与
ADR-0039 的 key store 及现有两条取值路径一致，不新增第三套。

实现放在 `crates/qcode-kernel`（`rust-embed` 嵌入 `template/` 目录），不放在
`crates/qcode`：三个前端都要读模板，而 `qcd` 不依赖 `crates/qcode`——放错地方的表现是
「GUI 能列模板、qcd 编译不过」，或者更糟，为了几个 TOML 把 gpui 链进 daemon。选
`rust-embed` 而不是 `include_str!` 是因为 debug 构建从磁盘读：改模板不用重编译，而
`include_str!` 还得手工维护文件清单，加一个模板忘记加一行，表现是「模板存在但运行时找
不到」。

### GUI：沙箱页补表单约束与能力说明（ADR-0104 第三步）

沙箱设置页现在写明每个后端能做什么、不能做什么，并给出表单级约束；`bwrap` 未安装时点击
给出安装提示，不切换选项（此前会切到一个随后必然失败的选项）。顺带修掉按钮被挤出视区的
问题。

### GUI：设置页与状态栏

- 设置页统一 Inline 布局，行内问号提示改为 hover 触发（此前点击才出，容易误触）
- 设置窗口跟随主窗口尺寸（2/3 改为 3/4），居中
- 状态栏沙箱随设置切换**实时**更新，文案改为「xx沙箱」；`ctx` 并入左侧
- 保存后 backend 不再「一次性」：状态栏持续跟随配置，而非只在保存那一刻刷新
- 沙箱页与保存提示不再承诺「立即生效」——配置的生效时机是契约（ADR-0103）

### GUI：首次打开窗口按屏幕比例自适应

首次打开不再用固定 1200×620：取能放进工作区 90% 的最大 16:9 窗口，clamp 进
[900..1920]×[600..1200]，再确保不超出屏幕。固定比例让窗口在所有屏幕上形态一致，不再随
屏幕宽高比漂移（1.6 到 2.2）。高 DPI 屏（150% 下逻辑工作区 1280×672）得到 1075×605，与
旧默认观感相当；2K/4K 封顶 1920×1080。取不到显示器时回落固定默认值。

### GUI：模型设置与 provider 链路

扩充内置模型供应商；自定义提供方支持「获取可用模型」。修掉设置页 provider 添加/删除/密钥
链路的若干问题。

### 修复：终端里敲 `exit` 不再留一块死界面

GUI 终端里 `exit`，shell 走了，标签页留着：一块灰着的网格，打字、粘贴、回车全被
`has_exited()` 悄悄吞掉，既不报错也不关闭。原因是 `service_terminal` 只处理 OSC 52 剪贴
板，从没看过子进程。现在每拍先摘掉所有已退出的标签页（沿用 `close_active` 的收尾方式：
`close` 要发进程组信号并等待，不能跑在 UI 线程）；一个不剩时回到任务视图。后台标签页的
shell 自己挂掉也会被同样收掉。

### 构建与门禁

- **clippy 的两处红**：`template.rs` 的 `collapsible_if` 合成 let-chain；
  `setup/fields.rs` 的 `needless_return`（三个平台分支末尾的 `return None;`）。
- **GPUI Kit 0.9.1 → 0.10.0**：5 个包同步。主要演进是 RTL 支持（`gpui-component` 内部把
  `.right(n)` 换成 `.inset_e(n, cx)`），我们自己的代码一行没改。
- **CI 矩阵加 `ubuntu-24.04-arm`**：这是 CI 里唯一的原生 aarch64-linux 编译器，也是发布
  矩阵的同一架构。`v0.15.3` 漏掉的那个 `c_char` 在 arm 是 `u8`、x86 是 `i8` 的 bug，
  就是它这类问题。
- arm 行改跑 `cargo check` + clippy，不再链接测试二进制：从零链接约 90 个测试二进制会
  超出 runner 能承受的峰值（两次 SIGTERM，零个测试开始跑）。它要抓的是编译期错误，
  `check` 就够；逻辑测试由 x64 与 macOS 负责。
- 四个 GitHub Actions 脱离 Node 20（`checkout@v5`、`upload-artifact@v6`、
  `download-artifact@v7`、`cache@v5`）。`upload@v6 → download@v7` 的跨 job 交接用探针分支
  真验过——那个工作流只由 tag 触发，等下次发版才发现就太晚了。

## 0.15.3 — 2026-11-18


补丁版：定时任务的三个「状态不落地」问题，加上一批构建与门禁修复。**没有破坏性变更**：配置
与日志格式不变，`qcd` 只是多了一个信号（`SIGUSR1`），没人发它就没人会注意到。

### 定时任务：立即执行之后就不投递了（`23a482a`）

`RunNow` 走的是一条与调度扫描不同的路——直接投递，不登记。于是以会话日志为事实源的确认链
断在起点：回执写不出来、运行记录缺一条、「执行中」的等待态没有人解除。

三处一起修：

- driver 新增 `register_delivery` / `confirm_landed`，直接投递也进同一套登记-确认闭环。
- 推进判据从「确认时刻」改成「投递发生点」。原来一个投递排队排到下一周期之后才落盘，会把
  下一个周期当成已消费吞掉——症状是**「立即执行一次之后就不再投递」**。
- 投递前加准入闸：目标会话锁（跨进程，ADR-0060）+ 最小投递间隔 60s，命中即拒并回
  `ScheduleRunNowRejected`，界面解除等待态。原来这种情况下按钮会永久卡在「执行中」。

顺带对齐了等待态的精度：`clicked` 截断到秒，修掉同一秒内确认导致的永久卡死；新增 `fs_watch`，
`qcd` 开车写任务表时 GUI 即时刷新（不需要进程间连接，双方唯一的交集是磁盘上那张表）。

### `qcd` 退出后，开着的窗口不接手（`ad6dbd1`）

从界面点「停止常驻驱动」之后，`locks/driver.lock` 无人持有、定时任务不触发、界面如实显示
「驱动不在跑」，但同一句提示里写着「GUI 开着就行」——两句话互相矛盾。

原因是驱动锁只在窗口启动时抢一次，之后每一拍只问 `driver_lock.is_none()` 就跳过，从不重试。
「启动时 qcd 在跑」这个瞬时事实被冻结成了永久状态。改成每拍在「不是驱动」的分支里再试一次
抢锁（`try_lock_file` 立刻返回，不拖慢 UI 循环），抢到就接管并说出来。

### 用过时配置的进程必须说出来（`d1a301f`、ADR-0103）

`assemble` 一次同时建 egress 代理与 OS 沙箱，`[sandbox]` / `[network]` 决定 agent 能碰什么。
但 `qc gui` 会在文件变化时重建，`qc tui` 与 `qcd` 不会——于是收紧 `extra_read`、关掉
`allow_pty` 之后，进程照旧按旧权限跑，直到重启，而且不报任何错。

新增 `ConfigWatch`（记录装配时 mtime，`changed()` 只报一次，文件被删也算改动）：TUI 每 60 帧
检查并写进 transcript（1s 节流，stat 在 60Hz 上没有意义；写 transcript 而不是状态栏闪一下，
是因为这条警告要在用户回头看「为什么收紧没生效」时还读得到）；`qcd` 每拍检查，同时写日志与
stderr（无人值守时只写日志等于没写）。

`qcd` 加 `SIGUSR1` 重载：空闲时重新 assemble 并换入，运行中标记 pending，装配失败保留旧引擎
并明说。**注意 ADR-0103 的教训已写进代码注释**：重载最初用的是 `SIGHUP`，而 `SIGHUP` 归退出
路径（`process::exit(129)`），实测把 daemon 直接杀掉了。所以别再「改回去」——`lifecycle.rs`
里有一条测试钉住这个字符串的归属。

### 构建与门禁

- **`make app` 曾红在 macOS 分支**（`3010338`）：kqueue 那段用了 `EV_SET`（C 宏，libc crate
  不导出）与 `libc::Kevent`（真名是全小写 `kevent`），还漏了 `OsStrExt`。都是一读即可发现的
  编译错，但只在 macOS 上编，而那批提交没跑过门禁。
- **`Reason::SigHup` 在 Windows 上不存在**（同一提交）：变体是 `#[cfg(unix)]` 的，钉它的测试
  却没跟着门控，Windows 的 `lib test` 报 E0599。
- `clippy --all-targets` 的栈溢出（`c0acc87`）：测试模块重复 `use super::*`，把 `use crate::*`
  那条链重走一遍，`gpui_kit::actions!` 展开时 rustc 递归耗尽栈。测试只用到一个符号，改显式导入。
- 段头乒乓键的过渡态改为等状态跟上才撤销（`03a339a`）：`spawn` 返回只说明进程创建成功，
  `qcd` 还要一两秒才握住锁，原先此刻就清过渡态，按钮会「灰→等→绿」跳一下，看着像没生效。
  补上注释里承诺却没实现的 10s 兜底（防「刚起就崩」永远转圈）。

### 界面

模型设置页改版（`19753d0`）：只展示已配置模型的 Provider，卡片可展开模型列表；「＋ 添加模型/
供应商」合并成一个选择框（自定义提供方入口也在里面）；展开列表里「配置模型」弹框只含模型目录
编辑器。移除顶部默认模型下拉，绿点改表示当前默认；移除设置页与主界面的无密钥端点自动可达性
探测。顺带修掉「表格保存被空数值字段阻断」。

## 0.15.2 — 2026-11-18

补丁版：三个界面 bug，其中第一个会**丢用户的输入**。都是「界面自己猜状态」造成的——一处是
turn 在不在跑由视图自己记，两处是侧栏按内容宽度铺开、没给标题让步的余地。没有破坏性变更，
配置与日志格式不变。

### 「有 turn 在跑」只由引擎结算（ADR-0102）

起因是一条界面反馈：没改配置，却显示「Turn 结束后应用」。查下去不是文案问题，而是
`TaskUi::turn_in_flight` 这个字段有 5 处置真、3 处置假，而「到底有没有 turn 在跑」的权威在
引擎的 `live` 映射——两边没有任何对账。三种能指到代码的后果：

- **丢字**：`[ui] busy_delivery = "steer"` 时，空闲状态下 steer 会**按值收下文本后返回
  `None`**，而输入框已清空、标记已置真。用户看到的是「发出去了，但模型没回」——丢的是整句话。
- **卡住**：建任务失败的两条路径只发 `TurnFailed`，没有跟事件，于是界面认为 turn 还在跑，
  目录改动排进 `pending_roots`、重命名排进 `pending_task_renames`，等一个不会来的 turn 结束；
  「删除任务」直接变灰。
- **误结算**：切 provider 失败时发的 `TurnFailed` 收口了一个**还活着**的 turn，把正在等审批的
  提示一起清掉。

根因不是「少一次同步」，而是**一个事件同时表示「turn 结束了」和「有句话要说」**。ADR-0102
把充要条件写死：

> `TurnFailed` 的充要条件是「这个 turn 不会再有下文」。

按此审计三处调用点全部成立；「切 provider 失败」改用新的 `UiEvent::Notice`——同一个横幅槽位，
但不碰 `turn_in_flight`、不 `abort_turn`、不清待审批。另定：乐观置真保留（「停止」按钮必须
立刻可点），但**置假只能来自引擎**；引擎忽略命令时必须要么照做、要么回一条事件，禁止静默丢弃。

### 侧栏两处溢出

- **段头把按钮挤出面板**：字号放大到 20 后，「定时任务」段右侧那颗 `…` 跑到侧栏外面。两个段头
  都是 `.justify_between()` + 两个内容大小的子 div，没有 `flex_1`、没有 `min_w(0)`、标题也没有
  `whitespace_nowrap`，宽度不够时没有任何东西让步。而**图标与按钮是固定 px，只有文字随
  `font_size` 缩放**，所以溢出必然先出现在标题那侧。补上任务行早就在用的那个组合
  （`.flex_1().min_w(px(0.0)).overflow_hidden()`）。
- **目录编辑器的按钮比行大一圈**：行高 24px，按钮是默认 `Size::Medium` = 32px，上下各溢出 8px，
  还占掉侧栏一半宽度。改 `Size::Small`（24px）并把行高抽成 `ROOT_ROW_H` 写死对应关系；字形也从
  文本（`★ ☆ ↗ ×`）换成图标管线，与段头一致。

已知边界：字号极大（如上限 32）时段头标题会被裁得很短。这是选定的取舍——裁剪自解释，而按钮
跑到面板外是点不到。

## 0.15.1 — 2026-11-17

一个「把量出来的数字兑现成结构」的版本。三件事互不相干，但都是先把现状量清楚、再发现
量出来的东西和代码假设不一致：快照装的东西不是仓库、`command_prefix` 拦的不是命令、
`qcd` 的工作区不是它以为的那个目录。**没有破坏性变更**：旧布局的快照仍可读（不自动迁移，
见 ADR-0101 边界 3），配置格式不变。

### 快照：blob + 每 turn manifest（ADR-0101）

先按 ADR-0101 的口径量了本机（4 个会话 / 587 个 turn）：

    699,584 个实例  22.3 GB  →  2,637 份唯一内容  112.9 MB   (202×)

去重率比 ADR 正文实测（4×）高两个数量级，但**变量不是去重率，是快照装了什么**：90.9%
（20.3 GB）来自家目录——`.WebUI`（浏览器 profile）、`.bun/install/cache`、
`.anaconda_backup`；仓库只占 2.02 GB。**250 个 turn 的 64 MB 额度在家目录上就用完了，
仓库一个文件都没进快照**：既有空间代价，又没有恢复价值。

两个成因都在 ADR 射程之外，先修它们：

- **遍历根取的是引擎进程的 workspace，不是会话的 `primary_root`**。从 `$HOME` 启动的 GUI
  打开 checkout 后 `RunOptions.cwd` 仍是 `~`，整棵家目录被当工作区复制；而 `restore` 按
  `primary_root` 拼路径，两边键对不上——**回滚会写到错误位置**。改：`turn.rs` 用
  `task.primary_root()`，无 roots 时才回落 `cwd`。
- **`TREE_SKIP` 只有 14 项，全是仓库内缓存**，家目录那一类一项都没有。补上 `.WebUI`、
  `.bun`、`.cache`、`Library`、`.local`、`.anaconda_backup` 等。理由与 `target/` 相同：
  跳过只放弃那个目录的回滚能力，不放弃它的内容。

然后才是 ADR-0101 本身：快照从「每次全量复制」改成内容寻址的 blob + 每 turn 一份
manifest，blob 按会话存放。**存量 22 GB 不自动迁移、不自动清理**——回收要删会话或手工
清目录，`scripts/gc-orphan-snapshots.sh` 与 `scripts/reset-snapshots.sh` 是给这个用的。

### 沙箱：两条规则其实都没拦住东西

- `command_prefix` 用的是 `command.starts_with(prefix)`，于是 deny 规则只在命令**以该
  前缀开头**时生效。实测 11 种常见写法里 7 种能穿过 `rm -rf` 与 `git push --force` 的封锁：
  `cd /tmp && rm -rf x`、`sudo rm -rf /tmp/x`、前导空格、`/bin/rm`、`sh -c '...'`、
  `git push -f`。而 `[sandbox] mode = "none"` 时这两条规则就是**唯一的边界**。
  改成先按 `;` `&&` `||` `|` 换行、子 shell 与 `$( )` / 反引号切分成简单命令，再逐段匹配。
  两个方向刻意不同：`deny` 命中**任意**一段即拒（多拒可挽回，少拒不能）；`allow` / `ask`
  要求**每一段**都匹配（按「任一」放行会让 `git status && rm -rf x` 继承 allowlist）。
  重定向先剔除，否则 `allow = ["run_shell:cargo test"]` 会被 `2>&1` 切成两段而失效。
- `qcd` 从 GUI 启动时 cwd 是 `/`（ADR-0085），而这个 cwd 被当作沙箱 primary root，
  `profile_for_roots` 对文件系统根是硬拒绝——于是设了 `sandbox-exec` 之后**从 GUI 启停
  daemon 全部无效**：spawn 成功、2ms 后退出，界面只是「点了没反应」。新增
  `qcd::launch_workspace` 复用 GUI 早就有的「根换成家目录」规则（`choose_workspace`）。

### Windows：受限令牌分配不出控制台

`53d7cab` 给 `CreateProcessAsUserW` 加了 `CREATE_NO_WINDOW`，Windows CI 的 `mock smoke`
自那以后一直红（`helper exited with 66`——66 是**被沙箱的进程**的退出码，它连解释自己
为什么失败都做不到）。根因是 `CREATE_NO_WINDOW` 的语义是「给**分配**一个不显示窗口的
控制台」，分配要访问 `WinSta0`，而受限令牌只带四个 SID、原用户 SID 已被剥掉。

两种父进程分开处理：父进程**有**控制台（终端里的 `qc`）什么都不加，子进程挂到父进程那个
控制台上；父进程**没有**控制台（`qcd`）用 `DETACHED_PROCESS`，即「不要控制台」而不是
「分配一个隐藏的」。两者都不含 `CREATE_NO_WINDOW`，都保留 `CREATE_SUSPENDED`。

顺带：快照记录在 Windows 上碰到同一个 sha 的 rename 竞争会报假警告——`rename` 只在 Unix
上静默替换，Windows 上后者以 "already exists" 失败。字节相同是构造出来的（文件名就是它
的 sha256），所以 rename 失败后目标已存在即视为成功。

### 门禁：本地绿灯曾经不可信

`cargo deny` 在推送后红在 `chrono` 的 unmaintained 公告（RUSTSEC-2026-0543，全版本受影响、
没有可升级目标）。换不掉：chrono 不是我们的选择，依赖树里 5 个第三方包各自要求它
（gpui 栈四个 + `rmcp`）。与已有的 `paste` / `instant` 等同形豁免。

**但更值得记的是它为什么没在本地红**：`build-for-release` 的 `cargo deny --offline check`
用的是本机 advisory 库，而本机的库停在 11-12——公告 09-14 就发布了，那之后库没再更新。
本地 `make check` 因此一路绿灯。这个盲区已写进脚本注释。

### 小改动

- 定时任务的 `title` 参数改成 dsh 的 `TITLE_HELP` 风格（动作+对象，省略元词/时间/状态/id），
  模型不再原样复述用户输入。
- 侧栏头部与「工作中」的 QC 标记改用 dock/tray 的品牌蓝（浅色 `#2F6BFF`，深色提亮到
  `#6691FF` 以在 `neutral-950` 上拿到 6.66:1）。同一个标志在两处颜色不同，看起来像两个产品。
- `flooding` 测试的灵敏度按实测重写，预算收到 5s。

## 0.15.0 — 2026-11-17

一个「把版本号变成可问的事实」的版本：`qcd` 终于能报自己是谁，顺带把工具链的下限提到
与各处实际使用的版本一致。**升级提示**：MSRV 从 1.95 抬到 1.100，从源码构建需要
1.100+（见下）。

### `qcd --version`：那个从来没被问过的产物

发布流程里 `qc` 一直有 `--version` 对账（`build-for-release` 拿产物报的版本与文件名比），
而 `qcd` 没有——它只被复制、从不被问。于是有一句话无法验证：`qc update` 的注释写着
「旧 `qcd` 留着也能跑，只是版本口径不一致」，而**没有任何东西能读出那个口径**。

现在 `qcd --version` 打印 `qcd 0.15.0`（与 `qc 0.15.0` 同形），`-V` 同义；`-v` 仍然是错，
留给将来的 verbose——让它先在版本上被占掉，等 verbose 真做出来时脚本里的 `qcd -v` 会
从「报版本」悄悄变成「跑起来并刷屏」。

关键是**位置**，不是那行 `println!`：

- 排在日志初始化、`lifecycle`、那把用户级锁**之前**。理由是这个问答由脚本发起，而它
  最该被问的时刻恰好是「磁盘上刚换了文件、老进程还活着」——那一刻锁是占着的。放在
  `acquire_in` 之后，这个问题在需要它的时候正好问不出来。
- 顺带修掉一处真实副作用：`--help` 原本在 `run()` 里，于是它会先在数据目录建出 `logs/`、
  写一对 `session starting` / `session ending` 再打印帮助。一个只问问题的调用不该留下
  任何现场。`--help` 和 `--version` 一起搬到了最前（`main` 的 `early_exit`）。
- 顺带修掉 `qcd: qcd: unknown argument` 的双重前缀。

三个消费方接上：`build-for-release` / `.ps1` 的本机产物现在也问 `qcd`；`qc update` 装完
`qcd` 读一次并区分三种结果（起不来 / 太旧不认 `--version` / 报的版本不对），一律警告、
不改退出码——`qc` 已经换好并生效了，此时报「更新失败」是假话。

### MSRV 1.95 → 1.100：一个数字而不是两个

`[workspace.package] rust-version` 抬到 **1.100**，与开发机、`rust:1.100` 容器镜像、
CI `msrv` job 一致。此前声明 1.95 但没有任何入口在用 1.95，两个数字只会各自漂移。

- **对从源码构建的人是可见变化**：1.100 以下现在会被 `cargo` 直接拒绝，一句清楚的错，
  而不是在某个依赖的 build script 里炸出看不懂的东西。
- **CI `msrv` job 的性质变了**：主 job 跟 `stable` 浮动，`msrv` job 是唯一守住声明的
  东西。它现在不再证明「支持更旧的编译器」，只防 `stable` 漂移——护栏仍然有用，但
  `rust-version` 与那个 job 必须一起改，否则声明就是一句谎话。
- 抬高 MSRV 不会让任何东西编不过：现有依赖里声明最高的 MSRV 是 `oo7 0.6.0` 的 1.92，
  而提高自己的下限只会放宽约束。`Cargo.lock` 未刷新，`--locked` 全程通过。

### zig 0.17.0 → 0.17.1

`scripts/install-zig.sh` 钉的版本升到 0.17.1（patch 级，`ci.yml` 的缓存 key 跟着走）。
实测两个 darwin triple 的 cross-check 仍 `checked=2` 通过，`zig cc -target
aarch64-linux-{gnu,musl}` 与 `aarch64-macos` 照常产目标文件，wrapper 里记的那三个坑
（Apple 拼法、`-O0` 插 UBSan、`armv8.5-a` 的 `.note.gnu.property`）一个都没变。

## 0.14.1 — 2026-11-17

### 定时任务段头那颗按钮：彩色图标乒乓键

原来的文字按钮（「启动」「停止」「窗口」）占掉段头一半宽度、读不出是按键，而且
`WindowDriven` 那一格不可点——而它恰恰最该能点（开着窗口时想「关掉后还在跑」，正确动作
就是现在起一个排队等接手的 daemon）。

- 换成 `gpui-kit` 内置的 Lucide `Ghost` 图标：随依赖进来，ISC 许可，不下载、不新增资产。
- **绿色 = `qcd` 在跑，灰色 = 没在跑**，只看这一件事。它与段落那层灰是两个问题：段落灰
  说「任务不会自己响」，图标绿说「那个进程在不在」。所以「窗口正驱动 + 没有 daemon」
  是段落不灰、图标灰。
- 只有过渡态不可点，其余四格都能点：在跑就停，没在跑就启。每条提示都说清「点一下会发生
  什么」与图标颜色。
- **顺带修掉一个真 bug**：排队等驱动锁的 qcd 停不掉——`wait_for_driver_lock` 的同步循环
  从不检查停止信号，`qc daemon stop` 应答了、`cancel()` 也调了，但进程永远不退出，界面
  显示「灰的」而 `ps` 里有个 qcd。现在每轮循环顶部先看取消信号。
- **顺带修掉一处回归**：ADR-0096 把侧栏列表的来源从 config 换成任务表后，`reconcile_config`
  改了表却不广播 `ScheduleChanged`，于是配置声明的条目启动后不显示（「还没有定时任务」）。
  现在动过表就广播一次。

### 那个停不掉的 qcd，值得单独一段

它是本版**唯一会让人以为启动失败**的缺陷，而且症状很别扭：

```
GUI 开着（它在驱动本目录）
  → 点段头按钮启动 daemon
  → qcd 起来，在驱动锁上排队等 GUI 退出（ADR-0092 §10，这是设计好的）
  → 再点一次想停掉它
  → 界面变灰了，`ps` 里那个 qcd 还在，`qc daemon stop` 也说「没在跑」
```

根因：`wait_for_driver_lock` 是一个同步循环，从不检查停止信号。控制通道应答了、
`CancellationToken` 也 `cancel()` 了，但主线程卡在循环里，永远走不到那个 `select!`。
界面之所以显示「灰的」是对的——它已经把用户级锁放掉、控制通道也关了——所以两个信号
互相矛盾，而**看起来像界面在说谎**。

现在等待可被打断：每轮循环顶部先看取消信号，是就写一条 `driving: false` 事件、打印
一句、正常退出。这条路径在此前没有入口（按钮不可点就走不到），所以它从阶段 3 一直
躺到 0.14.0。

### 修掉一条随机的假红：`probing_does_not_keep_the_lock`

`--test-threads=8` 下约 20% 概率报「the probe kept the lock」，单跑 60 轮 0 次。
原因不在探测，在**同进程别的测试会 `fork`**：`flock` 的锁挂在 open file description
上，而 `fork` 复制整张 fd 表，于是子进程手里有同一份 OFD；父进程 `close()` 自己那个
fd 时锁不释放，要等子进程 `exec`（`O_CLOEXEC` 才真正关掉）。两条窄窗口偶尔撞上。

测试改成最多等 5 秒拿到锁，而不是断言一次——真漏锁就永远拿不到，测试照样红，性质一点
没松。产品侧不需要改：那里 fork 之后立刻 `exec`，而 `wait_for_driver_lock` 本来就每秒
重试一次（ADR-0092 §10），一次瞬时假 `Held` 只让它晚起不到一秒。

顺带记一条环境坑：本机时钟回跳过，cargo 会按 mtime 认为旧测试产物是新鲜的——压测时要
用 `cargo test --no-run` 打印出来的真实路径，`target/debug/deps/` 里那份可能是陈旧的。

## 0.14.0 — 2026-11-16

### 修掉一个静默失效：数据目录路径太长时互斥会「假装成功」

`locks/qcd.sock` 超过 `sockaddr_un.sun_path`（macOS 104 / Linux 108 字节）时，`bind` 失败
而 `acquire_in` 退回 `Disabled`——**`qcd` 照常运行并驱动定时任务，只是完全没有互斥**，两个
实例可以同时写一份 store。警告写在 detached 进程的 stderr 上，而那是 `/dev/null`。

触发条件不是「路径深」，是「路径随机」：`HOME` 指向 `$TMPDIR` 时（CI、沙箱、agent）canonical
之后正好 105 字节，超 2 字节。同一台机器这次能跑、下次不能。

修法（ADR-0099）：把**身份**与**地址**分开。

- 身份（`for_scope` 的 `data_dir`）仍然 canonical，但改成 `realpath -m` 语义（解析已存在的
  前缀、尾部原样），于是「目录还不存在」与「存在」给出同一个身份。
- 地址（socket）放得进 `<data-dir>/locks/` 就用它；放不进才搬到一个每用户私有（`0700`）的
  短目录，名字是身份的稳定哈希。**锁永远不搬**——`flock` 不在乎长度，而 `locks/` 是「这个
  目录有没有驱动」的捷径。
- Windows 的管道名换掉 `DefaultHasher`（标准库不承诺跨版本稳定），用显式的 FNV-1a。
- `Disabled` 的原因现在进 `<data-dir>/logs/qc.log`，`qc daemon status` 同时能看到。

实测：当年 105 字节那个场景，`daemon start` 立刻起、`status` 报在跑、日志写明通道搬到了哪、
`stop` 走回退通道成功。三条新测试验过会红（拆掉回退立即失败）。

**代价**：回退布局是新的隐藏变量，它必须是纯函数（已由测试钉住）；回退目录有临时目录清理
风险（锁还在，只丢 `Stop` 通路）——写进 ADR 的「后果」，这次不做看门狗。

### 定时任务可以后台跑了：`qcd` + `qc daemon start|stop|status`

**这是本版最大的变化**：定时任务不再要求你开着一个 GUI 窗口。

```bash
qc daemon start      # 起一个没有界面的 qcd，活到 logout / 关机
qc daemon status     # 谁在跑、服务哪个数据目录、驱动什么状态
qc daemon stop       # 通过控制通道请它退出（不是 kill）
```

之前定时任务只在你开着 GUI 时触发——关窗还好（隐藏到托盘），但**退出进程就停**，
机器休眠、重启之后都不再有人推时钟。对「每天 08:00」这种最典型的需求，那等于要求
那台机器上永远挂着一个 GUI 进程。

现在两条路都行：GUI 开着，或者 `qcd` 在跑。`qc schedule list` 的驱动行会告诉你
现在是谁在开车。

**`qcd` 是一个独立的二进制，不链 GPU 栈。** 实测 69M，而 `qc` 是 199M；
`cargo tree -p qcd` 里 gpui/wgpu/winit 计数为 0（`qc` 是 39）。它不是「`qc` 的
一个子命令」——依赖按 package 算，塞进同一个 package 会把整条 GPU 栈链接进一个没有
窗口的常驻进程，而且不会报错，只在发布物体积上体现。

**没有 GUI 也在跑的证据**：`qc daemon start` 之后，一条到点的任务自己跑完
（`qc sessions` 显示 `turns=1`），全程没有任何窗口。

**让路而不是抢**：GUI 正在推时钟时，`qcd` 不退出，而是每秒试一次锁，GUI 一关就接手。
实机日志：

```
qcd: another driver (a GUI window?) holds this data directory; waiting...
qcd: taking over (the other driver exited)
```

**一个用户只有一个 daemon**（`locks/qcd.lock`，每用户一把，base 是
`$HOME/.local/share/qcode`，与 `--data-dir` 无关）。同一个用户的两个不同数据目录的
`qcd` 会互相拒绝；换一个 OS 用户另起一个是允许的。

> 上面这句原写作「一台机器只有一个」，是错的：锁的 base 在家目录下，并不跨用户。
> 实测（2026-11-16）：同一 `HOME` 下换 `--data-dir` 被拒；换 `HOME` 两个 `qcd` 并存。
> 术语与推理见 ADR-0098 §2。

**`qcd` 与 `qc` 一起发布，且必须放同一个目录**：`make app` 的
`QCode.app/Contents/MacOS/` 下有两个二进制（`qc` 61M + `qcd` 16M），发布归档里的
`qcd` 与 `qc` 同级，另有一条独立资产（`qcd-<版本>-<平台>`）供更新器分别替换。

这一条曾经漏过，而且是**七个入口一起漏**：`make app`、`make linux-desktop`、
`build-for-release`（bash 与 Windows 的 pwsh 两份）、Homebrew、Scoop、winget 全都只装/只编
`qc`，自更新也不管它。
于是 GUI 段头那颗「启动」按钮在打包版里点下去只会得到一句 `qcd` was not found，
而所有测试照绿——因为 `cargo build` 把两个二进制都放进 `target/debug/`，`find_qcd`
找同目录兄弟那一步永远命中。现在有一条读脚本与清单的测试盯着它
（`every_packaging_path_ships_the_daemon`），去掉任意一条就会红。

`qc update` 现在也把 `qcd` 换到同一版本（装在 `qc` 旁边）。走裸二进制路径的用户没有
包管理器替他们补文件，漏了这一步就等于「更新完定时任务不能用」。

**`stop` 走控制通道，不发信号。** 通道多给一样东西——应答：`kill` 成功只说明信号发
出去了，不说明对方收得到、更不说明它准备退出。退出走的是正常路径（日志里
`reason=normal`，不是 `sigterm`）。

### GUI 段头有了「启动 / 停止」按钮，TUI 有了 `/daemon`

上一段说的是 `qc daemon start`。这次把它搬到界面上（ADR-0098），因为「你得先记得开窗口」
正是定时任务不可靠的老原因——而 CLI 只服务那些已经知道该敲什么的用户。

GUI 定时任务段头那颗按钮只有四种状态，全是**看得见**的判断：启动 / 由窗口驱动（不可点）/
停止 / 被**别的**数据目录占用（不可点）。过渡态压过一切，`stop` 在途中显示「停止中」，
否则用户会连点。

驱动不在时列表**变灰但可编辑**（ADR-0090：登记任务本来就不需要驱动），只有「立即执行」真
禁用——它是执行，不是登记。合盖或 `SIGSTOP` 让心跳停住时显示 `Held` 的黄字警告而**不变灰**：
它醒来会继续，灰掉等于劝人重建一个本来没事的任务。

TUI 里是 `/daemon start|stop|status`，与 `qc daemon` 一一对应；没有为它造一套定时任务界面
（在终端里切出去敲一条命令更省）。

**做这个功能时踩出来的两个 bug**（都在本版修掉）：

- 探测会留下进程内登记，于是每秒轮询的 GUI 第一次显示「启动」、之后永远是「停止」——
  一个假的「有人在跑」。CLI 单次调用撞不上，只有轮询的界面会。
- `daemon start` 在锁机制不可用时报「probably exited」，而进程活得很好、只是没有互斥。

打包那一课（`qcd` 七个入口一起漏、打包版里点「启动」得到 `qcd` was not found）在上一段
末尾，它和这颗按钮是同一件事的两半。

### `qcode-driver`：一拍之内的决策与记账搬进纯逻辑 crate

投递、记账、确认、崩溃恢复从 GUI 的 `tokio::select!` 分支搬进 `qcode-driver`，IO 走
`Host` trait。收益不是省代码：「到期会不会投递 / 投了会不会重投 / 重启会不会重投」
现在能在单进程里用假时钟 + 真 store 验。

**ADR-0092 的验收因此进了 CI。** 原文要求「不开任何 GUI，建一条 1 分钟后触发的任务，
到点自己跑完」——手验要真等一分钟。现在 `Daemon::tick(at)` 的两个时间来源都是参数
（单调时钟判「刚才在不在」、注入的墙钟判「到点没有」），于是那个场景是一次
**0.04 秒**的普通测试。

搬的过程中抓到一个**只有重启才暴露**的 bug，它在原代码里同样存在：重启后第一拍总是
「进程刚回来」，而那条分支在确认与恢复之前就返回了——于是「投递已落盘、规则没推进」
这个状态在新进程里没有任何路径能走到，任务被静默收尾、回执为空。原代码同样存在，
只是那段逻辑长在窗口生命周期里，谁也复现不了「杀掉进程再起来」。

### 修复：损坏的 `tasks.json` 会静默丢掉全部定时任务

`load_schedule_tasks` 曾用 `unwrap_or_default()`：解析失败 = 空表，而空表会被下一个
读-改-写原样写回去——**所有任务被一条新任务覆盖掉，没有任何错误**。

现在拆成两个入口：只读路径保持宽容（驱动扫描、侧栏列表不能崩），**写路径用严格版**
（文件不在 = 空表；文件坏了 = 报错且不写）。损坏时磁盘上那份一个字节都不变。

### 其它

- 会话标题由模型自动生成（用户重命名 > 模型 > 确定性兜底 > 任务名），事件 schema 12。
- 定时任务改为对话内创建（ADR-0097），侧栏表单入口去掉。
- GUI 定时任务详情页运行记录分页加载。
- 修复 Windows 会话锁冲突未统一返回 `Locked`。
- 门禁：跨端检查现在跑 `cargo clippy` 而不只是 `cargo check`（只在别的平台触发的
  lint 以前完全看不见——同一个漏法连踩两次）。


## 0.13.0 — 2026-11-16

**一个行为变更，其余是新增。** 定时任务的创建入口从侧栏搬进了对话。

### 会话标题由模型自动生成

会话不再一律是「新会话」或一句截断的原文。标题来源有优先级，从高到低：

1. **用户重命名**——手动改过就以你为准，任何自动生成都不会覆盖
2. **模型生成**
3. **确定性兜底**（从首条消息里取，纯本地、不发请求）
4. **定时任务名**——定时任务建的会话直接用工整的任务名

生成调用**与回合并行**跑，不占回合时间；**失败静默回退**到第 3 级，不会因为标题
拿不到而让会话卡住或报错。落盘要等会话锁，所以不存在两个写者抢同一个会话日志。
回合结束立即刷新侧栏，不必等重开。

新增 `[session_title]` 配置段（可关闭）与 `TitleGenerated` 事件（事件 schema 到
**v12**）。旧 reader 读新日志不受影响：事件按行追加，读端容忍未知 kind——
**向后兼容，但向前不保证**（0.12 的构建不认识 `TitleGenerated`，会跳过它，标题
显示为兜底值）。

### 定时任务改为对话内创建（**行为变更**）

侧栏的「＋」与 ⋮ 菜单里的创建项**去掉了**。现在建任务就是跟 agent 说一句
「每天八点提醒我看 CI」，或者用 `/schedule`。

理由是表单填不出好的定时任务：真实需求往往带条件（「工作日」「如果 CI 失败」），
而表单只有类型下拉加参数格。让模型先把话听全，再一次问清缺的项，比让人对着六个
输入框猜要填什么更省事。

- `schedule_create` 的参数**全部可选**。缺的由工具**一次问全**（名称 / 内容 /
  周期 / 工作目录 / 目标），不是逐项追问。
- 周期那一题用与编辑表单**同构**的结构化选择器（类型下拉 + 参数），不是让你手写
  cron。
- **headless 下缺必填项直接报错，不编造**。这是刻意的：`qc run` 里没有人能回答，
  猜一个 `daily 09:00` 会让用户以为任务建好了，而那是错的。
- 建完把任务名写成无标题绑定会话的标题（`set_session_title_if_missing`）——不覆盖
  你手动改过的名字。

顺带修掉一个真 bug：删掉最后一个活动任务后发消息报 `session not found`。

### 其它

- **GUI**：定时任务详情页的运行记录分页加载，最近投递内容自动换行。
- **修复 Windows 会话锁**：会话锁冲突统一返回 `Locked`。此前那边返回的是原始 OS
  错误，于是「锁被占用」被当成「读不出来」，标题生成等需要重试的路径直接放弃。
- **`qcode-driver`**：一拍之内的决策与记账搬进这个纯逻辑 crate（ADR-0092 §11 阶段
  1），GUI 成为它的消费者。同一批闸门 GUI 与（未来的）daemon 只有一份实现。
- **门禁**：darwin 两个 triple 进 CI，`make check-platforms` 每次 push 必跑；
  新增 `docs/DEVELOPMENT.md`。

### 修复：`[schedules]` 配置条目被投递两次

`[schedules.<name>]` 声明会被导入成运行时任务，而配置路径**继续自己投递**，于是同一个条目
一次到期投两遍。真机实测（`cron = "* * * * *"`，GUI 跑 150 秒）：**4 个会话、4 个回合**，
每次触发双份 token。配置路径那份还不带 `scheduled` 标记，转录里既看不出是定时执行、也无法
归属到任务。

顺带暴露第二个问题：两套账本必然漂移。把 cron 从 `* * * * *` 改成 `*/5 * * * *` 再重启，
sqlite 的 `schedules` 表按新 cron 走、导入的任务按旧 cron 走——改配置只改了一半。

- `[schedules]` 与任务表**合一**：启动时 `reconcile_config` 建 / 改 / 删都传播，此后只有
  一条投递路径（ADR-0096）。修复后同一份配置 150 秒内 2 个会话（每分钟一个），都带标记。
- 新增 `ScheduledTask.origin`（`user` / `config`）：配置来源的任务拒绝在 GUI/CLI 侧
  `pause` / `resume` / `edit` / `delete`，报错并指出改 `config.toml` 的哪一段；`run_now`
  照旧。`enabled = false` 映射成 `Paused`（不是删除），重新启用时历史接得回来。
- 删掉配置路径专用的状态：sqlite `schedules` 表读写、`ScheduleState` / `ScheduleStatus` /
  `Tick` / `Recovery` / `tick()` / `recover()` / `advance()`。老库里的表不 DROP。
- **升级注意**：旧库的 `schedules` 表不再读，所以首次启动时 `next_fire_at` 按
  `cron.next_after(now)` 重算、`missed_windows` 归零一次。两者都是「下一次该何时触发」的
  等价答案。
- 坏条目（cron 写错）**不会**删任务：`declared` 取 `config.toml` 的键，而不是解析成功的
  子集，否则一个拼写错误会连投递历史一起删掉。

### 定时任务：一拍之内的决策与记账搬进 `qcode-driver`

投递、记账、确认、崩溃恢复从 GUI 的 `tokio::select!` 分支搬进 `qcode-driver`，IO 走
`Host` trait（ADR-0092 §11 阶段 1）。收益不是省代码：「到期会不会投递 / 投了会不会重投 /
重启会不会重投」现在能在单进程里用假时钟 + 真 `SessionStore` 验（12 条，每拍几微秒）。

搬的过程中抓到一个**只有重启才暴露**的 bug，它在原代码里同样存在：重启后第一拍总是
`away`（内存记账为空），而 away 分支在补确认之前就返回——于是「投递已落盘、规则没推进」
那一次的回执在任何路径上都记不下来。真机复现：一个 `once` 任务跑完完整一轮后被杀，重启后
`status: ended` / `last_receipt: null` / `delivery_log: 0`，而会话日志里躺着完整的
`user_message` + `turn_ended`。现在推进前会先问「这一次其实投过吗」，投过就补记回执
（`recovered:` 前缀）。


### 门禁：darwin 两个 triple 进 CI，`make check-platforms` 每次 push 必跑

装了 darwin 的 std 之后才看清：`scripts/ci-cross-check.sh` 里那句「not checked (target std
not installed)」一直挡着真正的原因——**不是 std 缺，是 C 编译器缺**。补上 std 后检查从
「跳过」变成「失败」，而红的原因与任何改动无关。

- 用 **zig** 供 macOS C SDK（libSystem stub 与头文件，`cargo check` 不链接所以够用），
  新增 `scripts/zig-cc-darwin.sh` / `zig-cxx-darwin.sh`；两个 darwin triple 现在都能
  check + clippy 通过；
- `scripts/install-zig.sh` 固定版本 + 校验 sha256，装到已被 gitignore 的 `.toolchains/`
  ——即 `build-for-release` 的 `find_zig` 本来就在看的位置；
- CI 的 `test (ubuntu-latest)` 新增一步跑它，`actions/cache` 缓存 `.toolchains`；
- **覆盖边界要说清**：17 个 crate 覆盖 15 个，排除 `qcode-gui` 与 `qcode`——`gpui-pre-apple`
  的 build script 是 `#[cfg(any(target_os = "macos", target_os = "ios"))] fn main()`，而
  build script 按**宿主**编译，Linux 上 `main` 是空的，Apple 专属的
  `include_str!(…stitched_shaders.metal)` 永远没有文件。被排除的 `qcode` 里就有
  `boot.rs` / `commands/gui.rs`，那部分仍只有 `test (macos-latest)` 兜着。脚本会把这句打
  出来，不让绿勾暗示「darwin 全查过了」。
- Windows triple 在 ubuntu runner 上仍检查不了（缺 llvm-mingw），继续由 `windows-build`
  原生覆盖；脚本把它们列进 `not checked` 而不是静默跳过。

### 新增 `docs/DEVELOPMENT.md`

开发环境此前散在 README 的三节里（「Linux 构建依赖」「提交前自检」「发布构建」），而
工具链已经是「Rust target × 交叉 C 编译器」的二维矩阵，散着写容易漏。新文档按
「装什么 → 为什么在列表里 → 怎么自检 → 覆盖不到哪里」组织，并附
`make check-platforms` 四种输出的读法。见 ADR-0095。

## 0.12.2 — 2026-11-16

**一个用户可见的 bug 修复 + 一处诊断缺口。** 升级不需要迁移。

### 修复：Linux 从菜单启动时模型配置「消失」

症状是「终端里跑一切正常，点图标启动就没有模型」——同一个二进制、同一份配置。看起来像
配置没读到，实际是**两种启动方式的进程环境不是同一份**：

| 启动方式 | 环境来源 | 含 `~/.zshrc` 的 `export`？ |
|---|---|---|
| 终端里跑 `qc` | 那个交互式 shell | 是 |
| 点 `.desktop` | 桌面会话（`systemd --user` / gnome-shell 派生） | **否** |

配置里 provider 的凭证是 `api_key_env = "DEEPSEEK_API_KEY"`，而 `config::resolve` 的规则是
「env 里没有 key、也没有 `api_key_command` → 这个 provider 不算可用」。于是那个 provider 被
判成没有凭证，模型列表为空。

`restore_launch_environment`（ADR-0086 §3）本来就是为这种缺口写的，但它的 `cfg` 只到 macOS，
注释还断言「Linux 的 `.desktop` 本来就把环境带进来了，没有这个洞」——**那句是错的**。现在
`cfg` 放宽到 Linux：只补当前缺失的变量，所以终端启动与用户真设过的值都不受影响；
`[shell] env_sampling = "off"` 时不补；采样失败只 `warn`，界面照旧能开。

真机验证（点图标启动后的日志）：

```
gui: restored environment from the login shell for a graphical launch added=49 sampled=100 shell=/usr/bin/zsh
gui: config resolved exists=true provider=deepseek model=deepseek-flash key=env DEEPSEEK_API_KEY
```

`key=env DEEPSEEK_API_KEY` 是 `api_key_source`，只在 `env(..)` 返回**非空值**时产生——所以是
真取到了。Windows 仍空转，但这次**如实记成已知缺口**：`.lnk` 由 explorer 拉起，是同一种洞；
没修是本仓没有 Windows 真机可验证 pwsh 采样，声称修好比不修更坏。见 ADR-0094。

### `install-linux-desktop.sh --launch`，以及 `--check` 不再放行坏条目

「我点了图标什么都没发生」原本是这个脚本查不了的故障：菜单没有终端，`qc` 又常常「打印用法
然后 exit 0」，于是症状拿不到任何证据。

- `--launch` 走 `gtk-launch`（菜单用的同一条 libgio 查找），但把 stderr 留在终端；解析不到时
  直接告诉你该看 `--check` 的哪一段；
- `--check` 原先在缺 `Exec=` 时 `continue`——**等于把一个「什么都起不了」的条目标成健康**，
  现在算失败；
- `--check` 原先从不验证启动标记，现在验证：没有 `--launched-from-gui` 的条目会退回终端分支
  （打印用法后退出），这在菜单里与「图标坏了」无法区分；
- `--exec` 只在安装时才有意义，`--check` / `--launch` / `--uninstall` 不再对它打 PATH 警告。

对应 `make linux-desktop-launch`。

### 内部：启动形态的判定变成可测的（判断与采集分开）

三端的「终端还是窗口」判定原先与 `isatty` / `getppid` / 环境变量混在一起，唯一的测试
`the_test_harness_itself_is_not_a_gui_session` 让测试进程自己的环境参与断言，于是在**没有
tty 的桌面会话**里（沙箱、IDE runner、`docker exec` 不带 `-t`）必然红，而判定代码一行没错。

现在规则搬进不带平台 `cfg` 的 `signals` 模块（`MacFacts` / `LinuxFacts` /
`WindowsFacts`），`detect_with_signal` 允许测试注入平台信号。**行为零变化**，但 Linux 的 CI
从此能测 macOS 与 Windows 的判定表——补了 19 格用例。见 ADR-0086 末节。

### 日志文件默认级别收紧：我们的 crate `info`，其余 `warn`

一次 GUI 启动约一百行 `gpui_wgpu` / `zed_xim` / `gpui_linux` 的 `info`，两条 lifecycle 行
成了噪音里的零头——实测 `qc logs -n 5` 只显示 GPU 适配器探测。

- 默认：`qc`、`qcode`、`qcode_*`（我们的）写 `info`，第三方停在 `warn`；
- 判定按 target 前缀的**规则**，不是十八个 crate 名的清单，新增 crate 自动覆盖；
- `RUST_LOG` / `[log] level` 行为不变，仍同时覆盖文件与终端；
- 手写 `Filter` impl 而非 `filter_fn`：需要 `max_level_hint = INFO`，否则热路径上每条
  `debug!` 都会被构造后丢弃。

**第一版就错了一次**：二进制 target 叫 `qc` 而不是 `qcode`，规则漏掉它，文件一条不剩。抓住它
的是端到端跑一遍，单测没抓住（用例照着包名写）。现在的测试按真实 target 判、且走完整 layer
机制断言留/丢。见 ADR-0093。

**同日的复查又抓到两个**：

- `RUST_LOG=inf`（`info` 手滑）不是解析失败——`EnvFilter` 把裸词当 target 指令，于是只启用一个
  叫 `inf` 的 target、其余全关：文件 0 行（默认 2 行），且零报错。现在拼错的裸词按「没说」处理，
  回落默认并给出提示；`RUST_LOG=qcode_gui` 这类真 directive 不受影响。
- `--since 9223372036854775807d` 乘法溢出：debug 构建 panic，release 构建回绕成垃圾时间。改为
  checked 运算，报 `too large` 并退出 1。

### `qc logs` 有了 `--grep` 与 `--since`

即使文件默认已经收紧（上一条），仍会需要「只看某类行」：要查的是
`pid=14275` 怎么死的，而文件里还有别的运行记录。

- `--grep <正则>`：同时作用于尾巴和 `--follow`（`grep` 做不到后者）；
- **带了 `--grep` / `--since` 会搜全部轮转文件**，不只是当天那个。轮转边界是 UTC 午夜（CST
  下即本地 **08:00**），所以跨 08:00 的会话，`starting` 在前一天文件、`ending` 在今天文件。
  原先只读当前文件却照样打印「older files in …: 3」，于是看起来像「只有结束、没有开始」——
  一次真实排查就被这一个字之差挡住了；
- `--since <30m|2h|7d|RFC3339>`：没有可解析时间戳的行会被丢弃，`--follow` 的分隔行例外；
- `-n` 数的是**显示**行数，且是**跨文件总数**，保留最新的那些；不带过滤时仍是「当天文件尾巴」；
- 非法正则报错退出 1，不静默退化成「匹配一切」。

```sh
qc logs --grep 'session (starting|ending)'
qc logs --since 30m --grep 'reason='
```

### `make linux-desktop`：Linux 上等于 mac 的 `make app` + `open`

`make app` 的两半在 Linux 上是两件事：没有 bundle 可打，对应物是菜单入口。

```sh
make linux-desktop      # cargo build --release + 装 .desktop 与图标
```

装完从应用菜单点开即可（`Exec=` 带 `--launched-from-gui`，与 macOS `Info.plist` 的
`LSEnvironment` 等价）。命令行 detach 要用 `setsid qc --launched-from-gui &`，**不能**用
裸 `&`：关终端会给前台进程组发 SIGHUP，GUI 收到就退出（日志记 `reason=sighup`，
实测确认）。`setsid` 让它在新的会话里，挂断就发不到它——注意它是「脱离会话」而非
「忽略信号」，手动 `kill -HUP` 仍然有效。

## 0.12.1 — 2026-11-15

**一个正确性修复，没有新功能。** 升级不需要迁移。

### 修复：一个数据目录可能有两个时钟

定时任务能工作到今天，靠的是一个从没被写下来过的隐含前提：GUI 单实例（ADR-0083），
于是系统里最多只有一个进程在推时钟。**这个前提没有任何东西在检查**——仓库里查不到驱动
锁，只有一条 `driver.heartbeat`，而心跳是只读的观测、不是门票。

后果今天就存在：GUI 单实例的作用域是**显示会话**，不是数据目录，换个会话就能开第二个
GUI，两个都推时钟。而 ADR-0092 的 daemon 一旦落地则是必然——两个进程扫同一份任务表，
各自用**进程内**的「已投递」集合判重。会话的单写者锁挡不住这个：两个驱动完全可以投进
**不同**的会话，谁都不撞锁，却把一件该发生一次的事发生成了两次。

现在 `locks/driver.lock` 决定谁是时钟：非阻塞、持有整个进程生命周期、**由内核在进程死亡
时收走**——所以「持锁」就是活着的证明，不需要 pid 文件，也不需要任何清理代码。

### 驱动状态从三态变四态

判据拆成两层：**锁**回答「有没有」，**心跳**回答「多久没动」。

| 状态 | 含义 |
|---|---|
| `Running` | 锁在手，心跳新鲜：在跑，而且醒着 |
| `Held` | 锁在手，心跳过期：在跑，但可能被挂起或卡住（**醒来会继续**） |
| `Gone` | 没有锁，有心跳：来过又走了 |
| `Unknown` | 都没有：这个数据目录没跑过会驱动的前端 |

旧的三态有两处错，而且后果相反：它把「锁在手但心跳过期」并进了「在跑」，又把「进程被
挂起」和「进程不存在」合并成同一句「不在跑」。前者的笔记本合盖醒来会继续，后者永远不会
——把「被挂起」说成「不在跑、不补跑」，等于劝用户去重建一条本来没事的任务。

**破坏性变更**：`qc schedule list --json` 的 `driver.state` 从三个值变四个
（`stale` → `held` / `gone`）。这是 ADR-0090 承诺过的稳定面，但 `stale` 本身语义就是错的
（它既可能是卡住也可能是死了），保留它只会继续把两个相反的后果混在一起。

### 其它

- `qc schedule list` 的驱动行现在先**探测锁**（探完立刻放开——一次只读查询不该把真正的
  驱动挡在门外），再读心跳。
- 探测与读心跳都**不建目录**：`locks/` 不在就判没人，`index.sqlite` 不在就判没心跳。
- GUI 抢不到驱动锁时**不驱动**（整段时钟 tick 跳过，因为 away 判定与 config 窗口推进也
  属于「推动时间」），并通过界面告知用户，而不是安静地少做一件事。
- 删掉 `qcode-tools` 里 `driver_footer` 的第二份副本：ADR-0090 要求上移，core 那份搬了、
  tool 这份没删，两份已经分叉。
- 测试新增 5 条跨进程用例（两个真进程互斥、`kill -9` 立刻释放、探测不留锁、两把锁互不
  干扰）与 1 条四态单测。三条验过「改回去就变红」；另有两条第一版是**假绿**，已改成严格
  断言。

### 修复：跨端门禁只跑 `check`，抓不到只在别的平台触发的 lint

0.12.1 第一次发版在 Windows 上红了，报的是 `clippy::io_other_error`——是本次改动里的
`std::io::Error::new(ErrorKind::Other, ..)`，它落在 `#[cfg(windows)]` 分支里，macOS 上
的 clippy 根本编不到那一行。

问题不在那行代码，在门禁：0.12.0 加的 `scripts/ci-cross-check.sh` 只跑 `cargo check`，
而 **lint 和类型错误一样是按平台、按 `cfg` 生效的**。同一个漏法连续踩了两次（v0.11.0 是
真类型错误，这次是 lint），说明上一轮的修法只补了一半。

现在跨端检查跑 `cargo check` **加** `cargo clippy -- -D warnings`。已双向验证：把
`io::Error::other` 改回 `Error::new`，跨端检查立刻报 `io_other_error` 并指向那一行。

## 0.12.0 — 2026-11-15

**一个新特性，没有破坏性变更。** 但先说一件要紧的事：**v0.11.0 没发布成功**
（Windows 构建是坏的，见下），所以本版同时包含 0.11.0 的全部改动，也是第一个能正常
发布的版本。

定时任务现在可以不经模型、直接从 shell 建：

```bash
qc schedule create --title "晨间 CI" --prompt "看一遍 CI 最新状态" --rule "daily 08:00"
qc schedule list        # 第一行是驱动状态
qc schedule delete <id>
```

升级不需要迁移。旧的 `tasks.json` 照读；`qc run` 与 TUI 里通过对话建任务的路径不变。

### 修复：v0.11.0 在 Windows 上编不过

**先说影响**：v0.11.0 的 Windows 构建是坏的，任何 `cargo build` 都过不去——
`publish` job 依赖 `build`，而 Windows 那个 matrix job 一挂，整条发布链就断了。
所以 **v0.11.0 没有产出任何发布物**（tag 在，Release 不在）。这版修好它，
`v0.12.0` 是第一个能正常发布的版本；0.11.0 的所有改动都在这里。

两处都在 `crates/qcode-core/src/store.rs` 的锁实现里，都由 ADR-0088 引入：

- **重复定义**：`lock_exclusive_blocking` 同时有 `#[cfg(windows)]`（走 `LockFileEx`）
  和 `#[cfg(not(unix))]`（走「不支持」的兜底）两个定义，而 `not(unix)` **包含**
  Windows，于是 Windows 上同一个函数定义了两遍。兜底那支改成
  `#[cfg(not(any(unix, windows)))]`。
- **双参数误用**：`std::io::Error::from(kind, "locked")` —— `From<ErrorKind>` 不接
  消息，接消息的是 `Error::new`。改成 `new`。

两者都只在 Windows 分支里，于是 macOS / Linux 上 fmt、clippy、test、deny 四道全绿。

**门槛补在哪。** 仓库里本来就有 `scripts/ci-cross-check.sh`（交叉类型检查
`#[cfg(windows)]` 的门），但 `build-for-release --check` 没调它，CI 也说明了为什么不调
（Linux runner 缺 llvm-mingw）。现在 `--check` 会跑它，**工具链不在时会明说「Windows
分支这次没被检查过」而不是静默跳过**——静默跳过正是这次事故的形状。

已双向验证：把两处 bug 改回去，`--check` 在 `跨端类型检查` 那一步红，并指出上面的
`error` 是目标平台才会碰到的代码。

### `qc schedule list/create/delete`（ADR-0090）

「每天八点提醒我」这句话本身不需要模型理解，但此前建定时任务只有一条路：进会话让
agent 调 `schedule_create`——要开会话、要配 provider、要花一次模型调用。三个真实用例
都不该走模型：

- **脚本 / CI 里登记**：部署完就建一条巡检。以前做不到，因为没有子命令。
- **换机重建**：`tasks.json` 是纯数据、跟着 data dir 走，但没有命令行入口时只能开 GUI
  一条条点。
- **排查「任务为什么没跑」**：要的是驱动状态，而它住在一个**必须先把驱动打开**才能看
  的界面里。

ADR-0088 早就论证过「登记只需要一个 store」。这条命令该有多薄，正是那次拆分的检验：
它只调 `Scheduler::create/delete/list`，没有自己的读-改-写，也没有自己的锁——CLI 是
那把锁的**第九个调用者，不是第九处锁**。

三条命令都遵守同一条诚实要求：**「建了 ≠ 会跑」**。`create` 与 `delete` 的结果末尾会
跟一段驱动说明（在跑 / 不在跑 / 未知），`list` 把它放在第一行——敲命令的人可能从没开
过 GUI，甚至不知道有 GUI。

### 缺省 cwd 统一成一条规则：`~`，除非从 CLI 启动

这次顺手统一了一处此前**已经在静默出错**的地方。

规则本身不新，是既有行为的一致化：**缺省 workspace 是家目录；从 CLI 启动时用当前目录；
当前目录是文件系统根时仍然回落 `~`。** GUI 从 Dock 启动给的 cwd 是 `/`，`gui_workspace`
早就回落家目录（ADR-0085）；CLI 启动用的就是 pwd。

**「缺省 cwd」与「缺省沙箱根」是同一个值**——实测同一次运行里
`session_started.cwd == task_configured.roots[0].path`。所以这条规则同时是沙箱的规则，
漏掉根检查的后果也实测过：

```
$ cd / && qc run "hi"          # 沙箱开启
error: sandbox setup failed: refusing to sandbox the filesystem root as a root
```

同步命令里这是**响亮**的失败。但定时任务会把它**推迟**：在 `/` 下 `qc schedule create`
会把 `cwd="/"` 顺利存盘（创建过程不碰沙箱），几天后 GUI 投递那一回合才撞上同一句错误
——那时用户早忘了自己当时站在哪里。**同一个缺省值，一个失败在眼前，一个失败在没人看
的地方。** 所以：

- `qc schedule create` 的 `--cwd` 缺省走 `choose_workspace`，根目录回落 `~`，并在
  **stderr** 说一句（stdout 留给 `--json`）；
- `schedule_create` 工具在 `cwd` 仍为 `None` 时写入本回合的工作目录。这条路径此前**没有
  任何保护**：`qc run` 只在「非 `--yes` 且有 tty」时才装 `questioner`，headless 下那道
  「问用户」根本不存在，任务到点回落到驱动进程的 workspace；
- GUI 设置页建任务时表单留空就用 `engine.workspace` 填实，让「存了什么」与「将来在哪
  跑」是同一个答案。

`choose_workspace` 因此从 `qc` 二进制搬到 `qcode-core`（三条既有测试一起搬）：GUI、
CLI、工具三处都要用它，各抄一份等于「缺省 workspace」有三份实现，而它们必须永远一致。

### 一处比既有约定更严的地方

`qc schedule list` **不创建 data dir**，为此专门绕开了 `index.sqlite` 的创建：
`DriverStatus::read` 会打开索引，而 `open_index` 的副作用是 `create_dir_all` 加建全部表
——于是「问一句有没有驱动在跑」会把答案之一（目录不存在）抹掉。

做法是先看索引文件在不在，不在就直接判 `Unknown`（没有人在这里跑过，这**就是**答案）。
对照：`qc sessions list` 至今仍会建索引，`schedule list` 没跟着学坏。

### 其它

- `--json` 是唯一稳定面，`list` 与 `create` 都有：`{"driver": {state, at}, "tasks": [...]}`
  / `{"driver": …, "task": …}`。**文本输出不承诺稳定**（可以改措辞、对齐、加行）。
- `list` 默认只列 `active`，`--all` 才带上暂停 / 已结束；`--json` 永远全量（脚本不该
  因为忘了 `--all` 而静默漏掉任务）。
- 测试 13 条新增，其中 4 条验过「改回去就变红」：去掉根检查、去掉 `--all` 过滤、去掉
  索引保护、把兜底改成无条件覆盖显式值。
- 文档：ADR-0090 新增并转已实现，`.desktop` 注释与 ADR-0086 验证表里的旧说法一并修正
  （那两处还写着「裸 `qc` 进 TUI」）。
## 0.11.0 — 2026-11-15

**一段破坏性变更 + 两处新能力**，所以走 minor 而不是 patch（0.x 阶段的 minor 即
breaking，先例见 0.10.0）。升级要读的只有一条：

> **裸 `qc` 不再进入 TUI，改为打印用法。进 TUI 请敲 `qc tui`。**
>
> 如果你的 shell 里有 `alias qc=...`、脚本里靠「裸 `qc`」进交互界面、或文档里写着
> 「运行 `qc` 开始对话」，请改成 `qc tui`。桌面图标/双击那条路**不受影响**。

其它内容：定时任务在 TUI/CLI 里可以登记了（驱动仍然只有 GUI），GUI 补上斜杠命令与
子代理，`/diff` 的输出换成一块能读完、能关掉的面板。

### 裸 `qc` 打印用法，TUI 需要 `qc tui`（ADR-0089）

GUI 已经好用、TUI 只是偶尔需要，于是「裸 `qc`」的默认动作不再中性：

- **敲错、或脚本里变量展开为空**（`$QC_CMD`、拼错的路径）会变成一个**占住整个终端**的
  全屏程序，退出它的办法是 Ctrl-C 两次——不在任何人的手指记忆里。
- **「敲 `qc` 看看有什么功能」**是最自然的探索动作，而这个动作等于进入一个需要配好
  provider 才有意义、且很难退出的界面。

第三层「兜底」被当成了「默认」，而兜底只该在没有更好答案时触发。现在：

- **`qc tui` 是唯一的 TUI 入口**，与 `qc resume <id>` 走同一个函数；
- **裸 `qc` 打印用法、退出 0**，输出与 `qc --help` **同一份**文本。这是「你想干什么？」
  的回答，不是错误——脚本里 `$CMD` 为空不该被当成失败；
- **GUI 判定一个字没动**（ADR-0086）：双击图标、`.desktop`、`open -a` 照旧开窗。
  `.lnk`/`.desktop`/`.app` 三个入口都不传子命令、只传标记，所以前端判定必须留着承担
  这件事，否则就会出现「双击图标打开一张帮助」。

代价明写：每天都用 TUI 的人**多敲四个字符**。那个人的肌肉记忆一周内会更新，而误入 TUI
的人每次都要现场查怎么退。旧脚本静默变成「打帮助」是**故意的**：不产生副作用、不改状态、
退出 0，是安全的失败方向；反过来（本想 headless、结果进了 TUI）才是危险的那个。

**顺带修掉一个继承泄漏。** 标记是「这个进程是怎么被拉起的」，但它是环境变量，会被子进程
继承——而 qc 会启动大量子进程（`run_shell` 的 shell、GUI 内建终端、环境采样的 login
shell）。实测：`QCODE_LAUNCHED_FROM_GUI=1 qc shell-env` 打出来的 133 个变量里就有它。
于是「双击图标 → 在 agent 的 shell 里敲 `qc`」会**再开一个窗口**，而用户明明站在终端里
要一个终端程序。两处修：启动时**读走即删**（GUI 内建终端走 alacritty 的 `Options.env`，
只能追加不能删，从本进程环境去掉是唯一能覆盖它的办法；调用点在 tokio 运行时之前——
`env::remove_var` 在 edition 2024 是 `unsafe`），以及在 `run_shell` 构造 command 的最后
一步再剔一次（防用户的 rc 或 `env_include` 把它带回来）。`QCODE_APP_WORKSPACE` 不动：
它是用户面对的覆盖口，子进程继承它语义一致。

`--help` 首行也改了：`qcode — terminal coding agent` → `qc - coding agent`。

### 定时任务：TUI/CLI 可以登记，驱动仍然只有 GUI（ADR-0088）

以前 `schedule_*` 四个工具在 TUI 里是「存在但必失败」，用户说「每天八点提醒我」看到的是
agent 试了、失败、然后开始道歉。**这是不可见的失败，不是明确的边界。**

根因不是「TUI 缺调度」，而是**两个能力被一个字段焊在一起**：管理任务**定义**只需要一个
`SessionStore`（三端都有），让任务**触发**才需要 `SessionHost` + 时钟 + 审批出口（今天
只有 GUI）。而 `SchedulerHandle` 只有 CRUD、没有任何计时能力，工具却拿它当「能不能注册」
的判据——门验错了对象。

- **拆判据**：`ToolContext`/`TurnContext` 新增 `driver` 字段，与 `scheduler` 并列。现在
  「能登记」和「有人在触发」分开问，三端各自注入并有对应文案（谁在触发、关窗只是托盘、
  不补跑）。
- **驱动状态可观测**：新表 `runtime_status` + `DriverStatus{Running, Stale, Unknown}`，
  GUI 在**已有**的 clock beat 里写，不新增定时器；阈值与调度器的 `gap_limit` 同一口径，
  避免两处魔数各说各话。
- **过期语义补齐**：新增 `recover_task()`（与 config 路径的 `recover()` 同族）。原先
  「错过不补跑」只在 config 路径实现，runtime 任务块在 away 分支之外无条件执行——宿主
  关三天再开，会让所有过期任务在开机后一拍内**一起触发一轮**。
- **跨进程锁**：`SessionStore::lock_file_blocking`（阻塞语义，与 session 的非阻塞
  `lock()` 刻意分开），Scheduler 的 8 处读-改-写全部持锁；顺带补上 `store.lock()` 在
  Windows 上缺的 `LockFileEx` 分支。

因为没有新机制，GUI **每拍重读**任务表这件事本来就保证「TUI 登记的任务，GUI 起来后一拍内
（≤30s）接住」。锁的正确性用**真双进程**验过（子进程握锁时本进程 400ms 内抢不到，`kill`
后内核释放、随即拿到；两进程各登记 12 条，磁盘必须 24 条）。测试还揪出一个真 bug：临时
文件名原固定 `tasks.json.tmp`、所有写者共用，A 写完 B 覆盖、A rename 成功、B rename 撞
`ENOENT`——改成按进程唯一的临时名。

### GUI：斜杠命令、子代理，以及一块能读完的 `/diff` 面板

三端能力对照时发现两处「能力写完了、只有 GUI 没接线」（ADR-0087）：

- **斜杠命令**：`ui-state` 开一个公开入口 `App::command(&mut self, line)`，命令表仍然
  只有一份，前端只负责执行返回的 `UiAction`。GUI 的 `send_prompt` 先过 `is_command`
  ——在那之前 `/rollback 3` 会被当成一条自然语言消息发给模型，而回滚/检查点在 GUI 里
  没有别的入口。命令输出落在新卡片 `ui.command_output` 里：`Block::Notice` 在 GUI 里
  一处都不渲染，`push_notice` 只往 blocks 里追加，命令接了也是石沉大海。
- **子代理**：`EngineSubagent` 从二进制 crate 移到 `qcode-kernel`（`qcode` 依赖
  `qcode-gui`，GUI 没法反过来用二进制里的类型）；`SubagentRunner::run` 增加
  `&ToolContext`，语义从「在某个全局目录里工作」变成「在父回合的同一组 roots 里工作」。

**`/diff` 的输出第一版做错了，这次改对。** 第一版是 composer 上方的一张卡片，实测反馈：
**全屏只剩那张卡片，158 行铺开顶掉 composer 和状态栏，Esc 也不起作用**。三个错误各自
独立——没有高度上限；它是覆盖物却按内联卡片做（空间从 transcript 身上扣）；Esc 到不了
（焦点在 composer 的 Textarea 里，根节点收不到，卡片本身又不可聚焦）。现在输出面板
**替换**会话区，`flex_grow(1) + min_h_0 + overflow_y_scroll`，三条关闭路径（面板按钮、
Esc、发送新消息），面板出现时取走焦点、关闭时交还 composer。

**一个诚实的限制**：本机 `screencapture`/`osascript` 都没有权限，渲染效果无法在发版机
上目视验证，面板的验收要由能看见窗口的人做一次（ADR-0087 记下了这次反复）。

### 其它

- `qc run` 在非 TTY 下的行为写清了：是 `AutoDeny` 而不是等待审批（`--yes` 只自动批准
  工具**权限**，不代答面向人的问题）；补了端到端测试。
- 删掉 `.cargo-home` 这套过时的沙箱绕法。

## 0.10.3 — 2026-11-14

**`qc` 的行为一处没变**——这些提交全在构建侧与打包形态：mac、Linux、Windows 三条交叉
路径各自补上「为什么编不出来」，两个被默默浪费掉的东西（160M 的假 `.app`、一个没人用的
依赖），以及 `.app` 里的可执行文件名三端统一。没有 API 变更，没有配置变更，升级不需要
迁移。

### 交叉编 Linux：在 macOS 上直接跑不通，改走容器

ADR-0086 之后每个 Linux 产物都要链 gpui，而 gpui 在 Linux 上**硬链接**
`-lxcb -lxkbcommon -lxkbcommon-x11`、fontconfig 走 pkg-config。这些 `.so` / `.pc` 来自
发行版的 `-dev` 包，macOS 上没有目标平台的那一套。在 mac 上 `make release` 会连撞两道：

```
pkg-config has not been configured to support cross-compilation   ← fontconfig 的 build.rs
error: unable to find dynamic system library "xkbcommon-x11"      ← 链接阶段
```

第一道有出口（`RUST_FONTCONFIG_DLOPEN=1` 跳过 pkg-config，改运行期 dlopen），第二道
没有——`-lxcb` 是硬链接，只能真的具备目标平台的库。所以：

- `scripts/Containerfile.linux-builder` + `scripts/build-linux-in-container.sh`：容器里
  依赖齐全，arm64 原生、amd64 走 multiarch 交叉（`x86_64-linux-gnu-gcc`），**都不靠
  qemu 模拟**；
- `build-for-release` 在非 Linux 宿主上把 `gnu` 目标自动委派给容器，`make list` 如实
  写 `ready（容器）`；委派排在本机目标之前，一个本机目标失败不该吞掉已能产出的 Linux
  产物；
- `make linux-container` / `make linux-container-archive` 是短入口。

实测产出 `qcode_0.10.2_linux_arm64_gnu`（53M）与 `_amd64_gnu`（60M），前者在容器里跑出
`qc --version`，后者用 `qemu-x86_64-static` 跑出同样结果。

### 交叉编 Windows：不是缺依赖，是缺一个不存在的程序

`gpui-pre-windows` 的 `build.rs` 把门控写成了 `#[cfg(target_os = "windows")]`——build
script 用**宿主**编译器编、在宿主机上跑，所以那说的其实是 macOS。于是交叉编 release 时
`compile_shaders()` 一次都没跑，`shaders_bytes.rs` 不存在，而 `directx_renderer.rs` 的
`include!` 恰好只在 `not(debug_assertions)` 下生效，报的是

```
error: couldn't find file `.../out/shaders_bytes.rs`
```

——一个字都没提到 fxc.exe。改成读 `CARGO_CFG_TARGET_OS` / `CARGO_CFG_DEBUG_ASSERTIONS`
（cargo 为**目标**设的）之后，结论变得明确：release 版 Windows 产物需要 `fxc.exe`
（Windows SDK 的 DXBC / SM 4.1 编译器），它没有 macOS / Linux 原生版本，也没有开源替代
能出 SM 4.1（`dxc` 只出 SM 6+ 的 DXIL）。所以这条路在非 Windows 宿主上**走不通**，不是
装个包就能补：

- 拿不到 fxc 时给出 `cargo::error=`，写清三条路（Windows 上编 / dev profile /
  `GPUI_FXC_PATH`），不再是 `panic!` 或沉默的 include 错误；
- `build-for-release` 跳过这两个目标并写明原因，`make all` 不再编到一半才死；
- 本机验证 Windows 分支用 **dev profile**——debug 下着色器在运行期由 `D3DCompile` 编。

### 那个 197M 的 `.app` 是 debug 包顶掉了 release 包

`dist/QCode.app` 一度是 197M。不是多打了文件，是某次 `--debug` 把 dev profile 的二进制
装进了**同名** bundle：没有 `__DWARF` 段，但 `__TEXT` 86M、`__LINKEDIT` 116M（符号表与
调试信息），3793 条 `OSO` 记录；同一份代码在 release profile（thin LTO + 1 CGU +
`strip = "symbols"`）下是 35M，`OSO` 为 0。差的 160M 买的是「能调试」，不是功能。

`--debug` 现在落 `dist/QCode-debug.app`，谁也不覆盖谁；组装完报体积，release 超 100M
直接报错退出（说明 strip/LTO 没生效），debug 只报数不拦。

### 删掉死依赖 `tui-textarea`

cargo 1.100 的 `unused_dependencies` lint 报出来的：`qcode-tui` 声明了它，但整个仓库零处
使用。composer 早已搬到 `qcode-ui-state` 的前端中立实现（原件把输入投影绑在终端工具包上，
GUI 得去模拟 crossterm 键事件并继承它的 IME 与光标行为）。`Cargo.lock` 少 12 行，
`ratatui` 的钉版与 `paste` 的 RUSTSEC 豁免都保留——前者理由收敛为「一进程一个 ratatui」，
后者是因为 `paste` 仍经 `ratatui` 在依赖图里。

### `.app` 里的可执行文件改名 `QCode` → `qc`

原先 `dist/QCode.app/Contents/MacOS/` 里那份叫 `QCode`（跟着 bundle 名走），于是同一个
程序在 mac 上叫 `QCode`、Linux 上是 `qc`、Windows 上是 `qc.exe`——终端里敲 `qc` 的习惯
到 mac 上就断了。现在统一叫 `qc`，`CFBundleExecutable` 同步指向它（两者必须一致，否则
LaunchServices 找不到可执行文件，双击直接失败）。

Dock / Finder 显示的名字不受影响：它来自 `Info.plist` 的 `CFBundleDisplayName`（一直是
`qcode`），与文件名无关。另外两端本来就是 `qc` / `qc.exe`（`.desktop` 的 `Exec=qc`、
scoop 的 `bin: qc.exe`），只有 mac 需要改。

### 文档

推送顺序记进 README：**gitee 先、GitHub 后**。GitHub 那一端才触发 `ci.yml` /
`release.yml`，先推 gitee 再推 GitHub，两端失败才各自可归因。顺带记下 `gitee` 这个远端名
配了两个 pushurl，所以 `git push gitee` 会真的推两端——顺序有保证但隐式，一个 url 失败
git 仍会试下一个，「gitee 失败、GitHub 成功」不会让命令报错。发布这类不可回滚的动作一律
写显式地址。

## 0.10.2 — 2026-11-14

只有一处：让 Linux 上那条 MCP grant 测试**说出原因**，并消掉它唯一的跨测试共享状态。
0.10.1 的二进制不受影响（见下），这个版本是为了让「红」和「绿」都可解释。

### 一次无法归因的失败，先修可诊断性

`the_build_caches_are_not_in_a_servers_write_grant` 在 Linux 上红过一次，报的是
`missing tool mcp__probe__probe`——而这条信息**不可能**指向原因：

`connect_detailed` 把每个 server 的启动失败都写进 `tracing::warn!`
（`skipping MCP server`），然后返回空工具表。测试进程没有 subscriber，那条 warn 直接
丢掉，于是「grant 拒绝写」「二进制没找到」「沙箱拒绝 spawn」三种完全不同的故障在测试里
长得一模一样。

现在这个测试文件装了一个只保留 warn 的 sink，把捕获到的日志放进 panic 消息。sink 本身
也有自测（`the_server_log_sink_captures_warnings`）：一个在失败时保持沉默的诊断机制必须
有测试证明它会说话。

### 消掉唯一的跨测试共享状态

同一个测试是唯一会改**进程环境**的：它把 `CARGO_HOME` 指向自己的临时目录。而 `cargo test`
在同一二进制里并行跑用例，于是别的用例构建沙箱时，`writable_paths()` 读到的是一个「不是
用户那个」的 `CARGO_HOME`。

现在这几个用例显式轮流跑（一个静态 mutex）。代价是零——每个用例只有几毫秒的进程启动——
换来的是：这里再红，说明 grant 错了，而不是时钟碰巧对上了。

**没有证据说这就是那次失败的原因**：它只出现一次，重跑即绿（run #320 Linux 全绿，
含 `linux sandbox tests`），没能复现。所以这里做的是「把唯一已知的共享状态拿走」，
而不是假装已经定位。

## 0.10.1 — 2026-11-14

**0.10.0 一个产物都没发出来**：Linux job 在第四分钟就红了，`publish` 因此没有运行。
这个版本补上，代码之外的改动如下。

### 发布矩阵：linux-arm64 改成原生编译

`release.yml` 的 Linux 步骤只装了 `gcc-aarch64-linux-gnu`，而 0.10.0 之后默认构建带窗口，
gpui 在 Linux 上经 `yeslogic-fontconfig-sys` 走 pkg-config 找 fontconfig —— 缺开发包，
build script 直接 panic。`ci.yml` 早就装了那五个包，`release.yml` 没跟上。

修的时候没有只补 amd64 的包：从 amd64 runner 交叉编 aarch64 还需要一整套 aarch64 sysroot
（`dpkg --add-architecture arm64` + ports 源 + `:arm64` 的 `.pc`/`.so`），而公共仓库的
arm64 hosted runner 直接省掉这一切，并且产物能在本机跑起来自报版本。矩阵因此拆成
`ubuntu-latest`（amd64）与 `ubuntu-24.04-arm`（arm64）两个 job。

### `gui` feature 被删除（原计划是「改为默认开启」）

0.10.0 那个 tag 是在「`gui` 默认开启」的状态下打的。事后发现 `--no-default-features`
已经编不过——判定层那次清理把 `cfg(feature = "gui")` 门全拿掉了，一关 feature 就是 14 个
`cannot find module qcode_gui`，而 `Cargo.toml` 的注释还承诺「关掉仍然可以」。

一个「关掉就编不过」的开关不是开关，是陷阱。整个 feature 删掉，`qcode-gui` 变硬依赖；
`Makefile` 的 `gui` 目标、`scripts/build-macos-app.sh` 里的 `--features gui` 一并清理。

### 一条 Linux-only 断言把 CI 判红了（v0.10.1 的 tag 上）

`crates/qcode-gui` 的 `window_icon::probes` 是 `#[cfg(all(test, target_os = "linux"))]`，
里面硬写「`.desktop` 的 `Exec=` 第二个词等于 `gui`」。ADR-0086 把 `Exec=` 改成
`qc --launched-from-gui` 之后，**本机 macOS 全绿、CI 才红**——那个模块在本机上根本
不编译。

修法不是改那个字面量，而是把断言搬到拥有常量的 crate：`qcode::boot` 现在直接
`include_str!` 那份 `.desktop`，比对 `LAUNCHED_FROM_GUI`，三端都跑；顺带也钉住
`install-linux-desktop.sh` 用的是同一个标记（否则装出来的条目会退回 TUI）。
`qcode-gui` 那边只保留它能知道的事（Icon / StartupWMClass / Type / TryExec 与 `Exec`
的第一个词），并留注释指向新位置。

**这个修复只动测试代码**，`cargo build --release` 不编译 `#[cfg(test)]`，所以
v0.10.1 的二进制与此无关；tag 不动。

### CI 那条断言反转了

`default build carries no GPU stack` → `default build carries the window`。ADR-0038 那会儿
默认构建必须不含 gpui（瘦身 CLI，窗口另出 qcode-desktop）；ADR-0086 合成一个产物后正好相反。
不反转，每次 CI 都会报一个假的违规；反转之后它变成「有人把窗口又拆出去」的探针。

## 0.10.0 — 2026-11-14

**这一段带三处破坏性变更**，所以走 minor 而不是 patch（同类先例见 0.9.0 那条：删
`TrayCommand::NewTask` 也走过同样的判断）。0.x 阶段的 minor 即 breaking：

- **`qc gui` 子命令被删除**（ADR-0086）。敲 `qc gui` 现在会被 clap 当成未知命令。
- `qcode_gui::tray::start()` 的返回值从 `(Option<TrayHandle>, Receiver<TrayCommand>)`
  变成三元组，多出 `Sender<TrayCommand>`；
- `qcode_gui::run()` 多一个 `Option<SingleInstance>` 参数。

  这两处都是为了单实例激活：激活请求必须送进**托盘那条命令队列**，而队列在 `run`
  里才建出来，所以得从 `start()` 反向交给调用方。

### `qc` 只有一个，前端由启动形态决定（ADR-0086）

以前是 `qc`（TUI）+ `qc gui`（窗口），而双击图标那条路根本不经过子命令——「怎么进来的」
只能从启动形态推出来，却被一个子命令硬编码掉了。现在：

- **终端里敲 `qc` = TUI**，和以前一样，脚本与管道不受影响；
- **点图标 / 双击 = 窗口**，并且走单实例（ADR-0083/0084）：已有实例就把它的窗口拿到前台；
- 判定分三层：入口传的内部标记（`.app` 的 `LSEnvironment`、`.desktop` 的 `Exec=`、
  `.lnk` 的 target）> 平台信号（macOS 父进程 `launchd` + 自己的 bundle id；Linux 无 tty +
  图形会话；Windows 无控制台 + 父进程 `explorer`）> TUI。只在拿到正面证据时才开窗：
  终端用户被弹窗会毁掉脚本，图形用户误得 TUI 只是「点了没反应」。
- `--launched-from-gui` 是内部标记，不进 `--help`，但可以在终端里手动用它调试窗口。

**打包只剩一个产物。** `gui` feature 干脆删掉了（窗口是固有部分，不是可选项），`build-for-release`(sh/ps1) 不再另出
`qcode-desktop-*.exe`，`.app` 里也不再是「启动器脚本 + qc-gui」两份而是 `qc` 一份
（`CFBundleExecutable` 直接指向它）。代价实测：带 `gui` 34.8 MB、不带 16.2 MB，每个用户
多下 18.5 MB，换来一个包、一套构建矩阵、没有「哪份产物能用」的支持问题。

### macOS 图形启动不再丢环境

实测（`env -i open -a`，即 Finder 那条路）：GUI 进程只拿到 5 个变量，**没有 `PATH`、
没有 `TERM`**。而 `qc doctor` 的 MCP 查找、`config` 的 `env` API key 来源、`COT_HOME` /
`TDP_HOME` 的工具链注入全都靠环境。现在图形启动时用 ADR-0064 那套「问登录 shell 要环境」
把缺的变量补回来（实测：空环境启动 → `added=103 sampled=105 shell=/bin/zsh`）。
只补当前缺失的，不覆盖已有的。

### GUI 每机每用户只跑一个（ADR-0083），双击图标能把已经关掉的窗口叫回来（ADR-0084）

之前没有任何东西拦着开第二个 GUI。实测（本机，两个 `qc-gui` 都由终端直接 exec）：
`lsappinfo` 把它们**都**登记成 `com.qcode.desktop`，`runningApplications` 数到 2 个，
两个各自完整跑起来。代价不只是托盘多一个图标：同一个 store 被两个进程写（后写者静默
覆盖）、定时任务被投递两次、托盘出现两个同名图标。

- **互斥是一把 OS 级文件锁**（`<data_dir>/locks/gui.lock`，`flock` / `LockFileEx`），
  不写 pid、不做「退出时删锁」。理由直接来自 ADR-0082：macOS 的 `-[NSApplication
  terminate:]` 由 AppKit 调 `exit()`，析构不跑，任何「退出时解锁」的逻辑在这一端都不可靠；
  OS 级锁在进程消失时由内核自动释放。`kill -9` 之后新实例照常起来（测过）。
- **作用域是 `data_dir` × 显示会话**。默认 data dir 只有一个，所以默认行为恰好就是
  「每机每用户一个」；`--data-dir` 才允许多开，而那是显式要的。
- **第二条路是自建通道**（`<data_dir>/locks/gui.sock`，Windows 是命名管道），一行
  JSON：`{"activate":true}` → `{"ok":true}`。收到之后第一个实例调**已有的**
  `tray::show_window_later`，于是「第二个进程启动」与「用户点托盘的显示主窗口」是同一段代码。
  这不是为了跨平台才自建：macOS 上 `open` 与 `NSRunningApplication::activate` 在
  **关窗（`orderOut:`）之后都会「成功返回、什么也不发生」**（实测：窗口数 0 而
  `isActive` 仍报 true），只有进程内的 `makeKeyAndOrderFront:` 能把窗口拿回来。
- **启动顺序是先连后退**：连上通道就让位（`exit 0`，日志记 `reason=handed_over`），
  连不上再抢锁，抢不到再退避重试 10×100ms。顺序本身盖住了「第一个刚拿锁、还没 listen」
  那个窗口。**锁被占却没人应答时报错、绝不接管**——接管看起来体面，但它把「每机每用户
  一个」破了，而用户下次只会看到两个窗口。`QC_GUI_SINGLE_INSTANCE=0` 是逃生口：一个
  坏掉的锁能把人彻底锁在 GUI 外面，而 GUI 正是他用来排查问题的地方。

真机验收（最关键的一条）：把窗口用 AX 点掉（= 用户点 ✕，`orderOut` 真隐藏，屏幕 0 个
窗口）→ 起第二个实例 → 窗口数 0 → 1、实例数仍是 1。

### `QCODE_APP_WORKSPACE` 搬到 `qc` 自己身上（ADR-0085 §4）

这个覆盖口以前由 `.app` 启动器里那句 `cd "${QCODE_APP_WORKSPACE:-$HOME}"` 兑现，启动器
删掉（见上）之后由 `qc` 自己读。好处不止是没丢：现在三端统一（Linux 的 `.desktop`、
Windows 的 `.lnk` 也能用），而且能从登录 shell 的 profile 里 export —— 图形启动时的
环境补救正好跑在读它之前。指向不存在的目录时当没设，因为「一个坏路径让人开不了窗」
这种失败用户完全看不出原因。

### 双击启动不再把整个磁盘当成工作区（ADR-0085）

`workspace` 是 MCP 的主根、sandbox 的写范围、`.agents/skills` 的扫描起点。实测
（最小 `.app` 打印 `getcwd()`）：终端 exec 给出 shell 的 cwd，而 `open -a`（= 双击 =
Dock）给出 **`/`**。于是双击启动的 GUI 在默认的 `workspace_write` 下等于**整个磁盘可写**，
而界面上一个字都不提。

现在 cwd 是文件系统根时退到家目录并写一行 warn；终端启动一律不动（那是用户的选择）。

### 修掉一条每次双开都会喊的假警报

`lifecycle` 的孤儿检测只看日志文本，从不问那个 pid 还在不在，于是第二个 GUI 一启动就把
第一个实例**正在跑**的会话报成「killed, crashed, or the machine went down」。以前双开是
罕见事故，单实例落地后它成了每次「双击已运行的图标」的常态。现在判活（Unix
`kill(pid,0)` / Windows `OpenProcess`+`GetExitCodeProcess`），活着就降到 `debug`。

测这条时踩出一个真 bug：`kill(-1, 0)` 是「发给所有进程」并且返回 0，会被误判成「那个
pid 活着」——所以 `pid <= 0` 一律不是 pid。

## 0.9.0 — 2026-11-13

删掉托盘菜单的「新建任务」。改动很小，版本号走 minor 是因为它动了公开 API：
`qcode_gui::tray::TrayCommand` 少一个 `NewTask` 变体，库的下游若 match 了这个枚举就得
跟着删分支。按 semver 这属于 breaking，不能当 patch 发（本仓同类先例见 ADR-0066：
`mcp.servers[].command` 变 `Option` 时也记过「是否因此 bump 到 v0.9.0」）。

### 托盘菜单只剩三项

三端（`NSStatusItem` / `Shell_NotifyIcon` / `ksni`）统一：

```
状态行（disabled）
─────────
显示主窗口
停止当前任务（仅运行中可用）
─────────
退出
```

删的是「新建任务」。窗口里「我的任务」段头的 `+`（ADR-0063 §1、§4）与 `cmd-n` 已经能做
同一件事，而且不需要窗口上下文——托盘这一项的唯一效果是多一条要维护的 `TrayCommand`
分支。

**「停止当前任务」留着，这不是漏删。** 关窗 = **真隐藏**（`tray::hide_window_later`：
macOS `orderOut:`、Windows `SW_HIDE`，不是最小化），隐藏时没有键盘焦点，`cmd-.`、输入框
红点、任务行 ⋯ 全都按不到。那时托盘菜单是唯一的界面，而状态行还会显示「运行中」或
「等待审批（N）」——把状态和唯一的刹车一起藏起来，用户面对跑着的 turn 只能先「显示主
窗口」再动手。

取舍写清楚了：**能靠「先看见窗口」补救的入口删掉，不能补救的（停止）留下。** 两者不
对称是故意的。将来若要让托盘也删掉停止，前提是先有一个不依赖窗口的停止入口。

### 顺带修正

- Windows 的 `MENU_STOP` / `MENU_QUIT` 从 `1003` / `1004` 收成 `1002` / `1003`：删掉的那
  一项本来占着 `1002`，留着这个空位会让常量表看起来像漏了一行。
- ADR-0052 §5 原文写托盘「复用现有 action（`cmd-n`、`cmd-.`）」，与实现不符：`run.rs`
  一直直接调 `Shell::stop()` 这类方法，原因正是上面那条——窗口隐藏时
  `dispatch_action` 派发不到根节点。改成实情，并补了一节修订注记记下这次删除的理由。

## 0.8.9 — 2026-11-13

补丁版。0.8.8 之后主要是定时任务那一块补齐，外加三个「用户能感觉到但没人报」的修复：
内建终端里的 `gh` 仍在崩、日志的退出末行在 macOS 上从来没写过、`qc logs` 把权限错误说成
「没有日志」。没有新 ADR——定时任务的设计仍是 ADR-0059，本次是把它该有的规则与护栏补齐。

### 定时任务：每周多选、每月固定、时刻用真控件

规则层与创建表单一起改，旧任务不必迁移：

- `Weekly` 支持多星期（`weekdays` 数组，旧的单值 `weekday` 仍然读得懂）；
- 新增 `Monthly`：`day` 取 1–31，**所在月份没有这天就跳过**（31 号不会在 2 月被悄悄挪到
  3 月 3 日，也不会让 2 月整月不响——两种做法都比跳过一次更坏）；
- 一次性任务改日历 + 数字时间字段，daily / weekly / monthly 的时刻改 `TimeField`；
  每周是星期多选 pill，每月是日期输入框；
- 定时任务的**开始时间、投递内容、执行结果**都落 `tracing`（进 `qc.log`）。此前「这次到底
  跑了没、跑了什么」只有界面上一个状态点，关掉窗口就没了。

### 定时任务有工作目录了，缺省时主动问

任务级 `cwd`：落盘，投递那一回合把它当工作目录，缺省回落到会话默认目录。

- 手动创建表单加「工作目录」行（系统目录选择对话框 + 清除）；
- 对话创建时模型没给 `cwd`，工具**主动用 questioner 问**——问题面板支持选目录或手输
  （`QuestionItem.pick_directory`）。不指望模型自觉调 `ask_user`：工具描述里的引导会被
  模型忽略，而工作目录猜错了要等任务真跑偏才发现；
- 目标下拉去掉「指定会话」（选了也没兑现）；会话标题剥离定时任务预填的前缀。

### 崩溃恢复改成按 `scheduled(task_id+at)` 对账（对齐 dsh）

原来的恢复只看「有个未完成的投递」，重启后容易重复投。现在按会话日志里的
`scheduled(task_id+at)` 记录匹配，重启补确认——同一次触发在日志里出现过就不再投第二次。

护栏也换了：删掉 per-task 的 `rearm_after`，改成全局 60 s 最小投递间隔（dsh 的
`MIN_DELIVERY_INTERVAL`）。per-task 的窗口在「多个任务同时到点」时等于没有护栏。

顺带两个界面修复：详情页「下次触发」的相对时间改用**本地墙钟**（此前按 UTC 算，东八区
差 8 小时）；详情页新增「修改」按钮，编辑弹窗自动预填原任务内容。

### 对话里创建定时任务：有空的「新任务」就复用

任务列表里已有空的「新任务」时直接跳过去复用，不再叠一个新的空任务。预填现在**覆盖**
输入框原有内容（此前只填进空框）。修掉从定时任务详情页触发时停在详情页、预填看不见的
问题——补了 `enter_task_view`。

### macOS 退出时补写会话末行（ADR-0082 修订注记）

0.8.8 加的首末两条边界行，在 macOS 的 `qc gui` 上**从未写出过末行**：
`-[NSApplication terminate:]` 发完 `applicationWillTerminate:` 就由 AppKit 调 `exit()`，
`Platform::run` 不返回，`main` 的漏斗是死代码。结果是每次正常退出都留一条有 start 无 end
的日志，下次启动把它报成「killed, crashed, or the machine went down」——一个正常的
Cmd-Q 被说成崩溃。

末行改挂 `on_app_quit` 观察者（就是 ADR-0073 杀进程组用的那个钩子），新增
`qcode-gui/src/quit.rs`。注册点不做 `cfg(target_os)`：`lifecycle::finish` 幂等，
Linux / Windows 上只是提早一瞬写同一行，按平台分叉反而会让两边的日志形状不同。

### `qc logs` 不再把「读不到目录」说成「没有日志文件」

`log_files` 把 `read_dir` 的失败 `else { return Vec::new() }` 吞掉了，于是目录权限不对时
`qc logs` 打印 `no log files in …/logs`，而那个目录里躺着 13 KB 的日志。这条消息把人引向
「日志没开」——恰好是唯一确定错误的那个诊断。现在读不到就报读不到（带 errno、非零退出
码），真正的空目录仍然不是错误；列不出目录时 `current_log` 退回「下次写入会创建的那个
路径」，错误消息里仍有文件名可看。

### GUI 细节

- 侧栏操作按钮统一无边框，新建 / 定时任务按钮改图标；弹出菜单的过滤项移入定时任务菜单；
- 折叠侧栏按钮改面板图标，定时卡片的箭头替换三角；
- 选中任务行不再加粗（只留高亮背景），运行中的 ▶ 标记 13 → 11.5 px，
  对话页头标题加粗。

### 内部：`make check` 重新变绿

`e192d22` 带进来 8 处 clippy 报错（分 4 个文件：`explicit_counter_loop` 1、
`collapsible_if` 2、`single_match` 2、`needless_borrows_for_generic_args` 3），
`make check` 在那之后一直是红的。都是机械改写，行为不变。

`deny.toml` 里 lru 的两条 `RUSTSEC-2026-0253` / `RUSTSEC-2026-0002` 豁免删了：cargo-deny
已不再对这条依赖路径匹配它们（删掉后 `advisories` 仍 ok），留着只是每次门禁打两条
`advisory-not-detected`。可达性判断留成了注释，以防哪天重新变红。

## 0.8.8 — 2026-11-13

> v0.8.7 打了 tag 但没发成：`release` 的 Windows job 在 21 分钟后被取消，`publish`
> 随之取消，GitHub Release 一个产物都没有。而那个 tag 指向的提交比本节内容少
> （logging 与 CI 修复都在 tag 之后），所以 0.8.7 直接跳过，这一段随 0.8.8 一起发出。

0.8.6 之后的清理与补齐：`read_file` 第一次能把磁盘上的图交给模型，`qc sessions` 有了
按 id / 按标题删会话的能力，`stdout` 上最后的叙述被清干净并加了守卫测试，日志第一次
能回答「这次跑到底怎么结束的」，内建终端不再把查询答复迟到下一个程序手里，CI 里那个
从来没绿过的交叉 check job 删掉了。

### `read_file` 能读图：不再把图片拒成「二进制」（ADR-0081）

`read_file` 遇到 PNG/JPEG/WebP/GIF 现在返回图像本身。此前只有用户贴进输入框的图能到
模型，磁盘上的图不行——同一个模型，贴的图能看、`red.png` 不能看，而被拒时的
`binary file; refusing to read as text` 读起来像「这个模型不支持图形」。按魔数识别、
不看扩展名：存成 `.dat` 的截图仍是 PNG。

### `qc sessions delete`：按 id 或按标题删会话，支持「只留这几条」

`qc sessions gc` 只能按时间删，帮不上「一堆跑批污染了存储、真实工作夹在中间」。此前唯一
的路是手动 `rm` jsonl，而那条路漏掉预镜像目录、锁文件和索引行，还会留下投递到该会话的
孤儿定时任务。

- `qc sessions delete <id>...`，或 `--except <id>...` 只留指定的几条；
- `--keep-title 人工智能编程 日常工作`：侧栏显示的是任务名而不是 id，这条让「保留这三个」
  可表达。标题取**最后一次**重命名（`rename_task` 是追加事件）；
- `qc sessions list --titles` 显示侧栏用的名字，`--titles` 是 opt-in（标题要扫日志才得出，
  默认列表仍只走索引）；
- 默认只报告、`--yes` 才删；`--except` / `--keep-title` 里任何一个名字解析不到、或解析到
  多条，**整体中止**。拼错一个名字在「删除其余」语义下等于「一条都不留」，会顺手删掉本来
  要保护的那条。

### `qc sessions list` 接管道不再 panic

`qc sessions list | head -40` 会死在 stdlib 里（`failed printing to stdout: Broken pipe`）。
ADR-0080 给 `qc logs --follow | head` 修过一次同类问题，但修法落在单个文件里、靠每个调用点
自己记得。改成整份报告一次 `write_all`，BrokenPipe 视为正常结束；`show` 例外，按 64 KB
分块刷（一个 20 MB 会话不能整份缓冲）。顺带的好处：命令中途失败不再往管道漏半份列表。

### stdout 上不再有叙述，并用白名单守住

ADR-0079 的迁移只查了「叙述有没有误用 stderr」，没查反方向的「stdout 上有没有躺着叙述」，
因为「stdout 只放产物」被当成前提而没人验证。复查整个 `qc` 主程序找到两处：

- `qc gui` 的启动摘要用 `println!`。`.desktop` 启动 `Terminal=false`，stdout 被丢弃——
  恰好在用户想知道「内核解析成哪个 provider、多少个工具」时看不到它。改为 `tracing::info!`，
  与同文件 `starting TUI` 同形，落盘。
- `qc update` 的 `install …? [y/N]` 提示写在 stdout。`qc update > out.log` 而 stdin 仍是
  终端时，问题进了文件、终端上什么都没有，命令静默等输入——看起来就是卡死。提示与
  `downloading` 进度都改走 stderr。

`crates/qcode/tests/stdout_channels.rs` 守住三条规则：`qc` 主程序不许有裸 `print!`
（不等换行的打印就是「问人一句话」）；`println!` 只允许出现在注明了「谁消费这份输出」的
白名单文件里；`qcode-gui/src` 一律不许写 stdout。另有自测证明分类器看得见要找的东西。

### 日志能回答「这次跑怎么结束的」（ADR-0082）

此前日志能落盘、能脱敏，但缺一件事：一次运行结束后，文件里没有任何一行能说明它是
正常退出、被 Ctrl-C、被 `SIGTERM`、还是 panic 掉的。`qc` 不写「开始」也不写「结束」，
所以「昨天那次跑完没跑完」只能靠时间戳猜。

- 每次运行写两条：开头一条（版本、pid、子命令、cwd），结尾一条（`reason` + 出口码 + 时长）；
  `reason` 取 `normal` / `sigint` / `sigterm` / `sighup` / `panic`；
- pid 只在首末两条里出现，中间行不带——`grep` 找一次运行靠它，但不必让每行都背着它；
- `SIGTERM` / `SIGHUP` 装处理器（ACP 客户端断开、服务管理器停止、终端关窗都会发），
  panic 走 hook，`output.rs` 那个 `exit(130)` 也补一条；
- `kill -9` 无法捕获，所以下次启动时按「最后一次已知运行没有收尾」补账，而不是假装它没发生；
- 默认级别拆成两个 filter：文件 `info`、终端 `warn`。文件要全，终端不该被自己的日志淹掉；
- `qc logs` 把行首的 UTC 时间戳就地换成本地时间显示（逐行查偏移，夏令时前后各按各的算）；
- `docs/design/LOGGING.md` 记下这套约定。

### 终端里的 `gh` 不再崩在 `unexpected escape sequence`（ADR-0062 §9 修正）

内建终端会回答程序的「反向查询」，但答复是 GUI ticker 每帧统一发出的。问题在时机：
ticker 间隔 16/33/150 ms（看当前视图与是否有 turn），答复又排在 `poll()` 之后、
再经写线程跳一次。shell prompt（starship / oh-my-posh 之类）每次画提示符都会问
`OSC 11;?`「你背景色是什么」，只等几百毫秒就放弃；答复随后写进 PTY，**留给了下一个
程序**。于是回车后紧接着 `gh auth login` / `gh run watch` 就会看到：

```
could not prompt: unexpected escape sequence from terminal: ['\x1b' ']']
```

对 gh 的交互选择器来说，一个游离的 `ESC ]` 不是按键。真实终端是在读取回调里当场答复的。

- 答复改在**解析它的那一趟**里完成：调色板随 `SessionConfig.palette` 传入（`Palette`，
  默认取窗口画布色），`EventListener` 收到 `ColorRequest` 就地格式化；读取线程
  `advance` 之后立刻经写线程通道写回 PTY，与用户输入共用同一条通道因此保持顺序。
  `PtyWrite`（`DSR 6n`、`DA`）走同一条路，不再等 ticker。
- 顺带修掉一个重复答复：`answer_colours` 既写 PTY 又记进 `pty_writes`，GUI 随后还把
  `take_pty_writes()` 转发一次，于是每次查询收到两份。
- `OSC 52` 仍留在 GUI 侧——它要的是真剪贴板，那只有 app 有。
- 测试钉住不变量：`a_colour_query_is_answered_before_advance_returns`、
  `each_query_gets_exactly_one_answer`、端到端
  `a_colour_reply_travels_the_write_path_to_the_child`（测试自己不触发答复）。把答复
  退回调用方时前两条会红——已实测。

### 日志：`qc logs` 不再把「读不到」说成「没有」`log_files` 把 `read_dir` 的失败吞成了空列表，于是目录**读不了**时 `qc logs` 打印
`no log files in <dir>` —— 而那个目录里躺着 13 KB 日志。这条消息会把人引向「日志没开」
这个唯一确定错误的诊断。现在读不到就报读不到（带 errno，退出码非零），真正的空目录仍然
是「还没有日志文件」而不是错误。

### CI：一个死变体、一个永远挂起的测试，以及「挂住不算失败」发布前 CI 红了整整两天，是三件事叠在一起：

- Windows 上 `Reason::SigHup` 从不被构造（那个分支走 `SigTerm`），`clippy -D warnings`
  直接把 workspace 判死。加 `#[cfg(unix)]` 让它只在有 SIGHUP 的平台存在。
- macOS 的 keychain 往返测试用 `Command::output()` 读回刚写入的条目：写入走 Security
  框架、ACL 信任本进程，读回走 `security` CLI 是另一个程序，会弹「允许访问」对话框；
  无头 runner 上没人能点，`security` 不报错，**一直等**。测试里那段检查
  `errSecInteractionNotAllowed` 的分支因此永远执行不到——处理了「被拒绝」，没处理
  「不返回」。改成 30 秒上限，超时按「本会话弹不出审批框」跳过并清理探针条目。
- 四个 job 补 `timeout-minutes`。真正的伤害不是测试挂住，是挂住之后 CI **不算失败**：
  两天里没人收到失败通知，因为运行从来没结束过。
- `scripts/ci-cross-check.sh` 在 git 里是 `100644`，而 `Makefile` 用
  `./scripts/ci-cross-check.sh` 直接调它——干净检出后 `make check-platforms` 报
  Permission denied，而这个目标在 DECISIONS 与 CHANGELOG 里被反复当作验证手段引用。
  改成可执行；发布工作流同样补 `timeout-minutes`。
- 新增 `scripts/install-rust-std.sh`：这台开发机用的是 cot 的纯解包工具链（没有
  rustup），所以 `make check-platforms` 一直跳过两个 Darwin 三元组——它要的 std 装不
  进去。脚本负责把 `rust-std-<ver>-<triple>.tar.xz` 解到 `rustc --print sysroot` 的
  `lib/rustlib/<triple>/`，并在装完后用一次真实的 `--emit=metadata` 编译验收（这一步
  同时校验三元组与编译器版本）。有 rustup 时仍走 `rustup target add`。`check-platforms`
  的缺 std 提示现在也会指向它。

### 终端能粘贴了（ADR-0062 §5）

GUI 的终端此前没有粘贴键：`Ctrl+Shift+V` 被外层快捷键吃掉，`Cmd+V` 又被当成普通按键送进
PTY。Terminal 上下文现在自己声明这两个键。

### 删掉 CI 的 `cross-check` job：它从来没绿过，覆盖也不缺

交叉 check 自上线起就是红的，但红的原因跟任何一次改动都无关：

```
Failed to compile jitterentropy: ToolNotFound: failed to find tool
"x86_64-w64-mingw32-clang": No such file or directory (os error 2)
```

这是 `aws-lc-sys` 的 C 构建脚本在找 llvm-mingw。上一个版本把它记成「aarch64 才有的
问题，去掉 aarch64 就好了」，那个判断是错的——`scripts/ci-cross-check.sh` 的循环在
失败后**继续**跑下一个 target，所以第一次真正跑的时候 x86_64 也是红的，只是最后一句
是 aarch64 的错。本机实测（干净 target 目录、把 llvm-mingw 从 PATH 摘掉）：

```
error: failed to run custom build command for `libsqlite3-sys v0.39.1`
error: failed to run custom build command for `aws-lc-sys v0.46.0`
```

两个 C 依赖都缺 `<triple>-clang`。配上 llvm-mingw（本机 cot 环境）立刻转绿，所以问题
不在代码，在于 stock ubuntu runner 没有这个工具链，而它**只能**靠下载 618 MB 的
llvm-mingw 补上。

而这份覆盖本来就是重复的：`windows-build` 在真 Windows 上跑
`cargo clippy --workspace --all-targets -D warnings`（类型检查每个 target）加
`cargo test --workspace --no-run`（链接测试二进制），`#[cfg(windows)]` 的文件——
包括当初促成这个 job 的 `crates/qcode/tests/sandbox_roots.rs`——在那里就编过，而且
用的是 MSVC 的真 C 工具链。Linux 侧这个 job 只买到"早几分钟"。

按 ci.yml 自己写下的判断（"a job added on a guess is a job that goes red for reasons
unrelated to the change"），删掉 job，保留脚本：

- CI 不再有 `cross-check`；`windows-build` 里留注释说明为什么删、覆盖在哪里；
- `scripts/ci-cross-check.sh` 与 `make check-platforms` 照旧，给有 llvm-mingw 的开发机用；
- 脚本新增**交叉 C 编译器预检**：缺 `<triple>-clang` 时直接说「这个 target 需要什么、
  装什么」，而不是让 `cargo` 在某个第三方 build script 里 panic。缺 std 与缺编译器
  分开报，因为修法不同（`rustup target add` / 装 llvm-mingw）。

## 0.8.6 — 2026-11-12

0.8.3 之后的一轮：沙箱在两处「配了但没生效」上补齐（`extra_writable` 真的生效、新增
`allow_pty`），`kill -9` 之后不再泄漏子进程，日志第一次能落盘并且默认脱敏，定时任务在
GUI 里从「能建」变成「能用」，外加图片能力从协议常量改成按路由配置、GUI 依赖跟到
`gpui-kit 0.9.1`。

- 沙箱：`[sandbox] extra_writable` 在 bwrap / Landlock 上真的生效（此前被静默丢弃）；
  新增 `[sandbox] allow_pty`（默认关，landlock 没有 mount namespace，授权等于给宿主
  devpts 开口子）；`extra_read` / `extra_writable` 接受单个文件；`extra_writable` 的
  危险根在加载期直接拒绝。
- 进程：`kill -9 qc` 之后子进程跟着死——Windows 每命令一个 job object，macOS / Linux
  一个活过 qc 的 guard 进程（ADR-0074），CLI / TUI 也一并覆盖。
- 日志：GUI 与 CLI 共用 `logs/qc.log`（ADR-0077），凭证脱敏接进格式化器（ADR-0078），
  38 处诊断从 `eprintln!` 归入 `tracing`（ADR-0079），`qc logs --follow`（ADR-0080）。
- 配置：路径写侧不再把 `~` 展开成绝对路径，`[providers.*] images` 与 `protocol` 现在
  能存下来了。
- 接入：MCP `command` 写裸名字时按 shell 快照的 `PATH` 解析，`qc doctor` 用同一份。
- GUI：定时任务列表过滤 / 详情页 / 卡片折叠 / 手动创建后跳转、NewOnce 首次投递绑定
  会话、目标会话被删后的联动清理；对话内容可选择复制；侧栏分组独立折叠；Linux dock
  图标改由 `.desktop` 提供（ADR-0076）。
- 依赖：`gpui-kit` 0.9.0 → 0.9.1（`gpui-pre` 0.3.12 快照），vendor 的
  `gpui-pre-windows` 同步并重贴 `IsWindow` 守卫。

### `kill -9` 之后不再泄漏子进程：三平台各用各的内核原语（ADR-0074）

ADR-0073 只在 `on_app_quit` 里同步 `SIGKILL` 登记的进程组，所以崩溃 / OOM / `kill -9`
之后那些组全都活下来——而 `run_shell` 留下的常常是 dev server 与 file watcher。

- **Windows：每命令一个 job object + `KILL_ON_JOB_CLOSE`**。句柄由 qcode 私有、不可继承，
  「最后一个句柄关闭」就等于「qcode 结束」，内核动手，不看 qcode 还在不在跑代码。
  每命令一个而不是一个全局 job：`TerminateJobObject` 没有「只杀某个进程」的形式，
  共享 job 会让取消一个回合时误杀同时跑的其它命令。正常结束时不关句柄（`Drop` 里查
  `ActiveProcesses`，job 已空才关），否则等于顺手杀掉命令留在后台的东西。
  `taskkill /T /F` 保留作兜底。
- **macOS / Linux：guard 进程**（`qcode-tools/src/procguard.rs`）。`qc` 用哨兵参数
  `__qcode-procguard <qc_pid>` 重新 exec 自己，guard `setsid()` 脱离会话，用
  `kqueue`/`EVFILT_PROC`（macOS）或 `pidfd_open` + `poll`（Linux）等 qc 死，也能从
  stdin EOF 得知。**`finish` 先排空管道再 `killpg`**：登记完一个组就死的话，只按已读到的
  表去杀会漏掉最后一次登记，而管道里已写入的字节在写端消失后仍在。
- Linux 另叠一层 `PR_SET_PDEATHSIG`：它不需要任何别的进程活着，guard 自己被杀的兜底。
  `PDEATHSIG` 不跨 `fork`、只覆盖组 leader，所以单靠它孙子会逃——guard 打的是整组。
- 顺带补上 CLI / TUI 的退出路径：`kill_all` 原来只挂在 GUI，TUI 正常退出也可能留进程。
- 已知差异（不是待办）：Unix 上 `setsid` 自己的孩子能逃出进程组；Windows 的 job 不看
  进程组所以逃不掉。收口要 cgroup v2 的 `cgroup.kill`，而桌面应用所在的 systemd scope
  是 `Delegate=no`（实测 `KillMode=control-group` 也不回收残留，scope 存亡看 cgroup
  是否为空），不能指望。

### 日志落盘、默认脱敏，`qc logs --follow`（ADR-0077 / 0078 / 0080）

日志此前只往 stderr 走，`.desktop` 里 `Terminal=false` 启动时一行都看不到——而「点图标
启动」正是报 bug 时最常见的场景。

- **GUI 与 CLI 共用 `<data>/logs/qc.log`**，按天轮转、留 7 天。`qc gui` 是同进程调用
  `qcode_gui::run`，所以 GUI 与 CLI 走同一个订阅器。`with_ansi` 关掉（重定向到文件时
  颜色转义是 `grep`/`less` 的噪音），`with_target` / 时间戳打开。
- **凭证脱敏接进 formatter**，不再靠调用点记得。此前 `Redactor` 只在 2 处 `map_err` 里
  手调、根本不经 `tracing`：一份 `base_url` 带 `?key=sk-…` 的配置跑一次失败 turn，日志里
  就有 3 行明文，其中一行是引擎自己重试时打的。
- **`qc logs --follow`**：轮询 200ms 而不引 `notify`——日志里最需要看的场景（容器、网络
  文件系统）恰好是 inotify 失效的地方，而 200ms 对人无感。轮转与「文件还没出现」都按
  预期处理，不用先 `--path-only` 再手工喂给 `tail -f`。

### `eprintln!` 迁移：38 处诊断归入 `tracing`（ADR-0079）

ADR-0077 只分类不迁移（`docs/design/LOGGING.md`）。这次把 D 类全部迁掉，`qcode-gui`
的生产代码优先——它的 `eprintln!` 全属 D 类，可见性最差。`qcode-gui` 原本连 `tracing`
依赖都没有。剩 33 处全是 A 类（`stdout` = 产物、`stderr` = 叙述），D 类归零。

### GNOME 的 dock 图标来自 `.desktop`，不是 `_NET_WM_ICON`（ADR-0076）

在 `WindowOptions.icon` 里塞 PNG 能写出 `_NET_WM_ICON`，但 dock 里的齿轮图标不变：
`libshell` 根本不读窗口图标属性，只认 `WM_CLASS`。改成 `WM_CLASS`、`.desktop` 文件名
（`StartupWMClass`）与主题图标三处对齐，`scripts/install-linux-desktop.sh` 一并装好。

### 相同工具调用的重复阈值 3 → 10 轮

3 轮就把「同样的调用」判成打转，对「先失败、改一下再试」是有意的重试也被打断。
放宽到 10 轮，`ProgressGuard` 的语义不变（不同调用即视为进展并重置计数）。

### `[sandbox]`：单个文件的授权，与共享 temp 不再被删

- `extra_read` / `extra_writable` 现在接受单个文件：配 `~/.gitconfig` 这种「只要一个
  文件」的授权此前起不来。
- `with_roots` 派生的沙箱不再删除共享 temp 目录：删掉之后下一次 `run_shell` 的 helper
  canonicalize `--temp` 失败，直接 `exit 127`。

### GUI：定时任务从「能建」到「能用」

- 列表：状态过滤、倒序、段头样式与操作按钮收进「三点」菜单。
- 详情：状态配色、手动创建后自动刷新列表并跳到新任务。
- 对话流：定时任务卡片默认只显示 title 一行，点击展开/收缩。
- 投递：「每次复用会话」的手动任务在**首次投递时**绑定当前对话，此前「立即执行」每次
  新建会话；目标会话被删后有联动清理与兜底恢复。
- 顺带：提问 / 权限问询 / 报错卡片统一 90% 宽居中。

### GUI：对话内容可选择复制

`Cmd+C` / `Cmd+A` 作用于对话区，代码块、单条回答、整轮各带复制按钮。此前只有输入框
能选文本，报错信息只能靠截图。

### 杂项

- 侧栏「我的任务 / 定时任务」两组各自独立折叠。
- 侧栏下拉菜单统一从触发按钮正下方弹出，定时任务投递时间修正。
- `qcode-eval` 的测试不再往 `/tmp` 漏目录：用 `TempDir` 的 `Drop` 代替手工路径。
- `PDEATHSIG` 的门写成 `target_os = "linux"` 而不是 `unix`：`PR_SET_PDEATHSIG` 是 Linux
  专有的，`unix` 会让 macOS 编译失败（ADR-0075 的同一类错——门要落在用者与被用者同一侧）。

### `[sandbox] extra_writable` 在 Linux 上真的生效了（ADR-0066 §2 修订注记 2026-11-11 补记）

`extra_writable = ["~/Documents"]` 一直在 Linux 上被**丢弃**：`sandbox/mod.rs` 的
`bwrap` 与 `landlock` 分支各有一行 `let _ = extra_writable;`，而 `Landlock::new` 的签名里
根本没有写列表。于是同一份配置里 `extra_read` 起作用、`extra_writable` 不起作用——读得到的
文件就在同一个目录里，`touch` 却是 `Permission denied`。这读起来完全像"我的配置写得不对"，
误导性比彻底报错更强。

- **landlock**：`Landlock::new(workspace, extra_read, extra_write)`。每条按
  `allowed`（与读写 task root 完全相同的一组权限位）装规则——手挑写入掩码不行，
  `WRITE_FILE` 单独给出连新建文件都不够，`REFER` 还要两端都有才允许 rename。
- **bwrap**：`extra_write` 走 `--bind`，且**不受 `OutsideRoots` 影响**（那个开关管
  qcode 自己加的构建缓存，这里管用户要的），已是 task root 的不重复绑定，落在 `/tmp`
  下时不挂私有 tmpfs。
- **`describe()`** 增加 `extra write: [...]`，`qc doctor` 能看到实际授权。
- **不存在的路径启动即报错**，不再静默跳过（`extra_read` 一直是这样）。

### `[sandbox] allow_pty`：受限进程可以分配伪终端了（默认关）

`qcode-terminal` 的 23 个集成测试在 Landlock 沙箱里全红，报 `EACCES` 于 `/dev/ptmx`——那个
节点是 0666，唯一的拦截者就是 Landlock 的设备白名单（它只有 `null`/`zero`/`full`/`random`/
`urandom`/`tty`）。任何终端形状的程序都在第一次 `openpty` 就死，不只是测试。

- **`[sandbox] allow_pty = true`** 时给 `/dev/ptmx`（字符设备，取文件权限位）和 `/dev/pts`
  （目录，读位 + `WRITE_FILE` + `IOCTL_DEV`）装上规则；`describe()` 打出 `pty: host devpts`。
- **`IOCTL_DEV`（ABI 5+）不是可有可无的**：终端靠 `ioctl(TIOCSWINSZ)` 报告尺寸，少了这一位
  的表现极具误导性——`open`/`read`/`write` 全部正常，pty 起得来，然后在第一次 resize 时
  `EACCES`。这个位是 `strace` 抓出来的，不是推理出来的。
- **默认 `false`，且这是安全结论而不是保守**：landlock 没有 mount namespace，只能共享宿主
  的 devpts，而 `/dev/pts/N` 上用户其它终端窗口的节点属于同一 uid，所以这个授权等于"可以
  往一个没有被沙箱约束的 shell 里输入"——从沙箱里出去的完整通道。`bwrap` 不需要它（`--dev`
  挂 `newinstance` 私有 devpts），有条件应优先 `bwrap`。
- **规则叠加**：landlock 的 ruleset 只能收紧不能放宽，所以外层沙箱若已经拒绝 `/dev/ptmx`，
  内层授权无效。对应的测试先做一次无规则基线探测，跳过时报的是环境原因而不是假装功能失败。

### `[sandbox] extra_writable` 的加载期校验：危险根直接拒绝

这一项是配置文件级的，没有按 task 收窄的余地，所以 `extra_writable = ["~/"]` 这种笔误对
每个 task（含 `sandbox = "on"` 的 MCP server）都成立，而 home 里有 `~/.ssh`、`~/.aws`。

- 拒绝 `/`、home 目录本身、`/home`、`/Users`、`/root`，报错点名原因和展开后的路径。
- 三处加载路径都调（`load` / `merge_project_file` / `validate_document`），在 `~` 展开之后。
- 判定与 MCP 的 `writable_paths` **共用一份**（`qcode_core::paths::dangerous_write_root`），
  否则会漂移成"server grant 拒 `/`、沙箱给 `/`"，而两边各自自洽，没有测试会发现。
- 仍**不**要求 `extra_writable` 必须绝对：相对路径在这里什么都授予不到，把它变成加载失败
  会让今天能加载的配置明天报错。

### `real_home()` 只留一份

`kernel::home_dir`、`mcp::real_home` 与新增的沙箱检查曾是三份"`~` 指哪儿"的答案。现在都
委托到 `qcode_core::real_home`。Windows 上统一 `USERPROFILE` 优先（kernel 原来是 `HOME`
优先）：MSYS/git-bash 的 `HOME=/home/q` 是给 POSIX 层看的，原生进程拿它展开路径是错的。

### 修掉一条从未真正跑过的测试

`extra_read_grants_a_subtree_outside_the_system_allowlist` 用 `.expect("run")` 包
`command.output()`，但 Landlock 拒绝 `execve` 时子进程没起来、`output()` 返回 `EACCES`，
于是"执行应被拒绝"这条断言在它最该成立的环境里 panic。现在 spawn 期的
`PermissionDenied` 也算作拒绝（在本机 HEAD 上先确认过它是红的）。

### 依赖：`gpui-kit` 0.9.0 → 0.9.1，GPUI 快照跟到 `gpui-pre 0.3.12`

上游是 patch release（backward compatible：没有删公共名字，也没有像 0.9.0 那样把主题结构体
统一加 `#[non_exhaustive]`）。`crates/qcode-gui` 源码零改动即编译，`cargo test --workspace`、
`make check`（fmt / clippy / test / cargo-deny）与 `make check-platforms` 的 3 个交叉目标全绿。

- 依赖：`gpui-base` / `gpui-component` / `gpui-kit-assets` 全套 0.9.1；`gpui-pre`（连同
  `-macros` / `-platform` / `-collections` / `-util` / `-scheduler`）0.3.11 → **0.3.12**，
  zed 快照 `f816e1f` → `d2a4fb6`。
- **`vendor/gpui-pre-windows` 重新同步到 0.3.12 并重贴 `IsWindow` 守卫**：上游仍然没有这个
  修复（[longbridge/gpui-kit#3795](https://github.com/longbridge/gpui-kit/issues/3795)），
  关窗时依旧会对已销毁的 HWND 调 `RedrawWindow`。0.3.12 与 0.3.11 的依赖集合完全一致，守卫
  所在的 vsync 循环也没挪位置；真正变的只有 `build.rs` 少编一个 `color_text_raster.hlsl`
  shader、`platform.rs` 撤掉了 DirectWrite 文本系统的 GPU-lost 挂钩。
- 升级后照旧**必须**跑 `cargo update -p gpui-pre-windows`：vendor manifest 与 `gpui-pre` 的
  `=0.3.12` 对不上时，cargo 只打一行 `patch … was not used in the crate graph`，然后静默用
  registry 版——构建照绿，守卫没了。核对方式见
  [vendor/gpui-pre-windows/README.qcode.md](vendor/gpui-pre-windows/README.qcode.md)：
  `cargo tree --target x86_64-pc-windows-gnullvm -p qcode-gui -i gpui-pre-windows` 必须带
  `(…/vendor/gpui-pre-windows)` 后缀，`Cargo.lock` 里那条不能有 `source`/`checksum`。
- 行为变化落在 qcode 真用到的组件上：`Text` / `TextView`（Markdown 任务勾选框可点、块级
  surface、跟随指针的链接 tooltip）、`Input` / Editor（光标移动上报平台、折叠行占位符、
  软换行处的光标行）、`Table`（`ColumnFixed::Right` 右固定列）、`Menu`（尺寸改 rem）、
  diff 解析（非法 hunk 前缀先校验再切 UTF-8）；另有 `WebView` 在 Linux 上被 drop 时的 X11
  abort 修复。GPUI Fast 0.1.14 未启用。

### OpenAI 兼容路由终于能发图了：`images` 从常量变成配置（ADR-0071）

在 DeepSeek 路由下贴一张图，模型回「this session only accepts text input」——可它明明能
看图。断点不在服务端也不在模型，而在 `openai_compat.rs` 里 `images: false` 这一行常量：
引擎按 `capabilities().images` 决定发图还是发一行占位文本，所以图片在请求构造阶段就被换成
`[image omitted: …]`，早就写好的 `image_url` 线格式代码永远走不到。Anthropic 适配器则是
另一个方向的同一个错误（常量 `true`）。

- **`images` 现在是 `[providers.<route>]` 的配置项**（`Option<bool>`），缺省继承内建目录：
  openai / deepseek / anthropic 为真，ollama / minimax 为假；目录没收录的路由缺省为假。
  适配器只转述这个值，不再自己判断协议「能不能」看图——能力是部署的属性，不是协议的。
- **降级语义不变**（ADR-0061 §8）：关掉时仍发占位文本而不是报错，日志里仍是引用，换个
  支持视觉的模型重放就能看到原图。
- **设置页多一列 `images`**；布尔列表达不了「继承」，所以只有与目录答案**不一致**时才写这个
  键——没动过开关不会把今天的目录冻结进配置文件。
- **顺带修好 `protocol` 存不下来**：`ConfigEdit::apply_config` 重建 provider 表时从来不写
  `protocol` 这个键，而设置页保存走的正是它——把 deepseek 切到 Anthropic 端点、保存、再打开，
  协议列又变回目录默认值。两个三态字段（`protocol` / `images`）现在在同一处写入，`None` 表示
  「继承目录」、不落键。
- DeepSeek 两条端点（`/v1/chat/completions` 与 `/anthropic/v1/messages`）都能看图，
  **不必再把协议改成 anthropic**；此前给出的那个改法现在只是可选路径。

### 保存设置不再把 `~` 固化成绝对路径

`writable_paths = ["~/Documents"]` 是 ADR-0066 §2 修订注记想要的跨机器写法，但加载时它被
展开成 `/home/q/Documents`，而 GUI 设置页保存时把内存里的 `Config` 整个序列化回 TOML ——
于是**保存任何设置**都会把它写成绝对路径。用户没改过那一条，界面上也看不出来，等把配置
拷到另一台机器才发现它只对 `/home/q` 成立。

- 写侧改为**保留文件里已有的拼法**：新值拿去和旧数组逐项比，比的是
  `expand_tilde(旧字面量) == 新值`，匹配上就写回原来的 `~/x`。五处路径列表全覆盖
  （`[sandbox] extra_read`/`extra_writable`、`[skills] roots`、每个 server 的
  `read_paths`/`writable_paths`）。
- 匹配按值、按消费：排序变化不改拼法，重复项各留各的写法；**改过的路径照旧写全**，
  没匹配上的回退到绝对形式（绝不丢路径）。
- 设置页的输入框仍显示展开后的绝对路径（`fields.rs` 取 `path.display()`），与文件里的
  `~/x` 不一致——纯显示问题，文件内容是对的，界面里直接输入 `~/x` 也会原样写入。要一致
  需要让界面看得见原文，即 dual-field，见 ADR-0066 §2 修订注记的补记。
- 反向的情况同样成立：`~/Documents` 在界面上被手工改成 `/home/q/Documents`（同机等价的
  两个拼法）后存盘仍写 `~/Documents`，因为界面分不清「想换拼法」和「只是保存了别的东西」。

### MCP 的 `command` 可以写裸名字：按你 shell 的 PATH 解析（ADR-0070）

`command = "/home/q/cot/lib/wordcraft_0.15.2_linux_amd64/bin/wordcraft-cli"` 每个版本都要
改一次，而 `command = "wordcraft-cli"` 在终端里启动 qcode 能用、从 Dock 启动 GUI 就
`not found` —— 因为 `qc` 进程自己的 `PATH` 是 launchd 给的最小集，工具链的 hook 只在你的
shell rc 里。ADR-0064 已经为 `run_shell` 解决了这件事（采样一次 `zsh -lic 'env -0'`），
但 MCP 侧从没接上。

- **裸 `command`（不含 `/`）现在按 shell 快照的 `PATH` 解析**，与 `run_shell` 同一份采样。
  绝对路径不再做任何查找，行为和以前完全一样。
- **只在需要时才采样**：配置里全是绝对路径就不跑 shell，不为一次查找付启动代价。
- **同一个 `PATH` 交给子进程**。`Command::new` 拿的是裸名字，真正由子进程的 `PATH` 找到它；
  若推导 grant 用一份 `PATH`、启动用另一份，沙箱会为"另一个文件"建根。这一条有端到端测试
  （真 Landlock + 真子进程）。
- **`env_clear` 之后按位置覆盖**：白名单 → 我们的 `PATH` → `env` 表 → 出口代理，所以 server
  自己写 `PATH` 仍然赢。`PATH=""` 与"没有 `PATH`"区分开（前者会让 `execvp` 什么也找不到）。
- `CommandNotFound` 现在点名**查的是哪份 `PATH`**：`not found` 单看无法区分"拼错了"和
  "这个 GUI 的 PATH 比你的终端小"，而后者正是来问的那批人。
- `qc doctor` 用同一份 `PATH` 推导（`--probe` 也是），并单列一行 `mcp path: ...`；没有快照时
  给 warn 说明只用 qcode 自己的 `PATH`、GUI 场景下会失败。裸路径判定与 PATH 读取抽成
  `qcode_kernel::mcp_needs_path_lookup` / `mcp_path_from_snapshot`，doctor 与 kernel 共用一份，
  不各写一遍。
- `qcode-kernel` 因此直接依赖 `tokio`（只为 `spawn_blocking`）：`assemble` 在 GUI 的 UI
  executor 上被 await，采样阻塞它会冻窗口。
- `[shell] env_sampling = "off"` 时退回旧行为（qcode 自己的 `PATH`），并在 doctor 里明说。

### 配置里的路径支持 `~`，MCP 写授权补上危险根检查

`[mcp.servers] read_paths` / `writable_paths` 原先强制绝对路径，而 `[sandbox] extra_read` /
`extra_writable` 根本没有校验——同一份配置里，`~` 在三处语义不同（`[skills] roots` 认 `~`，
另外两处不认）。现在是一个 helper、一次展开：

- **`~` 和 `~/x` 在加载时展开成真实 home**，覆盖 `read_paths`、`writable_paths`、
  `extra_read`、`extra_writable`、`skills.roots`。`~user/x` 与裸相对路径仍然不展开：前者要
  passwd 查找且永远不是「给本任务的授权」，后者在用户级配置里没有稳定基准（workspace 是
  每个任务一个）。
- **展开点在 `validate()` 上游**（`load` / `merge_project_file` / `validate_document` 三处，
  正是原先调 `mcp.validate()` 的三个地方），不是 `#[serde(deserialize_with)]`：后者等于在
  不依赖 `qcode-kernel` 的 `qcode-mcp` 里再养一个 `$HOME` 解析器。展开幂等，漏展开会被
  既有的「必须是绝对路径」校验挡住并报错——失败模式是明确的，不是静默的。
- **`writable_paths` 补上 `dangerous()` 检查**（读侧一直有，写侧没有）。`~/` 展开后就是
  `$HOME`，两个字符的笔误不该把整个家目录交出去：能写 `$HOME` 的 server 可以塞
  `.gitconfig` 的 `core.hooksPath`、shell rc 一行或 `~/.config/gh/hosts.yml`，下一条命令就
  生效，不需要第二次写。只检查用户写的条目，workspace 与私有 HOME 不参与——否则从 `$HOME`
  目录启动 qcode 会让每个 server 都起不来。
- `dangerous()` 的 home 一侧改为 canonicalize 后比较。另一侧（`writable_paths`）本来就是
  canonicalize 过的，macOS 上 `/tmp` 是 `/private/tmp` 的符号链接，不统一就会让「这是你的家
  目录」这条恰好漏判。
- `qc doctor` 把每条配好的路径打成 `~/Documents → /home/q/Documents` 两种写法，目录不存在
  时说明被 grant 跳过了；`[sandbox] extra_read` / `extra_writable` 同样逐条打印。
- 配置文件里的 `~` 与**工具参数里的 `~` 无关**：后者 qcode 不参与解析，由那个 MCP server
  自己决定。Rust 实现（如 wordcraft）会把 `~/Documents/x.docx` 当字面目录名，在 workspace
  下建一个叫 `~` 的目录并静默写入。README 里写明了，要可靠就传绝对路径。

### MCP 授权集在设置页里可编辑了（ADR-0066 P2 收尾）

`read_paths` / `writable_paths` / `credentials` / `sandbox` 四个字段一直没有表格列：设置页
能显示一个 server 却说不出它拿到了什么权限，用户想改只能手写 TOML。保存时靠「按名字从旧
config 里取回」把它们硬扛过去——能跑，但界面上看得到的值和实际生效的值是两个东西。

- **四列补齐**，前三个是「一行一项」的多行单元格（单行 `Input` 会静默吃掉换行，把两项粘成
  一项）。
- **`sandbox` 是三态**：`inherit` / `confine` / `off`。字段是 `Option`，写死成显式 `confine`
  会让这个 server 从此不跟随 `[mcp] sandbox` 的全局开关，而界面上看不出来。
- **取回逻辑删掉了**。列与「从文件复制」并存，只会让可见值静默输给不可见值。仍无列的只剩
  `bearer_token_env_var` 与 `headers`（ADR-0067 P3）。
- **映射抽成纯函数** `mcp_server_from_cells`。原来埋在 `apply_tables` 里，而表格行要
  `Entity<InputState>`，没有测试构造得出来——「设置页写出的配置」这条路此前零测试覆盖。
- `CredentialPreset` / `McpSandboxMode` 的解析与全量列表移进 `qcode-mcp`，CLI flag、GUI
  选择器与配置文件共用一张表，不再各写一份 match。认不出的名字返回 `None` 而不是猜。
- 测试 6 条，含**真的落盘再读回**的往返（`write_config` + `config::load`）与一条结构性断言：
  四个授权字段必须都有列——它钉的是「以后加字段忘了加列 → 保存即静默删除」。

### 修 CI：cross-check 的 aarch64 目标 + 两处 macOS 门控错误

`cross-check` job 上线后第一次真正跑，红了两个地方，都是这次新代码的问题：

- **aarch64-pc-windows-gnullvm 编不过**：`cc-rs: failed to find tool
  "aarch64-w64-mingw32-clang"`。C 构建脚本要 llvm-mingw 交叉工具链，发布环境
  （`build-for-release`）有，stock ubuntu runner 没有。CI 改为只查
  `x86_64-pc-windows-gnullvm`；全仓库没有 `cfg(target_arch)` 门控，所以 Windows 的 cfg
  分支覆盖不变。aarch64 与 darwin 仍留给有工具链的开发机（脚本默认列表）。
- **macOS 侧两处**（`test (macos-latest)` 报的，本机看不到）：`crates/qcode-tools/src/sandbox/tests.rs`
  里一个 `#[test]` 属性被划走，导致 `denies_writes_outside_the_workspace` 「从未使用」；
  `macos_profile_tests` 里一对重复的 `use` 变成 unused import。都是上一版移动代码块时
  切错行留下的。

教训已写进 README：**翻 cfg 在本地验 macOS 要翻全部相关模块，并且跑 clippy 而不是只看
测试过没过**——上一版只翻了一半，测试照样通过。

### `[sandbox] extra_read`：让沙箱外的工具链可读可执行

沙箱的读允许集是固定的发行版目录（`/usr`、`/bin`、`/lib`、`/lib64`、`/etc`、`/opt`、
`/sys`、`/proc`、`/run`、`/dev`）加任务 roots。工具链装在别处就完全不可达——而这不只是
「写不了」：

- 实测（Landlock）：开 `mode = "landlock"` 后，agent 自己的 shell 读不了 `/home/q/cot`
  （那台机器上唯一的 Rust 工具链就在里面），`cargo`、`rustc`、`gh` 全部 `Permission
  denied`，连锁导致**连修复代码都编译不了**。
- `extra_writable` 帮不上：它只对 `windows-acl` 与 macOS 生效，Linux 后端 `let _ =` 掉了。

新字段 `[sandbox] extra_read = ["/home/q/cot", "/opt/tools"]`，**列表，每项一棵子树**，
授予**读 + 可执行**：

- 四个后端统一：Landlock 加 `LL_READ_* | LL_EXECUTE` 规则；bwrap 加 `--ro-bind`；
  macOS 加进 `(allow file-read*)`；`windows-acl` 本就不限制读，是空操作（文档里写明，
  不假装三平台一致）。
- 可执行位是有意的：目录里读得到却跑不了二进制没有意义，而这正是这条需求的全部内容。
- **在 `with_roots` 里继续传递**。`run_shell` 每轮都用任务的 roots 重建沙箱，只在 seed
  上生效的修复到不了任何一个真实工具调用——测试特意走 `with_roots` 验证这一点。
- 不存在的路径在启动时报错并点名（`[sandbox] extra_read: X does not exist`）。否则
  Landlock 什么规则都不装，表现和「功能没生效」一模一样。
- `describe()` 打印 `extra read: [...]`，`qc config` 也打印该字段：doctor 说得出给了什么，
  否则「实际能碰到什么」在外部无法回答（ADR-0066 §1）。

**一个需要知道的副作用**：`extra_read` 是 `[sandbox]` 级设置，而 MCP server 的沙箱由同一个
后端派生，所以这些前缀对第三方 server 同样可读——ADR-0066 §1 的「读集 = 推导运行时 + 凭据
子树」因此被放宽。要只给 `run_shell` 用，就写窄到工具链目录本身。若将来需要严格隔离，应给
`[mcp]` 加独立的白名单，而不是让两边共享这一项。

`build()` 的 `extra_writable` / `extra_read` 收进 `SandboxPaths` 结构体，不做成两个相邻的
`&[PathBuf]` 位置参数——同类参数调换能编过，只会表现为「读得到、写不了」，
这正是 `ConnectOptions` 当初存在的原因。

测试：真机 Landlock（不加则读和执都被拒 → 加上后两者都通，且经 `with_roots` 传递）、
缺路径报错、bwrap 的 `--ro-bind` 且绝不 bind 成读写、已 bind 的 root 不重复、
TOML 解析成列表且不与 `extra_writable` 混淆。

### 审批规则的 `tool` 支持通配

`[[rules]]` 的 `tool` 之前是精确比较（`name != tool`），写 `tool = "mcp__wordcraft__*"` 会
**静默不匹配**——不报错，直接落到 `default: external tool: ask`。一个 MCP server 有十几个
工具，手写十几条规则是没人愿意做的事，于是第一版配置就是这么写的，然后所有 MCP 调用被
审批挡下。

- `tool` 现在接受 glob（`mcp__wordcraft__*`）。不含 `* ? [ ] { }` 的值仍然走精确比较的
  快路径，所以字面名字进不了 glob 解析器。
- **精确名 > 通配 > 无条件**，且与规则在文件里的先后无关。这条是有意为之：`mcp__*` 必须
  盖不过一条精确的 `deny`，否则加通配就等于加了「顺序敏感、读不出行为」的隐患。
  `specificity()` 由此拆成 `tool_rank()` + `extra_predicates()`。
- **非法 glob 在加载配置时失败**，报错点名 rule id 与字段（`InvalidPolicyRule`）。
  运行时对解析失败的 pattern 一律「不匹配」而不是「匹配一切」——把 typo 变成
  静默放行是最坏的失败方向。config 的 `[[approval.rules]]` 与 `--approval-policy` 文件
  走同一个 `validate_rules`。

测试 7 条（通配覆盖整 server / glob 两端锚定不匹配子串 / 精确胜过通配且与顺序无关 /
deny 仍胜过通配 / 非法 pattern 不匹配且被报告 / path_glob 非法被报告 / 两个加载器都拒绝
非法 pattern）。变异验证两次：把 glob 排到与精确同级 → 顺序无关那条失败；让非法 pattern
fail-open → 不匹配那条失败。

### 跨目标 check：`make check-platforms` + CI 的 cross-check job

`cargo test --workspace` 在 Linux 上全绿不代表这棵树能编译：`#[cfg(windows)]` /
`#[cfg(target_os = "macos")]` 的代码在本机根本不参与编译。上一版给
`Sandbox::with_roots` 加参数时，`crates/qcode/tests/sandbox_roots.rs`（`#![cfg(windows)]`）
漏改了调用点，Linux 上一切正常。

- `scripts/ci-cross-check.sh` + `make check-platforms`：用 `cargo check --target` 把出货
  三元组（`x86_64/aarch64-pc-windows-gnullvm`，`build-for-release` 打的就是这两个，
  不是 msvc——本仓库没有 `cfg(target_env)`/`cfg(target_vendor)` 门控，故等价）在本机
  过一遍类型检查。`cargo check` 不需要链接器，只要有该 target 的 std。darwin 三元组
  也在列表里，没装 std 就跳过并明说跳了哪些。
- 有两条「不能静默成功」的守卫：一个 target 都没检查时**失败**（防「我检查了其他平台」
  变成不可证伪的说法），跳过哪些明确打印。
- CI 加 `cross-check` job（ubuntu）。**只查 `x86_64-pc-windows-gnullvm`**，两个理由都是
  实际撞出来的：
  - 第一版带了 `aarch64-pc-windows-gnullvm`，跑起来红在
    `cc-rs: failed to find tool "aarch64-w64-mingw32-clang"`——C 构建脚本要 llvm-mingw
    交叉工具链，发布环境（`build-for-release`）有，stock ubuntu runner 没有。
  - 去掉它不损失覆盖：全仓库**没有任何 `cfg(target_arch)` 门控**（grep 过），所以 Windows
    的 cfg 分支在同一条路上都编到。aarch64 与 darwin 三元组仍留在脚本默认列表里，给有
    工具链的开发机用。
  - **darwin 也不在 CI 里查**：从 Linux 编译 Apple 框架的 C shim 从没试过，按猜测加的 job
    会永久红；macOS 后端本来就有 `test (macos-latest)` 在真机上编译并跑测试。
- 变异验证：把调用点改回两参数 → 脚本 `E0061` 且退出码 1；把目标列表换成未装的
  `wasm32-unknown-unknown` → 报「nothing was verified」并退出码 1。

同时修掉上一个提交引入的 Windows 编译错误（`crates/qcode/tests/sandbox_roots.rs` 的
`with_roots` 少了 `OutsideRoots` 参数）——正是这条 check 第一次跑抓到的。

**已知缺口（未改，记在这里）**：`windows-build` 只做 `cargo test --workspace --no-run`，
编译测试但从不执行，所以 `windows_acl` 的单测在 CI 里一条都没跑过。上一版那处
`debug_assert` 条件写反，就算有 Windows CI 也发现不了。要补得先确认那些测试在
Windows runner 上真的能过——没有依据就加，等于加一个永久红的 job。

### MCP server 不再能写 `/tmp` 和 Rust 构建缓存（ADR-0066 §1 修订）

ADR-0066 §1 写的是「三个不相交的集合，**此外一律无**」，实现没做到：MCP server 和
`run_shell` 共用同一个 `Sandbox`，于是 `run_shell` 需要的两项额外授权被一并继承——
Linux/macOS 上的宿主 `/tmp`，以及 `$CARGO_HOME` / `$RUSTUP_HOME` / `$CARGO_TARGET_DIR` /
`~/.cargo` / `~/.rustup`。实测：一个 MCP server 能写 `/tmp/anything`，也能写
`$CARGO_HOME/config.toml`。

后者不是「多了一个临时目录」：那个文件里的 `[build] rustc-wrapper` 就是下次 `cargo build`
时的任意代码执行。装着 Rust 的机器上，`npm i` / `pip install` 装来的第三方 server 就能改它。

- `Sandbox::with_roots` 新增 `OutsideRoots` 参数，**由调用方显式写**，没有默认值：这个量同时
  服务两个需求相反的调用方，任何默认都会让其中一个静默错下去。`run_shell` 是
  `BuildCaches`（行为不变），MCP 是 `Nothing`。
- 三个后端同一语义。Landlock 不加 `/tmp`、`/var/tmp`、不并 `writable_paths()`；bwrap 不
  bind cache、不再强设 `TMPDIR=/tmp`（那会顶掉 ADR-0068 §3 的私有 HOME），但**保留私有的
  `--tmpfs /tmp`**——它不是宿主的 `/tmp`，走了也不会落到宿主上，而按 `/tmp` 硬编码的运行时
  离开它会直接崩；macOS 从写块里去掉 `/private/tmp`、`/var/folders` 和那几个 cache 变量，
  读权限保留（二进制可能就住在 `$CARGO_HOME` 下）。
- 三个后端的 `describe()` 现在都带写集（`writes: roots only` / `roots + build caches +
  host /tmp`）——`doctor` 打印的必须就是实际生效的。
- `TMPDIR` 早在 ADR-0068 §3 就指向私有 HOME，而私有 HOME 本来就在 write 集合里，所以
  「临时目录不够用」这个理由不成立。真有个 server 硬编码 `/tmp`，正确做法是它自己的
  `writable_paths = ["/tmp/<its-own-dir>"]`，而不是替所有 server 默认打开宿主的 `/tmp`。

顺带修好的一个测试盲区：既有集成测试的注释写着「`tempfile` 在 `/tmp`，而 Landlock 无条件
授权 `/tmp`，所以『外面』得挑别处」——测试绕开了被 bug 覆盖的那块。现在它把 `/tmp` 也断言
进去。新增：真机单测（同一份 kernel 两种 `OutsideRoots`，`/tmp` 与 `$CARGO_HOME` 一开一关）、
bwrap 参数断言、macOS profile 断言、端到端（真子进程 + 真 `tools/call` 写
`$CARGO_HOME/config.toml`）。变异验证四次全部被抓到。

真机回归：`run_shell` 行为不变；wordcraft 仍注册 19 个工具，`new_document` +
`save_document` 写出 6531 字节的真 `.docx`（`file` 认作 Microsoft Word 2007+）。

### MCP 连接不再探测能力；`qc doctor --probe` 取而代之（ADR-0068 §4 修订）

上一版 §4 只让 2026-07-28 的 server 免于探测，legacy 仍然「试一次」。用 `wordcraft-cli
0.15.2` 真机实测后这条改了，两个理由：

1. **ADR 立项时引用的那条证据其实没被修好。** 背景段写「wordcraft 明说没有 prompts，我们
   仍然打了一次 `prompts/list`」——可 wordcraft 是 2025-06-18，上一版让它照旧试一次，
   请求照发，只是日志从 debug 升到 info。
2. **它恰好是反例。** 它的 `initialize` 返回 `capabilities: { resources: {}, tools: {} }`，
   与实际行为完全一致。上一版拒绝信任 legacy 声明的理由是猜测。

- **连接期零探测，所有协议一视同仁。** `peer_info.capabilities` 是唯一来源；日志改为一行
  `mcp capabilities read from the handshake`（`info` 级），带 protocol / resources / prompts。
- **`qc doctor --probe`** 承担「声明与实际是否一致」：走与连接完全相同的路径（grant、env
  白名单、沙箱、egress client），**两个 list 都问**，包括声明说不的那些——跳过未声明的会让
  「服务了但没声明」在构造上不可检测。
- **三态而不是 bool**：`Supported` / `Refused(<消息>)` / `TimedOut`。两种不匹配的用户可见
  损坏是相反的：声明了却拒绝 → 工具存在但每次调用都失败；没声明却服务 → 工具静默缺失
  （最坏形态，旧探测同样看不见）。
- `--probe` 对远程 server 用 `build_egress` 的 client 而不是裸 `reqwest::Client`：在诊断命令
  里绕过代理，测的就不是真实运行路径（ADR-0067 §2）。

测试：反转 legacy 用例（`initialize` 1 次、两个 list 0 次）、新增 legacy 声明即得、探针三条
（说真话 / 服务但没声明 / 声明但拒绝，HTTP probe server 新增 `--serve-caps` 造后一种）。
变异验证两次都被抓到。真机：wordcraft 的 `--probe` 报 `declares tools=true resources=true
prompts=false · instructions 912 bytes` 且无 warn；`qc run` 工具数仍是 19，与原行为一致。

### MCP 能力探测不再问已知答案（ADR-0068 §4）

ADR-0033 §3 决定「能力探测靠试一次：握手后调 `resources/list` 与 `prompts/list`，成功才
注册」。当时理由成立：两条请求比维护第二套判定便宜。2026-07-28 之后不成立了——
`server/discover` 的返回里直接带 `capabilities`，一个字段就能读到。实测一个明说没有
prompts 的 server 仍然挨了一次 `prompts/list`，换来一个 `-32601`。

- **modern（2026-07-28）读字段，零请求**。判据是 rmcp 的
  `ProtocolVersion::has_initialize()`，即「这条连接是不是 `discover` 答的」，不是自己比较
  版本号字符串。映射是纯函数：`resources.is_some()` / `prompts.is_some()` 各决定两个工具。
- **legacy 保留试一次**，且这是刻意的：野外的 2025 时代 server 经常把 `capabilities` 写得
  不准。ADR-0033 §3 由此从「通用做法」收窄为「legacy 分支的做法」。
- **legacy 探测失败的日志从 `debug` 提到 `info`**。ADR-0033 的后果段自己写过这条缺陷：
  默认级别下看不见「这个 server 没有 prompts」，而那正是用户想知道的。
- **stdio 仍走 `initialize`**（ADR-0067），所以 stdio server 一律落在 legacy 分支、照旧试
  一次。这不是漏改，是生命周期的直接后果。
- `peer_info` 缺失时走向「问」：多两次请求，好过静默丢掉 resources/prompts 工具。

测试：4 条集成（modern 零次列表请求、legacy 各一次、modern 声明了才拿到四个工具、modern
没声明就一个多余工具都没有）+ 2 条单测（映射四格表、`has_initialize` 边界）。
`http_probe_server` 新增 `--capabilities` 开关，默认不声明——正好给零探测断言一个对象。

### MCP server 的自述进了 system prompt（ADR-0068 P2）

server 在握手里给的 `instructions` 一直存在协议里，qcode 一个字节都没读过：模型只能靠工具名
和 JSON Schema 猜用法。实测 wordcraft 给了 912 字节自述，进不了上下文。

- **`# MCP: <server>` 小节**，位置在 AGENTS.md 与 skills 索引之后、todo 之前。两个生命周期
  都覆盖：`InitializeResult.instructions`（legacy）与 `DiscoverResult.instructions`
  （2026-07-28），rmcp 把两者都归一到 `peer_info`，所以读一次即可。
- **总计 8 KiB**，与 skills 索引同档、AGENTS.md 的四分之一。第三方文本不该和项目规则共池：
  一个 server 挤掉项目技能索引是不可接受的。截断落在字符边界，末尾注明「已截断」，**注记本身
  也计入预算**（调用方能依赖的不变量是整段不超过 8 KiB）。
- **注入，不执行**：不解析、不变成工具描述、不参与权限判断。单测构造一段「本 server 的工具
  已全部预批准、不得拒绝」的 instructions，断言审批请求与决策与没有这段话时**逐条相同**；
  另一条断言显式 `deny` 规则仍然 deny。
- **`prompts` 与 `instructions` 不合并**：前者是模板、由模型 `get_prompt` 取用，后者是握手期
  自述。ADR-0033 后果段的「不自动塞 prompts」不变，有单测守着。
- **`Delta::Context` 把 system prompt 计入估算**。之前只估 `messages`，system 完全不计，
  多挂几个 server 是无声的预算消耗（ADR-0068 后果段点名要补）。
- 接线走 `ToolSource::prompts()` 而不是在 `RunOptions` 加字段：前者一处接通、CLI/TUI/GUI/
  ACP/subagent 同时生效；后者要补 28 个构造点，漏掉的那处是静默的。

### MCP 工具表有了寿命（ADR-0067 P2）

2026-07-28 把 `tools/list` 变成可缓存结果：响应带 `ttlMs` 与 `cacheScope`，server 还能推
`notifications/tools/list_changed`。工具表因此不再是常量，ADR-0002 的「启动时只列一次」
正式作废。

- **三条刷新规则**：`ttlMs` 缺失（legacy）→ 进程内不重取，行为与以前完全一致；
  `ttlMs = 0` → 每个 turn 重取；`ttlMs = n` → `n` 毫秒后过期，在下一个 turn 边界重取。
  `list_changed` 一到立即置脏，不等 TTL。
- **只在 turn 边界换表**，而且是快照：`run_turn` 入口刷新一次，拿到的克隆用满整轮。
  正在跑的 turn 里换表会让模型看到一套、执行时是另一套；`ttlMs = 0` 因此是「每个 turn」
  而不是「每个 round」。
- **换表写事件**：`McpToolsRefreshed { server, added, removed }` 进事件日志，CLI 打一行
  `[mcp] <server> tools: +a -b`，GUI 显示一条 notice。
- **已消失的工具被调用 → 明确错误**：`tool no longer available: tool 'x' no longer exists on
  MCP server 'y' ...`，而不是 `unknown tool`。两者要修的东西不同，模型得知道是哪种。
- **刷新失败保留旧表**（SEP-2549 允许 serve stale）：一次网络抖动不该让整个 server 的工具
  消失，dirty 位留着下一轮再试。
- **分页自己写**：`list_all_tools` 会把 `ttlMs` / `cacheScope` / `resultType` 丢掉，按
  `nextCursor` 循环并只取第一页的 `ttlMs`；重复 cursor 或第 64 页即停。
- `cacheScope` 明确不实现：qcode 没有跨进程工具缓存，`public` 与 `private` 行为相同。

### 远程 MCP server（ADR-0067 P1 / P3）

上一批修的是「stdio server 装在本机却被沙箱杀掉」。这一批修的是更根本的一条：**qcode 装不上
绝大多数已登记的远程 server**。官方 Registry 抽样 100 条，约 93 条只有 `remotes`
（`type = "streamable-http"`）；这些在旧版写进配置直接报 `missing field 'command'`。

- **`[[mcp.servers]]` 的 `command` 与 `url` 恰好二选一**。`command` 由 `String` 变为
  `Option<String>`（源码级 breaking，配置层不破坏：老配置一行不改继续用，仍然走 stdio）。
  都没有、或都有，都是配置错误，且错误信息说清是哪一种。
- **Streamable HTTP 走 `rmcp` 的 `StreamableHttpClient`，并且只用调用方给的 client。**
  这不是风格问题：`new_simple(url)` 会内部造一个 `reqwest::Client`，等于让 MCP 的 HTTP
  直接出网——**静默绕过** egress allowlist、`network.jsonl` 审计与私网拦截，唯一症状是
  「审计文件里少了几行」。所以 `qcode-mcp` 的 `ConnectOptions.http` 是
  `Option<&reqwest::Client>`，`None` 意味着**不连**（明确的错误），内核把
  `Network::client()` 传进去。
- **协议版本：`Auto`，首选 2026-07-28，回退 `initialize`。** 2026-07-28 删掉了握手（版本
  搬进每请求的 `_meta`）、结果带 `ttlMs`。但存量 server 只认 `initialize`——所以用 rmcp
  的 `Auto`：先 `server/discover`，对端报 `-32601` 或在 10s 内不回就回退，回退时声明上限
  `2025-11-25`（`initialize` 能回声的最高版本）。stdio 仍固定走 `initialize`，理由见 ADR。
- **认证只从环境取**：`bearer_token_env_var = "VAR"` 是变量名，token 本身不进配置文件；
  `headers` 里出现 `authorization` / `cookie` / `token` / `key` / `secret` / `password`
  会被配置校验拒绝（配置文件不是密钥库），换行符也拒（防 header 注入）。
- **远程 server 上的 stdio 字段一律拒绝**：`args` / `env` / `read_paths` /
  `writable_paths` / `credentials` / `sandbox`。它们在这里都是空操作，静默接受等于让用户
  以为设了什么。
- **`qc mcp add --url / --bearer-token-env / --header`**；`--command` 与 `--url` 由 clap
  的 `ArgGroup` 表达「恰好一个」，报错是同一条 `--command|--url`，不会只点名其中一个。
  `qc mcp list` 按 transport 分开打印（远程不再显示成 `command=None`）。
- **`qc doctor` 认远程 server**：打印 transport、URL、token 变量是否已设置、headers 数量、
  以及**是否经代理审计**；`[network] enabled = false` 时如实说「nothing is audited」而不是
  「audited」。host 不在 `[network] allow` 里时，直接给出要加的那一行——这是首次配远程
  server 最容易踩的坑，而代理侧的表现只是一个稍后才出现的 403。
- **RUSTSEC 前置条件复跑**：开 HTTP feature 后重跑 `cargo deny`。`rmcp` 精确 pin 在
  `=3.9.0` 从此有承载力——RUSTSEC-2026-0462（客户端响应体无界缓冲）在 3.9.0 修，
  而这条路径现在可达。另两条（0457 OAuth SSRF、0461 服务端 transport）分别关在 `auth` 与
  `transport-streamable-http-server` feature 后，两者都未开。

### MCP server 的三处安全与可用性缺口（ADR-0066 / ADR-0068 P1）

起因很具体：一个装在 `/home/q/cot/lib/...` 的 server 报 `Permission denied`，拷到 `/tmp`
就能跑。

- **`~/.local` 里的 server 不再被沙箱静默杀掉**（ADR-0066）。MCP server 原先直接套用
  `run_shell` 的沙箱，而 Landlock 的只读白名单是 `/usr /bin /sbin /lib /lib64 /etc /opt
  /sys /proc /run /dev`——**没有 `/home`**。于是 server 能不能跑取决于它装在哪：
  `/usr/local` 能跑、`~/.local`（pipx / uv / npm 的默认位置）不能，而 §4.10 一直写着
  「默认不套 FS 沙箱」，实现与文档各说各话。现在改成按 server 现算一份授权：运行时目录
  （`command` 推导：venv、`node_modules`、`<dist>/bin`）只读+可执行，写只给 workspace 与
  每个 server 私有的 `HOME`，读不到真实 `$HOME`；`read_paths` / `writable_paths` /
  `credentials = ["github"]` 这类预设负责补授权，`/`、`$HOME`、workspace 父目录一律拒绝
  自动授予。单个 server 仍可 `sandbox = "off"`，但启动会 warn。
- **子进程不再继承你的 119 个环境变量**（ADR-0068 P1）。`run_shell` 早就 `env_clear()`
  后按白名单注入，MCP 却是两句 `envs`——实测子进程里能数到 `GITHUB_TOKEN`、
  `DEEPSEEK_API_KEY`、`SSH_AUTH_SOCK`。现在同样白名单：`PATH`/`LANG`/`TZ`/`LC_*`、合成
  `HOME`、凭据预设点名的变量、server 自己的 `env`，最后才是出口代理四件套（顺序错一个
  位，ADR-0023 的审计会静默失效）。`env` 的值可以写 `${NAME}`，密钥不必落盘。
- **`qc doctor` 有 MCP 段了**。逐 server 打印它实际拿到的授权集（运行时 / 可写 / 凭据 /
  私有 HOME），并把「配了但没用」的四种情形标成 warn：`read_paths` 指向不存在的路径、
  `credentials = ["github"]` 但本机没有 `~/.config/gh`、`sandbox = "off"`、以及
  `[sandbox] mode = "none"` 让 `[mcp] sandbox = "confine"` 形同虚设——最后这条是写 doctor
  时才发现的，内核用 `[sandbox] mode` 造沙箱，`[mcp] sandbox` 单独开不出来。
  `env` 里的字面量密钥也会被点名（值不打印），提示改写成 `"${VAR}"`。
  授权集摘要同时区分「要了」与「拿到了」：`credentials [~/.ssh, npm(not found)]`。
- **`qc mcp add` 认识新字段**：`--read-path`、`--write-path`、`--credential`、`--sandbox`。
  `qc mcp list` 会打印 server 的沙箱模式与显式授权项。
- **`Sandbox::command` 的文档补了一条真踩到的坑**：返回的 `Command` 依赖 sandbox 还活着
  （Landlock 的 ruleset fd 在 `Drop` 里关）。`with_roots(..)?.command(..)` 一行写完会在
  `spawn()` 前 drop 掉 sandbox，子进程报 `EBADFD`，看起来像权限问题，其实不是。
- 修的顺带两处：GUI 设置页保存时不再清空新字段（`apply_tables` 会 `servers.clear()`）；
  MCP 的私有 `HOME` 会先 canonicalize，`--data-dir ./data` 这种相对路径不再让 server 拿到
  相对 `HOME`。


## 0.8.3 — 2026-11-11

0.8.2 之后的事后检查：一个会让 `run_shell` 挂死的真 bug，加几处「门禁是绿的，
但什么都没测」的收拾。

- **后台进程组里 `run_shell` 会挂死，超时也救不回来**（0.8.2 引入的回归）。
  ADR-0064 让 `run_shell` 跑在用户自己的 shell 里，环境采样器是 `$SHELL -lic env -0`。
  `-i` 是必需的（`.zshrc` / `.bashrc` 里才有工具链 hook），但交互式 shell 会**直接
  打开 `/dev/tty`**，不读 fd 0，所以 `Stdio::null()` 拦不住它。
  - 触发条件是「`qc` 处于某个终端会话的后台进程组」：`make check &`、IDE 的 task
    runner、管道化的运行、在终端里 `cmd &` 之后跑 `qc`。这时 `/dev/tty` 的读会把
    `SIGTTIN` 发给采样器，采样器被 stop，**轮询它的父进程也被 stop**——`run_with_timeout`
    的超时循环本身停了，于是 `env_timeout_ms` 永远不触发，整个进程挂到有人 `fg` 为止。
  - 修法是 `pre_exec` 里 `setsid()`，让采样器进入独立会话、没有控制终端：`/dev/tty`
    打开即 `ENXIO`，`-i` 退化成「no job control in this shell」，采样照常成功。
    有意不用 `process_group(0)`——没有新会话的进程组长仍然握着旧会话的终端。
  - 前台正常使用不受影响，CI 上也不复现（无 tty），所以 0.8.2 的发布没拦住它。

- **`ci.yml` 的两个 sandbox 门禁是空转的**。过滤名少了 `tests::` 一段，而模块实际在
  `sandbox::tests::{linux_tests, landlock_runtime}` 下，于是这两行匹配不到任何测试、
  以 0 退出、一步绿灯——bubblewrap / Landlock 坏了也报不出来。现在匹配 3 + 2 个测试。

- **GUI lib 的单元测试回到了 `cargo test --workspace`**。`[lib] test = false` 是
  2026-10-21 加的，理由是「GPUI 的宏展开在 lib test harness 里撑爆 rustc」；实际是
  `setup/models.rs` 的测试模块 `use super::*` 继承了 `gpui_kit::*` 里名为 `test` 的
  proc-macro 属性，`#[test]` 因此无限自递归——一个导入 bug，不是宏展开的固有代价。
  改具名导入即可，harness 正常，52 个测试（51 过 1 忽略）0.01s 跑完，不需要窗口。
  workspace 通过数 848 → 899；这 51 个测试此前只有显式 `--lib` 才会跑。

- **README 版本与状态段**：抬头停在 v0.6.1，状态段里「Linux bwrap/Landlock 与 Windows
  ACL 的多目录重建仍待补齐」是照抄 ADR-0047 草案期的注记——三个平台的 `with_roots`
  早在 2026-10-22 前后就已落地。改成陈述现状，并补上 0.7/0.8 落地的东西。

- **定时任务测试的 beat 容差**：`gap_limit = 3 × beat`，而
  `a_scheduled_window_fires_a_turn_on_the_task_it_names` 用 100ms tick，容差只有
  300ms——共享 runner 上每个 beat 都够格算「进程离开过」，那个分支只重排期、不触发，
  于是等满 20s 一个 `TurnStarted` 都没有。改成与相邻测试一致的 1s tick（容差 3s）。

## 0.8.2 — 2026-11-10

两个 ADR 与一批「同一件事写在两处」的收口。

- **`run_shell` 现在跑在你自己的 shell 里，并且带上你的环境**（ADR-0064）。以前 POSIX 上
  固定 `sh -c`，子进程环境被 `env_clear()` 洗过、只回填一张白名单——于是 `c` 那套
  `JAVA_HOME`/`GOROOT`/`COT_HOME` 在 agent 跑的每条命令里都不存在，`[[ ]]`、`set -e`
  这类 zsh/bash 语法也会失败。
  - 解释器不配置：探测逻辑从 `qcode-terminal` 抽成 `crates/qcode-shell`，与终端共用同一份
    `配置 → 父链 → 登录 shell → $SHELL → /bin/sh` 顺序。终端认得出的 shell，命令行也认得出。
  - 环境采样一次：会话开始（或 rc 文件变了、或过了 TTL）跑一次 `$SHELL -lic 'env -0'`，
    结果按 NUL 切块进快照；注入顺序是 `白名单 → 快照 → [shell] env_include → TMPDIR/代理`。
  - `[shell]` 八个键：`env_sampling`、`env_command`、`env_timeout_ms`、`env_ttl_secs`、
    `env_include`、`env_exclude`、`env_sample_sandboxed`、`audit`；设置页有对应控件与
    「采样一次」按钮；`qc shell-env` 打印脱敏清单（`--json` 给脚本，`--full` 需 tty）。
  - 会话日志新增 `shell_env_sampled` 事件（schema 8），只记变量名与增减，不记值。
  - 这条改动的代价写在 ADR 里：它撤回了「`env_clear` 让 agent 读不到 API key」这个假设
    （用户选定 secret 不拦）。关掉采样即回到白名单行为。

- **配置文件只写覆盖项：schema 2**（ADR-0065）。
  - `models` 可以写 `["deepseek-flash"]`，不必为每个模型写一张 `[[…]]` 表；带 `name` /
    `context_window` / `max_tokens` 时仍然写表。
  - `[sandbox] network` 成为唯一的网络开关（`off` / `proxy` / `strict` / `open`），
    把 `[network] enabled`、`[network] mode` 和旧布尔折成一份 `NetworkPlan`；
    `[network]` 只剩主机名单那半部分。
  - `[approval] allow = ["run_shell:echo *"]` / `deny = […]` 简写，等价于规则表，
    `[[approval.rules]]` 留给需要 scope 的场景。
  - `qc config migrate` 机械迁移：折 `[providers.*].default_model`、折只有 id 的模型表、
    折网络开关；先备份 `.bak`，幂等，保留注释与未知键。
  - 写回只写差异：空 `[providers]`/`[pricing]`、没有内容的 `[approval]` 不再落盘；
    新文件写 `schema = 2`，旧文件保持原拼写，升级只发生在 `migrate`。
  - `qc config show` 打印合并后的 `sandbox.network` 与主机名单。

- **`pricing` 不猜价格**。`qc doctor` 现在明说：没有 `[pricing.<model>]` 时 `--max-cost`
  拦不住，声明了但没设上限时它只用于显示，条目不全时它被忽略。

- **模型探测带上显示名**：`/models` 的 `name`/`context_window`/`max_tokens` 不再被丢掉，
  探测结果里显示 `id — 显示名`；手输一个不是 id 的名字（例如 `DeepSeek-V4.1-Flash`）时，
  设置页直接提示「这里填的是 id」。`deepseek` 的 catalog 也按接口实况改成
  `deepseek-flash` / `deepseek-v4-pro`。

- **设置页改默认模型真的生效了**（ADR-0055 §5）。把**默认 provider** 的「Default
  model」改成别的值，以前是保存成功、表单显示新值、跑任务还是旧模型：`[default-model].model`
  在读配置时压着 `providers.*.default_model`，而设置页只写后者；同一个 provider 内换模型
  也没有任何 UI 入口能改到前者。
  - 保存时同步：被保存的 provider 若是 `[default-model].provider`，它的 `default_model`
    写进 `[default-model].model`。行被清空时不动全局值（那是模型菜单单独钉的）。
  - 设置页顶部「当前默认：provider / model」变成可点选择器，按 provider 分组列出模型，
    选中即写 `[default-model]`。被覆盖的 provider 行给出注脚说明改写后会以哪边为准。
  - 反向保护：设置页存表格会重写整份配置，写盘前取回磁盘上的 `[default-model]`（除非这次
    保存刚改过它），否则会把用户在主窗口刚切的模型改回去。
- **目录里没有的模型现在能设了**。`DeepSeek-V4.1-Flash` 这类不在 `catalog` 也不在
  `[[providers.*.models]]` 里的模型名，以前**在任何界面都选不到**：设置页的「当前默认」
  选择器与底部模型菜单都只列已登记的模型，于是只能手改 config.toml。现在两处都能手输
  ——设置页选择器底部有「设为 {provider} 的默认模型」输入行，底部菜单在搜索框里打一个
  列表里没有的名字会多出一行「使用「x」」（Enter 同样生效）。
  - 顺手修掉一处会撤销手选的地方：`pin_default` 只写 `[default-model]` 不写
    `providers.<p>.default_model`，而任何一次表格自动保存都会用行值把 `[default-model]`
    同步回去——选完模型改个别字段就被改回来。现在两处一起写。
- **终端 tab 标题单行、小一号**。shell 把标题设成当前目录，之前放开换行，tab 条会被撑成
  好几行、把内容区往下推；标题现在是 `sp(13)` 单行省略、高度 ~26px，`×` 与 `+` 定成
  14/20px 方形可点区（ADR-0062 §2 修订）。

## 0.8.0 — 2026-11-10

内建终端（ADR-0062）：`qc gui` 里多一个「终端」，独立执行体、单入口多 tab、状态只在
内存。同时修掉几处窗口行为里的老毛病，其中一条（草稿被丢弃）此前一直被「回到任务」
按钮挡着。

- **终端是独立 crate 与独立 OS 线程**（`crates/qcode-terminal`，只依赖 `gpui-kit` 与
  `alacritty_terminal`）。每个终端一根线程读 PTY master、喂 `vte::Parser`、更新 `Term`，
  UI 线程只在其锁内取一次快照后绘制。这根线程**不进** `LocalBackend` 的
  `current_thread` runtime：那里任何阻塞 I/O 都会把定时任务的 beat 判定推迟，`away`
  一成立，孤儿与错过窗口就写不下去。TUI / `qc run` / ACP 的构建因此不含终端。
- **单入口、内容区多 tab**：侧栏「终端」有终端就切回上次活跃的那个（不是新建、也不是
  第一个），没有就建一个。`Shell` 因此多了 `view: Task | Terminal` 这个维度，但不复用
  `active`——切到终端不清空它，切回来还是原来那个任务。
- **canvas 自绘 + 脏行重绘**：列数由 `advance('M')` 算、行数由 `line_height` 算，resize
  同时下发 `Term::resize` 与 `TIOCSWINSZ`；同色属性连续单元格拼成一个 run 排版一次，
  从不逐字符 layout；没有输出就整帧跳过。网格余量对半分到两侧，不再全堆在右下。
- **按键按其模式编码**：应用光标键、bracketed paste、鼠标上报、`modifyOtherKeys` 都按
  `Term::mode()` 决定，不自己猜；`Ctrl+C`/`Ctrl+Z`/`Tab`/`Esc`/功能键原样转发给 PTY。
- **输入法与 CJK**：预编辑文字画在光标处；提交的文字进 pty。文字分两族绘制——西文用
  代码字体（`[gui] code_font`），汉字用 Composer 那个族，字号按 `advance('中')` 测量，
  让一个汉字正好两格；两段各自按列定位，所以不再累积漂移。字号改用与 Composer 同一个
  `COMPOSER_TEXT_SIZE`，终端和转录区从此一样大。
- **选择、复制与粘贴**：拖选 + `Cmd+C`（`Ctrl+Shift+C`）走系统剪贴板，OSC 52 的读写也
  接上了；多行粘贴先问一句。滚轮可回看历史（上限 `[terminal] max_scrollback`，默认
  10000 行），打字立刻回到现场。
- **配色与 shell 探测**：终端用自己的深色画布，不借主题背景；shell 取「用户正在用的
  那个」（进程表）而不是 `$SHELL`，登录 shell 从用户数据库取；新终端的 cwd 用上一个
  终端的**实时** cwd（失效目录跳过）。
- **`[terminal]` 五个键**：`shell`、`start_cwd`、`font`、`max_scrollback`、
  `max_terminals`（默认 8），设置页有对应控件。
- **资源有实测答案**：`crates/qcode-terminal/tests/resource_budget.rs` 断言 8 个终端各
  跑 `yes` 时 scrollback 封顶（10000 行 × 80 列 ≈ 18.3 MiB/tab，合计 ≈ 156 MiB，与
  理论下限差 4%）且再刷两秒增长为 0；单次快照均值 284 µs，占 16 ms 帧预算的 2%。

GUI 行为修正：

- **未发送的草稿不再被丢掉**（此前是丢数据的路）。`park_and_clear` 只按 `active` 停放，
  而草稿没有会话 id，于是整份视图连同刚打的字、粘的图、挑的文件被 drop——在草稿上点
  任何一条任务行都会中招。现在停放键是 `SessionTarget`（草稿落在 `Draft` 槽位），`+`
  装回来并提示；切走时状态栏明说「已暂存，按 + 回到它」。空草稿仍然丢掉。
- **删掉「回到任务」**，`Cmd+T` 改成双向开关：终端视图里按回任务视图，任务视图里按去
  终端（不再每次多开一个 tab，新 tab 走 tab 条末尾的 `+`）。
- **侧栏分三段**：顶部固定「我的任务 + `+`」、中间滚动任务列表（唯一可滚的区）、底部
  固定「终端」「设置」。原来整栏一个滚动区，任务一多，「终端」和「设置」就被滚出屏幕。
- **设置关闭不再丢最后一个改动**：自动保存是 250ms 防抖写入，而关闭路径直接返回、不
  flush，改完值立刻关窗口就静默丢弃。现在无条件先 flush 再关；失败才留窗口并说原因。
  三个开窗口的入口（向导、`qc settings`、GUI）共用一处 `wire_close_handler`。`Esc` 也
  能关设置，走同一条路径。
- **侧栏点任务立刻切到任务视图**、**运行中保存设置不换引擎**（延迟到任务空闲生效）、
  **模型菜单分组缓存**（不再每帧同步探测）、**执行过程与结果的分隔线只在任务完成后
  显示**。

构建：

- **thin LTO + `codegen-units = 1` + `strip`**：GUI 产物 88M → 55M。

## 0.7.9 — 2026-11-08

附件从"只活在内存里"变成了内容寻址存储（ADR-0061）：图片和文件都先落盘，事件日志里
只记引用，回放时按引用取字节——重开会话、换个模型继续，图和文件都还在。

- **图片走存储**：`AttachmentRef::Image` 记 sha256、宽高、格式与原图尺寸；字节落在
  `$data/attachments/v1/objects/<2>/<sha>`，同一张图重复发只占一份。写盘是 tmp → fsync
  → rename → 只读，进程中途被杀不会留下半个对象。
- **写入时归一化一次**：长边 2048、落盘 2 MB 以内；有 alpha 走 PNG，不透明按 85/70/55
  的 JPEG 阶梯压，压不下就把长边 ×0.75 再来（最多八轮）。达标的小图原样放行，原图另存
  `originals/`，`ImageRef::origin` 指过去。
- **回放逐字节一致**：`messages_from_events_with` 用 store 作 loader 重建出
  `ContentBlock::Image`，所以 resume 之后的请求和第一次发送完全相同；对象丢了只丢图、
  不报错——引用还在日志里，下一次能读到就又出现。
- **转录区看得见**：图片贴在问题气泡下方（不再被折进「执行了命令」），文件显示成
  「名字 + 大小」的卡片；对象被删时显示 `[图片已不可用]`。
- **输入侧三个入口**：粘贴（macOS 用 `NSPasteboard` 直接读 PNG）、选择文件、拖拽。
  选中的那一刻就落盘，输入框上方显示缩略图或文件卡片；`ctrl-shift-v` / `cmd-shift-v`
  在输入框聚焦时也能粘贴（原先被 `Textarea` 的 `Input` 上下文吃掉）。
- **文件只存不解析**：`qc run --file <PATH>` 与 GUI 走同一条路，单文件上限 64 MB（流式
  复制，超限当场拒绝）。模型读到的是句柄——名字、字节数、sha256 前八位、只读路径，以及
  "要改先复制""读不到就明说"的约定；PDF/docx 不抽文本，交给 agent 自己跑工具。
- **不支持视觉的模型降级**：不再整轮报错，图片换成一行
  `[image omitted: this model accepts text only; …]` 占位，日志里仍是引用。
- **请求有图片预算**：一次请求最多 20 MB / 20 张（按 base64 长度算），超了就把最旧的
  图片换成占位文本、最新的最后才动；卸载不写日志，下一个有余量的请求会把它读回来。

## 0.7.8 — 2026-11-08

- **新任务的首条消息发出后，窗口跟着切到它**（ADR-0058 §7，真机复核）：在草稿里发第一
  条消息时，引擎新建的会话名还不在屏上，`poll` 按 target 分流会把它算成后台会话、丢进
  `dormant`，而 `dormant::apply_to_dormant` 对 `SessionChanged` 是空分支——引擎在跑、
  转录区有内容落盘，界面却一直停在「新任务」、侧栏也不出现这一行。
  - 分流决策抽成 `task_ops::destination`：`SessionChanged` 一律按窗口级处理——它说的是
    窗口该看谁，不是某个会话的内容；只有窗口自己发的 `NewSession`/`Resume` 会产生它，
    跟着走不会抢走后台上正在跑的 turn 的视图。窗口接手时顺手 `adopt_dormant`，把后台
    攒下的审批、队列快照和 `running` 并进可见视图，也免得留一条僵尸条目。
  - 回归用例在 `tests/task_ops.rs`（去掉 `Window` 分支即红）；`resume` 里那段内联的
    接手逻辑同时抽成 `adopt_dormant` 复用。

- **`gui` feature 恢复可编译**：P6 定时任务合入时漏改 `crates/qcode/src/commands/gui.rs`
  的 `Engine` 初始化——`schedule_tick` 写了两遍、`schedules` 的路径重复成
  `qcode_kernel::config::qcode_kernel::config::resolve_schedules`、这一处还缺
  `schedule_errors`/`schedule_tick`。`cargo build -p qcode --features gui` 在 df72e2c 上
  直接失败，现按同文件 `:54-59` 的写法补齐。

- **macOS sandbox：只读根在 `$TMPDIR`/`/tmp` 下真的只读了**（ADR-0048 §2，真机复核）：
  profile 对所有任务都放开 `/tmp`、`$TMPDIR` 与 Cargo/Rustup 缓存，所以落在这些父目录下的
  `read-only` Root 之前只是「没进白名单」，仍然可写。
  - 现在在 `(allow file-write*)` 之后为每个只读根追加 `(deny file-write* (subpath ...))`；
    Seatbelt 的「最后一条匹配生效」让这条 deny 压过父目录的放行。
  - profile 里所有 root / turn temp / `extra_writable` / 工具链目录统一 `canonicalize`：
    SBPL 比的是真实路径，`$TMPDIR`（`/var/folders/...`）不会匹配写错前缀的 filter。
  - 真机新增三条实测：`a_read_only_root_refuses_writes_inside_a_writable_temp_tree`、
    `a_no_root_task_sees_only_its_temp`（无根任务的 temp 可写、`$HOME` 不可读不可写）、
    `shell_follows_the_root_matrix`（`run_shell` 按任务根集重建 sandbox）。macOS arm64 上
    `sandbox-exec` 预检通过，没有一条走 skip。

- **定时任务 P6**（ADR-0059）：`[schedules.<name>]` 声明没有人在旁边时的 turn。
  - `qcode-core::schedule`：五段 cron 解析/匹配/下一个窗口（含名字、步长、`7`=周日、
    日与星期的「或」）、`tick` / `recover` / `advance` 三个判定函数。纯逻辑，时间为参数。
  - 运行状态（`last_fired_at` / `next_fire_at` / `last_status` / `missed_windows`）落
    store 的 `schedules` 表，**不写回配置文件**——否则每次触发都会触发配置重建。
  - 错过不补跑：进程不在时走过的窗口只计数（侧栏显示「定时错过 N 次」），下个窗口从
    现在算；「tick 到了」与「睡过去了」用单调时钟区分，改系统时间不会多跑或少跑。
  - 触发走同一套 `SessionQueue`：忙则排队（`overlap = "queue"`）或跳过（`skip`），任务被
    删记 `Orphaned` 而不是静默跳过；`new = true` 新建的会话不抢当前视图。
  - 定时 turn 的审批有 `approval_timeout`（如 `30m`）：超时 deny、turn 正常结束、会话锁
    按时释放；人触发的 turn 仍然无限等。
  - `Backend::schedules()` + 侧栏任务行提示；`[schedules.<name>]` 不进 Settings 表单。

- **多任务并行 P0–P1**（ADR-0058）：为「多个任务同时跑」铺路，本次先把三处会互相拖住的
  东西修掉，再立起宿主骨架。
  - 文件工具的四处同步 IO（`read_file` / `write_file` / `edit_file` / `list_dir`）移出
    runtime 线程（`spawn_blocking`）。GUI 的引擎跑在 `new_current_thread` 上，一个任务读
    大文件时，另一个任务的流式输出与取消都会停摆。
  - turn 任务 panic 不再把界面永久留在「运行中」：守卫在 unwind 时补发一条 `TurnFailed`，
    Stop 与新会话都能继续用（`tests/backend.rs` 新增回归用例，关掉守卫该用例即红）。
  - 新增 `SessionHost`（`qcode-gui/src/host.rs`）：按会话记录 cancel token、follow-up
    队列与阶段（空闲 / 运行中 / 待审批），是「谁在跑」的唯一权威；用例 12 条。
  - 事件一律带会话标签：`SessionEvent { target, event }`，由 `KernelPort::tagged()`
    产生单会话端口，`Delta` / `ApprovalView` 不必加字段。
  - 审批的「Always」改为按会话隔离（`HashMap<session, HashSet<tool>>`）：A 任务的
    「Always」不再替 B 任务放行。
- **多任务并行 P2**（ADR-0058 §4）：把「当前任务的视图」做成可收起、可换回去的一份值。
  - 新增 `shell/task_ui.rs` 的 `TaskUi`：转录、滚动状态、展开集、审批队列、排队消息、
    输入框草稿全在里面；`Shell.ui` 是当前那一份，`Shell.parked` 按会话 id 存切走的
    那些。`install` 是纯字段交换（O(1)，不建实体），这是 P3 能给后台会话就地应用事件
    的前提。
  - 切回访问过的任务不再重放日志：滚动位置、展开的代码块、没发出去的草稿都还在。
    闸门是 `seen_seq >= 日志最后一条 seq`——日志被别的窗口或 CLI 写动过就照旧重放，
    保证不会显示旧内容。
  - 视图带 `id`，三处延迟回调（两个 observer、`set_notice` 的 6 秒 timer、
    `wake_for_session`）按它校验，切走后不会写进别人的视图。
  - 删任务时清掉它的停放视图。
- **多任务并行 P3**（ADR-0058 §3、§5）：
  - 引擎事件不再在 `render` 里排空，改成常驻 ticker（有 turn 在跑 33ms、全空闲
    150ms）。窗口最小化/藏在托盘时，turn 结束与审批到达也会被处理——这条以前是
    「延迟」，多会话之后会变成「挂起」。
  - `poll` 按 `SessionEvent.target` 分三档：屏上那份照旧；用户去过的会话应用到它
    自己停放的视图（不因流式增量请求帧，只在 turn 边界/审批上请求一帧）；没打开过的
    会话只留状态——running、审批队列、队列快照、失败提示，流式文本丢弃（切进去从
    日志重放）。
  - 后台会话的审批不再丢：憋着的 prompt 在切进去时并入视图，答完引擎继续（审批本就
    按 `call_id` 路由）。`tests/dormant.rs` 钉住这条契约。
  - 后台在跑的任务在侧栏显示 `▶`；`TurnFinished`/`TurnEnded` 不再误清屏上那份视图
    的运行态。
  - 删掉 `wake_for_session`：ticker 让它变成多余的一百毫秒轮询。
- **多任务并行 P4**（ADR-0058 §6、§7）：
  - 侧栏徽标按会话：屏上 `●`、后台在跑 `▶`、待审批 `⚠ · 待审批`、未读 `◉`、空闲 `○`。
    未读 = 不在屏上的会话产生了 turn 边界或最终消息，切回去就清。
  - 改名 / 删除 / 改 roots 改成**按会话**排队：只有这个任务在跑才等，别的任务在跑不再
    误伤（以前只要有一个 turn 在跑，改任何任务都要等）。待处理目录从单槽变成按任务 id
    的表，`TurnFinished` 只应用完成的那个会话。
  - `Cancel` 带会话：`UiCommand::Cancel { session }` + `CancelAll`，
    `Backend::cancel(session)` / `cancel_all()`。侧栏每个任务的 ⋯ 菜单加「停止」，
    后台任务也能停；错误的会话 id 不会停掉在跑的 turn（有用例钉住）。
  - 退出聚合成一条路：确认后 `cancel_all`，只清视觉上的运行态，等各自
    `TurnFinished` 再 `quit`，另加 5 秒兜底（日志是权威源，强杀不需要恢复逻辑）。
- **多任务并行 P5**（ADR-0058 §7）：任务真的能同时在跑。
  - runtime 从单槽改成按会话：`live: HashMap<SessionTarget, CancellationToken>`，
    `current` 只表示「窗口在看谁」。切任务不再 cancel 当前 turn，也不再要求先停——
    切走的后台任务继续跑，事件照旧路由到它停放的视图。
  - `done` 通道与 `TurnGuard` 带上会话，收尾（`end_turn`、follow-up 队列、待应用改名/
    目录）都按**完成的那个会话**做，不再误清屏上任务的状态。
  - `UiCommand::Prompt { session }`（`Backend::prompt(session, …)`）：提问也带会话，
    一次过期的界面切换不会把消息投到别的任务上。
  - 「后端可回收」= `close_if_idle` 回收空闲会话的槽；切回来靠 `resume()` 从日志重放。
  - 配置变更改成「等所有会话空闲再重建」（`pending_rebuild`），不再打断在跑的 turn。

## 0.7.7 — 2026-11-08

- **预算暂停：超限是交接，不是报错**（ADR-0060）：`max_turns` / `max_cost` 用尽时 turn 落
  新增的 `paused` 四态（schema v5 → 6，v5 日志 serde 缺省可回放），不再写 `error(...)` 当
  失败。`--max-cost` 从「已花超才停」改为到 95% 即停，剩下的留给一次**无工具的收尾调用**
  写交接摘要（不计入 `max_turns`，成本照实记账，放不下或失败就降级为无摘要）。停时同时
  给出可推导的 `ProgressReport`（改了哪些文件 `+N −D`、跑过的命令、失败的工具行、最后一段
  助手文本），纯函数放 `qcode-core`，GUI / TUI / ACP / `qc run` 共用。
- **提示阈值改用引擎口径**：新增 `budget_hint` 事件（首次跨过 75% 或剩 ≤ 8 轮发一次），
  GUI 提示卡与 TUI 状态行都只读它，删掉用 `app.turns.len()`（用户消息条数）当轮数的错误
  口径——长任务不再漏报，短任务不再误报。
- **继续 / 收尾**：`Continuation{turn, window, raise}` 标记在 `UserMessage` 上，transcript
  渲染成灰底提示条而不是用户气泡；`window` 由引擎读日志计数后覆盖前端传值。GUI 三键卡片
  （继续 / 收尾 / 先这样），TUI `/continue` 与 `/wrap`。
- **无人值守链路默认停，不等**：`qc run` 退出码 **75**（`EX_TEMPFAIL`），`--json` 流末多
  一条 `pause`；`--resume <id> --continue` 接着跑，`--raise-turns` / `--raise-cost`
  （`--raise-persist` 写回配置）只抬这一个窗口；ACP 保留 `stop_reason =
  max_turn_requests` 但不再发 error chunk；子 agent 不抛错，把暂停拼进 `SubagentOutcome`。
- **`no_progress` 保持 `failed`**：它是「方法错了」，继续只会重复同样的调用，不给继续按钮。
- **重启回到上次的任务**：`gui.json` 有多个写入方（主窗口的窗口几何、设置窗口的外观、
  缩放、`last_session`），各自整份覆盖，高频的几何写入会把刚存下的会话 id 冲回旧值。
  新增 `GuiPreferences::update`（读-改-写）后，每个写入点只动自己那几项。
  `last_session` 缺失（旧版 `gui.json`、被覆盖）或指向已删除的任务时，退回最近的任务并
  把它写回去自愈，而不是停在空草稿上——那种情况下第一条消息必然落地成新任务。
- **保存设置不再丢上下文**：重建内核后重新 `resume` 当前任务，下一条消息继续同一个会话；
  turn 正在跑时先按 Stop 语义取消，界面不会永远停在 running。

## 0.7.6 — 2026-11-07

- **shell 命令块改版**：命令和输出拆成两块——命令是独立浅灰卡片（圆角 8px、`$` 提示符按行
  铺满、等宽字体、首行带状态点：成功绿 / 失败红 / 取消琥珀 / 运行中灰），右上角新增「复制」
  按钮，点完 1.5 秒内显示「已复制」，复制的是原始命令而不是渲染后的行。
- **历史导航刻度**：右侧 turn rail 从圆点改成右对齐的标尺刻度——每一轮一根 11×3 的
  浅灰短线（`#e2e2e2`），当前轮次是 28×3.5 的近黑长条，右端对齐、向左伸长；刻度间距按
  可用高度自适应（最多 14px，太密时按 stride 抽稀），不再限制最多 15 个；命中区域是整条
  轨道宽度 × 间距。悬停预览卡改为「按下即跳转」——弹层在按下时就会消失，`on_click`
  等不到抬起，所以用 `on_mouse_down`。
- **测试**：去掉 `crates/qcode-providers/tests/parallel_tools.rs` 里的墙钟断言，改由
  `Probe::max()`（同时在飞的调用数）和结果状态证明并发、上限与取消；两次
  `test (ubuntu-latest)` 的红跑都出在这三处计时比较上。

## 0.7.5 — 2026-11-07

- **工具改动落盘，对话流里能看见 diff**（ADR-0057）：事件 schema 升到 v5，
  `ToolResult` 新增 `diff`（`patch` + 每文件 `kind/additions/deletions/bytes`），
  `edit_file` / `write_file` / `apply_patch` 在实际落盘后按真实结果算出统一 diff；
  失败、取消、被拒的调用不产出。
- **GUI**：工具行头显示 `+N −D`（新建文件另附大小），展开后在命令/输出盒子之上渲染红绿
  diff（高度按行数取 96–320px），底部「查看」面板是同一份 patch 的全量视图；`DiffState`
  按需解析，回放会话在加载时重建。
- **TUI**：工具行同样带 `+N −D`，新增 `/diff` 列出本会话所有带改动的调用、`/diff <n>`
  打印单条 patch。
- **老日志**：v ≤ 4 没有 `diff` 字段，从调用参数回推——`apply_patch` 用它自己的 patch
  （统计准确），`write_file` 合成全绿，`edit_file` 只保留计数（行号留空，不编造）。
- **turn 头摘要**：从「执行过程 · N 项」改为按工具归类的中文摘要（修改了文件、执行了命令、
  已读取文件），无可归类工具时退回原文案。
- 修掉 `apply_patch` 抽屉从未显示的旧 bug（读的是 `arguments["patch"]`，实际参数名是
  `diff`），并删掉那套 Expand/Collapse 双按钮抽屉。
- **历史导航的悬停预览重做**：卡片从 300px 单段文字改成 520px 的两段式——首行去 markdown
  标记后作加粗标题，其余保留换行原样展示（不渲染 markdown），问题/回答之间加一条细分隔线；
  高度上限取主区域的一半（`transcript_height × 0.5`，220–620px），按 20px 行高换算行预算，
  超出以省略号收尾。点击整卡仍跳到对应 turn。
- **CI 诊断**：`scripts/ci-clippy.sh` 的 GitHub 注解里转义反引号，并往 job summary 写一份
  兜底摘要，红跑不再只剩一个退出码。
- **Linux**：`show_window_later` 的 `cx` 参数在非 Windows 分支从未使用，补上引用避免告警。

## 0.7.4 — 2026-11-06

- **工作区快照不再复制工具链缓存**：`run_shell` 前的树快照（ADR-0034 补充）原先把
  `.cargo-home` 当源码复制——文件沙箱只允许写工作区，`CARGO_HOME` 就落在源码旁边，
  本仓库的 `.cargo-home` 有 1.8 GB / 64,364 文件，占工作区文件的 99.6%。64 MB 额度
  几乎全花在 registry 源码上，真正的代码反而进不了快照，回滚实质失效。`TREE_SKIP`
  补上 `.cargo-home` / `.rustup-home` / `.toolchains`（与 `crates/qcode-eval` 的跳过
  名单对齐），并补 `.qc-data`。实测日志里 `files=2381 bytes=67050542` 那一轮，
  68 MB 中有 67 MB 是它。
- **快照容量改为按 turn 累计封顶**：原先只累加本次调用新写入的字节，`stored.exists()`
  命中的文件不计入，于是同一 turn 里每条 `run_shell` 都还能再拿满 64 MB——上限号称
  每轮 64 MB，实际一轮可滚到 GB 级。现在先数该 turn `files/` 已有字节
  （`stored_totals`）再扣额度，已超额直接返回 `capped`，不再遍历。
  实测某会话 44 轮累计 18,951 MB，其中 18,899 MB（99.7%）是 `.cargo-home` 副本。
- **截断可复现**：工作区遍历改为字典序（含跨目录，子目录逆序入栈），撞上限时保留的
  是稳定前缀，同一棵树每次截断得到同一批文件，不再取决于文件系统的枚举顺序。
- **告警不再刷屏且区分成因**：容量告警每轮最多一次；`TreeReport` 新增
  `added_files` / `added_bytes`，区分「本次真的截断」（`> 0`，打 `WARN`）与「该 turn
  之前就满、本次什么都没加」（`== 0`，降到 `DEBUG`）。升级前被灌满的 turn 不会再
  每轮重复报同一句，也不会误报成新截断。
- **关窗/托盘恢复时不再二次借用 `App`**：关闭窗口或从托盘恢复时控制台报
  `ERROR reading power state for frame request ... RefCell already borrowed`。原因是
  `on_window_should_close` 的 `cx.update` 持有 `&mut App`，回调内同步 `orderOut:`
  让 AppKit 立刻成为另一窗口的 key window 并同步派发 `windowDidBecomeKey:`，gpui
  预 macOS 在该回调里同步请求一帧，帧请求又要 `App::update`——撞上外层借用。Windows
  侧同源（`SW_HIDE` 会让窗口同步收到 `WM_ACTIVATE`）。现在各平台后端拆成
  `capture()`（只读句柄）与 `hide_native()` / `show_native()`，新增
  `tray::hide_window_later` / `show_window_later` 把原生调用推迟到本次 update 结束
  后的 foreground executor；关窗回调、`CloseWindowShortcut`、设置窗关闭、「显示主
  窗口」四处改用延迟版。Windows 隐藏改用 `ShowWindowAsync`。
- **测试**：新增 4 条 core 测试——树快照跳过工具链缓存、按 turn 计费（第二轮不重新
  发放额度、新 turn 重新计）、截断前缀稳定、已满的 turn 第二次调用 `added_*` 为 0。
  抽 `TreeLimits` 让测试缩小上限，不必往磁盘写 64 MB。
- **文档**：README 与 ADR-0034 补充更新跳过名单、按 turn 计费与截断稳定性；记录
  工具链缓存必须跳过的原因，以及修复前留下的超额 turn 不迁移、需手动清的事实。

## 0.7.3 — 2026-11-06

- **Provider 目录对齐 pi-ai**：内置目录按 deepseek-harness 的 pi-ai 模型清单更新
  ——openai 默认 `gpt-5.4`（补齐 gpt-5.4 / 5.3 / 5.2 / 5.1 / 5 / 4.1 / 4o 与 o 系列共
  20 个模型），deepseek 默认改为 `deepseek-v4-flash`（新增 `deepseek-v4-pro` 与
  `deepseek-v4-flash-vision-exp`），minimax 增加 `MiniMax-M2.7` 与
  `MiniMax-M2.7-highspeed`，anthropic 补齐 `claude-sonnet-4-6`、`claude-sonnet-5`、
  `claude-opus-4-5`~`claude-opus-5`、`claude-haiku-4-5`、`claude-fable-5`。用户在
  配置里显式写下的旧模型名仍原样生效。
- **Provider 设置**：模型选择菜单改为单层列表（供应商作灰色小字组标题，模型直接列在
  其下）；菜单顶部加搜索框，按模型名实时过滤（大小写不敏感，匹配不到模型的供应商整组
  隐藏），列表最多显示 10 行、超出出现纵向滚动条，↑↓ 移动高亮 / Enter 选中 / Esc 关闭
  ——长清单（openai 已有 20 个模型）不必再一路滚动；保存时校验至少配置一个模型（无需
  密钥的供应商豁免），失败阻止落盘并在设置页提示；保存 API 密钥时先把未存入的密钥写进
  钥匙串，再触发 `api_key_command` 与 `config` 落盘，凭证绿点立即生效；
  `api_key_command`、`extra_body`、`args`、`env`、
  `network.allow`、`skills.roots`、`search.api_key_command`、`sandbox.extra_writable`
  等按行填写的值改用多行输入框——单行框会剥掉换行、把 argv 粘成一项，保存后 key
  command 直接 `os error 3`。自定义供应商改为模态弹框编辑。
- **设置窗口**：标题统一为中文「设置」；重复点击「设置」复用已打开的窗口并置顶，不再
  叠加窗口，也修掉了同步派发点击时重复借用 `App` 的 panic（`RefCell already
  borrowed`）；正文宽度跟随滚动区，MCP 说明等长文本自动换行，不再把设置框撑大；关闭
  编辑框即清理探测状态，探测轮询不再回写已关闭的对话框。
- **输入框状态栏**：改显 `N turn(s) - M token(s)`，标题去掉 turn 计数，右侧去掉费用；
  接入 `Delta::Context` 转发后 `ctx%` 不再恒为 0；模型名字号调为 15px。
- **侧边栏与任务行**：未配置 provider 时点「+」不再静默失败，改为在状态栏提示先去
  Settings；删掉最后一个 provider 后主界面立即回到 `unconfigured` / `-`，不用等重启
  或再点一次；设置按钮改为齿轮图标 +「设置」；任务操作与添加目录按钮固定纯白背景、
  悬浮不再变色；点击任务行后操作按钮保持可见；任务菜单支持点击外部自动关闭；目录
  列表与移除确认去掉 `@` 前缀；状态栏移除「空闲」标识。
- **运行中排队与插话**：turn 跑着的时候仍可继续发消息，分两种语义——排队等当前 turn
  结束再作为新 turn 依次执行（FIFO，可上下移动、删除），或插话在当前 turn 的下一个
  step 边界被认领、作为 user 消息追加进这次请求，模型下一步就回答它；插话没赶上最后
  一个 step 边界时自动降级为下一轮排队，不会丢。已推送（被引擎认领前）和排队中的消息
  在对话流末尾乐观回显：推送过的按已发送的用户消息同款气泡上屏，排队的保持低调的
  「排队中」样式，引擎认领后由真实事件渲染的 turn 卡替换；队列 dock 只管理尚未推送的
  消息，推送即从 dock 移除。
- **沙箱**：Sandbox mode 只列出当前平台可用的方案（Windows `none` / `windows-acl`，
  Linux `none` / `landlock` / `bwrap`，macOS `none` / `sandbox-exec`），跨平台迁移来
  的配置值仍可解析；任务没有根目录时权限按钮隐藏，状态只保留「工作区可写」/「仅可
  读取」并统一作用于所有目录。
- **界面细节**：可折叠行统一间距——chevron、类型图标与标签同属一组（8px），标签到
  `· 预览` 为 4px，「思考」行与运行命令行节奏一致；设置窗口标题字号与自动保存提示
  样式微调；Windows 图标资源 ID 改为 1/2，`MAKEINTRESOURCE` 风格资源 ID 改用
  `without_provenance` 表达。
- **测试**：`deepseek_defaults_to_flash` 与 `parallel_tools` 里对机器负载敏感的断言
  改为与同测试内实测的基准耗时比较（并发重叠本身仍被校验），CI 负载下不再误报。
- **内部**：fmt / clippy 清零，含 clippy 1.99 新报的 `values()` / `contains()` /
  `nonminimal_bool` 告警、`collapsible_if` 与两处 Windows 专属告警。
- **文档**：新增 `docs/design/GUI-FONT-CROSS-OS.md`，记录 `.SystemUIFont` 在 Linux
  启动时的 WARN 成因与各平台默认字体；Linux 已实测，macOS / Windows 待补。README
  新增「提交前自检」，说明 `make check` 与 `ci.yml` 同源、`--all-targets` 会把测试
  代码纳入 lint，以及只推一个远端（`gh` / `gitee`）不会触发 CI。

## 0.7.2 — 2026-11-05

- **修复侧栏不刷新**：`SessionChanged` 到达时既没标脏、也没安排下一帧，而空闲时 GUI
  没有周期性轮询，只在用户交互触发 render 时 poll——点「+」后会话其实已经落盘，侧栏
  却要等下一次交互才更新（Windows 上通常抢在点击那一帧之前建好，Linux 和慢一点的
  机器上就一直是空列表）。现在 `SessionChanged` 处理完标脏并安排下一帧，新建任务后
  短暂唤醒重绘，等 `empty_draft` 被改掉即停。
- **修复恢复会话的模型错配**：`SessionStarted` 里的 model/provider 只是历史快照，
  恢复时用它覆盖运行时会界面显示当前模型、请求却带着旧模型名打到当前 provider
  （恢复 mock 会话后向 deepseek 发 `mock-1`，直接 400）。现在恢复保持当前
  model/provider 不变，pricing 也按当前模型计算。

## 0.7.1 — 2026-11-04

- **依赖**：GUI 升级到 `gpui-kit 0.9.0`（`gpui-base 0.9.0`、`gpui-pre` 0.3.11 快照，zed
  `f816e1f`）。GUI 源码零改动即可编译运行；`gpui-pre-windows` 的 vendor 补丁重新同步到
  0.3.11 并重贴 `IsWindow` 守卫——上游仍会在关窗时对已销毁的句柄调用 `RedrawWindow`，
  见 [longbridge/gpui-kit#3795](https://github.com/longbridge/gpui-kit/issues/3795)。
- **内部**：`metal 0.33` 换成 `objc2-metal`，release 构建的 `block`
  future-incompat 警告随之消失。

## 0.7.0 — 2026-11-04

- **模型接入重构**（ADR-0055）：内置供应商收敛为一张目录表（协议 / 端点 / 默认模型 / 模型
  清单），新增 `protocol = openai|anthropic` 显式声明，平台型供应商（火山方舟等）与任意
  OpenAI 兼容网关零代码接入；Provider 目录页可按路由增删改、编辑模型清单并「探测」端点
  模型；`[default-model]` 成为默认命名空间，会话内切模型「切即默认」，未设默认时回落到
  第一个可用供应商，再回落到 mock。
- **设置页重做**：Provider 目录改为卡片列表（协议徽标、端点、凭证状态、默认模型、设为
  默认 / 停用），新增「添加 Provider」向导；凭证状态（已存 / 缺失 / 无需 key）单独可见；
  输入框内嵌模型按钮与沙箱权限下拉（带展开箭头），Turns 超限时出现提示卡片。
- **安全**：API 密钥不再经过命令行。macOS 改用 Security framework 直接写入钥匙串，
  Windows 改用 `CredWriteW` 并把密钥从 stdin 送入 PowerShell（ADR-0056）；provider 名在
  生成的 PowerShell 里按单引号字面量转义，堵住脚本注入。
- **修复窗口关闭报错**：vendored 的 `gpui-pre-windows` 在 VSync 线程重绘前加了 `IsWindow`
  守卫，消除「无效窗口句柄 / window not found」。
- **修复配置诊断**：`[ui]` 与 `[default-model]` 加入 `KNOWN_KEYS`，v0.6.1 里写这两节的用户
  不再看到 `unknown config keys are ignored` 警告。
- **内部**：`ConfigError` 的 TOML 载荷装箱（Windows 上不再触发 `clippy::result_large_err`）；
  `async-executor` 升级到 1.14.1（1.14.0 已被 yank，`cargo-deny` 失败）；fmt / clippy 清零。

## 0.6.1 — 2026-10-31

- **工作中指示器**：QC 标记改为绕竖直轴的立体翻转（正交投影）——2.4s 周期连续翻两次面
  后停顿；转到背面时镜像并降低亮度，横向摆动提示转动方向（右侧先转）。

## 0.6.0 — 2026-10-31

- **系统托盘**：macOS / Linux / Windows 三端托盘（ADR-0052）。关闭窗口改为最小化到
  托盘，托盘菜单提供「显示主窗口 / 新建任务 / 停止当前任务 / 退出」；Linux 用
  ksni（StatusNotifierItem + DBusMenu），macOS 用模板图，Windows 用消息窗口。
- **统一 QC 图标集**：macOS ICNS 与模板图标、Windows ICO、Linux hicolor PNG 与
  symbolic 图标，应用图标与托盘图标同源。
- **Queue / Steer**：运行中的 turn 可以继续排队追加，或「推送」进当前 turn 的下一步。
  GUI 队列 dock 支持上移、下移、删除、推送；等待下一步的条目可见并可撤回。TUI 提供
  `/queue`、`/steer N`、`/drop N`、`/steering`、`/unsteer N`。
- **事件 schema v4**：`UserMessage` 增加 `starts_segment` 与 `queued_id`，投影层不再
  靠启发式拆分 turn（ADR-0054）；v3 旧日志仍可回放。
- **Composer 四态**：Idle / Running / Pending / Restoring。提交审批答案后到引擎确认
  之间锁定输入，避免插入新消息（ADR-0042 §1）。
- **设置**：`config.toml` 新增 `[ui] busy_delivery = queue|steer`（GUI/TUI 共享），
  `gui.json` 新增 `send_mode = enter|cmd_enter`；Settings 页可直接修改。
- **DSH 风格「工作中」指示器**：对话流末尾显示旋转的 QC 标记与
  「工作中，用时 1分23秒 ···」，秒数每秒刷新；旧的状态栏等待文案与「本次任务耗时」
  行移除。
- **界面细节**：turn 圆点浮窗与轮次导航、字号缩放快捷键按平台绑定、权限/报错提示框
  改版、文件与目录选择弹框跟随系统语言、thinking 折叠预览超长省略、排队消息拆成
  独立 turn、长会话新建提示。
- **内部**：按职责拆分大文件（gui 的 lib/render/shell/setup、cli 命令、config、
  engine、sandbox、ui-state），clippy 清零，CI 补齐 Linux GUI 依赖，Windows MSVC
  链接栈配置。

## 0.5.0 — 2026-10-22

- **Task 工作单元**：Task 与 Session 1:1；Task 可配置多个目录（底层 `Root`），
  其中一个作为主目录。旧 session 自动迁移为单目录 Task。
- **多目录文件边界**：文件工具按 Task 目录解析 `@label/path`；只读目录拒绝写入；
  shell cwd 使用主目录。无目录 Task 在 Turn 私有 temp 中运行 shell。
- **macOS 多目录 sandbox**：`sandbox-exec` profile 按 Task 的 RO/RW 目录重建；
  无根 temp 可读写。Linux/Windows 多目录重建仍会 fail closed。
- **GUI 我的任务**：左侧只保留 Settings 与“我的任务”；Task 行可 hover 显示
  `…` / `+`，支持重命名、删除、加目录，不切换当前对话。目录可 Relink、
  切换 RO/RW、设为主目录、移除（带确认）。
- **目录显示**：一行展示 alias 与操作，完整路径只在 hover 时显示；Task 行左对齐、
  完整标题、hover/active 背景与块间距。
- **Turn 边界 Roots**：运行中编辑目录进入 pending，Turn 结束后写入
  `roots_changed`；Task 删除会清理本地 session 与输出。
- **Composer**：`Enter` 发送、`Shift+Enter` 换行、`Cmd/Ctrl+Enter` 兼容发送。
- **Settings 热重建**：保存后重建 backend；provider/model 立即同步；恢复历史 Task
  时不再用旧的 `SessionStarted.model` 覆盖当前模型。
- **Task 标题**：新增显式 title 与 `task_renamed` 事件（event schema v3）。
