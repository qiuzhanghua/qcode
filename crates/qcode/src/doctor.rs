//! `qc doctor`: answer "why doesn't it run?" in one command.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use futures_util::StreamExt;
use qcode_core::Network;
use qcode_core::event::ContentBlock;
use qcode_core::provider::{CompletionRequest, Message, ProviderError, Role};
use qcode_mcp::McpServerConfig;
use qcode_tools::sandbox::{self, SandboxMode, SandboxNetwork};
use tokio_util::sync::CancellationToken;

use crate::config::{self, Config};

pub async fn run(
    data_dir: Option<PathBuf>,
    config_path: Option<PathBuf>,
    probe: bool,
) -> Result<bool, Box<dyn std::error::Error>> {
    let mut doctor = Doctor { failures: 0 };

    println!(
        "{}",
        qcode_i18n::trp("cli.doctor.banner", &[env!("CARGO_PKG_VERSION")])
    );
    println!();

    doctor.check_data_dir(&data_dir);
    let config = doctor.check_config(&config_path);
    doctor.check_search(&config);
    doctor.check_update(&config, &data_dir);
    doctor.check_provider(&config);
    doctor.check_connectivity(&config, &data_dir).await;
    doctor.check_toolchain();
    #[cfg(windows)]
    doctor.check_token();
    doctor.check_sandbox(&config);
    doctor.check_privilege_escalation(&config);
    doctor.check_mcp(&config, &data_dir);
    if probe {
        doctor.check_mcp_capabilities(&config, &data_dir).await;
    }
    doctor.ok(
        qcode_i18n::tr("cli.doctor.label.acp"),
        qcode_i18n::trp(
            "cli.doctor.detail.acp_ok",
            &[qcode_acp::PROTOCOL_VERSION.to_string().as_str()],
        ),
    );

    println!();
    if doctor.failures == 0 {
        println!("{}", qcode_i18n::tr("cli.doctor.all_passed"));
    } else {
        println!(
            "{}",
            qcode_i18n::trp("cli.doctor.failed", &[doctor.failures.to_string().as_str()])
        );
    }

    Ok(doctor.failures == 0)
}

struct Doctor {
    failures: usize,
}

/// Where to keep the key so it is not a plaintext file or registry value.
///
/// The hints are platform-specific because the mechanisms are: Keychain on
/// macOS, libsecret on Linux, the credential store on Windows. The API key
/// itself is never printed, only the command that would store it.
fn key_store_hint() -> Vec<String> {
    // 只翻前缀（`store it:` / `then:` / `avoid:`）；后面跟的是**要敲的命令**与
    // 配置片段，逐字保留——翻了就粘不进去。这也是这三句只能在这里拼、
    // 不能整句进译文表的原因。
    #[cfg(target_os = "macos")]
    {
        vec![
            format!(
                "{} security add-generic-password -a \"$USER\" -s qcode -w",
                qcode_i18n::tr("cli.doctor.detail.key_store_hint_store")
            ),
            format!(
                "{} api_key_command = [\"security\", \"find-generic-password\", \"-w\", \"-s\", \"qcode\", \"-a\", \"$USER\"]",
                qcode_i18n::tr("cli.doctor.detail.key_store_hint_then")
            ),
        ]
    }
    #[cfg(target_os = "linux")]
    {
        vec![
            format!(
                "{} secret-tool store --label qcode service qcode user deepseek",
                qcode_i18n::tr("cli.doctor.detail.key_store_hint_store")
            ),
            format!(
                "{} api_key_command = [\"secret-tool\", \"lookup\", \"service\", \"qcode\", \"user\", \"deepseek\"]",
                qcode_i18n::tr("cli.doctor.detail.key_store_hint_then")
            ),
        ]
    }
    #[cfg(target_os = "windows")]
    {
        vec![
            format!(
                "{} Settings > provider > key (CredWriteW, secret piped over stdin)",
                qcode_i18n::tr("cli.doctor.detail.key_store_hint_store")
            ),
            format!(
                "{} api_key_command = [\"powershell\", \"-NoProfile\", \"-Command\", \"...\"]",
                qcode_i18n::tr("cli.doctor.detail.key_store_hint_then")
            ),
            format!(
                "{} cmdkey /pass:<key>{}",
                qcode_i18n::tr("cli.doctor.detail.key_store_hint_avoid"),
                qcode_i18n::tr("cli.doctor.detail.key_store_avoid_reason")
            ),
        ]
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        Vec::new()
    }
}
impl Doctor {
    /// Prove the config directory accepts a new file: a policy can allow
    /// rewriting config.toml while denying new files beside it, which is exactly
    /// the failure the settings dialog hit.
    fn write_probe(&mut self, path: &Path) {
        let Some(dir) = path.parent() else {
            self.fail(
                qcode_i18n::tr("cli.doctor.label.config_writable"),
                qcode_i18n::tr("cli.doctor.detail.config_no_parent"),
            );
            return;
        };
        if config::dir_accepts_new_files(dir) {
            self.ok(
                qcode_i18n::tr("cli.doctor.label.config_writable"),
                dir.display().to_string(),
            );
        } else {
            self.fail(
                qcode_i18n::tr("cli.doctor.label.config_writable"),
                format!(
                    "{}: {}",
                    dir.display(),
                    // 日志里那份保持英文（ADR-0105 §4），用户可见的这份要翻。
                    // 改一处要改两处：`cli.doctor.detail.config_dir_hint`。
                    qcode_i18n::tr("cli.doctor.detail.config_dir_hint")
                ),
            );
        }
    }

    // 三个方法收的是**已经翻好的标签**（调用点写 `qcode_i18n::tr("cli.doctor.label.x")`），
    // 自己不查表：组合标签（`MCP 网络`）需要在调用点拼参数，帮不上忙。
    //
    // `[ok]` / `[warn]` / `[fail]` 这三个方括号标记保持英文：它们是行首的机器可读
    // 标记（`grep '^\[fail\]'` 是真实用法），与 `[tool]` / `[approval]` 同类
    // （I18N.md §10.15）。
    fn ok(&self, label: impl AsRef<str>, detail: impl AsRef<str>) {
        println!("[ok]   {}: {}", label.as_ref(), detail.as_ref());
    }

