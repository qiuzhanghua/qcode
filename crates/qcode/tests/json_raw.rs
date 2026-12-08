//! `--json` hides provider_raw unless --include-raw is passed.

use std::process::Command;

fn run(data: &std::path::Path, extra: &[&str]) -> String {
    // 钉死配置：标题生成会再花一次模型调用（默认开启），在这条用例里只会多出
    // 噪声；`QCODE_CONFIG` 不钉时读的是开发者自己的配置。
    let config = data.join("config.toml");
    std::fs::write(&config, "[session_title]\nenabled = false\n").expect("write config");
    let output = Command::new(env!("CARGO_BIN_EXE_qc"))
        .env("QCODE_CONFIG", &config)
        .args(["run", "hi", "--provider", "mock", "--json"])
        .args(extra)
        .args(["--data-dir", data.to_str().expect("utf-8 path")])
        .output()
        .expect("run qc");
    assert!(
        output.status.success(),
        "qc failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn provider_raw_is_hidden_by_default_and_shown_on_request() {
    let dir = tempfile::tempdir().expect("temp dir");
    let plain = run(dir.path(), &[]);
    assert!(plain.contains("assistant_message"), "{plain}");
    assert!(
        !plain.contains("provider_raw"),
        "provider_raw leaked into default JSON:\n{plain}"
    );

    let raw_dir = tempfile::tempdir().expect("temp dir");
    let with_raw = run(raw_dir.path(), &["--include-raw"]);
    assert!(
        with_raw.contains("provider_raw"),
        "--include-raw did not include provider_raw:\n{with_raw}"
    );
}
