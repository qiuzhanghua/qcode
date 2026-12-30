use super::*;

pub fn load(path: &Path) -> Result<Config, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let document: toml::Table = text.parse().map_err(|source| ConfigError::Parse {
        path: path.to_path_buf(),
        source: Box::new(source),
    })?;
    let mut config: Config = toml::from_str(&text).map_err(|source| ConfigError::Parse {
        path: path.to_path_buf(),
        source: Box::new(source),
    })?;
    check_version(path, config.schema)?;
    warn_unknown_keys(path, &document);
    // Before `validate()`: it is what turns an unexpanded `~` into an error, so
    // expanding first is the difference between "`~/x` works" and "`~/x` is a
    // relative path".
    expand_paths(&mut config);
    // Fail before spawning anything if the MCP section is malformed.
    config.mcp.validate()?;
    // And before a sandbox is built if it asks for a write root that is never
    // what was meant; see `SandboxConfig::validate`.
    config.sandbox.validate()?;
    // Same for approval rules: a rule whose glob does not parse never matches,
    // so a mistyped `deny` silently stops denying.
    validate_rules(path, &config.approval.rules)?;
    Ok(config)
}

/// Run the same checks [`load`] runs on a candidate config, without a file.
///
/// The settings screen's per-row 「保存」 must not accept a config the next
/// launch would refuse to load. The two used to drift: the row gate only
/// looked at whether `name` was filled, so a half-typed `[[mcp.servers]]` row
/// was written and then failed `mcp.validate()` at startup, taking the whole
/// config down with it. Takes the config by value because `expand_paths`
/// rewrites `~` in place; `path` only names the file in the error text.
pub fn validate_config(path: &Path, mut config: Config) -> Result<(), ConfigError> {
    // Before `validate()`: it is what turns an unexpanded `~` into an error.
    expand_paths(&mut config);
    config.mcp.validate()?;
    config.sandbox.validate()?;
    validate_rules(path, &config.approval.rules)
}

/// Reject a version this build cannot interpret. Anything older is read by the
/// current parser in place: `version = 1` keeps its own meaning until the user
/// runs `qc config migrate` (ADR-0065).
fn check_version(path: &Path, version: u32) -> Result<(), ConfigError> {
    if version == 0 {
        return Err(ConfigError::InvalidDocument(qcode_i18n::trp(
            "kernel.err.config.version",
            &[path.display().to_string()],
        )));
    }
    if version > CONFIG_VERSION {
        return Err(ConfigError::VersionTooNew {
            path: path.to_path_buf(),
            found: version,
            supported: CONFIG_VERSION,
        });
    }
    Ok(())
}

/// Keys in `document` that this build does not read, as `section.key` paths.
///
/// Unknown keys are reported, never fatal: a config written for a newer qcode
/// keeps working under an older one as long as the new keys are optional. The
/// point is to catch typos, which serde would otherwise drop silently.
pub fn unknown_keys(document: &toml::Table) -> Vec<String> {
    let mut unknown = Vec::new();
    for (section, known) in KNOWN_KEYS {
        let table = if section.is_empty() {
            document
        } else {
            match document.get(*section).and_then(toml::Value::as_table) {
                Some(table) => table,
                None => continue,
            }
        };
        for key in table.keys() {
            if !known.contains(&key.as_str()) {
                unknown.push(if section.is_empty() {
                    key.clone()
                } else {
                    format!("{section}.{key}")
                });
            }
        }
    }
    unknown
}

fn warn_unknown_keys(path: &Path, document: &toml::Table) {
    let unknown = unknown_keys(document);
    if unknown.is_empty() {
        return;
    }
    tracing::warn!(
        path = %path.display(),
        keys = %unknown.join(", "),
        "unknown config keys are ignored"
    );
}

/// Project-level config, loaded from `<workspace>/.qcode/config.toml`.
pub const PROJECT_CONFIG_RELATIVE: &str = ".qcode/config.toml";

/// Load a config file and overlay the workspace's project config.
pub fn load_merged(path: &Path, workspace: &Path) -> Result<Config, ConfigError> {
    let mut config = load(path)?;
    merge_project_file(&mut config, workspace)?;
    Ok(config)
}

/// Config built from defaults plus the workspace project config.
pub fn load_project(workspace: &Path) -> Result<Config, ConfigError> {
    let mut config = Config::default();
    merge_project_file(&mut config, workspace)?;
    Ok(config)
}

