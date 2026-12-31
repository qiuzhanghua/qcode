use super::save::{CloseOutcome, decide_close};
use super::save::{GrantCells, McpRowCells};
use super::{
    AutoSaveKind, credential_presets, extra_body_from_lines, images_from_row, images_override,
    is_lines_cell, lines_from, overridden_default_model, parse_sandbox_mode,
    search_missing_message, search_usable, stale_model_default, sync_default_model,
};
use crate::forms::{self, FieldKind};
use qcode_tools::web_search::SearchBackend;
use std::path::PathBuf;

/// Every `FieldKind::Lines` table column must be edited with a multi-line
/// textarea; `is_lines_cell` is the classification used when seeding rows. A
/// single-line Input silently strips `\n`/`\r` (gpui-base `normalize_input`),
/// which would glue a newline-joined list into one item on the next save.
#[test]
fn lines_columns_match_field_kind_lines() {
    for table in forms::TABLES {
        for column in table.columns {
            assert_eq!(
                is_lines_cell(column.key),
                matches!(column.kind, FieldKind::Lines),
                "column {} of {} must match its editor kind",
                column.key,
                table.path.join(".")
            );
        }
    }
    // Every key the classifier accepts must be a real Lines column.
    let lines_keys = forms::TABLES
        .iter()
        .flat_map(|table| table.columns)
        .filter(|column| matches!(column.kind, FieldKind::Lines))
        .map(|column| column.key)
        .collect::<Vec<_>>();
    for key in ["api_key_command", "extra_body", "args", "env"] {
        assert!(lines_keys.contains(&key), "{key} must be a Lines column");
    }
}

#[test]
fn switching_provider_drops_the_mock_default() {
    assert_eq!(stale_model_default("deepseek", Some("mock-1".into())), None);
    assert_eq!(
        stale_model_default("mock", Some("mock-1".into())),
        Some("mock-1".into())
    );
    assert_eq!(
        stale_model_default("deepseek", Some("deepseek-flash".into())),
        Some("deepseek-flash".into())
    );
}

/// ADR-0104 §7: `strict` is the one combination that can never assemble outside
/// macOS, so the settings page must not offer it for any other backend.
#[test]
fn strict_network_is_only_offered_for_sandbox_exec() {
    assert!(forms::network_strict_allowed("sandbox-exec"));
    for mode in ["none", "landlock", "bwrap", "windows-acl"] {
        assert!(
            !forms::network_strict_allowed(mode),
            "{mode} must not offer network = strict"
        );
    }
}

/// web_search 的「已启用但缺必填项」判定：与内核注册时的判定一致
/// （`SearchSettings::is_usable`），但不运行 `api_key_command` —— 设置页校验
/// 不该有执行用户命令的副作用。
#[test]
fn search_usable_matches_the_kernel_semantics() {
    // brave: 默认环境变量有值即可用；没有则不可用。
    assert!(search_usable(SearchBackend::Brave, "", "", "", &|key| (key
        == "BRAVE_API_KEY")
        .then(|| "k".to_string())));
    assert!(!search_usable(SearchBackend::Brave, "", "", "", &|_| None));
    // 显式 api_key_env 且变量已导出 → 可用；变量没导出 → 不可用。
    assert!(search_usable(
        SearchBackend::Tavily,
        "MY_KEY",
        "",
        "",
        &|key| (key == "MY_KEY").then(|| "k".to_string())
    ));
    assert!(!search_usable(
        SearchBackend::Tavily,
        "MY_KEY",
        "",
        "",
        &|_| None
    ));
    // 配置了 api_key_command 就算有密钥来源（内核会运行它取 key）。
    assert!(search_usable(
        SearchBackend::Brave,
        "",
        "echo hi",
        "",
        &|_| None
    ));
    // searxng 无 key，但要 base_url。
    assert!(!search_usable(SearchBackend::Searxng, "", "", "", &|_| {
        None
    }));
    assert!(search_usable(
        SearchBackend::Searxng,
        "",
        "",
        "http://localhost:8888",
        &|_| None
    ));
}

/// 缺必填项的提示要点名「还差什么」：key 型后端说出默认环境变量，
/// searxng 指出要填 base_url。
#[test]
fn search_missing_message_names_the_required_field() {
    qcode_i18n::pin_for_tests();
    let key = search_missing_message(SearchBackend::Brave);
    assert!(key.contains("BRAVE_API_KEY"), "{key}");
    assert!(key.contains("web_search"), "{key}");
    let url = search_missing_message(SearchBackend::Searxng);
    assert!(url.contains("SearXNG"), "{url}");
    assert!(url.contains("web_search"), "{url}");
}

/// The Network & Sandbox page must actually carry the sandbox controls: a
/// regression where the mode/network fields silently left the page would make
/// the settings screen unable to change the sandbox at all (ADR-0104 §7 — the
/// page was once described as having no form at all).
#[test]
fn network_sandbox_page_lists_the_sandbox_controls() {
    let fields: Vec<&forms::FieldSpec> = forms::fields_for(forms::Page::NetworkSandbox).collect();
    let paths: Vec<String> = fields.iter().map(|field| field.path.join(".")).collect();
    assert!(paths.contains(&"sandbox.mode".to_string()), "{paths:?}");
    assert!(paths.contains(&"sandbox.network".to_string()), "{paths:?}");
    assert!(
        paths.contains(&"sandbox.extra_writable".to_string()),
        "{paths:?}"
    );
    assert!(
        fields
            .iter()
            .any(|field| field.path == ["sandbox", "mode"]
                && matches!(field.kind, FieldKind::Select(_))),
        "sandbox.mode must be a Select"
    );
}

/// 分组渲染只按分组表取字段：分组表漏掉一个（或路径写错）会让该项从设置页
/// 上消失，所以要求「沙箱组 + 网络出口组（proxy 时的最大集合）」与
/// `fields_for` 一一对应。
#[test]
fn network_sandbox_groups_cover_exactly_the_page_fields() {
    let mut expected: Vec<String> = forms::fields_for(forms::Page::NetworkSandbox)
        .map(|field| field.path.join("."))
        .collect();
    let mut grouped: Vec<String> = forms::NETWORK_SANDBOX_SANDBOX_GROUP
        .iter()
        .chain(forms::network_egress_fields("proxy").iter())
        .map(|path| path.join("."))
        .collect();
    expected.sort();
    grouped.sort();
    assert_eq!(expected, grouped);
}

/// 代理不启动时（off/open）白名单等四项没有执行者：整组应为空，由页面用
/// 一行说明代替；否则界面会把死配置展示成可调项。
#[test]
fn network_egress_hides_proxy_only_fields_when_no_proxy_runs() {
    for mode in ["off", "open"] {
        assert!(
            forms::network_egress_fields(mode).is_empty(),
            "{mode} must hide the proxy-only fields"
        );
    }
    for mode in ["proxy", "strict"] {
        let paths: Vec<String> = forms::network_egress_fields(mode)
            .iter()
            .map(|path| path.join("."))
            .collect();
        assert_eq!(
            paths,
            vec![
                "network.allow",
                "network.allow_private",
                "network.unknown",
                "network.audit"
            ],
            "{mode}"
        );
    }
    // 旧写法 `[network] mode` / `enabled` 完全不下发控件：兼容由加载逻辑完成。
    let all: Vec<String> = forms::FIELDS
        .iter()
        .map(|field| field.path.join("."))
        .collect();
    assert!(!all.iter().any(|path| path == "network.mode"), "{all:?}");
    assert!(!all.iter().any(|path| path == "network.enabled"), "{all:?}");
}

#[test]
fn sync_default_model_moves_the_global_default_with_the_provider_row() {
    let mut default = qcode_kernel::config::DefaultModelConfig {
        provider: Some("deepseek".into()),
        model: Some("deepseek-flash".into()),
    };
    assert!(sync_default_model(
        &mut default,
        "deepseek",
        Some("DeepSeek-V4.1-Flash")
    ));
    assert_eq!(default.model.as_deref(), Some("DeepSeek-V4.1-Flash"));

    // 不是默认 provider 的行不碰全局默认。
    assert!(!sync_default_model(
        &mut default,
        "minimax",
        Some("MiniMax-M3")
    ));
    assert_eq!(default.model.as_deref(), Some("DeepSeek-V4.1-Flash"));

    // 行被清空（交给目录默认）时保留全局默认：那是从模型菜单单钉的值，
    // 一次无关的表格自动保存不该把它抹掉。
    assert!(!sync_default_model(&mut default, "deepseek", None));
    assert!(!sync_default_model(&mut default, "deepseek", Some("  ")));
    assert_eq!(default.model.as_deref(), Some("DeepSeek-V4.1-Flash"));

    // 没变就不报成功，省掉一次多余的写盘。
    assert!(!sync_default_model(
        &mut default,
        "deepseek",
        Some("DeepSeek-V4.1-Flash")
    ));
}

