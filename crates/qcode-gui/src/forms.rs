//! Schema for the Setup wizard and the Settings page.
//!
//! Every key in `qcode_kernel::config::known_keys()` must be represented here,
//! with `version` as the only automatic exception. The UI renders these specs;
//! the coverage test in `tests/schema.rs` fails when a new config key is added
//! without a control.

/// One page of the Setup wizard. Settings reuses the same pages without the
/// wizard navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Welcome,
    /// One model bar: default model + the provider routes table.
    Models,
    Agent,
    NetworkSandbox,
    Search,
    Mcp,
    Skills,
    ApprovalPricing,
    Appearance,
    Update,
    Review,
}

impl Page {
    pub const ALL: [Page; 11] = [
        Page::Welcome,
        Page::Models,
        Page::Agent,
        Page::NetworkSandbox,
        Page::Search,
        Page::Mcp,
        Page::Skills,
        Page::ApprovalPricing,
        Page::Appearance,
        Page::Update,
        Page::Review,
    ];

    /// 侧栏里的页面名（已翻译）。
    ///
    /// 这里原本硬编码 11 个英文名，中文界面下整条侧栏是英文，而中文那条门禁
    /// （只查汉字）对它完全沉默。译文 key 直接写成 `tr("…")` 的字面量：门禁 6
    /// 靠这些字面量才知道「这些 key 有人在用」，绕一层 `*_key()` 它就看不见了。
    pub fn title(self) -> std::borrow::Cow<'static, str> {
        use qcode_i18n::tr;
        match self {
            Self::Welcome => tr("gui.setup.page.welcome"),
            Self::Models => tr("gui.setup.page.models"),
            Self::Agent => tr("gui.setup.page.agent"),
            Self::NetworkSandbox => tr("gui.setup.page.network_sandbox"),
            Self::Search => tr("gui.setup.page.search"),
            Self::Mcp => tr("gui.setup.page.mcp"),
            Self::Skills => tr("gui.setup.page.skills"),
            Self::ApprovalPricing => tr("gui.setup.page.approval_pricing"),
            Self::Appearance => tr("gui.setup.page.appearance"),
            Self::Update => tr("gui.setup.page.update"),
            Self::Review => tr("gui.setup.page.review"),
        }
    }
}

/// How a scalar is edited. Tables add columns of the same kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    OptionalText,
    Integer,
    Float,
    Bool,
    Select(&'static [&'static str]),
    /// One item per line (paths, host patterns, argv).
    Lines,
}

#[derive(Debug, Clone, Copy)]
pub struct FieldSpec {
    pub path: &'static [&'static str],
    /// 输入框名字的**译文 key**（`gui.setup.spec.<path>.label`）。
    ///
    /// 这里原本放英文原文。中文界面下整张设置页的字段名与说明因此一直是英文，
    /// 而「禁止裸中文」那条门禁只查汉字，对它完全沉默（I18N.md §10.12）。
    pub label: &'static str,
    pub page: Page,
    pub kind: FieldKind,
    /// 一行说明的译文 key（`gui.setup.spec.<path>.help`）。
    pub help: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct ColumnSpec {
    pub key: &'static str,
    /// 列名的译文 key（`gui.setup.spec.<table>.col.<key>`）。
    pub label: &'static str,
    pub kind: FieldKind,
}

/// 计价表的「模型」列是选择器，不是输入框：价格表的 key 就是 provider 里的
/// 模型 id（`deepseek-v4.1-flash` 与 `deepseek-v4-1-flash` 是两条），用户看不到
/// 后台存的字符串，手填必然写出一行匹配不上的价格。选中值存在行的 `selects`
/// 里，读法与 `FieldKind::Select` 一致。
pub(crate) fn is_model_picker_column(table_key: &str, column_key: &str) -> bool {
    table_key == "pricing" && column_key == "model"
}

#[derive(Debug, Clone, Copy)]
pub struct TableSpec {
    pub path: &'static [&'static str],
    /// 表标题的译文 key（`gui.setup.spec.<table>.title`）。渲染时加粗。
    pub title: &'static str,
    /// 跟在标题后面的单位说明的译文 key（`gui.setup.spec.<table>.unit`），
    /// 渲染成不加粗的小字（「计价」后面那个「（美元 / 百万 token）」）。
    pub title_unit: Option<&'static str>,
    pub page: Page,
    pub columns: &'static [ColumnSpec],
    /// 表下那行说明的译文 key（`gui.setup.spec.<table>.help`），没有就是 `None`。
    ///
    /// 放在数据表里而不是让渲染处硬写 `tr("…pricing.help")`：门禁 8 是**从这张
    /// 表反查译文**的（`tests/spec_i18n.rs`），渲染处硬写的 key 它看不见，于是
    /// 译文被当成没人引用的孤儿。
    pub help: Option<&'static str>,
    /// 表格样式（表头 + 每行一条 + 行尾删除按钮），而不是每行一张竖排卡片。
    /// 审批与计价那两张表用表格：字段少、每行都是同一组列；`providers` /
    /// `mcp.servers` 列多且带编辑弹框，仍是一行一张卡片。
    pub grid: bool,
}

