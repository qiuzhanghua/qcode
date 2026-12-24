use std::path::Path;
use std::sync::Arc;
#[cfg(unix)]
use std::time::Duration;

use qcode_core::event::ToolStatus;
use qcode_core::task::{Root, RootAccess};
use qcode_core::tool::{Tool, ToolContext};
use qcode_net::{Egress, EgressOptions};
use qcode_tools::fetch::WebFetch;
use qcode_tools::fs::{EditFile, ListDir, ReadFile, WriteFile};
use qcode_tools::patch::ApplyPatch;
use qcode_tools::shell::RunShell;
use serde_json::json;
#[cfg(unix)]
use tokio_util::sync::CancellationToken;

fn context(dir: &Path) -> ToolContext {
    ToolContext::for_test(dir.to_path_buf())
}

#[cfg(unix)]
#[tokio::test]
async fn rootless_shell_uses_the_turn_temp() {
    let workspace = tempfile::tempdir().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let expected = temp.path().canonicalize().unwrap();
    let ctx = ToolContext::for_test(workspace.path())
        .with_roots(Vec::new())
        .with_temp_dir(temp.path());

    let output = RunShell::default()
        .execute(&ctx, json!({"command": "pwd"}))
        .await
        .unwrap();
    assert!(output.output.contains(expected.to_str().unwrap()));
}

#[tokio::test]
async fn concurrent_edits_to_one_file_do_not_lose_updates() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = context(dir.path());
    let file = dir.path().join("log.txt");
    std::fs::write(&file, "base\n").unwrap();

    let mut tasks = Vec::new();
    for index in 0..8 {
        let ctx = ctx.clone();
        tasks.push(tokio::spawn(async move {
            EditFile
                .execute(
                    &ctx,
                    json!({
                        "path": "log.txt",
                        "old_string": "base",
                        "new_string": format!("base\nline-{index}")
                    }),
                )
                .await
        }));
    }
    for task in tasks {
        let output = task.await.unwrap().unwrap();
        assert_eq!(output.status, ToolStatus::Ok, "{}", output.output);
    }

    let content = std::fs::read_to_string(&file).unwrap();
    for index in 0..8 {
        assert!(
            content.contains(&format!("line-{index}")),
            "lost line-{index}: {content}"
        );
    }
}

#[tokio::test]
async fn file_tools_respect_alias_roots_and_readonly_access() {
    let code = tempfile::tempdir().unwrap();
    let docs = tempfile::tempdir().unwrap();
    std::fs::write(docs.path().join("guide.md"), "guide\n").unwrap();
    let ctx = ToolContext::for_test(code.path()).with_roots(vec![
        Root {
            id: "code".into(),
            label: "code".into(),
            path: code.path().to_path_buf(),
            access: RootAccess::ReadWrite,
            primary: true,
        },
        Root {
            id: "docs".into(),
            label: "docs".into(),
            path: docs.path().to_path_buf(),
            access: RootAccess::ReadOnly,
            primary: false,
        },
    ]);

    WriteFile
        .execute(&ctx, json!({"path": "@code/new.txt", "content": "new\n"}))
        .await
        .unwrap();
    assert!(code.path().join("new.txt").exists());

    let read = ReadFile
        .execute(&ctx, json!({"path": "@docs/guide.md"}))
        .await
        .unwrap();
    assert!(read.output.contains("guide"));

    let error = EditFile
        .execute(
            &ctx,
            json!({"path": "@docs/guide.md", "old_string": "guide", "new_string": "x"}),
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("read-only"));
}