/// 用户报的那个 bug：在设置页把默认 provider 的「Default model」改成
/// `DeepSeek-V4.1-Flash`，保存成功、表单显示新值，跑任务还是旧模型。
///
/// 原因是读配置时 `[default-model].model` 压着 `providers.*.default_model`。
/// 这条用例走的是真实的 `resolve`，所以它验的不是「同步函数被调用过」，
/// 而是「保存之后真正会用的模型变了」——前者可以全绿而用户仍然看到旧模型。
#[test]
fn a_saved_provider_model_is_the_one_resolve_returns() {
    use qcode_kernel::config::{Overrides, ProviderConfig, resolve};

    let mut config = qcode_kernel::config::Config {
        default_model: qcode_kernel::config::DefaultModelConfig {
            provider: Some("deepseek".into()),
            model: Some("deepseek-flash".into()),
        },
        ..qcode_kernel::config::Config::default()
    };
    config.providers.insert(
        "deepseek".into(),
        ProviderConfig {
            base_url: Some("https://api.deepseek.com/v1".into()),
            api_key_env: Some("DEEPSEEK_API_KEY".into()),
            default_model: Some("deepseek-flash".into()),
            ..ProviderConfig::default()
        },
    );
    let env = |key: &str| (key == "DEEPSEEK_API_KEY").then(|| "sk-test".to_string());
    assert_eq!(
        resolve(&config, &Overrides::default(), &env)
            .expect("resolves")
            .model,
        "deepseek-flash"
    );

    // What the form's save path does: the row now says the new model, and the
    // tables are applied (which is where the sync lives).
    config
        .providers
        .get_mut("deepseek")
        .expect("row")
        .default_model = Some("DeepSeek-V4.1-Flash".into());
    let row_model = config.providers["deepseek"].default_model.clone();
    assert!(sync_default_model(
        &mut config.default_model,
        "deepseek",
        row_model.as_deref()
    ));

    assert_eq!(
        resolve(&config, &Overrides::default(), &env)
            .expect("resolves")
            .model,
        "DeepSeek-V4.1-Flash"
    );
}

#[test]
fn the_shadowed_model_is_the_one_the_global_default_names() {
    use qcode_kernel::config::DefaultModelConfig;
    let default = DefaultModelConfig {
        provider: Some("deepseek".into()),
        model: Some("deepseek-flash".into()),
    };
    // The user's actual state: the row says one thing, `[default-model]` another.
    assert_eq!(
        overridden_default_model(&default, "deepseek", "DeepSeek-V4.1-Flash"),
        Some("deepseek-flash")
    );
    // Same value on both sides: nothing is being shadowed.
    assert_eq!(
        overridden_default_model(&default, "deepseek", "deepseek-flash"),
        None
    );
    // Another provider's row is never shadowed by it (resolve only applies the
    // global model to the provider it names).
    assert_eq!(
        overridden_default_model(&default, "minimax", "MiniMax-M3"),
        None
    );
    // An empty row means "inherit the catalog", which is not an override.
    assert_eq!(overridden_default_model(&default, "deepseek", ""), None);
}

#[test]
fn the_images_switch_only_becomes_an_override_when_it_disagrees() {
    // deepseek's catalog entry takes images (ADR-0071), so an untouched switch
    // says `true` and must not be written: freezing `images = true` into the
    // file would outlive the catalog entry that justifies it.
    assert_eq!(images_override("deepseek", true), None);
    // Turning it off is a real decision, so it is written.
    assert_eq!(images_override("deepseek", false), Some(false));

    // A route the catalog does not ship inherits "text only", so the untouched
    // switch says `false` and stays out of the file …
    assert_eq!(images_override("my-gateway", false), None);
    // … while turning it on is what the user came to say.
    assert_eq!(images_override("my-gateway", true), Some(true));
}

/// 行里**根本没有**这一列时，不能读成「关」。
///
/// `add_provider_preset` 建行时只给了 `stream_usage`，所以从预设里添加的
/// provider 没有 `images` 这一格。老代码把它读成 `false`（`unwrap_or(false)`），
/// 于是「从预设加一个 DeepSeek」这一次保存就往 `config.toml` 里冻进
/// `images = false` —— 覆盖掉 catalog 里的 `true`。之后每张图都被引擎换成
/// 「[image omitted: this model accepts text only]」，而配置文件里那一行看起来
/// 像是用户自己关的（2026-12-08 现场）。
#[test]
fn a_missing_images_cell_inherits_the_catalog() {
    // 预设添加的 deepseek 行：没有这一格 → 不写覆盖，继续用 catalog 的 true。
    assert_eq!(images_from_row("deepseek", None), None);
    // 真的被关掉了才写。
    assert_eq!(images_from_row("deepseek", Some(false)), Some(false));
    // catalog 里没有的路由：缺失一格同样不该写（它本来就继承「不支持」）。
    assert_eq!(images_from_row("my-gateway", None), None);
    assert_eq!(images_from_row("my-gateway", Some(true)), Some(true));
}

/// 设置页写表格时会重写整份配置，`[default-model]` 也在里面；但它另有写者
/// （主窗口的模型菜单）。没改过它就用磁盘现值，改过就用草稿——两条都要，
/// 少一条就有一类「改完又被改回去」。
#[test]
fn a_table_save_keeps_the_model_the_menu_just_picked() {
    use super::save::adopt_disk_default_model;
    use qcode_kernel::config::{Config, DefaultModelConfig};

    let snapshot = DefaultModelConfig {
        provider: Some("deepseek".into()),
        model: Some("deepseek-flash".into()),
    };
    let disk = Config {
        default_model: DefaultModelConfig {
            provider: Some("deepseek".into()),
            model: Some("DeepSeek-V4.1-Flash".into()),
        },
        ..Config::default()
    };

    // Untouched by this save → the menu's choice survives.
    let mut draft = Config {
        default_model: snapshot.clone(),
        ..Config::default()
    };
    adopt_disk_default_model(&mut draft, &snapshot, Some(&disk));
    assert_eq!(
        draft.default_model.model.as_deref(),
        Some("DeepSeek-V4.1-Flash")
    );

    // This save moved it (the row was edited) → the draft wins.
    let mut draft = Config {
        default_model: DefaultModelConfig {
            provider: Some("deepseek".into()),
            model: Some("another-model".into()),
        },
        ..Config::default()
    };
    adopt_disk_default_model(&mut draft, &snapshot, Some(&disk));
    assert_eq!(draft.default_model.model.as_deref(), Some("another-model"));

    // No readable file yet (first save): keep the draft.
    let mut draft = Config {
        default_model: snapshot.clone(),
        ..Config::default()
    };
    adopt_disk_default_model(&mut draft, &snapshot, None);
    assert_eq!(draft.default_model.model.as_deref(), Some("deepseek-flash"));
}