// Sandbox mode 按平台展示：每种系统只列出可用的沙箱方案，跨平台迁移配置时
// 其它平台的值仍可解析，但设置页下拉不再出现不可用的选项。
#[cfg(target_os = "windows")]
const SANDBOX_MODES: &[&str] = &["none", "windows-acl"];
#[cfg(target_os = "linux")]
const SANDBOX_MODES: &[&str] = &["none", "landlock", "bwrap"];
#[cfg(target_os = "macos")]
const SANDBOX_MODES: &[&str] = &["none", "sandbox-exec"];
#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
const SANDBOX_MODES: &[&str] = &["none"];
const NETWORK_MODES: &[&str] = &["off", "proxy", "strict", "open"];

/// Whether `[sandbox] network = "strict"` may be selected for a mode.
///
/// ADR-0104 §7: `strict` is implemented only for macOS `sandbox-exec`
/// (`sandbox::build` rejects `ProxyOnly` for every other backend), so the
/// settings page hides the option unless that backend is selected — a user
/// must not be able to pick a combination that fails at assembly.
pub fn network_strict_allowed(mode: &str) -> bool {
    mode == "sandbox-exec"
}
const UNKNOWN_HOSTS: &[&str] = &["ask", "deny", "allow"];
const SEARCH_BACKENDS: &[&str] = &["brave", "tavily", "searxng"];
const RULE_ACTIONS: &[&str] = &["allow", "ask", "deny"];
const RULE_SCOPES: &[&str] = &["session", "project", "user"];
/// `[mcp] sandbox`: the crate-wide default, overridable per server (ADR-0066).
/// `confine` is the default value, so it is what an untouched config means.
const MCP_SANDBOX_MODES: &[&str] = &["confine", "off"];
/// The same choice on one server's row, where "no override" is a real state:
/// the field is `Option`, and writing an explicit `confine` would freeze that
/// server out of a later `[mcp] sandbox = "off"` (ADR-0066 §1). A third entry
/// rather than a sentinel value, so the picker cannot produce a name the loader
/// rejects.
const MCP_SERVER_SANDBOX_MODES: &[&str] = &["inherit", "confine", "off"];
/// MCP 的传输方式选择：本地子进程（stdio）还是远程 Streamable HTTP。存的是
/// 这一格的选择，不是 config 字段——配置里传输由 `command` / `url` 哪个非空
/// 决定（`McpServerConfig::transport`）。
const MCP_SERVER_TRANSPORTS: &[&str] = &["stdio", "http"];
/// `Option<bool>` needs three states, so this is a picker rather than a Bool
/// column: `inherit` means "whatever `[skills] mcp` says", and a checkbox has
/// no way to express it (ADR-0108 §1, §6).
const MCP_SERVER_SKILLS_MODES: &[&str] = &["inherit", "on", "off"];
/// `[terminal] shell` 的候选是「本机装了哪些 shell」，静态表给不出来：真正的
/// 列表由 `terminal_shell_options` 在渲染时算。空表只是占位——`FIELDS` 里
/// 只有这一处 Select 的选项是动态的，渲染处按 path 认它。
const TERMINAL_SHELLS: &[&str] = &[];

/// 一个下拉项：写进配置的 `value`、显示给用户的 `label`，以及只在悬停时才
/// 出现的 `hint`。`[terminal] shell` 用它做到「选项只写 shell 名字，路径藏在
/// 悬停提示里」——一条 `/usr/local/bin/zsh` 摆在选项上比名字长得多，也挤着
/// 旁边那几项。
pub struct SelectOption {
    pub value: String,
    pub label: String,
    pub hint: Option<String>,
}

