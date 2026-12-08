//! Offline CLI smoke for `todo_write`: the mock scenario writes a checklist,
//! the event log records it, and the renderer/model can see the state.

use std::process::{Command, Stdio};

#[test]
fn mock_todo_scenario_writes_a_checklist() {
    let dir = tempfile::tempdir().expect("temp dir");
    // 钉死配置：标题生成会再花一次模型调用（默认开启），把 mock 按顺序发出的
    // 脚本吃掉一条；`QCODE_CONFIG` 不钉时读的是开发者自己的配置。
    std::fs::write(
        dir.path().join("config.toml"),
        "[session_title]\nenabled = false\n",
    )
    .expect("write config");
    let output = Command::new(env!("CARGO_BIN_EXE_qc"))
        // 断言比对的是 mock provider 的夹具文本，而夹具跟着 UI 语言走
        // （I18N.md 不变量 5：测试进程钉 `zh-CN`）。
        .env("QCODE_LANG", "zh-CN")
        .env("QCODE_CONFIG", dir.path().join("config.toml"))
        .args([
            "run",
            "demo",
            "--provider",
            "mock-todo",
            "--json",
            "--data-dir",
            dir.path().to_str().expect("utf-8 path"),
        ])
        .stdin(Stdio::null())
        .output()
        .expect("run qc");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "qc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        stdout.contains(r#""name":"todo_write""#),
        "no todo_write call in:\n{stdout}"
    );
    assert!(
        stdout.contains("[x] 读 SPEC 的工具契约"),
        "checklist missing from the tool result:\n{stdout}"
    );
    assert!(
        stdout.contains("[~] 实现 todo_write"),
        "in-progress item missing:\n{stdout}"
    );
    assert!(
        stdout.contains("待办清单已更新。"),
        "the model did not continue after the tool result:\n{stdout}"
    );
    assert!(
        stdout.contains(r#""status":"completed""#),
        "turn did not complete:\n{stdout}"
    );
}