/// 上面两条测的是函数。这一条测**落盘**：设置页保存走 `write_config`
/// （fresh `ConfigEdit::open` + `apply_config` + 原子写），如果 `apply_config`
/// 或 `save` 不写 `[default-model]`，前两条全绿也没用——文件里还是旧值。
#[test]
fn the_synced_model_survives_a_real_write_and_read() {
    use super::save::write_config;
    use qcode_kernel::config::{Overrides, resolve};
    use std::io::Write as _;

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("config.toml");
    let seed = "\
version = 1

[providers.deepseek]
base_url = \"https://api.deepseek.com/v1\"
api_key_env = \"DEEPSEEK_API_KEY\"
default_model = \"deepseek-flash\"

[default-model]
provider = \"deepseek\"
model = \"deepseek-flash\"
";
    std::fs::File::create(&path)
        .expect("seed")
        .write_all(seed.as_bytes())
        .expect("seed write");

    let mut config = qcode_kernel::config::load(&path).expect("load");
    assert_eq!(config.default_model.provider.as_deref(), Some("deepseek"));
    assert_eq!(
        config.default_model.model.as_deref(),
        Some("deepseek-flash")
    );

    // What the form's save path does with an edited "Default model" cell.
    config
        .providers
        .get_mut("deepseek")
        .expect("row")
        .default_model = Some("DeepSeek-V4.1-Flash".into());
    let row_model = config.providers["deepseek"].default_model.clone();
    assert!(sync_default_model(
        &mut config.default_model,
        "deepseek",
        row_model.as_deref()
    ));
    write_config(&path, &config).expect("write");

    let text = std::fs::read_to_string(&path).expect("read back");
    assert!(
        text.contains("model = \"DeepSeek-V4.1-Flash\""),
        "[default-model] 没跟着落盘：\n{text}"
    );
    // The file must stay loadable and comment-free of duplicates: a second
    // `[default-model]` table would make TOML invalid.
    let reread = qcode_kernel::config::load(&path).expect("reload");
    assert_eq!(
        reread.default_model.model.as_deref(),
        Some("DeepSeek-V4.1-Flash")
    );
    assert_eq!(
        reread.providers["deepseek"].default_model.as_deref(),
        Some("DeepSeek-V4.1-Flash")
    );

    let env = |key: &str| (key == "DEEPSEEK_API_KEY").then(|| "sk-test".to_string());
    assert_eq!(
        resolve(&reread, &Overrides::default(), &env)
            .expect("resolves")
            .model,
        "DeepSeek-V4.1-Flash"
    );
}

/// 用户手选/手输的模型必须扛得住下一次无关的表格保存。
///
/// `pin_default` 只写 `[default-model]`（第一版就是这样）时，用户选完模型后
/// 改任何别的字段 —— `apply_tables` 都会用 provider 行的旧 `default_model`
/// 覆盖回去，界面上「已设 X 为默认」然后下次打开变回旧模型。所以两处必须一起
/// 写，这条用例钉的是这个成对关系。
#[test]
fn a_pinned_model_survives_the_next_table_save() {
    use qcode_kernel::config::{Config, ModelEntry, ProviderConfig};
    let mut config = Config {
        default_model: qcode_kernel::config::DefaultModelConfig {
            provider: Some("deepseek".into()),
            model: Some("deepseek-flash".into()),
        },
        ..Config::default()
    };
    config.providers.insert(
        "deepseek".into(),
        ProviderConfig {
            default_model: Some("deepseek-flash".into()),
            models: vec![ModelEntry {
                id: "deepseek-v4-pro".into(),
                ..ModelEntry::default()
            }],
            ..ProviderConfig::default()
        },
    );

    // 用户手输一个目录里没有的模型名（就是本次报告里的那个）。
    super::models::pin_default_fields(&mut config, "deepseek", Some("DeepSeek-V4.1-Flash"));
    assert_eq!(
        config.default_model.model.as_deref(),
        Some("DeepSeek-V4.1-Flash")
    );
    assert_eq!(
        config.providers["deepseek"].default_model.as_deref(),
        Some("DeepSeek-V4.1-Flash")
    );

    // 之后改一个无关字段 → 表格保存 → `apply_tables` 用行值同步回来：
    // 值必须还是用户选的那个。
    let row_model = config.providers["deepseek"].default_model.clone();
    assert!(
        !sync_default_model(&mut config.default_model, "deepseek", row_model.as_deref()),
        "行值与全局默认已经一致，不该再报一次改动"
    );
    assert_eq!(
        config.default_model.model.as_deref(),
        Some("DeepSeek-V4.1-Flash")
    );

    // 遗留键不能被继续写。
    config.default_provider = Some("minimax".into());
    super::models::pin_default_fields(&mut config, "deepseek", Some("DeepSeek-V4.1-Flash"));
    assert_eq!(config.default_provider, None);
}

#[test]
fn extra_body_cell_parses_json_and_falls_back_to_strings() {
    let body = extra_body_from_lines(&[
        "reasoning_split = true".to_string(),
        "foo = bar".to_string(),
        "quoted = \"a string\"".to_string(),
        "= no-key".to_string(),
    ]);
    assert_eq!(body.get("reasoning_split"), Some(&serde_json::json!(true)));
    assert_eq!(body.get("foo"), Some(&serde_json::json!("bar")));
    assert_eq!(body.get("quoted"), Some(&serde_json::json!("a string")));
    assert!(!body.contains_key(""), "a line without a key is dropped");
    assert!(extra_body_from_lines(&[]).is_empty());
}

/// Windows credential store round trip: `keychain_store` writes a generic
/// credential through `CredWriteW` (the secret arrives on stdin) and returns a
/// one-line PowerShell read command; that command must print the stored secret
/// back. Uses a per-process target so parallel test runs cannot collide, and
/// cleans up afterwards.
#[test]
#[cfg(target_os = "windows")]
fn windows_keychain_store_round_trips_via_credwrite_and_powershell() {
    use super::credentials::windows_credential_delete_script;
    use super::keychain_store;
    let provider = format!("test-{}", std::process::id());
    let secret = "sk-roundtrip-123";
    let argv = keychain_store(&provider, secret).expect("store");
    assert_eq!(argv.first().map(String::as_str), Some("powershell"));
    assert_eq!(argv.get(1).map(String::as_str), Some("-NoProfile"));
    assert_eq!(argv.get(2).map(String::as_str), Some("-Command"));
    // The script is stored verbatim in api_key_command (one argv per line), so
    // it must survive the newline split: no embedded newlines.
    assert!(
        !argv[3].contains('\n'),
        "the read script must be a single line"
    );
    assert!(
        !argv.iter().any(|arg| arg.contains(secret)),
        "the secret must never reach argv"
    );
    let output = std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output()
        .expect("run the read command");
    assert!(output.status.success(), "read command failed");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(secret), "stdout: {stdout:?}");
    let _ = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &windows_credential_delete_script(&format!("qcode/{provider}")),
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// `keychain_exists` mirrors the store round trip: a key that was stored is
/// reported with the read argv, and after the credential is deleted it reports
/// nothing. This is the check `add_provider_preset` uses to restore a
/// re-added provider's stored key.
#[test]
#[cfg(target_os = "windows")]
fn windows_keychain_exists_tracks_the_stored_credential() {
    use super::credentials::windows_credential_delete_script;
    use super::{keychain_exists, keychain_store};
    let provider = format!("test-{}", std::process::id());
    keychain_store(&provider, "sk-exists-123").expect("store");
    let argv = keychain_exists(&provider).expect("the stored key must be visible");
    assert_eq!(argv.first().map(String::as_str), Some("powershell"));
    let _ = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &windows_credential_delete_script(&format!("qcode/{provider}")),
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    assert!(
        keychain_exists(&provider).is_none(),
        "after delete the key must not be reported"
    );
}

/// The generated PowerShell must stay on one line and must not let a provider
/// name close the string it is embedded in.
#[test]
#[cfg(any(target_os = "windows", test))]
fn windows_credential_scripts_quote_provider_names() {
    use super::credentials::{
        ps_single_quoted, windows_credential_delete_script, windows_credential_read_script,
        windows_credential_write_script,
    };
    assert_eq!(ps_single_quoted("deepseek"), "'deepseek'");
    assert_eq!(ps_single_quoted("o'brien"), "'o''brien'");
    let write = windows_credential_write_script("qcode/o'brien", "o'brien");
    assert!(!write.contains('\n'), "the write script must be one line");
    assert!(write.contains("'qcode/o''brien'"), "{write}");
    assert!(
        write.contains("[Console]::In.ReadToEnd()"),
        "the secret must come from stdin: {write}"
    );
    let read = windows_credential_read_script("qcode/deepseek");
    assert!(!read.contains('\n'), "the read script must be one line");
    assert!(read.ends_with("[QCred]::Get('qcode/deepseek')"), "{read}");
    let delete = windows_credential_delete_script("qcode/deepseek");
    assert!(!delete.contains('\n'), "the delete script must be one line");
    assert!(
        delete.contains("[QCred]::Del('qcode/deepseek')"),
        "{delete}"
    );
}

