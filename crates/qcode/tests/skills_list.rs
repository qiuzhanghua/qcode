//! `qc skills list` walks the configured roots and reports what it found.

use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

fn write_skill(root: &Path, name: &str, description: &str) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: {description}\n---\n\nbody\n"),
    )
    .unwrap();
}

fn list(config: &Path, workspace: &Path, home: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_qc"))
        .args(["skills", "list", "--config"])
        .arg(config)
        .current_dir(workspace)
        .env("HOME", home)
        // 钉住语言（ADR-0105 §6）：`skills list` 的标题行现在跟随 `[ui] language` /
        // `QCODE_LANG`。技能名与 `[global]` 这类来源标签不翻，所以只有计数行要改。
        .env("QCODE_LANG", "zh-CN")
        .output()
        .expect("run qc");
    assert!(
        output.status.success(),
        "qc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).to_string()
}

/// 没有家目录的那一路：内置技能包跟着 `<data_dir>`（家目录下）走，所以家目录
/// 解析不出来时发现链里只剩 imported / project 两个根。用于覆盖「没有发现技能」
/// 那一支——8cb8125 之后它不再是空 workspace 的默认状态。
fn list_without_home(config: &Path, workspace: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_qc"))
        .args(["skills", "list", "--config"])
        .arg(config)
        .current_dir(workspace)
        .env_remove("HOME")
        // Windows 上 `real_home` 先看 USERPROFILE。
        .env_remove("USERPROFILE")
        .env_remove("XDG_DATA_HOME")
        .env_remove("QCODE_DATA_DIR")
        .env("QCODE_LANG", "zh-CN")
        .output()
        .expect("run qc");
    assert!(
        output.status.success(),
        "qc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).to_string()
}

#[test]
fn lists_global_configured_and_project_roots() {
    let home = TempDir::new().unwrap();
    let workspace = TempDir::new().unwrap();
    let extra = TempDir::new().unwrap();

    write_skill(
        &home.path().join(".agents/skills"),
        "global-one",
        "from the npx skills global root",
    );
    write_skill(
        &home.path().join(".config/agents/skills"),
        "global-two",
        "from the universal agent root",
    );
    write_skill(extra.path(), "delta", "from an absolute config root");
    write_skill(
        &home.path().join("home-skills"),
        "tilde",
        "from a tilde config root",
    );
    write_skill(
        &workspace.path().join(".agents/skills"),
        "project-agents",
        "from the project agents root",
    );
    write_skill(
        &workspace.path().join(".qcode/skills"),
        "project-skill",
        "from the qcode project root",
    );

    let config = workspace.path().join("config.toml");
    std::fs::write(
        &config,
        // Literal strings: a Windows path's backslashes are not escapes there.
        format!(
            "[skills]\nroots = ['{}', '~/home-skills']\n",
            extra.path().display()
        ),
    )
    .unwrap();

    let stdout = list(&config, workspace.path(), home.path());
    assert!(stdout.contains("global-one  [global]"), "{stdout}");
    assert!(stdout.contains("global-two  [global]"), "{stdout}");
    assert!(stdout.contains("delta  [config]"), "{stdout}");
    assert!(stdout.contains("tilde  [config]"), "{stdout}");
    assert!(stdout.contains("project-agents  [project]"), "{stdout}");
    assert!(stdout.contains("project-skill  [project]"), "{stdout}");

    // 内置技能包（`template/skill/`，8cb8125 起）是发现链最低优先级来源，也会
    // 出现在这份列表里。总数 = 上面 6 个 + 内置的个数，内置个数不写死——
    // 加一个技能包不该让这条断言红。
    let builtin = stdout.matches("  [builtin]  ").count();
    assert!(builtin > 0, "内置技能没有出现在列表里:\n{stdout}");
    assert!(
        stdout.contains("brainstorming  [builtin]"),
        "内置技能包应带 [builtin] 标签:\n{stdout}"
    );
    assert!(
        stdout.contains(&format!("{} 个技能", 6 + builtin)),
        "总数应为 6 个自定义 + {builtin} 个内置:\n{stdout}"
    );
}

/// ADR-0108 §7: this command must not connect to MCP servers, so it cannot
/// list what they serve — but it can say how many would contribute. Without
/// that line, turning `[skills] mcp = true` on and seeing nothing looks broken.
#[test]
fn points_at_servers_that_would_contribute_skills() {
    let home = TempDir::new().unwrap();
    let workspace = TempDir::new().unwrap();
    let config = workspace.path().join("config.toml");

    std::fs::write(
        &config,
        "[[mcp.servers]]\nname = \"github\"\ncommand = \"/bin/true\"\nskills = true\n",
    )
    .unwrap();
    let stdout = list(&config, workspace.path(), home.path());
    assert!(stdout.contains("另有 1 个 MCP 服务器"), "{stdout}");
    assert!(stdout.contains("qc doctor"), "{stdout}");

    // The default: a configured server without the per-server switch inherits
    // `[skills] mcp = false`, so there is nothing to explain.
    std::fs::write(
        &config,
        "[[mcp.servers]]\nname = \"github\"\ncommand = \"/bin/true\"\n",
    )
    .unwrap();
    let stdout = list(&config, workspace.path(), home.path());
    assert!(!stdout.contains("另有"), "{stdout}");
}

#[test]
fn reports_disabled_and_empty_discovery() {
    let home = TempDir::new().unwrap();
    let workspace = TempDir::new().unwrap();
    let config = workspace.path().join("config.toml");

    // 8cb8125 起内置技能包（`template/skill/`）总是被物化到 `<data_dir>/skills/builtin`
    // 并参与发现，所以「一个都没有」不再是有家目录时的状态——那一支只在解不出家目录
    // 时还能走到（内置根与 global/user 根都跟着家目录走）。
    std::fs::write(&config, "").unwrap();
    let stdout = list_without_home(&config, workspace.path());
    assert!(stdout.contains("没有发现技能"), "{stdout}");
    assert!(stdout.contains("[project]"), "{stdout}");

    // 有家目录时：发现链里有内置技能，空发现那一支不出现。
    let stdout = list(&config, workspace.path(), home.path());
    assert!(!stdout.contains("没有发现技能"), "{stdout}");
    assert!(stdout.contains("[builtin]"), "{stdout}");

    std::fs::write(&config, "[skills]\nenabled = false\n").unwrap();
    let stdout = list(&config, workspace.path(), home.path());
    assert!(stdout.contains("技能已关闭"), "{stdout}");
}