    fn warn(&self, label: impl AsRef<str>, detail: impl AsRef<str>) {
        println!("[warn] {}: {}", label.as_ref(), detail.as_ref());
    }

    fn fail(&mut self, label: impl AsRef<str>, detail: impl AsRef<str>) {
        self.failures += 1;
        println!("[fail] {}: {}", label.as_ref(), detail.as_ref());
    }

    fn check_data_dir(&mut self, explicit: &Option<PathBuf>) {
        let dir = qcode_kernel::resolve_data_dir(explicit.clone());
        let result = std::fs::create_dir_all(&dir).and_then(|()| {
            let probe = dir.join(".qcode-doctor-write");
            std::fs::write(&probe, b"ok")?;
            std::fs::remove_file(&probe)
        });

        match result {
            Ok(()) => self.ok(
                qcode_i18n::tr("cli.doctor.label.data_dir"),
                dir.display().to_string(),
            ),
            Err(err) => self.fail(
                qcode_i18n::tr("cli.doctor.label.data_dir"),
                format!("{}: {err}", dir.display()),
            ),
        }
    }

    fn check_config(&mut self, explicit: &Option<PathBuf>) -> Config {
        let explicit = explicit
            .clone()
            .or_else(|| std::env::var("QCODE_CONFIG").ok().map(PathBuf::from));

        let path = match &explicit {
            Some(path) => path.clone(),
            None => match config::default_path() {
                Ok(path) => path,
                Err(err) => {
                    self.fail(qcode_i18n::tr("cli.doctor.label.config"), err.to_string());
                    return Config::default();
                }
            },
        };

        if !path.exists() {
            if explicit.is_some() {
                self.fail(
                    qcode_i18n::tr("cli.doctor.label.config"),
                    qcode_i18n::trp(
                        "cli.doctor.detail.config_not_found",
                        &[path.display().to_string().as_str()],
                    ),
                );
            } else {
                self.warn(
                    qcode_i18n::tr("cli.doctor.label.config"),
                    qcode_i18n::trp(
                        "cli.doctor.detail.config_not_found_defaults",
                        &[path.display().to_string().as_str()],
                    ),
                );
            }
            return Config::default();
        }

        let workspace = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        match config::load_merged(&path, &workspace) {
            Ok(config) => {
                self.ok(
                    qcode_i18n::tr("cli.doctor.label.config"),
                    path.display().to_string(),
                );
                self.write_probe(&path);
                self.ok(
                    qcode_i18n::tr("cli.doctor.label.config_schema"),
                    qcode_i18n::trp(
                        "cli.doctor.detail.schema_version",
                        &[
                            config.schema.to_string().as_str(),
                            config::CONFIG_VERSION.to_string().as_str(),
                        ],
                    ),
                );
                if workspace.join(config::PROJECT_CONFIG_RELATIVE).exists() {
                    self.ok(
                        qcode_i18n::tr("cli.doctor.label.project_config"),
                        workspace
                            .join(config::PROJECT_CONFIG_RELATIVE)
                            .display()
                            .to_string(),
                    );
                }
                config
            }
            Err(err) => {
                self.fail(qcode_i18n::tr("cli.doctor.label.config"), err.to_string());
                Config::default()
            }
        }
    }

    fn check_search(&mut self, config: &Config) {
        if !config.search.enabled {
            self.ok(
                qcode_i18n::tr("cli.doctor.label.web_search"),
                qcode_i18n::tr("cli.doctor.detail.search_disabled"),
            );
            return;
        }
        let settings = config.search.settings(&|key| std::env::var(key).ok());
        if settings.is_usable() {
            self.ok(
                qcode_i18n::tr("cli.doctor.label.web_search"),
                qcode_i18n::trp(
                    "cli.doctor.detail.search_backend_ready",
                    &[settings.backend.name()],
                ),
            );
        } else if settings.backend == qcode_tools::web_search::SearchBackend::Searxng {
            self.warn(
                qcode_i18n::tr("cli.doctor.label.web_search"),
                qcode_i18n::tr("cli.doctor.detail.search_searxng_needs_url"),
            );
        } else {
            self.warn(
                qcode_i18n::tr("cli.doctor.label.web_search"),
                qcode_i18n::trp(
                    "cli.doctor.detail.search_needs_key",
                    &[config.search.key_env_name().unwrap_or_default().as_str()],
                ),
            );
        }
    }

    /// OAuth2 客户端密钥的存放方式。明文写在 config.toml 里仍受支持（向后
    /// 兼容），但值得提示一次：这个文件会被备份、被同步、被贴进聊天窗口。
    fn check_oauth2_secret(&mut self, resolved: &config::Resolved) {
        let Some(oauth2) = &resolved.oauth2 else {
            return;
        };
        if oauth2.secret_source() != config::SecretSource::Plaintext {
            return;
        }
        self.warn(
            qcode_i18n::tr("cli.doctor.label.oauth2_secret"),
            qcode_i18n::tr("cli.doctor.detail.oauth2_secret_plaintext"),
        );
    }

    fn check_provider(&mut self, config: &Config) {
        match config::resolve(config, &config::Overrides::default(), &|key| {
            std::env::var(key).ok()
        }) {
            Ok(resolved) => {
                self.ok(qcode_i18n::tr("cli.doctor.label.provider"), &resolved.name);
                self.ok(qcode_i18n::tr("cli.doctor.label.model"), &resolved.model);
                if let Some(base_url) = &resolved.base_url {
                    self.ok(qcode_i18n::tr("cli.doctor.label.base_url"), base_url);
                }
                if resolved.is_mock {
                    self.warn(
                        qcode_i18n::tr("cli.doctor.label.credentials"),
                        qcode_i18n::tr("cli.doctor.detail.creds_mock"),
                    );
                } else if resolved.api_key.is_some() {
                    // The source, never the value: `env NAME`, `command NAME`.
                    self.ok(
                        qcode_i18n::tr("cli.doctor.label.credentials"),
                        qcode_i18n::trp(
                            "cli.doctor.detail.creds_key_present",
                            &[resolved.api_key_source.to_string().as_str()],
                        ),
                    );
                } else {
                    self.ok(
                        qcode_i18n::tr("cli.doctor.label.credentials"),
                        qcode_i18n::tr("cli.doctor.detail.creds_keyless"),
                    );
                }
                self.check_pricing(config, &resolved.model);
                self.check_oauth2_secret(&resolved);
            }
            Err(err) => {
                let missing_key =
                    matches!(err, qcode_kernel::config::ConfigError::MissingKey { .. });
                self.fail(qcode_i18n::tr("cli.doctor.label.provider"), err.to_string());
                if missing_key {
                    for line in key_store_hint() {
                        self.warn(qcode_i18n::tr("cli.doctor.label.key_storage"), &line);
                    }
                }
            }
        }
    }