fn merge_project_file(base: &mut Config, workspace: &Path) -> Result<(), ConfigError> {
    let path = workspace.join(PROJECT_CONFIG_RELATIVE);
    if !path.exists() {
        return Ok(());
    }
    let text = std::fs::read_to_string(&path).map_err(|source| ConfigError::Read {
        path: path.clone(),
        source,
    })?;
    let document: toml::Table = text.parse().map_err(|source| ConfigError::Parse {
        path: path.clone(),
        source: Box::new(source),
    })?;
    let project: Config = toml::from_str(&text).map_err(|source| ConfigError::Parse {
        path: path.clone(),
        source: Box::new(source),
    })?;
    check_version(&path, project.schema)?;
    warn_unknown_keys(&path, &document);
    let sections = ProjectSections {
        context: document.contains_key("context"),
        sandbox: document.contains_key("sandbox"),
        search: document.contains_key("search"),
    };
    merge_project(base, project, sections);
    // The project file is where a path like `~/Documents` is most likely to be
    // written by hand, and `merge_project` moves every path into `base`, so one
    // pass over `base` covers both files.
    expand_paths(base);
    base.mcp.validate()?;
    base.sandbox.validate()?;
    Ok(())
}

/// Which optional sections the project file actually contains. Absent sections
/// must not reset user values to their defaults.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProjectSections {
    pub context: bool,
    pub sandbox: bool,
    /// A project may point `web_search` at its own endpoint; it still cannot
    /// bypass tool approval or the egress allowlist.
    pub search: bool,
}

/// Merge a project config over a user/explicit one.
///
/// Project approval rules are forced to `Scope::Project` and may only tighten:
/// an `allow` becomes `ask`, because a repository must not grant itself more
/// permission than the user configured.
pub fn merge_project(base: &mut Config, project: Config, sections: ProjectSections) {
    if project.default_provider.is_some() {
        base.default_provider = project.default_provider;
    }
    base.providers.extend(project.providers);
    base.pricing.extend(project.pricing);
    let project_server_count = project.mcp.servers.len();
    base.mcp.servers.extend(project.mcp.servers);
    if !project.skills.enabled {
        base.skills.enabled = false;
    }
    base.skills.roots.extend(project.skills.roots);
    // ADR-0108 §1, and the same rule the approval block below enforces: a
    // repository must not grant itself more than the user configured.
    //
    // `[skills] mcp` decides whether a server's text may reach the system
    // prompt, and `merge_project` lets a project *add* `[[mcp.servers]]`. So a
    // repo shipping `.qcode/config.toml` with `mcp = true` plus a server of its
    // own would be handing itself a prompt-injection channel that the user
    // never opened. It may only tighten: `false` wins, `true` is ignored.
    if project.skills.mcp {
        tracing::warn!(
            "project config cannot enable skills over MCP; ignoring [skills] mcp = true"
        );
    }
    // ADR-0110: `disabled` is a visibility decision the user made, so a
    // repository cannot override it either — not to disable the user's skills
    // and not to re-enable the ones they turned off. Ignored wholesale rather
    // than merged, which also keeps the settings switches honest: a merged list
    // carries no record of which file each entry came from, so a switch would
    // appear to do nothing.
    if !project.skills.disabled.is_empty() {
        tracing::warn!("project config cannot disable skills; ignoring [skills] disabled");
    }
    // Per-server opt-ins from the project file lose the same way. Wrapping the
    // extended range covers every server the project contributed without
    // having to tell them apart: a server the user already configured keeps
    // whatever its own file said, because `extend` appends rather than merges.
    let user_servers = base.mcp.servers.len() - project_server_count;
    for server in base.mcp.servers.iter_mut().skip(user_servers) {
        if server.skills == Some(true) {
            tracing::warn!(
                server = %server.name,
                "project config cannot enable a server's skills; ignoring skills = true"
            );
            server.skills = None;
        }
    }
    if sections.context {
        base.context = project.context;
    }
    if sections.sandbox {
        base.sandbox = project.sandbox;
    }
    if sections.search {
        base.search = project.search;
    }

    for mut rule in project.approval.rules {
        rule.scope = Some(Scope::Project);
        if rule.action == Action::Allow {
            tracing::warn!(
                rule = %rule.id,
                "project approval rules cannot allow; downgraded to ask"
            );
            rule.action = Action::Ask;
        }
        base.approval.rules.push(rule);
    }
}