/// The argv the settings page writes into `api_key_command` after storing a key.
///
/// Pure string work on purpose: `qcode_kernel::keychain` recognises this exact
/// shape and answers the read in-process (no system dialog), so its shape is a
/// contract worth pinning without touching the real keychain.
#[test]
#[cfg(target_os = "macos")]
fn the_stored_read_command_has_the_shape_the_kernel_recognises() {
    let argv = super::keychain_read_argv("deepseek");
    assert_eq!(
        argv,
        vec![
            "security",
            "find-generic-password",
            "-w",
            "-s",
            "qcode",
            "-a",
            "deepseek",
        ]
    );
    // 密钥不能出现在命令里：`argv` 对同用户的每个进程都可见（`ps`）。
    assert!(!argv.iter().any(|arg| arg.starts_with("sk-")), "{argv:?}");
}

/// macOS round trip: the key reaches the keychain without passing through
/// `argv`, and it reads back.
///
/// **Opt-in.** This is the one test that touches the user's real login keychain,
/// and macOS makes that observable: writing an item goes through the framework's
/// authorization session (a killed or wedged `SecurityAgent` turns it into a
/// 30-second stall), and reading through `/usr/bin/security` puts a system
/// dialog on screen that nobody is there to answer. `cargo test` must not do
/// that behind a developer's back:
///
/// ```text
/// QCODE_TEST_KEYCHAIN=1 cargo test -p qcode-gui --lib keychain
/// QCODE_TEST_KEYCHAIN=1 QCODE_TEST_KEYCHAIN_PROMPT=1 …   # 连 /usr/bin/security 那条也验
/// ```
#[test]
#[cfg(target_os = "macos")]
fn macos_keychain_store_keeps_the_secret_out_of_argv() {
    use super::credentials::macos;
    use super::keychain_store;

    if std::env::var_os("QCODE_TEST_KEYCHAIN").is_none() {
        eprintln!("skipping: set QCODE_TEST_KEYCHAIN=1 to touch the real login keychain");
        return;
    }
    if !macos::available() {
        eprintln!("skipping: this session has no default keychain");
        return;
    }
    let provider = format!("test-{}", std::process::id());
    let secret = "sk-roundtrip-123";
    let argv = match keychain_store(&provider, secret) {
        Ok(argv) => argv,
        Err(error) if is_keychain_unavailable(&error) => {
            eprintln!("skipping: keychain unavailable ({error})");
            return;
        }
        Err(error) => panic!("store failed: {error}"),
    };
    assert!(
        !argv.iter().any(|arg| arg.contains(secret)),
        "the secret must never reach argv: {argv:?}"
    );
    // Saving the same provider twice goes through the duplicate-item branch.
    keychain_store(&provider, secret).expect("rewrite the existing item");
    // The argv is the whole contract with the runtime: it must read the item
    // that was just written, and nothing in it may be the secret.
    assert_eq!(
        argv,
        vec![
            "security".to_string(),
            "find-generic-password".to_string(),
            "-w".to_string(),
            "-s".to_string(),
            "qcode".to_string(),
            "-a".to_string(),
            provider.clone(),
        ],
        "the stored command must read the item that was written"
    );

    // Reading back has two paths, and only the first one may run unattended:
    //
    // * in-process (Security framework): the process that created the item is
    //   on its ACL, so the read is answered without a dialog. Runs every time,
    //   and proves the secret actually round-trips.
    // * `/usr/bin/security`: the real runtime path (`api_key_command`), but a
    //   *different program* than the one that stored the item, so macOS puts up
    //   "security wants to use the confidential information stored in your
    //   keychain 'qcode'" — and waits for a human. It pops once per test run,
    //   the dialog is usually left behind, and it is why `cargo test` kept
    //   interrupting whoever was using the machine (reported 2026-12-26;
    //   nothing to do with the sandbox). Opt in to check it:
    //
    //       QCODE_TEST_KEYCHAIN_PROMPT=1 cargo test -p qcode-gui --lib keychain
    match macos::read("qcode", &provider) {
        Ok(read) => assert_eq!(read, secret, "the stored secret must read back"),
        Err(status) => {
            let _ = macos::delete("qcode", &provider);
            panic!("in-process read failed: {}", macos::describe(status));
        }
    }
    if std::env::var_os("QCODE_TEST_KEYCHAIN_PROMPT").is_some() {
        // Bounded, because an unbounded `.output()` here hangs the whole CI job:
        // the prompt nobody answers never returns, it just waits.
        let Some(output) = run_bounded(&argv[0], &argv[1..], KEYCHAIN_READ_TIMEOUT) else {
            let _ = macos::delete("qcode", &provider);
            eprintln!(
                "skipping: the keychain read did not finish within {}s; nobody \
                 answered the approval prompt",
                KEYCHAIN_READ_TIMEOUT.as_secs()
            );
            return;
        };
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() {
            let _ = macos::delete("qcode", &provider);
            // A headless or loaded session refuses the interaction with
            // errSecInteractionNotAllowed — an environment property, not a bug
            // in the store path — so skip instead of failing the next machine.
            if stderr.contains("User interaction is not allowed")
                || stderr.contains("-25308")
                || stderr.contains("errSecInteractionNotAllowed")
            {
                eprintln!("skipping: keychain refused a non-interactive read ({stderr})");
                return;
            }
            panic!("read command failed: {stderr}");
        }
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), secret);
    }
    macos::delete("qcode", &provider).expect("delete the probe item");
    assert!(
        macos::read("qcode", &provider).is_err(),
        "the probe item must be gone"
    );
}

/// How long the keychain read gets before the test calls the session headless.
///
/// Generous next to a local run (`security -w` answers in milliseconds) and small
/// next to the job's budget: the alternative is the whole macOS CI job hanging for
/// hours, which is what happened between runs 298 and 307. Wide enough that a
/// developer who has to click "Allow" in the approval dialog still gets through,
/// because that click is the case that actually verifies the round trip.
#[cfg(target_os = "macos")]
const KEYCHAIN_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Run a command to completion, or kill it at `timeout` and return `None`.
///
/// Used instead of `Command::output()` because `output()` waits forever, and the
/// thing being waited on here waits on a human. Output is drained on separate
/// threads so a child that fills the pipe buffer cannot deadlock against the
/// poll — irrelevant for `security -w` and exactly the kind of assumption that
/// breaks later.
#[cfg(target_os = "macos")]
fn run_bounded(
    program: &str,
    args: &[String],
    timeout: std::time::Duration,
) -> Option<std::process::Output> {
    use std::io::Read as _;
    use std::time::Instant;

    let mut child = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .ok()?;

    let mut stdout = child.stdout.take()?;
    let mut stderr = child.stderr.take()?;
    let read_stdout = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });
    let read_stderr = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        bytes
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    // The readers end on EOF once the pipes close.
                    let _ = read_stdout.join();
                    let _ = read_stderr.join();
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(_) => return None,
        }
    };

    Some(std::process::Output {
        status,
        stdout: read_stdout.join().unwrap_or_default(),
        stderr: read_stderr.join().unwrap_or_default(),
    })
}

#[cfg(target_os = "macos")]
fn is_keychain_unavailable(error: &str) -> bool {
    error.contains("errSecInteractionNotAllowed") || error.contains("errSecNoSuchKeychain")
}

/// Closing the window must not drop the edit the debounce is still holding.
///
/// The bug this pins down: the timer woke up, saw `closing`, and returned without
/// writing, so anything typed in the last ~250 ms was lost — by the X button and by a
/// window close alike, on a screen that says 自动保存.
#[test]
fn closing_flushes_the_pending_auto_save_instead_of_dropping_it() {
    let mut flushed = Vec::new();
    let outcome = decide_close(
        false,
        Some(AutoSaveKind::Scalar(&["providers", "key"])),
        false,
        |kind| {
            flushed.push(kind);
            Ok(())
        },
    );
    assert_eq!(outcome, CloseOutcome::Close);
    assert_eq!(
        flushed,
        vec![AutoSaveKind::Scalar(&["providers", "key"])],
        "the pending edit was never written"
    );
}

#[test]
fn closing_with_nothing_pending_writes_nothing() {
    let mut flushed = false;
    let outcome = decide_close(false, None, false, |_| {
        flushed = true;
        Ok(())
    });
    assert_eq!(outcome, CloseOutcome::Close);
    assert!(
        !flushed,
        "nothing was pending, so nothing should be written"
    );
}