    /// Prices are never guessed (ADR-0065 决定 7): say what `--max-cost` will
    /// do instead of inventing a number.
    fn check_pricing(&mut self, config: &Config, model: &str) {
        let limit = config.agent.max_cost_usd;
        match config.pricing.get(model) {
            Some(price) if price.validate() => {
                if limit.is_some() {
                    self.ok(
                        qcode_i18n::tr("cli.doctor.label.pricing"),
                        qcode_i18n::trp("cli.doctor.detail.pricing_stops", &[model]),
                    );
                } else {
                    self.ok(
                        qcode_i18n::tr("cli.doctor.label.pricing"),
                        qcode_i18n::trp("cli.doctor.detail.pricing_no_stop", &[model]),
                    );
                }
            }
            Some(_) => self.warn(
                qcode_i18n::tr("cli.doctor.label.pricing"),
                qcode_i18n::trp("cli.doctor.detail.pricing_incomplete", &[model]),
            ),
            None => self.warn(
                qcode_i18n::tr("cli.doctor.label.pricing"),
                qcode_i18n::trp("cli.doctor.detail.pricing_missing", &[model]),
            ),
        }
    }

    async fn check_connectivity(&mut self, config: &Config, data_dir: &Option<PathBuf>) {
        let resolved = match config::resolve(config, &config::Overrides::default(), &|key| {
            std::env::var(key).ok()
        }) {
            Ok(resolved) => resolved,
            // check_provider already reported the resolution failure.
            Err(_) => return,
        };
        if resolved.is_mock {
            self.ok(
                qcode_i18n::tr("cli.doctor.label.connectivity"),
                qcode_i18n::tr("cli.doctor.detail.conn_skipped_mock"),
            );
            return;
        }

        let dir = qcode_kernel::resolve_data_dir(data_dir.clone());
        let egress =
            match qcode_kernel::build_egress(config, &dir, resolved.base_url.as_deref()).await {
                Ok(egress) => egress,
                Err(err) => {
                    self.fail(
                        qcode_i18n::tr("cli.doctor.label.connectivity"),
                        qcode_i18n::trp(
                            "cli.doctor.detail.conn_proxy_failed",
                            &[err.to_string().as_str()],
                        ),
                    );
                    return;
                }
            };
        let provider = match qcode_kernel::build_provider(
            &resolved,
            egress.as_ref().map(|egress| egress.proxy_url()),
        ) {
            Ok(provider) => provider,
            Err(err) => {
                self.fail(
                    qcode_i18n::tr("cli.doctor.label.connectivity"),
                    err.to_string(),
                );
                return;
            }
        };
        let request = CompletionRequest {
            model: resolved.model.clone(),
            system: String::new(),
            messages: vec![Message {
                role: Role::User,
                blocks: vec![ContentBlock::Text {
                    text: "Reply with the single word ok.".to_string(),
                }],
                tool_call_id: None,
            }],
            tools: Vec::new(),
            max_output_tokens: Some(8),
        };
        let cancel = CancellationToken::new();
        let probe = async {
            let mut stream = provider.stream(request, cancel.clone()).await?;
            // One event (headers/first chunk) is enough to prove reachability.
            let _ = stream.next().await;
            Ok::<(), ProviderError>(())
        };

        match tokio::time::timeout(Duration::from_secs(10), probe).await {
            Ok(Ok(())) => self.ok(
                qcode_i18n::tr("cli.doctor.label.connectivity"),
                qcode_i18n::tr("cli.doctor.detail.conn_responded"),
            ),
            Ok(Err(ProviderError::Auth(err))) => {
                self.fail(
                    qcode_i18n::tr("cli.doctor.label.connectivity"),
                    qcode_i18n::trp(
                        "cli.doctor.detail.conn_auth_failed",
                        &[err.to_string().as_str()],
                    ),
                );
            }
            Ok(Err(ProviderError::InvalidRequest(err))) => {
                self.fail(
                    qcode_i18n::tr("cli.doctor.label.connectivity"),
                    qcode_i18n::trp(
                        "cli.doctor.detail.conn_invalid_request",
                        &[err.to_string().as_str()],
                    ),
                );
            }
            Ok(Err(err)) => self.warn(
                qcode_i18n::tr("cli.doctor.label.connectivity"),
                err.to_string(),
            ),
            Err(_) => self.warn(
                qcode_i18n::tr("cli.doctor.label.connectivity"),
                qcode_i18n::tr("cli.doctor.detail.conn_timeout"),
            ),
        }
    }

    fn check_toolchain(&self) {
        match Command::new("rustc").arg("--version").output() {
            Ok(output) if output.status.success() => {
                let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
                self.ok(qcode_i18n::tr("cli.doctor.label.rustc"), version);
            }
            Ok(_) => self.warn(
                qcode_i18n::tr("cli.doctor.label.rustc"),
                qcode_i18n::tr("cli.doctor.detail.rustc_version_failed"),
            ),
            Err(_) => self.warn(
                qcode_i18n::tr("cli.doctor.label.rustc"),
                qcode_i18n::tr("cli.doctor.detail.rustc_missing"),
            ),
        }
    }