#[tokio::test]
async fn write_read_edit_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = context(dir.path());

    WriteFile
        .execute(
            &ctx,
            json!({"path": "src/main.rs", "content": "fn main() {}\n"}),
        )
        .await
        .unwrap();

    let read = ReadFile
        .execute(&ctx, json!({"path": "src/main.rs"}))
        .await
        .unwrap();
    assert!(read.output.contains("1| fn main()"));

    EditFile
        .execute(
            &ctx,
            json!({
                "path": "src/main.rs",
                "old_string": "fn main()",
                "new_string": "fn run()"
            }),
        )
        .await
        .unwrap();

    let read = ReadFile
        .execute(&ctx, json!({"path": "src/main.rs"}))
        .await
        .unwrap();
    assert!(read.output.contains("fn run()"));
    assert!(!read.output.contains("fn main()"));
}

#[tokio::test]
async fn the_write_tools_record_what_they_changed() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = context(dir.path());

    // A new file is all additions against /dev/null.
    let created = WriteFile
        .execute(&ctx, json!({"path": "notes.md", "content": "one\ntwo\n"}))
        .await
        .unwrap();
    let diff = created.diff.expect("write_file records a diff");
    assert_eq!(diff.files.len(), 1);
    assert_eq!(diff.files[0].path, "notes.md");
    assert_eq!(diff.files[0].kind, qcode_core::event::DiffKind::Created);
    assert_eq!(diff.files[0].additions, 2);
    assert!(diff.patch.starts_with("--- /dev/null\n+++ b/notes.md\n"));

    // An edit has a real before/after and therefore a real hunk header.
    let edited = EditFile
        .execute(
            &ctx,
            json!({"path": "notes.md", "old_string": "two", "new_string": "2"}),
        )
        .await
        .unwrap();
    let diff = edited.diff.expect("edit_file records a diff");
    assert_eq!(diff.files[0].kind, qcode_core::event::DiffKind::Modified);
    assert_eq!((diff.files[0].additions, diff.files[0].deletions), (1, 1));
    assert!(diff.patch.contains("@@ -1,2 +1,2 @@"), "{}", diff.patch);
    assert!(diff.patch.contains("-two\n"));
    assert!(diff.patch.contains("+2\n"));

    // A read-only call has nothing to show.
    let read = ReadFile
        .execute(&ctx, json!({"path": "notes.md"}))
        .await
        .unwrap();
    assert!(read.diff.is_none());
}

#[tokio::test]
async fn apply_patch_reports_one_diff_per_file() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = context(dir.path());
    std::fs::write(dir.path().join("one.rs"), "fn main() {}\n").unwrap();

    let patch = "--- a/one.rs\n+++ b/one.rs\n@@ -1 +1 @@\n-fn main() {}\n+fn run() {}\n--- /dev/null\n+++ b/two.rs\n@@ -0,0 +1 @@\n+second\n";
    let output = ApplyPatch
        .execute(&ctx, json!({ "diff": patch }))
        .await
        .unwrap();

    let diff = output.diff.expect("apply_patch records a diff");
    assert_eq!(diff.files.len(), 2);
    assert_eq!(diff.files[0].path, "one.rs");
    assert_eq!(diff.files[0].kind, qcode_core::event::DiffKind::Modified);
    assert_eq!(diff.files[1].path, "two.rs");
    assert_eq!(diff.files[1].kind, qcode_core::event::DiffKind::Created);
    assert!(diff.patch.contains("--- a/one.rs"));
    // The new file is an addition: nothing on the left-hand side.
    assert!(diff.patch.contains("--- /dev/null"));
    assert!(diff.patch.contains("+++ b/two.rs"));
    // The file itself really changed.
    assert_eq!(
        std::fs::read_to_string(dir.path().join("one.rs")).unwrap(),
        "fn run() {}\n"
    );
}

#[tokio::test]
async fn edit_requires_unique_match() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = context(dir.path());
    WriteFile
        .execute(&ctx, json!({"path": "a.txt", "content": "x\nx\n"}))
        .await
        .unwrap();

    let output = EditFile
        .execute(
            &ctx,
            json!({"path": "a.txt", "old_string": "x", "new_string": "y"}),
        )
        .await
        .unwrap();
    assert_eq!(output.status, qcode_core::event::ToolStatus::Error);
    assert!(output.output.contains("appears 2 times"));
}