#[test]
fn a_failed_write_keeps_the_window_open_once_and_then_lets_it_go() {
    let failing = |_: AutoSaveKind| Err("config.toml 没能写入：磁盘满".to_string());
    let pending = Some(AutoSaveKind::Tables);

    // First attempt: stay open so the message is read.
    let first = decide_close(false, pending, false, failing);
    assert_eq!(
        first,
        CloseOutcome::StayOpen("config.toml 没能写入：磁盘满".to_string()),
        "a failed write must not lose the edit silently"
    );

    // Second attempt: the user has seen the message and asked again. A read-only
    // config file must not trap someone in the settings window.
    let second = decide_close(false, pending, true, failing);
    assert_eq!(second, CloseOutcome::CloseDespiteFailure);
}

/// The wizard has an explicit save form and never auto saves, so closing it is its
/// Cancel — no flush, and no "did you save?" interruption.
#[test]
fn the_wizard_closes_without_touching_auto_save() {
    let mut flushed = false;
    let outcome = decide_close(true, Some(AutoSaveKind::Tables), false, |_| {
        flushed = true;
        Ok(())
    });
    assert_eq!(outcome, CloseOutcome::Close);
    assert!(!flushed);
}

/// 一个 MCP 行的格子里，两种传输的字段都填上值——用来验证「选哪种传输就只
/// 写哪一组」。
fn mcp_cells(transport: &str) -> McpRowCells {
    McpRowCells {
        name: "probe".to_string(),
        transport: transport.to_string(),
        command: "npx".to_string(),
        url: "https://mcp.example.test/mcp".to_string(),
        bearer_token_env_var: "PROBE_TOKEN".to_string(),
        headers: vec!["X-Team: ops".to_string(), "no-colon".to_string()],
        args: vec!["-y".to_string()],
        env: vec!["RUST_LOG=debug".to_string()],
        enabled: true,
        timeout_secs: 60,
        grant: GrantCells {
            read_paths: vec!["/opt/probe".to_string()],
            writable_paths: Vec::new(),
            credentials: vec!["github".to_string()],
            sandbox: Some("off".to_string()),
        },
        skills: None,
    }
}

/// 传输方式由 `transport` 那一列显式决定（ADR-0067 §1 的「一个传输格」已被
/// 设置页推翻：远程服务器要填地址，逼用户往「命令」里填 URL 谁也猜不到）。
/// 选哪种传输就只写那一组字段——另一组即使还有内容也不落盘，`check_transport`
/// 本来就会拒绝那种配置。
#[test]
fn the_transport_column_decides_which_fields_are_written() {
    let stdio = super::save::mcp_server_from_cells(mcp_cells("stdio"), None).expect("server");
    assert_eq!(stdio.command.as_deref(), Some("npx"));
    assert_eq!(stdio.url, None);
    assert_eq!(stdio.bearer_token_env_var, None);
    assert!(stdio.headers.is_empty(), "headers are an HTTP-only field");
    assert_eq!(stdio.args, vec!["-y"]);
    assert_eq!(stdio.env.len(), 1);
    assert_eq!(stdio.read_paths, vec![PathBuf::from("/opt/probe")]);
    assert_eq!(stdio.sandbox, Some(qcode_mcp::McpSandboxMode::Off));

    let http = super::save::mcp_server_from_cells(mcp_cells("http"), None).expect("server");
    assert_eq!(http.url.as_deref(), Some("https://mcp.example.test/mcp"));
    assert_eq!(http.command, None, "a remote server has no command");
    assert_eq!(http.bearer_token_env_var.as_deref(), Some("PROBE_TOKEN"));
    assert_eq!(http.headers.get("X-Team").map(String::as_str), Some("ops"));
    assert_eq!(http.headers.len(), 1, "a line without `:` is dropped");
    assert!(http.args.is_empty(), "stdio knobs are not written for HTTP");
    assert!(http.env.is_empty());
    assert!(http.read_paths.is_empty());
    assert!(http.credentials.is_empty());
    assert_eq!(http.sandbox, None);
}

/// 两格都空 = 没有传输：`validate()` 会以 `NoTransport` 拦住保存（这是对的：
/// 这行本来就是半成品，不该悄悄变成一个空命令的 stdio server）。
#[test]
fn an_empty_transport_cell_writes_neither_field() {
    let mut cells = mcp_cells("http");
    cells.url = "   ".to_string();
    cells.command = "  ".to_string();
    let server = super::save::mcp_server_from_cells(cells, None).expect("server");
    assert_eq!(server.url, None);
    assert_eq!(server.command, None);
}

/// ADR-0066 §1: the grant set is part of the server row now, so the settings
/// screen must be a lossless round trip. Before the columns existed the four
/// fields were copied back from the file on every save — which worked, but made
/// them uneditable and left the "value you can see" and "value that gets used"
/// as two different things.
///
/// Written through the same `write_config` the save path uses and read back
/// through the same loader qcode uses, because a test that compared `Config` to
/// itself would not catch a field the writer forgets.
#[test]
fn the_mcp_grant_set_survives_a_save_and_reload() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("config.toml");
    let server = qcode_mcp::McpServerConfig {
        name: "probe".into(),
        command: Some("/usr/bin/true".into()),
        read_paths: vec!["/opt/probe".into()],
        writable_paths: vec!["/tmp/probe-logs".into()],
        credentials: vec![
            qcode_mcp::CredentialPreset::Github,
            qcode_mcp::CredentialPreset::Ssh,
        ],
        sandbox: Some(qcode_mcp::McpSandboxMode::Off),
        ..Default::default()
    };
    let config = qcode_kernel::config::Config {
        mcp: qcode_mcp::McpConfig {
            sandbox: qcode_mcp::McpSandboxMode::Confine,
            servers: vec![server.clone()],
        },
        ..Default::default()
    };

    super::save::write_config(&path, &config).expect("write");
    let reread = qcode_kernel::config::load(&path).expect("reload");

    let back = &reread.mcp.servers[0];
    assert_eq!(back.read_paths, server.read_paths);
    assert_eq!(back.writable_paths, server.writable_paths);
    assert_eq!(back.credentials, server.credentials);
    assert_eq!(back.sandbox, server.sandbox);
}

/// A `~/x` path must come back out of a settings save as `~/x` (ADR-0066 §2
/// 修订注记的补记).
///
/// The settings page loads `Config` — where `~` is already expanded — and
/// writes the whole thing back. Serializing `PathBuf` verbatim therefore turned
/// "the user saved the theme" into "the config no longer works on another
/// machine", invisibly. `write_config` is the exact seam the save button uses,
/// so this asserts at the level the bug lived at rather than at `ConfigEdit`'s.
#[test]
fn a_tilde_path_survives_the_settings_save() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("config.toml");
    std::fs::write(
        &path,
        "schema = 2\n\n[[mcp.servers]]\nname = \"wordcraft\"\ncommand = \"wordcraft-cli\"\n\
         writable_paths = [\"~/Documents\"]\n",
    )
    .expect("seed");

    // Exactly what the view holds after loading: expanded, with no memory of
    // how the file spelled it.
    let mut config = qcode_kernel::config::load(&path).expect("load");
    assert!(config.mcp.servers[0].writable_paths[0].is_absolute());

    // Saving anything at all is enough; the point is that it is *not* the path.
    config.agent.max_turns = 5;
    super::save::write_config(&path, &config).expect("write");

    let text = std::fs::read_to_string(&path).expect("read");
    assert!(
        text.contains(r#"writable_paths = ["~/Documents"]"#),
        "saving a setting froze the tilde into an absolute path:\n{text}"
    );
}

/// The other half of the same invariant: `sandbox` is `Option`, and "no
/// override" has to survive as `None` rather than being written out as an
/// explicit `confine`. Otherwise a server pinned in the GUI would stop
/// following a later `[mcp] sandbox = "off"`.
#[test]
fn an_inherited_sandbox_stays_inherited() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("config.toml");
    let config = qcode_kernel::config::Config {
        mcp: qcode_mcp::McpConfig {
            sandbox: qcode_mcp::McpSandboxMode::Off,
            servers: vec![qcode_mcp::McpServerConfig {
                name: "probe".into(),
                command: Some("/usr/bin/true".into()),
                ..Default::default()
            }],
        },
        ..Default::default()
    };

    super::save::write_config(&path, &config).expect("write");
    let reread = qcode_kernel::config::load(&path).expect("reload");
    assert_eq!(
        reread.mcp.servers[0].sandbox, None,
        "no key must be written"
    );
    // And the effective mode still follows the global switch.
    assert_eq!(
        reread.mcp.servers[0].sandbox_mode(reread.mcp.sandbox),
        qcode_mcp::McpSandboxMode::Off
    );
}