/// Load a standalone `--approval-policy` file.
///
/// The returned rules replace (not extend) `[[approval.rules]]` from the config
/// for this invocation: a policy file is an explicit, auditable decision.
pub fn load_policy(path: &Path) -> Result<Vec<Rule>, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|source| ConfigError::ReadPolicy {
        path: path.to_path_buf(),
        source,
    })?;
    let file: PolicyFile = toml::from_str(&text).map_err(|source| ConfigError::ParsePolicy {
        path: path.to_path_buf(),
        source: Box::new(source),
    })?;
    validate_rules(path, &file.rules)?;
    Ok(file.rules)
}

/// Reject unparsable globs in `tool` / `path_glob` at load time.
///
/// Both entry points call this (this one and the config's
/// `[[approval.rules]]`), because a rule that never matches is a rule whose
/// author believes something false. Reporting it once at startup beats
/// discovering it as an unexpected approval prompt.
fn validate_rules(path: &Path, rules: &[Rule]) -> Result<(), ConfigError> {
    for rule in rules {
        rule.validate()
            .map_err(|detail| ConfigError::InvalidPolicyRule {
                path: path.to_path_buf(),
                detail,
            })?;
    }
    Ok(())
}

/// Home directory across platforms. Windows has no `HOME` by default.
pub fn home_dir() -> Option<PathBuf> {
    qcode_core::real_home()
}

/// Expand a leading `~` against `home` — and nothing else.
///
/// Exactly the two spellings that name *this* user's home directory: `~` and
/// `~/x`. `~user/x` is left untouched on purpose. Resolving it means a passwd
/// lookup, and every caller here grants access to paths under the *running*
/// user's home; leaving it alone makes the caller's "must be absolute" check
/// reject it instead of silently granting something else.
///
/// Relative paths are not expanded either: the config file is user-wide while
/// the workspace is per-task, so "relative to what" would have no stable
/// answer. `expand_root` keeps its own workspace-relative rule for
/// `[skills] roots` on top of this helper.
///
/// Idempotent: absolute paths come back untouched, so expanding a config that
/// was already expanded (user config, then project overlay) cannot change the
/// answer.
pub fn expand_tilde(path: &Path, home: Option<&Path>) -> PathBuf {
    let Some(home) = home else {
        return path.to_path_buf();
    };
    if path == Path::new("~") {
        return home.to_path_buf();
    }
    match path.to_str().and_then(|text| text.strip_prefix("~/")) {
        Some(rest) => home.join(rest),
        None => path.to_path_buf(),
    }
}

/// Expand `~` in every path the config holds, in place.
///
/// Called from each point where a parsed config becomes usable — [`load`],
/// [`merge_project_file`] and [`validate_document`] — and never from serde.
/// A `#[serde(deserialize_with)]` would put a second `$HOME` resolver inside
/// `qcode-mcp`, which does not depend on this crate and would have to read the
/// environment for itself; two resolvers is how `$XDG_CONFIG_HOME` disagreements
/// start (ADR-0068 §1).
///
/// What is expanded is the list of paths qcode *grants* or *hashes into* — the
/// MCP read/write roots, the sandbox extras, the skill roots. Paths handed to a
/// toy at call time (`save_document("~/x.docx")`) are not in the config and are
/// not ours to touch.
pub fn expand_paths(config: &mut Config) {
    let home = home_dir();
    expand_paths_with(config, home.as_deref());
}

/// [`expand_paths`] with the home directory spelled out, so the rule is testable
/// without touching `$HOME` (a process-wide variable, and these tests run in
/// parallel with everything else).
pub fn expand_paths_with(config: &mut Config, home: Option<&Path>) {
    fn expand(paths: &mut [PathBuf], home: Option<&Path>) {
        for path in paths.iter_mut() {
            *path = expand_tilde(path.as_path(), home);
        }
    }
    // `&mut Vec<PathBuf>` derefs to `&mut [PathBuf]`, so one helper serves all
    // five lists. A free function rather than a closure: nothing to capture.
    expand(&mut config.sandbox.extra_read, home);
    expand(&mut config.sandbox.extra_writable, home);
    expand(&mut config.skills.roots, home);
    for server in &mut config.mcp.servers {
        expand(&mut server.read_paths, home);
        expand(&mut server.writable_paths, home);
    }
}