#[tokio::test]
async fn rejects_parent_directory_escape() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = context(dir.path());

    let error = WriteFile
        .execute(&ctx, json!({"path": "../escape.txt", "content": "nope"}))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("escapes"));
}

#[cfg(unix)]
#[tokio::test]
async fn rejects_symlink_escape() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();

    let ctx = context(dir.path());
    let error = WriteFile
        .execute(&ctx, json!({"path": "link/evil.txt", "content": "nope"}))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("escapes"));
}

#[tokio::test]
async fn list_dir_skips_build_directories() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = context(dir.path());
    std::fs::create_dir_all(dir.path().join("target")).unwrap();
    std::fs::create_dir_all(dir.path().join(".git")).unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), "pub fn x() {}\n").unwrap();

    let output = ListDir.execute(&ctx, json!({"path": "."})).await.unwrap();
    assert!(output.output.contains("src"));
    assert!(!output.output.contains("target"));
    assert!(!output.output.contains(".git"));
}

#[tokio::test]
async fn shell_reports_exit_code_and_scrubs_env() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = context(dir.path());

    // SAFETY: tests use a unique variable name; no other test reads it.
    unsafe { std::env::set_var("QCODE_TEST_SECRET", "sk-should-not-leak") };
    // `run_shell` uses a POSIX shell on Unix and PowerShell on Windows, so the
    // script has to be written for the platform it runs on.
    let script = if cfg!(windows) {
        "if ($env:QCODE_TEST_SECRET) { $env:QCODE_TEST_SECRET } else { Write-Output 'missing' }"
    } else {
        "printf '%s' \"${QCODE_TEST_SECRET:-missing}\""
    };
    let output = RunShell::default()
        .execute(&ctx, json!({ "command": script }))
        .await
        .unwrap();
    unsafe { std::env::remove_var("QCODE_TEST_SECRET") };

    assert!(output.output.contains("missing"));
    assert!(!output.output.contains("sk-should-not-leak"));
    assert_eq!(output.metadata.exit_code, Some(0));

    if let Ok(cargo_home) = std::env::var("CARGO_HOME") {
        let output = RunShell::default()
            .execute(
                &ctx,
                json!({"command": if cfg!(windows) {
                    "Write-Output $env:CARGO_HOME"
                } else {
                    "printf '%s' \"${CARGO_HOME:-missing}\""
                }}),
            )
            .await
            .unwrap();
        assert!(output.output.contains(&cargo_home));
    }

    let failed = RunShell::default()
        .execute(&ctx, json!({"command": "exit 3"}))
        .await
        .unwrap();
    assert_eq!(failed.metadata.exit_code, Some(3));
}