/// `credentials` and `sandbox` cells are free text at heart, so the parsers are
/// what keep a typo from becoming a config the loader rejects.
#[test]
fn unknown_grant_text_is_not_written_verbatim() {
    let (presets, unknown) = credential_presets(&[
        "github".to_string(),
        " ssh ".to_string(),
        "github".to_string(),
        "github-enterprise".to_string(),
    ]);
    assert_eq!(
        presets,
        vec![
            qcode_mcp::CredentialPreset::Github,
            qcode_mcp::CredentialPreset::Ssh
        ],
        "known names parse, duplicates collapse"
    );
    assert_eq!(unknown, vec!["github-enterprise".to_string()]);

    // `inherit` is the absence of an override, not a mode.
    assert_eq!(parse_sandbox_mode(Some("inherit")), None);
    assert_eq!(parse_sandbox_mode(None), None);
    assert_eq!(
        parse_sandbox_mode(Some("confine")),
        Some(qcode_mcp::McpSandboxMode::Confine)
    );
    assert_eq!(
        parse_sandbox_mode(Some("off")),
        Some(qcode_mcp::McpSandboxMode::Off)
    );
    // The picker cannot produce this; a hand-edited file could, and the safe
    // reading is "leave the global default alone".
    assert_eq!(parse_sandbox_mode(Some("yolo")), None);
}

/// `skills` is `Option<bool>`: the picker's third state (`inherit`) has to be
/// distinguishable from `false`, or turning inheritance back on would be
/// impossible from the settings screen.
#[test]
fn the_skills_picker_keeps_inherit_and_off_apart() {
    let mapping = |cell: Option<&str>, previous: Option<&qcode_mcp::McpServerConfig>| {
        super::save::mcp_server_from_cells(
            McpRowCells {
                name: "probe".to_string(),
                transport: "stdio".to_string(),
                command: "/bin/true".to_string(),
                url: String::new(),
                bearer_token_env_var: String::new(),
                headers: Vec::new(),
                args: Vec::new(),
                env: Vec::new(),
                enabled: true,
                timeout_secs: 60,
                grant: GrantCells {
                    read_paths: Vec::new(),
                    writable_paths: Vec::new(),
                    credentials: Vec::new(),
                    sandbox: None,
                },
                skills: cell.map(str::to_string),
            },
            previous,
        )
        .expect("server")
        .skills
    };

    let old = qcode_mcp::McpServerConfig {
        name: "probe".to_string(),
        skills: Some(false),
        ..Default::default()
    };
    assert_eq!(mapping(Some("on"), Some(&old)), Some(true));
    assert_eq!(mapping(Some("off"), Some(&old)), Some(false));
    assert_eq!(
        mapping(Some("inherit"), Some(&old)),
        None,
        "inherit clears the override even when the file had one"
    );
    assert_eq!(
        mapping(None, Some(&old)),
        Some(false),
        "a row with no cell predates the column and must not clear it"
    );
    assert_eq!(
        mapping(Some("yolo"), Some(&old)),
        Some(false),
        "an unknown label keeps what the file had"
    );
}

/// The grid is the only place the grant set is edited, so this mapping is the
/// whole feature: everything the user typed must land in the config entry, and
/// nothing the loader would reject may be written.
#[test]
fn an_mcp_row_becomes_the_config_entry() {
    let server = super::save::mcp_server_from_cells(
        McpRowCells {
            name: "  probe  ".to_string(),
            transport: "stdio".to_string(),
            command: "/usr/bin/probe".to_string(),
            url: String::new(),
            bearer_token_env_var: String::new(),
            headers: Vec::new(),
            args: vec!["--port".to_string(), "0".to_string()],
            env: vec![
                "RUST_LOG=debug".to_string(),
                "  SPACED = value  ".to_string(),
                "not-a-pair".to_string(),
            ],
            enabled: true,
            timeout_secs: 45,
            grant: GrantCells {
                read_paths: vec!["/opt/probe".to_string()],
                writable_paths: vec!["/tmp/probe-logs".to_string()],
                credentials: vec!["github".to_string(), "ssh".to_string()],
                sandbox: Some("off".to_string()),
            },
            skills: Some("on".to_string()),
        },
        None,
    )
    .expect("a named row becomes a server");

    assert_eq!(server.name, "probe", "surrounding spaces are trimmed");
    assert_eq!(server.command.as_deref(), Some("/usr/bin/probe"));
    assert_eq!(server.url, None);
    assert_eq!(server.args, vec!["--port", "0"]);
    assert_eq!(
        server.env.into_iter().collect::<Vec<_>>(),
        vec![
            ("RUST_LOG".to_string(), "debug".to_string()),
            ("SPACED".to_string(), "value".to_string()),
        ],
        "a line without `=` is dropped rather than stored whole"
    );
    assert_eq!(server.timeout_secs, 45);
    assert_eq!(server.read_paths, vec![PathBuf::from("/opt/probe")]);
    assert_eq!(
        server.writable_paths,
        vec![PathBuf::from("/tmp/probe-logs")]
    );
    assert_eq!(
        server.credentials,
        vec![
            qcode_mcp::CredentialPreset::Github,
            qcode_mcp::CredentialPreset::Ssh
        ]
    );
    assert_eq!(server.sandbox, Some(qcode_mcp::McpSandboxMode::Off));
    assert_eq!(
        server.skills,
        Some(true),
        "the skills picker is the only source for the per-server switch"
    );

    // An unnamed row is not a server: it would be an entry with an empty name,
    // which `validate()` rejects and which nothing could ever address.
    assert!(
        super::save::mcp_server_from_cells(
            McpRowCells {
                name: "   ".to_string(),
                transport: "stdio".to_string(),
                command: "/bin/true".to_string(),
                url: String::new(),
                bearer_token_env_var: String::new(),
                headers: Vec::new(),
                args: Vec::new(),
                env: Vec::new(),
                enabled: true,
                timeout_secs: 60,
                grant: GrantCells {
                    read_paths: Vec::new(),
                    writable_paths: Vec::new(),
                    credentials: Vec::new(),
                    sandbox: None,
                },
                skills: None,
            },
            None,
        )
        .is_none()
    );
}

/// 远程专用字段（`url` / `bearer_token_env_var` / `headers`）现在都是格子里的
/// 值，不再从旧配置"取回"——`servers.clear()` 在重建前跑，只靠取回的字段会
/// 变成「界面上看不见、改了也不算数」。
///
/// `previous` 只剩一个用处：技能的未知标签（手写的 `skills = true`）保留。
#[test]
fn remote_fields_come_from_the_columns_not_the_previous_entry() {
    let previous = qcode_mcp::McpServerConfig {
        name: "probe".into(),
        url: Some("https://old.example.test/mcp".into()),
        bearer_token_env_var: Some("OLD_TOKEN".into()),
        headers: [("X-Old".to_string(), "1".to_string())]
            .into_iter()
            .collect(),
        skills: Some(true),
        ..Default::default()
    };
    let server = super::save::mcp_server_from_cells(
        McpRowCells {
            name: "probe".to_string(),
            transport: "http".to_string(),
            command: String::new(),
            url: " https://new.example.test/mcp ".to_string(),
            bearer_token_env_var: "NEW_TOKEN".to_string(),
            headers: vec!["X-Team: ops".to_string()],
            args: Vec::new(),
            env: Vec::new(),
            enabled: true,
            timeout_secs: 60,
            grant: GrantCells {
                read_paths: Vec::new(),
                writable_paths: Vec::new(),
                credentials: Vec::new(),
                sandbox: Some("inherit".to_string()),
            },
            // 未知标签（这行手抄过什么）保留文件里的值。
            skills: Some("yolo".to_string()),
        },
        Some(&previous),
    )
    .expect("server");

    assert_eq!(server.url.as_deref(), Some("https://new.example.test/mcp"));
    assert_eq!(server.command, None, "a remote server has no command");
    assert_eq!(server.bearer_token_env_var.as_deref(), Some("NEW_TOKEN"));
    assert_eq!(
        server.headers.keys().collect::<Vec<_>>(),
        vec!["X-Team"],
        "the cells win over the file's headers"
    );
    assert_eq!(server.sandbox, None, "inherit is not an override");
    assert_eq!(server.skills, Some(true), "unknown label keeps the file");
}