    /// The token decides whether the sandbox can create its private temp, and a
    /// refused `create_dir_all` there is otherwise reported only as a warning
    /// from deep inside the helper. Print the facts next to the other checks.
    #[cfg(windows)]
    fn check_token(&self) {
        let lines = qcode_tools::windows_acl::diagnose();
        let field = |prefix: &str| {
            lines
                .iter()
                .find_map(|line| line.strip_prefix(prefix))
                .map(|value| value.trim().to_string())
                .unwrap_or_else(|| "unknown".to_string())
        };
        self.ok(
            // i18n:keep 解析 windows_acl::diagnose() 的英文行前缀：是值，翻了对不上
            qcode_i18n::tr("cli.doctor.label.token"),
            qcode_i18n::trp(
                "cli.doctor.detail.token_details",
                &[
                    field("token integrity:").as_str(),
                    field("token restricted sids:").as_str(),
                ],
            ),
        );
        for line in lines.iter().filter(|line| line.starts_with("create ")) {
            if line.contains(": error:") {
                self.warn(
                    qcode_i18n::tr("cli.doctor.label.temp"),
                    qcode_i18n::trp("cli.doctor.detail.temp_fallback", &[line.as_str()]),
                );
            }
        }
    }

    fn check_update(&mut self, config: &Config, data_dir: &Option<PathBuf>) {
        let update = &config.update;
        if !update.enabled {
            self.warn(
                qcode_i18n::tr("cli.doctor.label.update"),
                qcode_i18n::tr("cli.doctor.detail.update_disabled"),
            );
            return;
        }

        let directory = qcode_kernel::resolve_data_dir(data_dir.clone());
        let schedule = if update.check {
            qcode_i18n::trp(
                "cli.doctor.detail.update_schedule_days",
                &[update.check_days.to_string().as_str()],
            )
        } else {
            qcode_i18n::tr("cli.doctor.detail.update_schedule_manual").into_owned()
        };
        let detail = qcode_i18n::trp(
            "cli.doctor.detail.update_detail",
            &[
                crate::update::CURRENT_VERSION,
                schedule.as_str(),
                update.repo.as_str(),
            ],
        );

        let Some((checked_at, latest)) = crate::update::cached(&directory) else {
            self.ok(
                qcode_i18n::tr("cli.doctor.label.update"),
                qcode_i18n::trp("cli.doctor.detail.update_no_cache", &[detail.as_str()]),
            );
            return;
        };
        let age = crate::update::cache_age_days(checked_at);
        match latest {
            Some(latest) if crate::update::is_newer(&latest, crate::update::CURRENT_VERSION) => {
                self.warn(
                    qcode_i18n::tr("cli.doctor.label.update"),
                    qcode_i18n::trp(
                        "cli.doctor.detail.update_available",
                        &[detail.as_str(), latest.as_str(), age.to_string().as_str()],
                    ),
                );
            }
            Some(latest) => self.ok(
                qcode_i18n::tr("cli.doctor.label.update"),
                qcode_i18n::trp(
                    "cli.doctor.detail.update_latest_seen",
                    &[detail.as_str(), latest.as_str(), age.to_string().as_str()],
                ),
            ),
            None => self.ok(
                qcode_i18n::tr("cli.doctor.label.update"),
                qcode_i18n::trp(
                    "cli.doctor.detail.update_nothing_found",
                    &[detail.as_str(), age.to_string().as_str()],
                ),
            ),
        }
    }

