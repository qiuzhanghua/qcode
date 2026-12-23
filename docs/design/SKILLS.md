# Skills

> 状态：已实现（2026-10-19）。格式遵循公开的
> [Agent Skills specification](https://agentskills.io/specification)；本文件只记录
> qcode 的取舍与边界。

## 1. 是什么

Skill 是一个目录，至少包含 `SKILL.md`（YAML frontmatter + Markdown 正文），可选带
`scripts/`、`references/`、`assets/` 等附件。它是一包**按需加载的指令**，不是权限：
skill 里让模型跑的命令仍然走正常的策略与审批。

## 2. 发现与优先级

| 来源 | 目录 |
|---|---|
| builtin | `<data_dir>/skills/builtin/<name>/SKILL.md`（随二进制分发，见下） |
| global | `~/.agents/skills/<name>/SKILL.md`（`npx skills -g` 的通用位置） |
| global | `~/.config/agents/skills/<name>/SKILL.md`（universal agent 位置） |
| user | `~/.config/qcode/skills/<name>/SKILL.md` |
| config | `[skills] roots = [...]` 里的目录，按列出顺序 |
| project | `<workspace>/.agents/skills/<name>/SKILL.md` |
| project | `<workspace>/.qcode/skills/<name>/SKILL.md`（qcode 专属，最高） |

- 优先级 builtin → global → user → config → project(.agents) → project(.qcode)，后者覆盖
  前者；`roots` 支持 `~/`，相对路径按 workspace 解析。
- **builtin 是最低优先级来源**（ADR-0116）：`crates/qcode-kernel/template/skill/` 下的
  技能包（现 23 个）随二进制分发，首次发现时**幂等物化**到 `<data_dir>/skills/builtin/`
  （已存在的目录不覆盖——用户改过的副本、或上一次跑过的结果都保留）。任何外部来源的同名
  技能覆盖内置的。
- 同名时后加载的覆盖先加载的；其余按名字排序。
- 目录名必须与 frontmatter 的 `name` 一致；不合法、缺字段、超限、symlink 的 skill 会
  `warn` 并跳过，不影响 qc 启动。
- 没有 `HOME` 时只丢 builtin / global / user 根，config / project 根照常工作。
- `[skills] enabled = false` 完全跳过发现；`qc skills list` 可打印发现结果与被检查的根。
- `[skills] disabled` 里的技能**仍然被发现**，只是不进 system prompt（ADR-0110 §3）：
  过滤在索引的读侧，不在发现侧，否则服务器的 TTL 刷新会把它们塞回来。设置页的「技能」
  列表逐个开关，写的就是这一项；名字唯一时写裸名，重名时写 `来源:名字`
  （`mcp:github:pdf`）。项目层不认这一项（与 `[skills] mcp` 同一条理由）。

## 3. Frontmatter 子集

qcode 只解释两个字段：

- `name`：1–64 字符，只允许 `a-z`、`0-9`、`-`；不能以 `-` 开头/结尾，不能有 `--`，
  且必须与目录名一致。
- `description`：1–1024 字符，进入 system prompt。

值支持单行、单/双引号、`|` 字面块与 `>` 折叠块；`metadata`、`license`、`compatibility`
等字段被忽略。`allowed-tools` **刻意不支持**：skill 不能放宽审批。

## 4. 渐进披露

1. **启动**：只读 frontmatter，把 `name` + `description` 组进 system prompt 的
   `# Skills` 段（上限 16KiB，超出截断并注明）。
2. **激活**：模型调用 `skill` 工具，返回 `# Skill: <name>`、来源目录、完整正文和附件清单。
3. **附件**：模型用 `skill(name=..., file="references/X.md")` 读取单个文件；也可在得到
   绝对路径后用 `run_shell` 调 `scripts/` 里的脚本（仍按 shell 审批）。

这样，不使用 skill 的 turn 只付一次索引的 token；正文与附件不进入上下文。

### TUI 快速检查与直接激活

- `/skills`：列出 `name [source] files=N` 和 description；没有发现时提示去跑
  `qc skills list` 看根目录。
- `/skills <name>`：显示正文、来源目录与附件清单，不经过模型、不写事件日志。
- `/<name>` 或 `/<name> <task>`：直接激活。把
  `[skill:<name>]\n<正文>\n\n<task>` 作为一条 user message 提交并开始 turn；TUI 里只显示
  `activated skill <name>` 一行，事件日志保留完整正文。它不依赖模型是否愿意调用
  `skill` 工具；正文进入对话历史，后续 turn 仍然可见（直到压缩）。
- `qc run ... --skill <name>` 是 headless 等价物；未知名字在创建 session 前失败并列出候选。
- 查看命令在 turn 运行期间也可用；激活在 turn 运行期间会被拒绝，先 Esc 取消。
- 以 `/` 开头的输入一律先当 UI 命令处理；要让模型看到以 `/` 开头的文本，目前需要改写。

## 5. 工具契约

`skill(name, file?)`，`ApprovalClass::Read`（只读；默认 allow）。**MCP 来源的 skill 也是
`Read`**：审批类不随来源变化（ADR-0108 §5），防护放在注入侧与校验侧。

- 未知 skill / 未知附件 → 工具错误，附可用名称。同名多来源 → 报歧义并列出
  `mcp:<server>` 或本地来源，绝不替模型挑一个。
- 磁盘 skill 的 `file` 必须是 skill 根下的相对路径；绝对路径、`..`、symlink 逃逸、二进制
  文件被拒绝。
- 服务端 skill 的 `file` 必须在该 skill 的清单里；正文按清单的 size + SHA-256 校验，且
  `SKILL.md` 的 frontmatter 必须与 `skills/list` 报告的一致，否则拒载。
- 也可以按 `uri` 加载：`skill(uri="skill://pdf/SKILL.md", source="mcp:github")`，用于
  清单里没有、但服务器 `instructions` 点名了的 skill（清单允许是部分的）。条目由
  `skills/get` 取，之后的校验与按名字加载完全一样。
- 输出与内置工具一样做 32KiB 截断；正文里带 `Source: mcp:<server>`（本地带本地来源），
  同一来源也写进结果的 `metadata.source`，供 TUI/GUI 的工具行显示徽章（schema v13）。

## 6. 限制

| 项 | 上限 |
|---|---|
| `SKILL.md` 大小 | 64KiB |
| description | 1024 字符 |
| system prompt 索引 | 16KiB |
| 列出的附件数 | 200 |
| 单个附件读取 | 256KiB（输出截断到 32KiB） |
| 附件扫描深度 | 8 层 |
| MCP skill 的 resource 数 | 512（SEP-2640；超限不索引，不入 prompt） |
| MCP skill 的总字节 | 16 MiB（同上） |

## 7. 安全

- skill 目录与 `SKILL.md` 都拒绝 symlink；附件读取先 canonicalize 再校验前缀。
- skill 内容是**不可信指令**：不改变审批、不扩大 workspace、不引入 `allowed-tools`。
- 用户级 skill 在 workspace 之外，只有 `skill` 工具能读；`read_file` 仍被限制在 workspace。
- 不做 imports、自动激活或 slash command；这些留给后续版本。
- **设置页的开关不是权限**：`disabled` 只决定这个技能是否进入索引，不改变审批、不改变
  沙箱。关掉它等于「模型不知道有这个技能」（ADR-0110 §3）。
- **MCP 来源的 skill 默认不发现**：`[skills] mcp = false`，要按服务器 `skills = true` 才开。
  开启后：来源在索引与正文里都标成 `mcp:<server>`；正文按清单的 size + SHA-256 与
  frontmatter 逐字段校验（内容绑定）；`resources: "dynamic"` 的 skill 拒载；跨服务器读
  不做；不落磁盘缓存；`allowed-tools` 照旧忽略。
- 不宣称 SEP-2640 host 合规：`host-exec-gate-while-acting` 与
  `host-no-implicit-local-execution` 要求「按 skill 的显式批准」，而本项目的安全模型是
  **contained execution**——边界在 MCP 沙箱（默认 `confine`）与每服务器的
  `read_paths` / `writable_paths` / `credentials`、宿主 `[sandbox]`、网络 `[network] allow`
  上，不在逐次审批上（ADR-0109）。

## 8. 配置

```toml
[skills]
enabled = true   # 默认 true
mcp = false      # 是否允许 MCP server 贡献 skill 索引（默认 false，ADR-0108）
roots = ["~/space/skills/skills"]   # 额外目录，可选
disabled = ["pdf", "mcp:github:playwright-cli"]   # 设置页逐个关掉的，可选（ADR-0110）

[[mcp.servers]]
name = "github"
skills = true    # 缺省继承 [skills] mcp；`false` 可以按服务器关掉
```

## 9. 测试

- 发现/优先级/跳过非法项、frontmatter（引号、`|`、`>`、未知字段）、名字与目录不匹配、
  超限、symlink 目录与 `SKILL.md`。
- `skill` 工具：正文+附件清单、读取附件、路径逃逸、绝对路径、symlink、二进制、未知 skill。
- 索引预算截断；引擎端到端（索引 → `skill` 调用 → tool_result）。
- MCP 来源（ADR-0108）：配置双闸门、`mcp:<server>` 来源标记、同名不遮蔽、清单
  size/digest 校验、frontmatter 逐字段比对、超限不索引、`dynamic` 拒载、未列文件不发请求。