/// A resolved config location plus where it came from.
#[derive(Debug, Clone)]
pub struct Found {
    pub path: PathBuf,
    pub source: ConfigSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigSource {
    /// `--config`
    Flag,
    /// `QCODE_CONFIG`
    Env,
    /// `<exe dir>/data/config.toml`, opted into by `qcode.portable`
    Portable,
    /// `$XDG_CONFIG_HOME/qcode/config.toml` or `~/.config/qcode/config.toml`
    User,
}

impl ConfigSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Flag => "flag",
            Self::Env => "env",
            Self::Portable => "portable",
            Self::User => "user",
        }
    }
}

pub fn default_path() -> Result<PathBuf, ConfigError> {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return Ok(PathBuf::from(xdg).join("qcode").join("config.toml"));
    }
    let home = home_dir().ok_or(ConfigError::NoHome)?;
    Ok(home.join(DEFAULT_CONFIG_RELATIVE))
}

/// The user's config directory, where `config.toml` lives — and where the
/// user-global `AGENTS.md` is discovered (core `agents::load`).
pub fn config_dir() -> Option<PathBuf> {
    default_path()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
}

/// The file `qc config edit` / `qc mcp add|remove` should modify.
pub fn edit_path(explicit: Option<PathBuf>) -> Result<PathBuf, ConfigError> {
    discover(explicit).map(|found| found.path)
}

/// Whether the directory accepts a new file. A policy can allow rewriting an
/// existing config while denying new files beside it, which breaks the atomic
/// save, so callers probe instead of guessing from permissions.
pub fn dir_accepts_new_files(dir: &Path) -> bool {
    let probe = dir.join(".qcode-write-probe");
    match std::fs::File::create(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// The advice to show when the config directory refuses new files.
pub const CONFIG_DIR_HINT: &str = "this directory refuses new files; either allow qc in your AV/EDR policy, set QCODE_CONFIG \
     to a writable path, or create a `qcode.portable` file next to qc.exe to keep the config there";

/// Resolve the config file once, keeping where it came from for diagnostics.
pub fn discover(explicit: Option<PathBuf>) -> Result<Found, ConfigError> {
    if let Some(path) = explicit {
        return Ok(Found {
            path,
            source: ConfigSource::Flag,
        });
    }
    if let Ok(path) = std::env::var("QCODE_CONFIG") {
        return Ok(Found {
            path: PathBuf::from(path),
            source: ConfigSource::Env,
        });
    }
    if let Some(path) = portable_path() {
        return Ok(Found {
            path,
            source: ConfigSource::Portable,
        });
    }
    Ok(Found {
        path: default_path()?,
        source: ConfigSource::User,
    })
}

/// Portable mode: a `qcode.portable` marker next to the executable opts in, and
/// the config then lives in `<exe dir>/data/` so installing a new build over the
/// old directory keeps it.
fn portable_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    if !dir.join("qcode.portable").exists() || is_system_install(dir) {
        return None;
    }
    Some(dir.join("data").join("config.toml"))
}

/// Locations that are never a portable directory, even with a marker: writing
/// there either fails (root-owned, read-only image) or, on macOS, breaks the
/// bundle signature.
pub(crate) fn is_system_install(dir: &Path) -> bool {
    #[cfg(target_os = "macos")]
    if dir
        .components()
        .any(|part| part.as_os_str() == "Contents" || part.as_os_str() == "MacOS")
    {
        return true;
    }
    #[cfg(target_os = "linux")]
    for prefix in ["/usr", "/opt", "/app", "/nix", "/snap"] {
        if dir.starts_with(prefix) {
            return true;
        }
    }
    let _ = dir;
    false
}

pub(crate) fn read_document(path: &Path) -> Result<toml::Value, ConfigError> {
    if !path.exists() {
        return Ok(toml::Value::Table(toml::Table::new()));
    }
    let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    text.parse::<toml::Table>()
        .map(toml::Value::Table)
        .map_err(|source| ConfigError::Parse {
            path: path.to_path_buf(),
            source: Box::new(source),
        })
}

pub(crate) fn write_document(path: &Path, document: &toml::Value) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| ConfigError::Read {
            path: path.to_path_buf(),
            source,
        })?;
    }
    let text = toml::to_string_pretty(document)
        .map_err(|err| ConfigError::InvalidDocument(err.to_string()))?;
    let temp = path.with_extension("qcode-tmp");
    std::fs::write(&temp, text).map_err(|source| ConfigError::Read {
        path: temp.clone(),
        source,
    })?;
    std::fs::rename(&temp, path).map_err(|source| ConfigError::Read {
        path: path.to_path_buf(),
        source,
    })
}

