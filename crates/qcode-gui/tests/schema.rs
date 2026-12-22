use std::collections::BTreeSet;

use qcode_gui::forms::{FIELDS, GUI_FIELDS, Page, TABLES};

#[test]
fn every_known_config_key_has_a_control() {
    let known = qcode_kernel::config::known_keys();
    let sections: BTreeSet<&str> = known.iter().map(|(section, _)| *section).collect();
    let mut missing = Vec::new();
    for (section, keys) in known {
        for key in *keys {
            // `version` 与 `schema`：前者是内部版本号，后者是 `qc config init`
            // 写入的文件格式标记——都不该由用户表单编辑。
            if *key == "version"
                || *key == "schema"
                || (section.is_empty() && sections.contains(key))
            {
                continue;
            }
            // V2.1: `default_provider` and `[default-model]` no longer have
            // form controls — the default is pinned per provider card
            // ("设为默认") and via "切即默认"; the keys stay known for
            // read-compatibility (no unknown-key warnings on old configs).
            let auto_managed = (section.is_empty() && *key == "default_provider")
                || (*section == "default-model" && matches!(*key, "provider" | "model"))
                // `[schedules.<name>]` is a table of tables keyed by a name the
                // user invents (cron, prompt, task, overlap, timeout). A form
                // cannot invent keys, so it is edited in the config file; the
                // sidebar shows the run state (ADR-0059 §1).
                || (section.is_empty() && *key == "schedules")
                // ADR-0065: `[network] mode` / `enabled` were folded into the
                // authoritative `[sandbox] network`. The page shows only the
                // latter; old files keep working through the loader's fallback
                // (`Config::network_mode_with`), and a save never rewrites the
                // legacy keys, so they need no control.
                || (*section == "network" && matches!(*key, "mode" | "enabled"))
                // ADR-0110 §6: `[skills] disabled` is owned by the 技能 list's
                // per-skill switches, not by a field — it is a set of names
                // discovered at runtime, which `FieldSpec` cannot express
                // (a text box would be a worse editor than the switches).
                || (*section == "skills" && *key == "disabled")
                // 会话标题的调参旋钮：设置页只留 `enabled` 与 `max_title_bytes`
                // 两个控件，其余 9 项走内置默认值。键仍留在 known_keys 里：
                // 老配置不告警，手改 config.toml 仍生效（同 `[network] mode`）。
                || (*section == "session_title"
                    && matches!(
                        *key,
                        "fallback_max_words"
                            | "fallback_max_bytes"
                            | "max_input_bytes"
                            | "max_output_tokens"
                            | "timeout_ms"
                            | "target_words"
                            | "target_cjk_chars"
                            | "provider"
                            | "model"
                    ));
            if auto_managed {
                continue;
            }
            let path: Vec<&str> = if section.is_empty() {
                vec![key]
            } else {
                vec![section, key]
            };
            let scalar = FIELDS.iter().any(|field| field.path == path);
            let table = TABLES.iter().any(|table| table.path == path);
            if !scalar && !table {
                missing.push(path.join("."));
            }
        }
    }
    assert!(missing.is_empty(), "missing form controls: {missing:?}");
}

#[test]
fn every_page_has_a_title_and_some_control() {
    for page in Page::ALL {
        assert!(!page.title().is_empty());
    }
    for page in Page::ALL
        .into_iter()
        .filter(|page| !matches!(page, Page::Welcome | Page::Review))
    {
        let fields = FIELDS.iter().filter(|field| field.page == page).count();
        let tables = TABLES.iter().filter(|table| table.page == page).count();
        let gui = GUI_FIELDS.iter().filter(|field| field.page == page).count();
        assert!(fields + tables + gui > 0, "{page:?} has no controls");
    }
}

#[test]
fn paths_and_labels_are_unique() {
    let mut paths = std::collections::BTreeSet::new();
    for field in FIELDS.iter().chain(GUI_FIELDS) {
        assert!(paths.insert(field.path), "duplicate field {:?}", field.path);
        assert!(!field.label.is_empty());
    }
    let mut tables = std::collections::BTreeSet::new();
    for table in TABLES {
        assert!(
            tables.insert(table.path),
            "duplicate table {:?}",
            table.path
        );
        assert!(!table.columns.is_empty());
    }
}