    fn check_sandbox(&mut self, config: &Config) {
        let strict = config.network.mode == config::NetworkMode::Strict;
        if config.sandbox.mode == SandboxMode::None {
            if strict {
                self.fail(
                    qcode_i18n::tr("cli.doctor.label.network_hard_mode"),
                    qcode_i18n::tr("cli.doctor.detail.net_requires_sandbox_exec"),
                );
                return;
            }
            self.warn(
                qcode_i18n::tr("cli.doctor.label.sandbox"),
                qcode_i18n::tr("cli.doctor.detail.sandbox_none_boundary"),
            );
            return;
        }

        if strict {
            if config.sandbox.mode != SandboxMode::SandboxExec {
                self.fail(
                    qcode_i18n::tr("cli.doctor.label.network_hard_mode"),
                    qcode_i18n::tr("cli.doctor.detail.net_requires_sandbox_exec"),
                );
                return;
            }
            if !config.network.enabled {
                self.fail(
                    qcode_i18n::tr("cli.doctor.label.network_hard_mode"),
                    qcode_i18n::tr("cli.doctor.detail.net_requires_proxy"),
                );
                return;
            }
        }

        // A Deny profile only exercises the filesystem rules; the proxy-only
        // profile is built at startup once the egress port is known. Keep the
        // preflight independent of a live proxy.
        let network = if strict {
            SandboxNetwork::Deny
        } else if config.network_plan().raw {
            SandboxNetwork::Allow
        } else {
            SandboxNetwork::Deny
        };

        let workspace = std::env::current_dir()
            .ok()
            .and_then(|path| path.canonicalize().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        // Same two spellings as the MCP section, for the same reason: `~/cot`
        // in the file has to be recognisable as `/home/q/cot` in the failure
        // message that `extra_read` produces when the directory is gone.
        let home = config::home_dir();
        for (field, paths) in [
            // 在这里就 `tr()`：门禁靠 `tr("字面量")` 认「这个 key 有人用」，
            // 往数组里塞裸 key 再在循环里 `tr(field)`，对门禁就是**没人用**——
            // 它会以「声明了但没人引用」报出来。这不是门禁的毛病：能 grep 到
            // 的引用才是引用。
            (
                qcode_i18n::tr("cli.doctor.label.sandbox_extra_read"),
                &config.sandbox.extra_read,
            ),
            (
                qcode_i18n::tr("cli.doctor.label.sandbox_extra_writable"),
                &config.sandbox.extra_writable,
            ),
        ] {
            for path in paths {
                self.ok(&field, show_path(path, home.as_deref()));
            }
        }
        match sandbox::build(
            config.sandbox.mode,
            &workspace,
            network,
            sandbox::SandboxPaths {
                writable: &config.sandbox.extra_writable,
                readable: &config.sandbox.extra_read,
                allow_pty: config.sandbox.allow_pty,
            },
        ) {
            Ok(sandbox) => {
                self.ok(
                    qcode_i18n::tr("cli.doctor.label.sandbox"),
                    sandbox.describe(),
                );
                if strict {
                    self.ok(
                        qcode_i18n::tr("cli.doctor.label.network_hard_mode"),
                        qcode_i18n::tr("cli.doctor.detail.net_proxy_only"),
                    );
                }
            }
            Err(err) => self.fail(qcode_i18n::tr("cli.doctor.label.sandbox"), err.to_string()),
        }
    }

    /// What a setuid binary started by a tool can do.
    ///
    /// This is not a security check — nothing here is misconfigured, so it never
    /// fails. It exists because the two Linux backends that work without root
    /// set `PR_SET_NO_NEW_PRIVS` on every child, and that flag cannot be cleared
    /// by the process carrying it: `sudo` and `doas` fail *inside* `run_shell`,
    /// and neither message states the cause (`doas` prints "not installed
    /// setuid" — it is installed setuid; the kernel refused the transition).
    /// One line here is the difference between a five-second read and an hour
    /// spent checking `ls -l /usr/bin/doas`.
    ///
    /// Printed unconditionally, including the `mode = "none"` cases that return
    /// early from [`Self::check_sandbox`]: "you *can* escalate here" is the
    /// answer in those, and it is the one that matters when the question is
    /// "why did this work yesterday?".
    fn check_privilege_escalation(&mut self, config: &Config) {
        let mode = config.sandbox.mode;
        let detail = if mode.strips_privilege_escalation() {
            qcode_i18n::trp("cli.doctor.detail.escalation_blocked", &[mode.label()])
        } else {
            qcode_i18n::trp("cli.doctor.detail.escalation_possible", &[mode.label()])
        };
        self.ok(qcode_i18n::tr("cli.doctor.label.escalation"), detail);
    }

    /// `qc doctor --probe`: connect for real and compare the handshake's
    /// `capabilities` with what the server actually answers (ADR-0068 §4).
    ///
    /// This is the other half of "trust the declaration at connect time": the
    /// trust is not free, so the check exists — just on demand, where it costs a
    /// probe the user asked for instead of two round trips per server on every
    /// start.
    ///
    /// Both directions are reported, because they fail differently:
    ///
    /// * **declares, refuses** — the resource/prompt tools are registered and
    ///   every call to them will fail. The user sees two broken tools.
    /// * **serves, does not declare** — the tools are silently absent. The user
    ///   sees nothing at all, which is the worse failure and the one the old
    ///   connect-time probe could not detect either (it only asked, and believed
    ///   the answer).
    async fn check_mcp_capabilities(&mut self, config: &Config, data_dir: &Option<PathBuf>) {
        if config.mcp.servers.iter().all(|server| !server.enabled) {
            return;
        }
        let dir = qcode_kernel::resolve_data_dir(data_dir.clone());
        let workspace = std::env::current_dir()
            .ok()
            .and_then(|path| path.canonicalize().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        // Sampling blocks, and this is an `async fn` — but `--probe` already
        // awaits a real server handshake per server, so one shell startup is not
        // the expensive part. Not doing it would make `--probe` disagree with a
        // run about whether a bare `command` exists (ADR-0070).
        let search_path = self.mcp_search_path(config);

        // The same two seams a run wires: a per-server sandbox from
        // `[sandbox] mode`, and the session egress proxy for remote servers
        // (ADR-0067 §2 forbids building a bare client here).
        let sandbox_network = if config.network_plan().proxy {
            SandboxNetwork::Allow
        } else {
            SandboxNetwork::Deny
        };
        let sandbox = match sandbox::build(
            config.sandbox.mode,
            &workspace,
            sandbox_network,
            sandbox::SandboxPaths {
                writable: &config.sandbox.extra_writable,
                readable: &config.sandbox.extra_read,
                allow_pty: config.sandbox.allow_pty,
            },
        ) {
            Ok(sandbox) => sandbox,
            Err(error) => {
                self.warn(
                    qcode_i18n::tr("cli.doctor.label.mcp_probe"),
                    qcode_i18n::trp(
                        "cli.doctor.detail.mcp_no_sandbox",
                        &[error.to_string().as_str()],
                    ),
                );
                return;
            }
        };
        let confine = qcode_kernel::mcp_confine(sandbox, &workspace);
        let egress = match qcode_kernel::build_egress(config, &dir, None).await {
            Ok(egress) => egress,
            Err(error) => {
                self.warn(
                    qcode_i18n::tr("cli.doctor.label.mcp_probe"),
                    qcode_i18n::trp(
                        "cli.doctor.detail.mcp_proxy_failed",
                        &[error.to_string().as_str()],
                    ),
                );
                None
            }
        };
        let http = egress.as_ref().map(|egress| egress.client());
        let env = egress
            .as_ref()
            .map(|egress| Network::env(egress.as_ref()))
            .unwrap_or_default();

        let reports = qcode_mcp::probe_capabilities(
            &config.mcp,
            &workspace,
            &dir,
            &env,
            qcode_mcp::ConnectOptions {
                http: http.as_ref(),
                confine: Some(confine.as_ref()),
                // Same `PATH` the run would use (ADR-0070), or `--probe` would
                // report "not found" for a server that starts fine.
                path: search_path.as_deref(),
                // Same `[mcp] sandbox` the run would use: a probe that starts a
                // server under a different sandbox is not probing that server.
                sandbox_default: config.mcp.sandbox,
            },
        )
        .await;

        for report in &reports {
            let label = format!(
                "{} {}",
                qcode_i18n::tr("cli.doctor.label.mcp_probe"),
                report.server
            );
            if let Some(error) = &report.error {
                // `warn`, not `fail`: one unreachable server loses its own
                // tools and the session still runs (ADR-0066's rule for the
                // whole MCP section).
                self.warn(&label, error);
                continue;
            }
            let registered = if report.registered.is_empty() {
                "none".to_string()
            } else {
                report
                    .registered
                    .iter()
                    .map(|extra| extra.suffix())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            // ADR-0108: a server that declares skills is worth saying out loud,
            // and so is the case where it declares them but the config will not
            // index them — otherwise "I turned it on and nothing happened" has
            // no diagnosis.
            let skills_note = if report.declared.skills {
                let directory_read = report.declared.directory_read.to_string();
                let declared = qcode_i18n::trp(
                    "cli.doctor.detail.mcp_probe_skills",
                    &[directory_read.as_str()],
                );
                let indexed = config.skills.enabled
                    && config
                        .mcp
                        .servers
                        .iter()
                        .find(|server| server.name == report.server)
                        .is_some_and(|server| server.skills_allowed(config.skills.mcp));
                if indexed {
                    match report.skill_count {
                        Some(count) => format!(
                            "{declared}{}",
                            qcode_i18n::trp(
                                "cli.doctor.detail.mcp_probe_skills_count",
                                &[count.to_string().as_str()],
                            )
                        ),
                        None => declared,
                    }
                } else {
                    format!(
                        "{declared}{}",
                        qcode_i18n::tr("cli.doctor.detail.mcp_probe_skills_not_indexed")
                    )
                }
            } else {
                String::new()
            };
            self.ok(
                &label,
                qcode_i18n::trp(
                    "cli.doctor.detail.mcp_probe_ok",
                    &[
                        report.protocol_version.as_deref().unwrap_or("-"),
                        report.declared.tools.to_string().as_str(),
                        report.declared.resources.to_string().as_str(),
                        report.declared.prompts.to_string().as_str(),
                        registered.as_str(),
                        match report.instructions_bytes {
                            Some(bytes) => qcode_i18n::trp(
                                "cli.doctor.detail.mcp_probe_instructions",
                                &[bytes.to_string().as_str()],
                            ),
                            None => String::new(),
                        }
                        .as_str(),
                        skills_note.as_str(),
                    ],
                ),
            );

            // `declares, refuses`: two tools that exist and always fail.
            for (name, declared, answer) in [
                ("resources", report.declared.resources, &report.resources),
                ("prompts", report.declared.prompts, &report.prompts),
            ] {
                if answer.agrees_with(declared) {
                    continue;
                }
                let detail = match (declared, answer) {
                    (true, qcode_mcp::ProbeAnswer::Refused(message)) => format!(
                        "declares {name} but `{name}/list` failed ({message}); the {name} tools \
                         are registered and every call to them will fail — this is a server bug"
                    ),
                    (true, qcode_mcp::ProbeAnswer::TimedOut) => format!(
                        "declares {name} but `{name}/list` did not answer in {}s; the {name} \
                         tools are registered and may hang",
                        config
                            .mcp
                            .servers
                            .iter()
                            .find(|server| server.name == report.server)
                            .map(|server| server.timeout_secs)
                            .unwrap_or(0)
                    ),
                    (false, qcode_mcp::ProbeAnswer::Supported) => format!(
                        "does not declare {name} but `{name}/list` answers; qcode registers no \
                         {name} tools for it, so they are missing from the model's tool list — \
                         the declaration in the handshake is what is wrong"
                    ),
                    // Covered by `agrees_with`; listed so the match is total.
                    _ => continue,
                };
                self.warn(
                    format!(
                        "{} {} {name}",
                        qcode_i18n::tr("cli.doctor.label.mcp_probe"),
                        report.server
                    ),
                    detail,
                );
            }
        }
    }

    /// One line per remote server, plus the two things that stop it working
    /// silently: no proxy, and a host outside the allowlist (ADR-0067 §8).
    ///
    /// No live probe here. Connecting would mean starting every stdio server
    /// or opening a second egress proxy inside a diagnostic command, and the
    /// questions the user actually has — "is the proxy on", "is the host
    /// allowed", "is the token variable set" — are all answerable from the
    /// config. The negotiated protocol version is logged at startup instead.
    fn check_remote(&mut self, label: &str, server: &McpServerConfig, config: &Config) {
        let Some(url) = server.url.as_deref() else {
            self.warn(label, qcode_i18n::tr("cli.doctor.detail.mcp_no_url"));
            return;
        };
        let parsed = match reqwest::Url::parse(url) {
            Ok(parsed) => parsed,
            Err(error) => {
                self.warn(
                    label,
                    qcode_i18n::trp(
                        "cli.doctor.detail.mcp_bad_url",
                        &[format!("{url:?}").as_str(), error.to_string().as_str()],
                    ),
                );
                return;
            }
        };
        let host = parsed.host_str().unwrap_or_default().to_string();
        let port = parsed
            .port_or_known_default()
            .unwrap_or(if parsed.scheme() == "https" { 443 } else { 80 });

        let token = match &server.bearer_token_env_var {
            Some(var) if std::env::var_os(var).is_some() => format!("{var} (set)"),
            Some(var) => format!("{var} (NOT set)"),
            None => "none".to_string(),
        };
        // Three states, and the middle one matters: `audit = true` is the
        // default, but with no proxy there is no audit log to write to, so
        // "audited" would be a claim about a mechanism that is not running.
        let proxy = config.network_plan().proxy;
        let audit = if !proxy {
            qcode_i18n::tr("cli.doctor.detail.audit_none")
        } else if config.network.audit {
            qcode_i18n::tr("cli.doctor.detail.audit_on")
        } else {
            qcode_i18n::tr("cli.doctor.detail.audit_off")
        };
        self.ok(
            label,
            qcode_i18n::trp(
                "cli.doctor.detail.mcp_remote_ok",
                &[
                    url,
                    token.as_str(),
                    server.headers.len().to_string().as_str(),
                    audit.as_ref(),
                ],
            ),
        );

        // A named-but-unset variable is a hard stop for this server: the
        // request is never made, so nothing else here can compensate.
        if let Some(var) = &server.bearer_token_env_var
            && std::env::var_os(var).is_none()
        {
            self.warn(
                qcode_i18n::trp("cli.doctor.label.mcp_bearer", &[label]),
                qcode_i18n::trp("cli.doctor.detail.mcp_bearer_unset", &[var.as_str()]),
            );
        }

        if !proxy {
            // The kernel hands MCP the `Network` the proxy provides; without
            // one there is no client, and a remote server is refused rather
            // than connected around the proxy (ADR-0067 §2).
            self.warn(
                qcode_i18n::trp("cli.doctor.label.mcp_network", &[label]),
                qcode_i18n::tr("cli.doctor.detail.mcp_no_egress"),
            );
            return;
        }
        if qcode_net::is_allowlisted(&config.network.allow, &host, port) {
            return;
        }
        if config.network.unknown == config::UnknownHost::Allow {
            // `unknown = "allow"` lets the proxy through, but it lets every
            // other host through too; worth one line so it is a choice.
            self.warn(
                qcode_i18n::trp("cli.doctor.label.mcp_network", &[label]),
                qcode_i18n::trp(
                    "cli.doctor.detail.mcp_unknown_allow",
                    &[host.as_str(), port.to_string().as_str()],
                ),
            );
            return;
        }
        self.warn(
            qcode_i18n::trp("cli.doctor.label.mcp_network", &[label]),
            qcode_i18n::trp(
                "cli.doctor.detail.mcp_not_allowed",
                &[host.as_str(), port.to_string().as_str()],
            ),
        );
    }

    /// The `PATH` the kernel will resolve bare `command`s in (ADR-0070).
    ///
    /// Mirrors `qcode_kernel::build_tools`: sample only when some enabled stdio
    /// server has a bare name, because sampling costs a shell startup. The
    /// sample is synchronous here — `qc doctor` is a one-shot diagnostic with no
    /// executor to block — which is also why doctor gets its own cache instead
    /// of the session's (`qc shell-env` does the same).
    fn mcp_search_path(&mut self, config: &Config) -> Option<std::ffi::OsString> {
        // Shared with the kernel on purpose: two copies of this predicate would
        // drift into "doctor samples, a run does not".
        if !qcode_kernel::mcp_needs_path_lookup(&config.mcp) {
            return None;
        }
        let cache = qcode_tools::shell_env::ShellEnvCache::new(config.shell.clone());
        let snapshot = cache.current();
        match qcode_kernel::mcp_path_from_snapshot(snapshot.as_deref()) {
            Some(path) => {
                let program = snapshot
                    .as_ref()
                    .map(|env| env.program().display().to_string())
                    .unwrap_or_default();
                // Which `PATH` is in play is the whole answer when a bare name
                // is not found, so it goes on its own line rather than being
                // inferred from a `not found` message.
                self.ok(
                    qcode_i18n::tr("cli.doctor.label.mcp_path"),
                    qcode_i18n::trp(
                        "cli.doctor.detail.mcp_path_sampled",
                        &[
                            show_path_list(&path.to_string_lossy()).as_str(),
                            program.as_str(),
                        ],
                    ),
                );
                Some(path)
            }
            None => {
                self.warn(
                    qcode_i18n::tr("cli.doctor.label.mcp_path"),
                    qcode_i18n::tr("cli.doctor.detail.mcp_path_no_snapshot"),
                );
                None
            }
        }
    }

    /// MCP servers: one line per server with the grant it would get
    /// (ADR-0066), plus the silent no-ops that make a server "configured but
    /// useless" (ADR-0068 §2).
    ///
    /// Nothing here counts as a failure. A broken server only loses its own
    /// tools and the session continues, so exiting non-zero would overstate it;
    /// what doctor owes the user is the *reason*, which is what the warnings
    /// are.
    fn check_mcp(&mut self, config: &Config, data_dir: &Option<PathBuf>) {
        if config.mcp.servers.is_empty() {
            return;
        }
        let workspace = std::env::current_dir()
            .ok()
            .and_then(|path| path.canonicalize().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        let data_dir = qcode_kernel::resolve_data_dir(data_dir.clone());
        let real_home = qcode_mcp::real_home();
        // ADR-0070: the same `PATH` the kernel will resolve bare commands in.
        // Doctor has to *sample* rather than read a cache — it is a separate
        // process, and the cache belongs to a session that does not exist yet.
        // Only when a bare `command` exists, exactly like `build_tools`.
        let search_path = self.mcp_search_path(config);
        // `[mcp] sandbox` is not the last word: the kernel builds MCP sandboxes
        // out of `[sandbox] mode`, and `none` there means nothing is confined
        // whatever the per-server setting says. Saying "sandbox confine" in
        // that case is exactly the doc-says-one-thing, code-does-another bug
        // this ADR set out to remove.
        let global = config.sandbox.mode != SandboxMode::None;
        if !global && config.mcp.servers.iter().any(|server| server.enabled) {
            self.warn(
                qcode_i18n::tr("cli.doctor.label.mcp"),
                qcode_i18n::tr("cli.doctor.detail.mcp_sandbox_none"),
            );
        }

        for server in &config.mcp.servers {
            let label = format!("{} {}", qcode_i18n::tr("cli.doctor.label.mcp"), server.name);
            if !server.enabled {
                self.ok(&label, qcode_i18n::tr("cli.doctor.detail.mcp_disabled"));
                continue;
            }

            // A remote server has no process and therefore no grant: its only
            // boundary is the egress proxy (ADR-0067 后果). Everything the
            // grant section checks is inapplicable, and the proxy replaces it.
            match server.transport() {
                Some(qcode_mcp::Transport::StreamableHttp) => {
                    self.check_remote(&label, server, config);
                    continue;
                }
                Some(qcode_mcp::Transport::Stdio) => {}
                None => {
                    self.warn(
                        &label,
                        qcode_i18n::tr("cli.doctor.detail.mcp_bad_transport"),
                    );
                    continue;
                }
            }

            // The one way a token still reaches the config file.
            for (key, value) in &server.env {
                if !is_secret_name(key) || is_env_reference(value) {
                    continue;
                }
                self.warn(
                    qcode_i18n::trp("cli.doctor.label.mcp_env", &[label.as_str(), key.as_str()]),
                    qcode_i18n::tr("cli.doctor.detail.mcp_env_literal"),
                );
            }

            // `derive` drops explicit paths that do not exist and presets with
            // nothing behind them, which is correct (the server may create the
            // directory itself) but leaves the user with a server that fails
            // for no visible reason. Say it here.
            //
            // Every entry gets a line, existing or not, in `~/x → /abs` form:
            // `~` is expanded at load time, so this is the only place the two
            // spellings — the one in the config file, the one the grant uses —
            // can be seen next to each other.
            for (field, paths) in [
                ("read_paths", &server.read_paths),
                ("writable_paths", &server.writable_paths),
            ] {
                for path in paths {
                    let shown = show_path(path, real_home.as_deref());
                    if path.exists() {
                        self.ok(
                            qcode_i18n::trp("cli.doctor.label.mcp_field", &[label.as_str(), field]),
                            shown,
                        );
                    } else {
                        self.warn(
                            qcode_i18n::trp("cli.doctor.label.mcp_field", &[label.as_str(), field]),
                            qcode_i18n::trp("cli.doctor.detail.grant_missing", &[shown.as_str()]),
                        );
                    }
                }
            }
            for preset in &server.credentials {
                let granted = real_home.as_ref().is_some_and(|home| {
                    preset
                        .home_paths()
                        .iter()
                        .any(|relative| home.join(relative).exists())
                });
                if granted {
                    continue;
                }
                let wanted = preset
                    .home_paths()
                    .iter()
                    .map(|relative| format!("~/{relative}"))
                    .collect::<Vec<_>>()
                    .join(" or ");
                self.warn(
                    qcode_i18n::trp("cli.doctor.label.mcp_credentials", &[label.as_str()]),
                    qcode_i18n::trp(
                        "cli.doctor.detail.grant_nothing",
                        &[preset.label(), wanted.as_str()],
                    ),
                );
            }

            if !server.sandbox_mode(config.mcp.sandbox).is_confined() {
                self.warn(
                    &label,
                    qcode_i18n::tr("cli.doctor.detail.sandbox_off_unconfined"),
                );
                continue;
            }

            let grant = qcode_mcp::GrantSet::derive(qcode_mcp::GrantInput {
                server,
                workspace: &workspace,
                server_state: server.state_dir(&data_dir),
                real_home: real_home.as_deref(),
                confined: global,
                path: qcode_mcp::SearchPath::from(search_path.as_deref()),
            });
            match grant {
                Ok(grant) => self.ok(&label, grant.describe()),
                Err(error) => self.warn(&label, error.to_string()),
            }
        }
    }
}

/// A `PATH` value, shortened for a doctor line.
///
/// Directories under the real home print as `~/...`: a full `PATH` on this
/// machine is 700+ characters of `~/cot/lib/...`, and a line nobody can read is
/// a line nobody checks. Deliberately the *short* form only — unlike a
/// configured path, a `PATH` entry has no "spelling in the file" to compare
/// against, so the `~/x → /abs` form would be noise repeated twelve times.
fn show_path_list(path: &str) -> String {
    let home = config::home_dir();
    let shown: Vec<String> = std::env::split_paths(path)
        .map(|dir| shorten_path(&dir, home.as_deref()))
        .collect();
    if shown.len() <= 6 {
        return shown.join(":");
    }
    let head = shown[..3].join(":");
    let tail = shown[shown.len() - 2..].join(":");
    format!("{head}:…({} more)…:{tail}", shown.len() - 5)
}

/// `~/Documents` for a path under the real home, otherwise the path as-is.
fn shorten_path(path: &Path, home: Option<&Path>) -> String {
    if let Some(home) = home
        && let Ok(rest) = path.strip_prefix(home)
        && !rest.as_os_str().is_empty()
    {
        return format!("~/{}", rest.display());
    }
    path.display().to_string()
}

/// A configured path in both spellings: `~/Documents → /home/q/Documents`.
///
/// Doctor only ever sees the expanded value — `~` is resolved at load time — so
/// this re-derives the short form rather than remembering it. Both statements
/// are true of the path regardless of how the file spells it, and putting them
/// next to each other is what makes "did my `~` mean what I thought" a
/// one-line check instead of an experiment.
///
/// The `~` form is only used under the real home; everything else is printed
/// as-is, because `~` there would be a lie.
fn show_path(path: &Path, home: Option<&Path>) -> String {
    let short = shorten_path(path, home);
    if short == path.display().to_string() {
        return short;
    }
    format!("{short} → {}", path.display())
}

/// Does this variable name look like it holds a secret?
///
/// Matched per `_`/`-`-separated segment, not as a substring: the substring
/// version that ADR-0068 rejected hits `MONKEY` and `KEYBOARD_LAYOUT` while
/// missing nothing that the segment version catches. A false positive here is
/// only a warning, but it is a warning users learn to ignore.
fn is_secret_name(key: &str) -> bool {
    const SECRET_SEGMENTS: &[&str] = &[
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "KEY",
        "APIKEY",
        "CREDENTIAL",
        "CREDENTIALS",
    ];
    key.split(['_', '-'])
        .any(|segment| SECRET_SEGMENTS.contains(&segment.to_ascii_uppercase().as_str()))
}

/// `"${NAME}"` — the whole-value form `expand_env` understands.
fn is_env_reference(value: &str) -> bool {
    value
        .strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
        .is_some_and(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_names_are_matched_by_segment() {
        for name in [
            "GITHUB_TOKEN",
            "AWS_SECRET_ACCESS_KEY",
            "API_KEY",
            "NPM_TOKEN",
            "DOCKER_PASSWORD",
            "GH_TOKEN",
        ] {
            assert!(is_secret_name(name), "{name} should look like a secret");
        }
        // The substring approach ADR-0068 rejected caught these.
        for name in ["MONKEY", "KEYBOARD_LAYOUT", "PATH", "LANG"] {
            assert!(
                !is_secret_name(name),
                "{name} should not look like a secret"
            );
        }
    }

    #[test]
    fn only_the_whole_value_form_counts_as_a_reference() {
        assert!(is_env_reference("${GITHUB_TOKEN}"));
        assert!(!is_env_reference("$GITHUB_TOKEN"));
        assert!(!is_env_reference("Bearer ${TOKEN}"));
        assert!(!is_env_reference("${}"));
        assert!(!is_env_reference("literal"));
    }

    #[test]
    fn a_path_under_the_home_directory_is_shown_in_both_spellings() {
        let home = Path::new("/home/q");
        assert_eq!(
            show_path(Path::new("/home/q/Documents"), Some(home)),
            "~/Documents → /home/q/Documents"
        );
        // Outside the home there is no `~` form to offer, and inventing one
        // would be the "docs say A, code does B" failure this section exists
        // to avoid.
        assert_eq!(show_path(Path::new("/opt/tool"), Some(home)), "/opt/tool");
        // The home directory itself has no `/`-less suffix; `~/` would claim a
        // subdirectory that is not there.
        assert_eq!(show_path(home, Some(home)), "/home/q");
        // No home known at all (`$HOME` unset): plain path.
        assert_eq!(
            show_path(Path::new("/home/q/Documents"), None),
            "/home/q/Documents"
        );
    }
}