#[cfg(unix)]
fn process_alive(pid: i32) -> bool {
    // SAFETY: signal 0 only performs the permission/existence check.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// Wait for the background child's pid to appear, then cancel the run. Returns
/// the pid so the test can assert that it is gone.
#[cfg(unix)]
async fn cancel_once_child_is_running(pid_file: &Path, cancel: &CancellationToken) -> Option<i32> {
    for _ in 0..200 {
        if let Ok(text) = std::fs::read_to_string(pid_file)
            && let Ok(pid) = text.trim().parse::<i32>()
        {
            cancel.cancel();
            return Some(pid);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    None
}

#[cfg(unix)]
async fn wait_until_gone(pid: i32) -> bool {
    for _ in 0..150 {
        if !process_alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

#[cfg(unix)]
#[tokio::test]
async fn cancellation_kills_the_whole_process_group() {
    qcode_i18n::pin_for_tests();
    let dir = tempfile::tempdir().unwrap();
    let cancel = CancellationToken::new();
    let ctx = context(dir.path()).with_cancel(cancel.clone());
    let pid_file = dir.path().join("child.pid");

    let shell = RunShell::default();
    let run = shell.execute(
        &ctx,
        json!({"command": "sleep 30 & echo $! > child.pid; wait"}),
    );
    let (output, pid) = tokio::join!(run, cancel_once_child_is_running(&pid_file, &cancel));

    let output = output.unwrap();
    assert_eq!(output.status, ToolStatus::Cancelled);
    assert!(output.output.contains("用户已取消"));

    let pid = pid.expect("background child never wrote its pid");
    assert!(
        wait_until_gone(pid).await,
        "grandchild {pid} survived cancellation"
    );
}

#[tokio::test]
async fn web_fetch_goes_through_the_egress_proxy() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let server = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = server.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut socket, _) = server.accept().await.unwrap();
        let mut request = Vec::new();
        let mut chunk = [0u8; 1024];
        while !request.windows(4).any(|window| window == b"\r\n\r\n") {
            let read = socket.read(&mut chunk).await.unwrap();
            if read == 0 {
                return;
            }
            request.extend_from_slice(&chunk[..read]);
        }
        socket
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 5\r\n\r\nhello",
            )
            .await
            .unwrap();
    });

    let egress = Egress::start(EgressOptions {
        allow: vec![format!("127.0.0.1:{port}")],
        allow_private: true,
        ..EgressOptions::default()
    })
    .await
    .expect("egress");
    let ctx = context(Path::new(".")).with_network(Arc::new(egress));

    let output = WebFetch
        .execute(&ctx, json!({"url": format!("http://127.0.0.1:{port}/")}))
        .await
        .expect("fetch");
    assert_eq!(output.status, ToolStatus::Ok);
    assert!(output.output.contains("hello"), "{}", output.output);
}

#[cfg(unix)]
#[tokio::test]
async fn shell_receives_the_proxy_environment() {
    let egress = Egress::start(EgressOptions::default())
        .await
        .expect("egress");
    let proxy_url = egress.proxy_url().to_string();
    let ctx = context(Path::new(".")).with_network(Arc::new(egress));

    let output = RunShell::default()
        .execute(
            &ctx,
            json!({"command": "printf '%s' \"$HTTPS_PROXY\"", "timeout_secs": 10}),
        )
        .await
        .expect("shell");
    assert_eq!(output.status, ToolStatus::Ok, "{}", output.output);
    assert!(output.output.contains(&proxy_url), "{}", output.output);
}

/// `run_shell` rebuilds the confinement for the task's roots (ADR-0048 §2): the
/// read-write root accepts a file, the read-only root next to it refuses one.
///
/// The fixture lives under `$TMPDIR`, which the macOS profile keeps writable for
/// every task, so the read-only half only holds if the deny rule really wins
/// over its parent's allowance. Skips when `sandbox-exec` cannot be nested.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn shell_follows_the_root_matrix() {
    use qcode_tools::sandbox::{Sandbox, SandboxExec, SandboxNetwork};

    let base = tempfile::tempdir().unwrap();
    let base = base.path().canonicalize().unwrap();
    let rw = base.join("code");
    let ro = base.join("docs");
    for dir in [&rw, &ro] {
        std::fs::create_dir_all(dir).unwrap();
    }

    let seed = SandboxExec::new(&rw, SandboxNetwork::Deny).unwrap();
    if let Err(error) = seed.check() {
        let detail = error.to_string();
        assert!(
            detail.contains("Operation not permitted") || detail.contains("EPERM"),
            "sandbox-exec preflight failed: {detail}"
        );
        eprintln!("skipping: nested sandbox-exec is not permitted here: {detail}");
        return;
    }

    let ctx = ToolContext::for_test(base.clone()).with_roots(vec![
        Root {
            id: "code".into(),
            label: "code".into(),
            path: rw.clone(),
            access: RootAccess::ReadWrite,
            primary: true,
        },
        Root {
            id: "docs".into(),
            label: "docs".into(),
            path: ro.clone(),
            access: RootAccess::ReadOnly,
            primary: false,
        },
    ]);
    let shell = RunShell::new(Arc::new(seed));

    let inside = shell
        .execute(
            &ctx,
            json!({"command": format!("printf hi > '{}'", rw.join("ok.txt").display())}),
        )
        .await
        .expect("shell");
    assert_eq!(inside.metadata.exit_code, Some(0), "{}", inside.output);
    assert!(rw.join("ok.txt").is_file());

    let outside = shell
        .execute(
            &ctx,
            json!({"command": format!("printf hi > '{}'", ro.join("denied.txt").display())}),
        )
        .await
        .expect("shell");
    assert_ne!(
        outside.metadata.exit_code,
        Some(0),
        "read-only root accepted a write: {}",
        outside.output
    );
    assert!(!ro.join("denied.txt").exists());
}