/// `[mcp.servers]` 的每个字段都要有列：行是它唯一的来源，少一列就是保存时
/// 静默删字段（旧版「从文件复制回来」的 hack 正是为这个存在的）。
#[test]
fn every_mcp_config_field_has_a_column() {
    let table = forms::TABLES
        .iter()
        .find(|table| table.path == ["mcp", "servers"])
        .expect("the mcp table");
    let keys: Vec<&str> = table.columns.iter().map(|column| column.key).collect();
    for expected in [
        "name",
        "command",
        "url",
        "bearer_token_env_var",
        "headers",
        "args",
        "env",
        "enabled",
        "timeout_secs",
        "read_paths",
        "writable_paths",
        "credentials",
        "sandbox",
        "skills",
    ] {
        assert!(
            keys.contains(&expected),
            "{expected} has no column in {keys:?}"
        );
    }
    // 传输选择是界面自己的一列，不是 config 字段。
    assert!(keys.contains(&"transport"));
}

/// 两种传输各自的字段，浮窗里只显示该显示的那一组（`mcp_column_visible`）。
#[test]
fn the_dialog_shows_only_the_fields_of_the_chosen_transport() {
    assert!(forms::mcp_column_visible("name", true));
    assert!(forms::mcp_column_visible("transport", true));
    assert!(forms::mcp_column_visible("url", true));
    assert!(forms::mcp_column_visible("bearer_token_env_var", true));
    assert!(forms::mcp_column_visible("headers", true));
    assert!(!forms::mcp_column_visible("command", true));
    assert!(!forms::mcp_column_visible("args", true));
    assert!(!forms::mcp_column_visible("read_paths", true));
    assert!(!forms::mcp_column_visible("sandbox", true));

    assert!(forms::mcp_column_visible("command", false));
    assert!(forms::mcp_column_visible("args", false));
    assert!(forms::mcp_column_visible("sandbox", false));
    assert!(!forms::mcp_column_visible("url", false));
    assert!(!forms::mcp_column_visible("bearer_token_env_var", false));
    assert!(!forms::mcp_column_visible("headers", false));
}

/// Paths going into a cell and coming back out must be the same list. `PathBuf`
/// → `display()` → `PathBuf::from` is not guaranteed lossless on every OS, so
/// pin the invariant where it matters: an ordinary absolute path.
#[test]
fn path_cells_round_trip() {
    let paths = vec![
        PathBuf::from("/opt/probe"),
        PathBuf::from("/tmp/probe logs"),
    ];
    let text = super::tables::lines_from_paths(&paths);
    assert_eq!(text, "/opt/probe\n/tmp/probe logs");
    assert_eq!(
        lines_from(&text)
            .into_iter()
            .map(PathBuf::from)
            .collect::<Vec<_>>(),
        paths
    );
}

/// 设置页两类下拉框的**读方向**。
///
/// `scalar_string` 最后一条 `_ => options.first()` 很危险：任何忘了写分支的字段
/// 都会永远显示第一个选项。`[ui] busy_delivery` 与 `[ui] language` 就都踩过——
/// 写回是对的、显示是错的，界面上看不出「配置已生效」，用户会再点一次。
#[test]
fn ui_selects_read_back_the_configured_value() {
    use qcode_kernel::config::{BusyDelivery, Config};

    let mut config = Config::default();
    assert_eq!(
        super::scalar_string(&config, &["ui", "busy_delivery"], &["queue", "steer"]),
        "queue"
    );
    config.ui.busy_delivery = BusyDelivery::Steer;
    assert_eq!(
        super::scalar_string(&config, &["ui", "busy_delivery"], &["queue", "steer"]),
        "steer"
    );

    // 没设置过 `language` 时显示 `auto`（跟随系统），而不是空串。
    assert_eq!(
        super::scalar_string(&config, &["ui", "language"], &["auto", "zh-CN", "en"]),
        "auto"
    );
    config.ui.language = Some("zh-CN".into());
    assert_eq!(
        super::scalar_string(&config, &["ui", "language"], &["auto", "zh-CN", "en"]),
        "zh-CN"
    );
}

/// 写方向：`auto` 落成 `None`，于是 `config.toml` 里那一行干脆不出现。
#[test]
fn ui_language_writes_auto_as_absent() {
    use qcode_kernel::config::Config;

    let mut config = Config::default();
    super::apply_scalar(&mut config, &["ui", "language"], "zh-CN").expect("写 zh-CN");
    assert_eq!(config.ui.language.as_deref(), Some("zh-CN"));

    super::apply_scalar(&mut config, &["ui", "language"], "auto").expect("写 auto");
    assert_eq!(config.ui.language, None);

    super::apply_scalar(&mut config, &["ui", "language"], "").expect("写空");
    assert_eq!(config.ui.language, None);
}

/// 会话标题组只剩 `enabled` 与 `max_title_bytes` 两条可配置。读方向与写方向
/// 都要真的走 config，否则界面改了不落盘——`scalar_bool` / `scalar_string` /
/// `apply_scalar` 缺臂时静默失效（历史教训同 `[ui] busy_delivery`）。
#[test]
fn session_title_kept_fields_round_trip() {
    use qcode_kernel::config::Config;

    let mut config = Config::default();
    // 读方向：开关种成配置值、字节上限种成数字，而不是 `_ => false` / 空串。
    assert!(super::scalar_bool(&config, &["session_title", "enabled"]));
    assert_eq!(
        super::scalar_string(&config, &["session_title", "max_title_bytes"], &[]),
        "80"
    );
    // 写方向：改完落进 draft config，保存才能写盘。
    super::apply_scalar(&mut config, &["session_title", "enabled"], "false").expect("关掉");
    assert!(!config.session_title.enabled);
    super::apply_scalar(&mut config, &["session_title", "max_title_bytes"], "64").expect("改上限");
    assert_eq!(config.session_title.max_title_bytes, 64);
}

/// 语言切换的「重启后生效」提示（ADR-0105 §9）只在**有效语言**真的变了才弹：
/// `None` / `auto` / 空串都是「跟随系统」，从没设置换成 `auto` 不算改动。
#[test]
fn language_change_compares_the_normalised_choice() {
    assert!(!super::language_changed(None, None));
    assert!(!super::language_changed(None, Some("auto")));
    assert!(!super::language_changed(Some("en"), Some("en")));
    assert!(!super::language_changed(Some("EN"), Some("en")));
    // 繁体与简体共用一份中文译文（qcode_i18n::normalize），换写法不算换语言。
    assert!(!super::language_changed(Some("zh-CN"), Some("zh-Hant-TW")));

    assert!(super::language_changed(None, Some("en")));
    assert!(super::language_changed(Some("zh-CN"), Some("en")));
    assert!(super::language_changed(Some("en"), None));
}

/// 成本上限没有该模型的计价条目时拦住写盘（否则配置会停在「有上限、无价格」：
/// CLI 下次启动直接退出、GUI 第一条消息就失败）。消息要点名该补哪个模型。
#[test]
fn a_cost_cap_without_pricing_is_refused_by_name() {
    use super::save::cost_cap_needs_pricing;
    use qcode_core::cost::Pricing;
    use qcode_kernel::config::{Config, DefaultModelConfig, ProviderConfig};

    let mut config = Config {
        default_model: DefaultModelConfig {
            provider: Some("deepseek".into()),
            model: Some("deepseek-flash".into()),
        },
        ..Config::default()
    };
    config.providers.insert(
        "deepseek".into(),
        ProviderConfig {
            base_url: Some("https://api.deepseek.com/v1".into()),
            // 无密钥提供方：这条用例不该依赖跑测试的那台机器导出过什么 env。
            api_key_env: Some(String::new()),
            default_model: Some("deepseek-flash".into()),
            ..ProviderConfig::default()
        },
    );
    // 没设上限时，价格表在不在都不关这里的事。
    assert_eq!(cost_cap_needs_pricing(&config), None);

    config.agent.max_cost_usd = Some(2.0);
    let message = cost_cap_needs_pricing(&config).expect("no pricing entry");
    assert!(message.contains("deepseek-flash"), "{message}");

    // 补上这一条就放行。
    config.pricing.insert(
        "deepseek-flash".into(),
        Pricing {
            input_usd_per_mtok: 0.28,
            output_usd_per_mtok: 0.42,
            ..Pricing::default()
        },
    );
    assert_eq!(cost_cap_needs_pricing(&config), None);

    // 条目在但不合法（负数）同样拦住。
    config
        .pricing
        .get_mut("deepseek-flash")
        .expect("row")
        .input_usd_per_mtok = -1.0;
    assert!(cost_cap_needs_pricing(&config).is_some());
}