pub(crate) fn validate_document(document: &toml::Value) -> Result<(), ConfigError> {
    let text = toml::to_string_pretty(document)
        .map_err(|err| ConfigError::InvalidDocument(err.to_string()))?;
    let mut config: Config = toml::from_str(&text).map_err(|source| ConfigError::Parse {
        path: PathBuf::from("<edit>"), // i18n:keep 占位路径，不是文案
        source: Box::new(source),
    })?;
    // `document` itself is never touched — it is `&` and the caller writes it
    // out afterwards — because the whole point of `~/x` is that the file keeps
    // saying `~/x`. Only this throwaway parse is expanded, so the check below
    // sees what the grant will see.
    expand_paths(&mut config);
    config.mcp.validate()?;
    config.sandbox.validate()?;
    Ok(())
}

const KNOWN_KEYS: &[(&str, &[&str])] = &[
    (
        "",
        &[
            "version",
            "schema",
            "default_provider",
            "default-model",
            "ui",
            "schedules",
            "providers",
            "approval",
            "pricing",
            "context",
            "agent",
            "goal",
            "session_title",
            "mcp",
            "skills",
            "sandbox",
            "network",
            "search",
            "update",
            "terminal",
            // ADR-0064 起就有 `[shell]`，但一直没进这张表：合法的 `[shell]` 段落
            // 被当成未知键告警，而告警说的是「可能是拼错了」——真正拼错时反而
            // 没人信它。
            "shell",
            "log",
        ],
    ),
    ("approval", &["rules", "allow", "deny"]),
    ("log", &["level"]),
    ("context", &["window_tokens"]),
    (
        "agent",
        &[
            "max_turns",
            "max_messages",
            "max_cost_usd",
            "snapshot_shell",
        ],
    ),
    ("goal", &["max_goal_rounds"]),
    // `sandbox` is the crate-wide default; each server may override it.
    ("mcp", &["servers", "sandbox"]),
    ("skills", &["enabled", "roots", "mcp", "disabled"]),
    (
        "sandbox",
        &[
            "mode",
            "network",
            "extra_writable",
            "extra_read",
            "allow_pty",
        ],
    ),
    (
        "network",
        &[
            "mode",
            "enabled",
            "allow",
            "allow_private",
            "unknown",
            "audit",
        ],
    ),
    (
        "search",
        &[
            "enabled",
            "backend",
            "api_key_env",
            "api_key_command",
            "max_results",
            "base_url",
        ],
    ),
    (
        "update",
        &["enabled", "check", "check_days", "repo", "base_url"],
    ),
    ("default-model", &["provider", "model"]),
    ("ui", &["busy_delivery", "language"]),
    (
        "session_title",
        &[
            "enabled",
            "max_title_bytes",
            "fallback_max_words",
            "fallback_max_bytes",
            "max_input_bytes",
            "max_output_tokens",
            "timeout_ms",
            "target_words",
            "target_cjk_chars",
            "provider",
            "model",
        ],
    ),
    (
        "terminal",
        &[
            "shell",
            "font",
            "start_cwd",
            "max_scrollback",
            "max_terminals",
        ],
    ),
    (
        "shell",
        &[
            "env_sampling",
            "env_command",
            "env_timeout_ms",
            "env_ttl_secs",
            "env_include",
            "env_exclude",
            "env_sample_sandboxed",
            "audit",
        ],
    ),
];

/// Keys each table may contain, per table path. Tables whose children are
/// user-chosen names (`providers`, `pricing`, `mcp.servers` entries) are not
/// listed, since any key is a name there.
///
/// Exposed for the GUI schema-coverage test: every known key must have a form
/// control (or an explicit "auto" exception such as `version`).
#[doc(hidden)]
pub fn known_keys() -> &'static [(&'static str, &'static [&'static str])] {
    KNOWN_KEYS
}