/// 某个 Select 字段此刻的候选。
///
/// 静态表的直接展开成同名项；`[terminal] shell` 的候选是「本机装了哪些
/// shell」，只能运行时算。
pub fn select_options(field: &FieldSpec, configured: &str) -> Vec<SelectOption> {
    if field.path == ["terminal", "shell"] {
        return terminal_shell_options(configured);
    }
    match field.kind {
        FieldKind::Select(options) => options
            .iter()
            .map(|option| SelectOption {
                value: option.to_string(),
                label: option.to_string(),
                hint: None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// `[terminal] shell` 的候选：「自动探测」+ 本机**确实存在**的常见 shell。
///
/// `value` 是写进配置的字符串：空串（自动探测，对应 `TerminalConfig::shell`
/// 的「留空 = 探测」）、shell 名字（`zsh`、`pwsh`），或者用户原来手写的那个
/// 字符串。`hint` 是这个名字此刻解析到的绝对路径——只列解析得到的，因为把一
/// 个没装的 shell 摆进列表，选中后 `detect_with` 会退回探测，看起来像设置没
/// 生效。`configured` 非空且不在候选里时也追加进去，否则用户手写的路径进一
/// 次这一页就被悄悄改掉。
pub fn terminal_shell_options(configured: &str) -> Vec<SelectOption> {
    use qcode_terminal::shell::{Probe, System};

    /// `/usr/local/bin/zsh` → `zsh`，`pwsh.exe` → `pwsh`。
    fn name_of(path: &str) -> String {
        std::path::Path::new(path)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or(path)
            .to_string()
    }

    let probe = System;
    let detected = qcode_terminal::shell::detect_with(&probe, None).program;
    let mut options = vec![SelectOption {
        value: String::new(),
        label: qcode_i18n::tr("gui.setup.terminal.shell_auto").into_owned(),
        hint: Some(qcode_i18n::trp(
            "gui.setup.terminal.shell_auto_path",
            &[detected.display().to_string().as_str()],
        )),
    }];
    for name in ["zsh", "bash", "fish", "sh", "pwsh", "powershell", "cmd"] {
        let Some(program) = probe.resolve(name) else {
            continue;
        };
        options.push(SelectOption {
            value: name.to_string(),
            label: name.to_string(),
            hint: Some(program.display().to_string()),
        });
    }
    let configured = configured.trim();
    if !configured.is_empty() && !options.iter().any(|known| known.value == configured) {
        let resolved = probe.resolve(configured);
        options.push(SelectOption {
            value: configured.to_string(),
            label: name_of(configured),
            hint: Some(
                resolved
                    .as_deref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| configured.to_string()),
            ),
        });
    }
    options
}

pub const FIELDS: &[FieldSpec] = &[
    FieldSpec {
        path: &["context", "window_tokens"],
        label: "gui.setup.spec.context.window_tokens.label",
        page: Page::Agent,
        kind: FieldKind::Integer,
        help: "gui.setup.spec.context.window_tokens.help",
    },
    FieldSpec {
        path: &["agent", "max_turns"],
        label: "gui.setup.spec.agent.max_turns.label",
        page: Page::Agent,
        kind: FieldKind::Integer,
        help: "gui.setup.spec.agent.max_turns.help",
    },
    FieldSpec {
        path: &["agent", "max_messages"],
        label: "gui.setup.spec.agent.max_messages.label",
        page: Page::Agent,
        kind: FieldKind::Integer,
        help: "gui.setup.spec.agent.max_messages.help",
    },
    FieldSpec {
        path: &["agent", "max_cost_usd"],
        label: "gui.setup.spec.agent.max_cost_usd.label",
        page: Page::Agent,
        kind: FieldKind::Float,
        help: "gui.setup.spec.agent.max_cost_usd.help",
    },
    FieldSpec {
        path: &["goal", "max_goal_rounds"],
        label: "gui.setup.spec.goal.max_goal_rounds.label",
        page: Page::Agent,
        kind: FieldKind::Integer,
        help: "gui.setup.spec.goal.max_goal_rounds.help",
    },
    FieldSpec {
        path: &["session_title", "enabled"],
        label: "gui.setup.spec.session_title.enabled.label",
        page: Page::Agent,
        kind: FieldKind::Bool,
        help: "gui.setup.spec.session_title.enabled.help",
    },
    FieldSpec {
        path: &["session_title", "max_title_bytes"],
        label: "gui.setup.spec.session_title.max_title_bytes.label",
        page: Page::Agent,
        kind: FieldKind::Integer,
        help: "gui.setup.spec.session_title.max_title_bytes.help",
    },
    // 会话标题组只留两个开关：`enabled`（总闸）与 `max_title_bytes`（硬字节
    // 上限）。其余 9 项（fallback_max_words / fallback_max_bytes /
    // max_input_bytes / max_output_tokens / timeout_ms / target_words /
    // target_cjk_chars / provider / model）不再展示：界面走内置默认值。键仍
    // 留在 `known_keys()` 里（老配置不告警、手改文件仍生效），schema 测试的
    // `auto_managed` 例外表登记了它们，与 `[network] mode/enabled` 同待遇。
    //
    // 界面语言放在 `FIELDS`（config.toml）而不是 `GUI_FIELDS`（gui.json）：CLI
    // 与 daemon 也要读它，gui.json 它们看不见。按用户要求在「外观」页**首位**
    // 展示——与 SETTINGS-UI-V2.md §4.2 的原始拆分不同（该页现在不限于
    // gui.json 字段）；保存仍走 config.toml 的 `apply_scalar` 路径。
    FieldSpec {
        path: &["ui", "language"],
        label: "gui.setup.spec.ui.language.label",
        page: Page::Appearance,
        kind: FieldKind::Select(&["auto", "zh-CN", "en"]),
        help: "gui.setup.spec.ui.language.help",
    },
    FieldSpec {
        path: &["terminal", "shell"],
        label: "gui.setup.spec.terminal.shell.label",
        page: Page::Appearance,
        // 候选是「本机装了哪些 shell」，见 `terminal_shell_options`。
        kind: FieldKind::Select(TERMINAL_SHELLS),
        help: "gui.setup.spec.terminal.shell.help",
    },
    FieldSpec {
        path: &["terminal", "start_cwd"],
        label: "gui.setup.spec.terminal.start_cwd.label",
        page: Page::Appearance,
        kind: FieldKind::Text,
        help: "gui.setup.spec.terminal.start_cwd.help",
    },
    FieldSpec {
        path: &["terminal", "font"],
        label: "gui.setup.spec.terminal.font.label",
        page: Page::Appearance,
        kind: FieldKind::Text,
        help: "gui.setup.spec.terminal.font.help",
    },
    FieldSpec {
        path: &["terminal", "max_scrollback"],
        label: "gui.setup.spec.terminal.max_scrollback.label",
        page: Page::Appearance,
        kind: FieldKind::Integer,
        help: "gui.setup.spec.terminal.max_scrollback.help",
    },
    FieldSpec {
        path: &["terminal", "max_terminals"],
        label: "gui.setup.spec.terminal.max_terminals.label",
        page: Page::Appearance,
        kind: FieldKind::Integer,
        help: "gui.setup.spec.terminal.max_terminals.help",
    },
    FieldSpec {
        path: &["shell", "env_sampling"],
        label: "gui.setup.spec.shell.env_sampling.label",
        page: Page::Appearance,
        kind: FieldKind::Select(&["auto", "off"]),
        help: "gui.setup.spec.shell.env_sampling.help",
    },
    FieldSpec {
        path: &["shell", "env_command"],
        label: "gui.setup.spec.shell.env_command.label",
        page: Page::Appearance,
        kind: FieldKind::Text,
        help: "gui.setup.spec.shell.env_command.help",
    },
    FieldSpec {
        path: &["shell", "env_timeout_ms"],
        label: "gui.setup.spec.shell.env_timeout_ms.label",
        page: Page::Appearance,
        kind: FieldKind::Integer,
        help: "gui.setup.spec.shell.env_timeout_ms.help",
    },
    FieldSpec {
        path: &["shell", "env_ttl_secs"],
        label: "gui.setup.spec.shell.env_ttl_secs.label",
        page: Page::Appearance,
        kind: FieldKind::Integer,
        help: "gui.setup.spec.shell.env_ttl_secs.help",
    },
    FieldSpec {
        path: &["shell", "env_include"],
        label: "gui.setup.spec.shell.env_include.label",
        page: Page::Appearance,
        kind: FieldKind::Lines,
        help: "gui.setup.spec.shell.env_include.help",
    },
    FieldSpec {
        path: &["shell", "env_exclude"],
        label: "gui.setup.spec.shell.env_exclude.label",
        page: Page::Appearance,
        kind: FieldKind::Lines,
        help: "gui.setup.spec.shell.env_exclude.help",
    },
    FieldSpec {
        path: &["shell", "env_sample_sandboxed"],
        label: "gui.setup.spec.shell.env_sample_sandboxed.label",
        page: Page::Appearance,
        kind: FieldKind::Bool,
        help: "gui.setup.spec.shell.env_sample_sandboxed.help",
    },
    FieldSpec {
        path: &["shell", "audit"],
        label: "gui.setup.spec.shell.audit.label",
        page: Page::Appearance,
        kind: FieldKind::Select(&["names", "off"]),
        help: "gui.setup.spec.shell.audit.help",
    },
    FieldSpec {
        path: &["ui", "busy_delivery"],
        label: "gui.setup.spec.ui.busy_delivery.label",
        page: Page::Agent,
        kind: FieldKind::Select(&["queue", "steer"]),
        help: "gui.setup.spec.ui.busy_delivery.help",
    },
    FieldSpec {
        path: &["agent", "snapshot_shell"],
        label: "gui.setup.spec.agent.snapshot_shell.label",
        page: Page::Agent,
        kind: FieldKind::Bool,
        help: "gui.setup.spec.agent.snapshot_shell.help",
    },
    FieldSpec {
        path: &["sandbox", "mode"],
        label: "gui.setup.spec.sandbox.mode.label",
        page: Page::NetworkSandbox,
        kind: FieldKind::Select(SANDBOX_MODES),
        help: "gui.setup.spec.sandbox.mode.help",
    },
    FieldSpec {
        path: &["sandbox", "network"],
        label: "gui.setup.spec.sandbox.network.label",
        page: Page::NetworkSandbox,
        kind: FieldKind::Select(NETWORK_MODES),
        help: "gui.setup.spec.sandbox.network.help",
    },
    FieldSpec {
        path: &["approval", "allow"],
        label: "gui.setup.spec.approval.allow.label",
        page: Page::NetworkSandbox,
        kind: FieldKind::Lines,
        help: "gui.setup.spec.approval.allow.help",
    },
    FieldSpec {
        path: &["approval", "deny"],
        label: "gui.setup.spec.approval.deny.label",
        page: Page::NetworkSandbox,
        kind: FieldKind::Lines,
        help: "gui.setup.spec.approval.deny.help",
    },
    FieldSpec {
        path: &["sandbox", "extra_writable"],
        label: "gui.setup.spec.sandbox.extra_writable.label",
        page: Page::NetworkSandbox,
        kind: FieldKind::Lines,
        help: "gui.setup.spec.sandbox.extra_writable.help",
    },
    FieldSpec {
        path: &["sandbox", "extra_read"],
        label: "gui.setup.spec.sandbox.extra_read.label",
        page: Page::NetworkSandbox,
        kind: FieldKind::Lines,
        help: "gui.setup.spec.sandbox.extra_read.help",
    },
    FieldSpec {
        path: &["sandbox", "allow_pty"],
        label: "gui.setup.spec.sandbox.allow_pty.label",
        page: Page::NetworkSandbox,
        kind: FieldKind::Bool,
        help: "gui.setup.spec.sandbox.allow_pty.help",
    },
    FieldSpec {
        path: &["network", "allow"],
        label: "gui.setup.spec.network.allow.label",
        page: Page::NetworkSandbox,
        kind: FieldKind::Lines,
        help: "gui.setup.spec.network.allow.help",
    },
    FieldSpec {
        path: &["network", "allow_private"],
        label: "gui.setup.spec.network.allow_private.label",
        page: Page::NetworkSandbox,
        kind: FieldKind::Bool,
        help: "gui.setup.spec.network.allow_private.help",
    },
    FieldSpec {
        path: &["network", "unknown"],
        label: "gui.setup.spec.network.unknown.label",
        page: Page::NetworkSandbox,
        kind: FieldKind::Select(UNKNOWN_HOSTS),
        help: "gui.setup.spec.network.unknown.help",
    },
    FieldSpec {
        path: &["network", "audit"],
        label: "gui.setup.spec.network.audit.label",
        page: Page::NetworkSandbox,
        kind: FieldKind::Bool,
        help: "gui.setup.spec.network.audit.help",
    },
    FieldSpec {
        path: &["search", "enabled"],
        label: "gui.setup.spec.search.enabled.label",
        page: Page::Search,
        kind: FieldKind::Bool,
        help: "gui.setup.spec.search.enabled.help",
    },
    FieldSpec {
        path: &["search", "backend"],
        label: "gui.setup.spec.search.backend.label",
        page: Page::Search,
        kind: FieldKind::Select(SEARCH_BACKENDS),
        help: "gui.setup.spec.search.backend.help",
    },
    FieldSpec {
        path: &["search", "api_key_env"],
        label: "gui.setup.spec.search.api_key_env.label",
        page: Page::Search,
        kind: FieldKind::Text,
        help: "gui.setup.spec.search.api_key_env.help",
    },
    FieldSpec {
        path: &["search", "api_key_command"],
        label: "gui.setup.spec.search.api_key_command.label",
        page: Page::Search,
        kind: FieldKind::Lines,
        help: "gui.setup.spec.search.api_key_command.help",
    },
    FieldSpec {
        path: &["search", "max_results"],
        label: "gui.setup.spec.search.max_results.label",
        page: Page::Search,
        kind: FieldKind::Integer,
        help: "gui.setup.spec.search.max_results.help",
    },
    FieldSpec {
        path: &["search", "base_url"],
        label: "gui.setup.spec.search.base_url.label",
        page: Page::Search,
        kind: FieldKind::OptionalText,
        help: "gui.setup.spec.search.base_url.help",
    },
    FieldSpec {
        path: &["skills", "enabled"],
        label: "gui.setup.spec.skills.enabled.label",
        page: Page::Skills,
        kind: FieldKind::Bool,
        help: "gui.setup.spec.skills.enabled.help",
    },
    FieldSpec {
        path: &["skills", "roots"],
        label: "gui.setup.spec.skills.roots.label",
        page: Page::Skills,
        kind: FieldKind::Lines,
        help: "gui.setup.spec.skills.roots.help",
    },
    FieldSpec {
        path: &["skills", "mcp"],
        label: "gui.setup.spec.skills.mcp.label",
        page: Page::Skills,
        kind: FieldKind::Bool,
        help: "gui.setup.spec.skills.mcp.help",
    },
    FieldSpec {
        path: &["update", "enabled"],
        label: "gui.setup.spec.update.enabled.label",
        page: Page::Update,
        kind: FieldKind::Bool,
        help: "gui.setup.spec.update.enabled.help",
    },
    FieldSpec {
        path: &["update", "check"],
        label: "gui.setup.spec.update.check.label",
        page: Page::Update,
        kind: FieldKind::Bool,
        help: "gui.setup.spec.update.check.help",
    },
    FieldSpec {
        path: &["update", "check_days"],
        label: "gui.setup.spec.update.check_days.label",
        page: Page::Update,
        kind: FieldKind::Integer,
        help: "gui.setup.spec.update.check_days.help",
    },
    FieldSpec {
        path: &["update", "repo"],
        label: "gui.setup.spec.update.repo.label",
        page: Page::Update,
        kind: FieldKind::Text,
        help: "gui.setup.spec.update.repo.help",
    },
    FieldSpec {
        path: &["update", "base_url"],
        label: "gui.setup.spec.update.base_url.label",
        page: Page::Update,
        kind: FieldKind::OptionalText,
        help: "gui.setup.spec.update.base_url.help",
    },
    FieldSpec {
        path: &["log", "level"],
        label: "gui.setup.spec.log.level.label",
        page: Page::Appearance,
        kind: FieldKind::Text,
        help: "gui.setup.spec.log.level.help",
    },
    FieldSpec {
        path: &["mcp", "sandbox"],
        label: "gui.setup.spec.mcp.sandbox.label",
        page: Page::Mcp,
        kind: FieldKind::Select(MCP_SANDBOX_MODES),
        help: "gui.setup.spec.mcp.sandbox.help",
    },
];

pub const TABLES: &[TableSpec] = &[
    TableSpec {
        path: &["providers"],
        title: "gui.setup.spec.providers.title",
        title_unit: None,
        page: Page::Models,
        help: None,
        grid: false,
        columns: &[
            ColumnSpec {
                key: "name",
                label: "gui.setup.spec.providers.col.name",
                kind: FieldKind::Text,
            },
            ColumnSpec {
                key: "base_url",
                label: "gui.setup.spec.providers.col.base_url",
                kind: FieldKind::Text,
            },
            ColumnSpec {
                key: "protocol",
                label: "gui.setup.spec.providers.col.protocol",
                kind: FieldKind::Select(&["openai", "anthropic"]),
            },
            ColumnSpec {
                key: "api_key_env",
                label: "gui.setup.spec.providers.col.api_key_env",
                kind: FieldKind::OptionalText,
            },
            ColumnSpec {
                key: "images",
                label: "gui.setup.spec.providers.col.images",
                kind: FieldKind::Bool,
            },
            ColumnSpec {
                key: "api_key_command",
                label: "gui.setup.spec.providers.col.api_key_command",
                kind: FieldKind::Lines,
            },
            ColumnSpec {
                key: "default_model",
                label: "gui.setup.spec.providers.col.default_model",
                kind: FieldKind::OptionalText,
            },
            ColumnSpec {
                key: "extra_body",
                label: "gui.setup.spec.providers.col.extra_body",
                kind: FieldKind::Lines,
            },
            ColumnSpec {
                key: "stream_usage",
                label: "gui.setup.spec.providers.col.stream_usage",
                kind: FieldKind::Bool,
            },
        ],
    },
    TableSpec {
        path: &["pricing"],
        title: "gui.setup.spec.pricing.title",
        title_unit: Some("gui.setup.spec.pricing.unit"),
        page: Page::ApprovalPricing,
        help: Some("gui.setup.spec.pricing.help"),
        grid: true,
        columns: &[
            ColumnSpec {
                key: "model",
                label: "gui.setup.spec.pricing.col.model",
                kind: FieldKind::Text,
            },
            ColumnSpec {
                key: "input_usd_per_mtok",
                label: "gui.setup.spec.pricing.col.input_usd_per_mtok",
                kind: FieldKind::Float,
            },
            ColumnSpec {
                key: "output_usd_per_mtok",
                label: "gui.setup.spec.pricing.col.output_usd_per_mtok",
                kind: FieldKind::Float,
            },
            ColumnSpec {
                key: "cache_read_usd_per_mtok",
                label: "gui.setup.spec.pricing.col.cache_read_usd_per_mtok",
                kind: FieldKind::Float,
            },
            ColumnSpec {
                key: "cache_write_usd_per_mtok",
                label: "gui.setup.spec.pricing.col.cache_write_usd_per_mtok",
                kind: FieldKind::Float,
            },
        ],
    },
    TableSpec {
        path: &["approval", "rules"],
        title: "gui.setup.spec.approval.rules.title",
        title_unit: None,
        page: Page::ApprovalPricing,
        help: None,
        grid: true,
        // 没有 ID 列：规则 ID 由表内自动生成（见 `setup/tables.rs` 的
        // `next_rule_id`），用户不该给它起名——它只出现在裁决理由与日志里。
        columns: &[
            ColumnSpec {
                key: "tool",
                label: "gui.setup.spec.approval.rules.col.tool",
                kind: FieldKind::OptionalText,
            },
            ColumnSpec {
                key: "command_prefix",
                label: "gui.setup.spec.approval.rules.col.command_prefix",
                kind: FieldKind::OptionalText,
            },
            ColumnSpec {
                key: "path_glob",
                label: "gui.setup.spec.approval.rules.col.path_glob",
                kind: FieldKind::OptionalText,
            },
            ColumnSpec {
                key: "action",
                label: "gui.setup.spec.approval.rules.col.action",
                kind: FieldKind::Select(RULE_ACTIONS),
            },
            ColumnSpec {
                key: "scope",
                label: "gui.setup.spec.approval.rules.col.scope",
                kind: FieldKind::Select(RULE_SCOPES),
            },
        ],
    },
    TableSpec {
        path: &["mcp", "servers"],
        title: "gui.setup.spec.mcp.servers.title",
        title_unit: None,
        page: Page::Mcp,
        help: None,
        grid: false,
        columns: &[
            ColumnSpec {
                key: "name",
                label: "gui.setup.spec.mcp.servers.col.name",
                kind: FieldKind::Text,
            },
            // 传输方式：本地 stdio 还是远程 Streamable HTTP。这一列不是 config
            // 字段（配置里传输由 `command` / `url` 哪个非空决定），它只决定弹窗
            // 显示哪一组字段、以及 `mcp_server_from_cells` 写哪一组（ADR-0067 §1）。
            ColumnSpec {
                key: "transport",
                label: "gui.setup.spec.mcp.servers.col.transport",
                kind: FieldKind::Select(MCP_SERVER_TRANSPORTS),
            },
            ColumnSpec {
                key: "command",
                label: "gui.setup.spec.mcp.servers.col.command",
                kind: FieldKind::Text,
            },
            ColumnSpec {
                key: "url",
                label: "gui.setup.spec.mcp.servers.col.url",
                kind: FieldKind::Text,
            },
            ColumnSpec {
                key: "args",
                label: "gui.setup.spec.mcp.servers.col.args",
                kind: FieldKind::Lines,
            },
            ColumnSpec {
                key: "env",
                label: "gui.setup.spec.mcp.servers.col.env",
                kind: FieldKind::Lines,
            },
            // 远程（Streamable HTTP）才有的两格：令牌的环境变量名，和额外的请求
            // 头。ADR-0067 §6 定了 token 不进配置文件，所以这里填的是变量名。
            ColumnSpec {
                key: "bearer_token_env_var",
                label: "gui.setup.spec.mcp.servers.col.bearer_token_env_var",
                kind: FieldKind::Text,
            },
            ColumnSpec {
                key: "headers",
                label: "gui.setup.spec.mcp.servers.col.headers",
                kind: FieldKind::Lines,
            },
            ColumnSpec {
                key: "enabled",
                label: "gui.setup.spec.mcp.servers.col.enabled",
                kind: FieldKind::Bool,
            },
            ColumnSpec {
                key: "timeout_secs",
                label: "gui.setup.spec.mcp.servers.col.timeout_secs",
                kind: FieldKind::Integer,
            },
            // ADR-0066 §1: the grant set, editable here so the settings screen
            // is not a lossy round trip. Before these columns existed the grid
            // preserved the four fields by copying them from the file on save
            // — invisible, and unusable for "give this server its project
            // directory".
            ColumnSpec {
                key: "read_paths",
                label: "gui.setup.spec.mcp.servers.col.read_paths",
                kind: FieldKind::Lines,
            },
            ColumnSpec {
                key: "writable_paths",
                label: "gui.setup.spec.mcp.servers.col.writable_paths",
                kind: FieldKind::Lines,
            },
            ColumnSpec {
                key: "credentials",
                label: "gui.setup.spec.mcp.servers.col.credentials",
                kind: FieldKind::Lines,
            },
            ColumnSpec {
                key: "sandbox",
                label: "gui.setup.spec.mcp.servers.col.sandbox",
                kind: FieldKind::Select(MCP_SERVER_SANDBOX_MODES),
            },
            ColumnSpec {
                key: "skills",
                label: "gui.setup.spec.mcp.servers.col.skills",
                kind: FieldKind::Select(MCP_SERVER_SKILLS_MODES),
            },
        ],
    },
];

/// MCP 的某一列在当前传输下该不该显示。
///
/// `command` / `args` / `env` / 授权那几格只属于本地 stdio；`url` /
/// `bearer_token_env_var` / `headers` 只属于远程 HTTP（`check_transport` 对两者
/// 的互斥是硬校验，界面把它们摆在一起只会让人填完再被退回）。名称、传输本身、
/// 启用、超时、技能两种都有。
pub(crate) fn mcp_column_visible(key: &str, http: bool) -> bool {
    match key {
        "command" | "args" | "env" | "read_paths" | "writable_paths" | "credentials"
        | "sandbox" => !http,
        "url" | "bearer_token_env_var" | "headers" => http,
        _ => true,
    }
}

/// GUI-only preferences live in `gui.json`, not `config.toml`.
pub const GUI_FIELDS: &[FieldSpec] = &[
    FieldSpec {
        path: &["gui", "theme"],
        label: "gui.setup.spec.gui.theme.label",
        page: Page::Appearance,
        kind: FieldKind::Select(&["system", "light", "dark"]),
        help: "gui.setup.spec.gui.theme.help",
    },
    FieldSpec {
        path: &["gui", "font_size"],
        label: "gui.setup.spec.gui.font_size.label",
        page: Page::Appearance,
        kind: FieldKind::Integer,
        help: "gui.setup.spec.gui.font_size.help",
    },
    FieldSpec {
        path: &["gui", "code_font"],
        label: "gui.setup.spec.gui.code_font.label",
        page: Page::Appearance,
        kind: FieldKind::Text,
        help: "gui.setup.spec.gui.code_font.help",
    },
    FieldSpec {
        path: &["gui", "density"],
        label: "gui.setup.spec.gui.density.label",
        page: Page::Appearance,
        kind: FieldKind::Select(&["comfortable", "compact"]),
        help: "gui.setup.spec.gui.density.help",
    },
    FieldSpec {
        path: &["gui", "send_mode"],
        label: "gui.setup.spec.gui.send_mode.label",
        page: Page::Appearance,
        kind: FieldKind::Select(&["enter", "cmd_enter"]),
        help: "gui.setup.spec.gui.send_mode.help",
    },
];

pub fn fields_for(page: Page) -> impl Iterator<Item = &'static FieldSpec> {
    FIELDS.iter().filter(move |field| field.page == page)
}

/// `Network & Sandbox` 页「沙箱」组的字段，按渲染顺序排列。
///
/// 审批两条归在沙箱组：`mode = none` 时审批就是唯一边界（ADR-0065）。
pub const NETWORK_SANDBOX_SANDBOX_GROUP: &[&[&str]] = &[
    &["sandbox", "mode"],
    &["sandbox", "network"],
    &["sandbox", "extra_writable"],
    &["sandbox", "extra_read"],
    &["sandbox", "allow_pty"],
    &["approval", "allow"],
    &["approval", "deny"],
];

/// 「网络出口」组在当前沙箱网络模式下的**有效**字段。
///
/// 只有代理启动（`proxy` / `strict`）时白名单、私有网段、未知主机策略和审计
/// 才有执行者；`off` 由沙箱直接断网、`open` 直连裸网络，这四项都无从生效，
/// 于是返回空表，让页面用一行说明代替整组。
///
/// 旧写法 `[network] mode` / `enabled` 不在这里：兼容完全交给加载逻辑
/// （`Config::network_mode_with` 在 `[sandbox] network` 未写时回退推导），
/// 设置页只呈现权威键，保存时也不会改写这两个键。
pub fn network_egress_fields(mode: &str) -> Vec<&'static [&'static str]> {
    if matches!(mode, "proxy" | "strict") {
        vec![
            &["network", "allow"],
            &["network", "allow_private"],
            &["network", "unknown"],
            &["network", "audit"],
        ]
    } else {
        Vec::new()
    }
}

/// 按路径取字段定义（分组渲染时用；路径不存在返回 `None`）。
pub fn field_at(path: &[&str]) -> Option<&'static FieldSpec> {
    FIELDS.iter().find(|field| field.path == path)
}

pub fn tables_for(page: Page) -> impl Iterator<Item = &'static TableSpec> {
    TABLES.iter().filter(move |table| table.page == page)
}