/// 设置模式下只有三张表是「点保存才落盘」的（`RowMode` + `commit_row`）；
/// providers 走自己的弹框保存，向导整页提交。
#[test]
fn the_commit_tables_are_the_three_row_edited_ones() {
    use super::is_commit_table;
    assert!(is_commit_table("mcp.servers"));
    assert!(is_commit_table("approval.rules"));
    assert!(is_commit_table("pricing"));
    assert!(!is_commit_table("providers"));
}

/// 查看态：空值显示 `—`（用户定的），多行用「, 」连成一行，`Bool` 是/否。
#[test]
fn view_cells_show_a_dash_for_empty_and_join_lines() {
    use super::RowSnapshot;
    use super::render::{join_lines, view_cell_text};

    let table = forms::TABLES
        .iter()
        .find(|table| table.path == ["mcp", "servers"])
        .expect("mcp table");
    let column = |key: &str| {
        table
            .columns
            .iter()
            .find(|column| column.key == key)
            .expect("column")
    };

    // 没提交过的行（新加的）与空快照都是 `—`。
    let empty = RowSnapshot::default();
    assert_eq!(view_cell_text("mcp.servers", column("name"), None), "—");
    assert_eq!(
        view_cell_text("mcp.servers", column("name"), Some(&empty)),
        "—"
    );
    assert_eq!(
        view_cell_text("mcp.servers", column("args"), Some(&empty)),
        "—"
    );

    let mut snapshot = RowSnapshot::default();
    snapshot.cells.insert("name", "  fs  ".into());
    snapshot
        .textareas
        .insert("args", "-y\n\n  /tmp  \nnpx".into());
    snapshot.bools.insert("enabled", true);
    assert_eq!(
        view_cell_text("mcp.servers", column("name"), Some(&snapshot)),
        "fs"
    );
    assert_eq!(
        view_cell_text("mcp.servers", column("args"), Some(&snapshot)),
        "-y, /tmp, npx"
    );
    let yes = view_cell_text("mcp.servers", column("enabled"), Some(&snapshot));
    assert!(
        matches!(yes.as_str(), "Yes" | "是"),
        "Bool 列在查看态是「是/否」，实际拿到 {yes}"
    );
    assert_eq!(join_lines(Some(" \n \n")), None);
}

/// MCP 列表行显示四样：名称、传输（本地 / 远程）、命令或地址、是否启用。没提交
/// 过的行（新加的）还没有值，名称留空让调用方显示占位文案。
#[test]
fn mcp_list_values_show_name_transport_and_enabled() {
    use super::RowSnapshot;
    use super::render::mcp_list_values;

    assert_eq!(
        mcp_list_values(None),
        (String::new(), false, String::new(), true)
    );
    let mut snapshot = RowSnapshot::default();
    snapshot.cells.insert("name", "  fs  ".into());
    snapshot.cells.insert("command", " npx ".into());
    snapshot
        .cells
        .insert("url", "https://mcp.example.test/mcp".into());
    snapshot.bools.insert("enabled", false);
    assert_eq!(
        mcp_list_values(Some(&snapshot)),
        ("fs".to_string(), false, "npx".to_string(), false),
        "本地服务器：传输列是本地，值那一列显示命令"
    );

    snapshot.selects.insert("transport", "http".into());
    assert_eq!(
        mcp_list_values(Some(&snapshot)),
        (
            "fs".to_string(),
            true,
            "https://mcp.example.test/mcp".to_string(),
            false
        ),
        "远程服务器：传输列是远程，值那一列显示地址"
    );
}

/// 计价表那四列费率（`FieldKind::Float`）只收数字和一个小数点，`timeout_secs`
/// 这种 `Integer` 列连小数点也不收；空串合法（清空重填）。
#[test]
fn numeric_cells_only_accept_numbers() {
    use super::is_number_text;

    assert!(is_number_text("", true));
    assert!(is_number_text("0", true));
    assert!(is_number_text("12.5", true));
    assert!(is_number_text(".5", true));
    assert!(!is_number_text("abc", true), "文字敲不进去");
    assert!(!is_number_text("12a", true));
    assert!(!is_number_text("1.2.3", true), "只允许一个小数点");
    assert!(!is_number_text("-1", true), "费率没有负的");

    assert!(is_number_text("60", false));
    assert!(!is_number_text("1.5", false));
    assert!(!is_number_text("x", false));
}

/// 计价表的键是模型 id，与 provider 无关：选择器的候选必须是去重后的扁平列表。
///
/// 分组（`provider_model_groups`）是主界面模型菜单要的「哪条路由 + 哪个模型」；
/// 计价表里同一个 id 配在两家套餐下只会变成两行一样的价格，用户还得先分清
/// 「这家套餐有没有配这个模型」。
#[test]
fn pricing_model_options_are_deduplicated_ids_without_providers() {
    use qcode_kernel::config::{Config, ModelEntry, ProviderConfig};

    let mut config = Config::default();
    config.providers.insert(
        "alpha".into(),
        ProviderConfig {
            models: vec![
                ModelEntry {
                    id: "shared-model".into(),
                    ..ModelEntry::default()
                },
                ModelEntry {
                    id: "alpha-only".into(),
                    ..ModelEntry::default()
                },
            ],
            ..ProviderConfig::default()
        },
    );
    config.providers.insert(
        "beta".into(),
        ProviderConfig {
            models: vec![ModelEntry {
                id: "shared-model".into(),
                ..ModelEntry::default()
            }],
            ..ProviderConfig::default()
        },
    );

    assert_eq!(
        crate::pricing_model_options(&config),
        vec!["alpha-only".to_string(), "shared-model".to_string()],
        "同一个 id 在两家 provider 下只出现一次，且不出现 provider 名"
    );
}

/// `[terminal] shell` 的候选：从「自动探测」（空值）开始、值不重复、选项上只
/// 写 shell 名字（完整路径放在悬停提示 `hint` 里），并且不能把用户手写的值
/// 弄丢——列表里没有它，进一次这一页就等于悄悄改掉了配置。
#[test]
fn terminal_shell_options_show_names_and_keep_the_configured_value() {
    let options = forms::terminal_shell_options("");
    let auto = options.first().expect("至少有一项");
    assert_eq!(auto.value, "", "第一项必须是自动探测（配置里的空串）");
    assert!(
        auto.hint.is_some(),
        "自动探测的悬停提示要说明它此刻会用到哪个 shell"
    );

    let mut seen = std::collections::BTreeSet::new();
    for option in &options {
        assert!(
            seen.insert(option.value.clone()),
            "重复的值: {}",
            option.value
        );
        // 选项上只写名字：值里不带路径分隔符，写上去的就是名字本身。
        assert!(
            !option.label.contains('/') && !option.label.contains('\\'),
            "选项文字不该是路径: {}",
            option.label
        );
        assert!(
            option.hint.is_some(),
            "每一项都要有悬停路径: {}",
            option.value
        );
    }

    // 配了一个本机探测不到的值：它仍然要出现在列表里，否则选中别的就回不去了。
    // 选项文字取文件名（`/opt/custom/mysh` → `mysh`），完整路径在 hint 里。
    let custom = "/opt/custom/mysh";
    let with_custom = forms::terminal_shell_options(custom);
    let last = with_custom.last().expect("至少有一项");
    assert_eq!(last.value, custom);
    assert_eq!(last.label, "mysh");
    assert_eq!(last.hint.as_deref(), Some(custom));

    // 空白等同于空串（`detect_with` 也是这么 trim 的），不该多出一项。
    let blank: Vec<String> = forms::terminal_shell_options("   ")
        .into_iter()
        .map(|option| option.value)
        .collect();
    let plain: Vec<String> = options.iter().map(|option| option.value.clone()).collect();
    assert_eq!(blank, plain);
}