/// 一次性的 `workspace_write` 提权（审批放行后写的 `ApprovalGrant`）只对**本次**
/// 调用生效：它会把只读 roots 临时改成可写，好让脚本真正能写进去；下一次没有
/// 授权的调用照旧被拒。反过来说，任务级的 `WorkspaceWrite` 预设**不是**提权——
/// 那种情况下只读标记必须保留（`shell_follows_the_root_matrix` 盯的就是这一半）。
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_one_off_escalation_widens_a_read_only_root_for_that_call_only() {
    use qcode_core::tool::ApprovalGrant;
    use qcode_core::write_scope::WriteScope;
    use qcode_tools::sandbox::{Sandbox, SandboxExec, SandboxNetwork};

    let base = tempfile::tempdir().unwrap();
    let base = base.path().canonicalize().unwrap();
    let rw = base.join("code");
    let ro = base.join("docs");
    for dir in [&rw, &ro] {
        std::fs::create_dir_all(dir).unwrap();
    }

    let seed = SandboxExec::new(&rw, SandboxNetwork::Deny).unwrap();
    if let Err(error) = seed.check() {
        let detail = error.to_string();
        assert!(
            detail.contains("Operation not permitted") || detail.contains("EPERM"),
            "sandbox-exec preflight failed: {detail}"
        );
        eprintln!("skipping: nested sandbox-exec is not permitted here: {detail}");
        return;
    }

    let roots = vec![
        Root {
            id: "code".into(),
            label: "code".into(),
            path: rw.clone(),
            access: RootAccess::ReadWrite,
            primary: true,
        },
        Root {
            id: "docs".into(),
            label: "docs".into(),
            path: ro.clone(),
            access: RootAccess::ReadOnly,
            primary: false,
        },
    ];
    let shell = RunShell::new(Arc::new(seed));
    let command = json!({"command": format!("printf hi > '{}'", ro.join("granted.txt").display())});

    // 提权只在「比任务当前范围更宽」时成立：任务预设是只读，一次性授权是
    // workspace_write —— 这才是引擎会发出的那一种组合。
    let escalated = ToolContext::for_test(base.clone())
        .with_roots(roots.clone())
        .with_preset(qcode_core::task::AccessPreset::ReadOnly)
        .with_grant(ApprovalGrant {
            shell_scope: Some(WriteScope::WorkspaceWrite),
            ..ApprovalGrant::default()
        });
    let output = shell
        .execute(&escalated, command.clone())
        .await
        .expect("shell");
    assert_eq!(
        output.metadata.exit_code,
        Some(0),
        "one-off escalation should widen the read-only root: {}",
        output.output
    );
    assert!(ro.join("granted.txt").is_file());

    // 没有授权的那一次照旧被拒（同一预设、同一 roots）。
    let plain = ToolContext::for_test(base.clone())
        .with_roots(roots)
        .with_preset(qcode_core::task::AccessPreset::ReadOnly);
    let denied = shell.execute(&plain, command).await.expect("shell");
    assert_ne!(
        denied.metadata.exit_code,
        Some(0),
        "the grant must not outlive the call: {}",
        denied.output
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_sampled_environment_reaches_the_command() {
    // ADR-0064: what the user's shell knows has to show up inside `run_shell`,
    // otherwise `JAVA_HOME`/`GOROOT` stay invisible to the agent.
    let settings = qcode_tools::shell_env::ShellSettings {
        env_command: "echo QCODE_SAMPLED=yes".to_string(),
        ..qcode_tools::shell_env::ShellSettings::default()
    };
    let cache = Arc::new(qcode_tools::shell_env::ShellEnvCache::new(settings));
    let workspace = tempfile::tempdir().unwrap();
    let ctx = ToolContext::for_test(workspace.path());

    let output = RunShell::with_env(Arc::new(qcode_tools::sandbox::NoSandbox), cache)
        .execute(&ctx, json!({"command": "printf '%s' \"$QCODE_SAMPLED\""}))
        .await
        .unwrap();
    assert!(
        output.output.contains("yes"),
        "the sampled variable should be visible: {}",
        output.output
    );
}

#[cfg(unix)]
#[tokio::test]
async fn turning_sampling_off_keeps_the_allow_list_behaviour() {
    let settings = qcode_tools::shell_env::ShellSettings {
        env_sampling: qcode_tools::shell_env::EnvSampling::Off,
        env_command: "echo QCODE_SAMPLED=yes".to_string(),
        ..qcode_tools::shell_env::ShellSettings::default()
    };
    let cache = Arc::new(qcode_tools::shell_env::ShellEnvCache::new(settings));
    let workspace = tempfile::tempdir().unwrap();
    let ctx = ToolContext::for_test(workspace.path());

    let output = RunShell::with_env(Arc::new(qcode_tools::sandbox::NoSandbox), cache)
        .execute(&ctx, json!({"command": "printf '%s' \"$QCODE_SAMPLED\""}))
        .await
        .unwrap();
    assert!(
        !output.output.contains("yes"),
        "sampling is off, so the variable must not exist: {}",
        output.output
    );
}

/// The real thing: sample the user's own shell, then read a variable back
/// through `run_shell`.
///
/// Ignored by default because it spawns the login shell (reads rc files, up to
/// `env_timeout_ms`) and the answer depends on the machine. Run it with
/// `cargo test -p qcode-tools --test tools -- --ignored real_shell`.
#[cfg(unix)]
#[tokio::test]
#[ignore = "spawns the real login shell"]
async fn the_real_shell_environment_reaches_the_command() {
    let cache = Arc::new(qcode_tools::shell_env::ShellEnvCache::new(
        qcode_tools::shell_env::ShellSettings::default(),
    ));
    let Some(sample) = cache.current() else {
        panic!("sampling failed: {:?}", cache.last_report());
    };

    // A variable the sample has and this test process does not: that difference
    // is the thing the injection carries. Values like `COT_SESSION_ID` change on
    // every shell, so the assertion is "the child sees it", not equality.
    let inherited = std::env::vars().collect::<std::collections::BTreeMap<_, _>>();
    let volatile = [
        "SESSION",
        "RANDOM",
        "PWD",
        "SHLVL",
        "TMPDIR",
        "TERM_SESSION",
    ];
    let stable = [
        "JAVA_HOME",
        "GOROOT",
        "COT_HOME",
        "CARGO_HOME",
        "NODE_HOME",
        "M2_HOME",
        "ANDROID_HOME",
    ];
    let pick = |wanted: &dyn Fn(&str) -> bool| {
        sample
            .vars()
            .iter()
            .find(|(name, value)| {
                !value.is_empty()
                    && wanted(name)
                    && !volatile.iter().any(|part| name.contains(part))
                    && inherited
                        .get(*name)
                        .map(|own| own != *value)
                        .unwrap_or(true)
            })
            .map(|(name, _)| name.clone())
    };
    let name = pick(&|name| stable.contains(&name))
        .or_else(|| pick(&|_| true))
        .unwrap_or_else(|| {
            panic!(
                "the sample ({:?}) is indistinguishable from this process; nothing to prove",
                sample.program()
            )
        });

    let workspace = tempfile::tempdir().unwrap();
    let ctx = ToolContext::for_test(workspace.path());
    let command = format!("printf '%s' \"${{{name}}}\"");
    let output = RunShell::with_env(Arc::new(qcode_tools::sandbox::NoSandbox), cache)
        .execute(&ctx, json!({ "command": command }))
        .await
        .unwrap();

    let printed = output
        .output
        .lines()
        .last()
        .unwrap_or_default()
        .trim()
        .to_string();
    assert!(
        !printed.is_empty(),
        "{name} from the sample should reach the command; got: {}",
        output.output
    );
}

/// A real 1x1 PNG, byte for byte.
fn png_bytes() -> Vec<u8> {
    vec![
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 218, 99, 252, 207, 192, 80,
        15, 0, 4, 133, 1, 128, 132, 169, 140, 33, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ]
}

/// A picture is something the model can look at, so `read_file` hands it over
/// as an image instead of refusing it as "binary" (ADR-0081).
#[tokio::test]
async fn read_file_returns_a_picture_as_an_image() {
    // Pinned here rather than borrowed from another test: `pin_for_tests` is
    // process-wide, and cargo does not promise that the test which calls it runs
    // first.
    qcode_i18n::pin_for_tests();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("shot.png"), png_bytes()).unwrap();
    let ctx = ToolContext::for_test(dir.path().to_path_buf());

    let output = ReadFile
        .execute(&ctx, json!({"path": "shot.png"}))
        .await
        .unwrap();

    assert_eq!(output.status, ToolStatus::Ok);
    assert_eq!(
        output.images.len(),
        1,
        "the picture has to reach the engine"
    );
    let image = &output.images[0];
    assert_eq!(image.mime_type, "image/png");
    assert_eq!(image.data, png_bytes());
    assert!(image.label.ends_with("shot.png"), "{}", image.label);
    // The text is what a text-only model sees, and what a human reads in the
    // transcript, so it has to say what happened.
    assert!(output.output.contains("image/png"), "{}", output.output);
    // 「字节」而不是 `bytes`：这句话跟着界面语言走（`tool.fs.image_returned`）。
    assert!(output.output.contains("字节"), "{}", output.output);
}

/// Detection is by content, not by name: the tool must not trust an extension
/// it never verified, in either direction.
#[tokio::test]
async fn read_file_detects_images_by_content_not_extension() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("disguised.dat"), png_bytes()).unwrap();
    std::fs::write(dir.path().join("lying.png"), "just text\n").unwrap();
    let ctx = ToolContext::for_test(dir.path().to_path_buf());

    let picture = ReadFile
        .execute(&ctx, json!({"path": "disguised.dat"}))
        .await
        .unwrap();
    assert_eq!(picture.images.len(), 1, "a PNG named .dat is still a PNG");

    let text = ReadFile
        .execute(&ctx, json!({"path": "lying.png"}))
        .await
        .unwrap();
    assert!(text.images.is_empty(), "text named .png is still text");
    assert!(text.output.contains("just text"), "{}", text.output);
}

/// Other binaries keep the old answer: the model must not be handed a JPEG of
/// garbage pretending to be a picture, and an .exe still says why it is refused.
#[tokio::test]
async fn read_file_still_refuses_non_image_binaries() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("blob.bin"), [0u8, 1, 2, 3, 0, 5]).unwrap();
    let ctx = ToolContext::for_test(dir.path().to_path_buf());

    let output = ReadFile
        .execute(&ctx, json!({"path": "blob.bin"}))
        .await
        .unwrap();

    assert!(output.images.is_empty());
    assert_eq!(output.status, ToolStatus::Error);
    assert!(output.output.contains("binary"), "{}", output.output);
}
