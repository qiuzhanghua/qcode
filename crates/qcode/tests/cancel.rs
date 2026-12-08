//! End-to-end cancellation: a real `qc` process talking to a server that
//! accepts the connection and then never answers. Covers Ctrl-C (exit 130)
//! and the whole-turn `--timeout` (exit 124); both must end the turn as
//! `cancelled` instead of hanging.

use std::io::Read;
use std::net::{SocketAddr, TcpListener};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

fn wait_for_exit(child: &mut Child, limit: Duration) -> std::process::ExitStatus {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().expect("try_wait") {
            return status;
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            panic!("qc did not exit within {limit:?}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Accept one connection, never answer it, and signal once the request is in
/// flight. That is exactly when cancellation has to work.
fn silent_server() -> (SocketAddr, Receiver<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    let (accepted_tx, accepted_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut buffer = [0u8; 4096];
        let _ = stream.read(&mut buffer);
        let _ = accepted_tx.send(());
        std::thread::sleep(Duration::from_secs(30));
    });
    (addr, accepted_rx)
}

fn spawn_qc(addr: SocketAddr, dir: &Path, extra: &[&str]) -> Child {
    let config = dir.join("config.toml");
    // Keyless local server: no API key is needed for this fake endpoint. The
    // sandbox is pinned off so the test does not depend on the host being able
    // to apply Landlock — a nested container cannot, and the default backend
    // would abort `qc` before it ever dials this fake server.
    std::fs::write(
        &config,
        "[sandbox]\nmode = \"none\"\n\n[providers.openai]\napi_key_env = \"\"\n\n\
         # 标题生成会再花一次模型调用，把假服务器的应答顺序打乱。\n\
         [session_title]\nenabled = false\n",
    )
    .expect("write config");

    let mut args: Vec<String> = [
        "run",
        "hi",
        "--provider",
        "openai",
        "--model",
        "test-model",
        "--base-url",
        &format!("http://{addr}/v1"),
        "--json",
        "--config",
        config.to_str().expect("utf-8 config path"),
        "--data-dir",
        dir.join("data").to_str().expect("utf-8 data path"),
    ]
    .iter()
    .map(|arg| arg.to_string())
    .collect();
    args.extend(extra.iter().map(|arg| arg.to_string()));

    Command::new(env!("CARGO_BIN_EXE_qc"))
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn qc")
}

fn drain(child: &mut Child) -> (String, String) {
    let mut stdout = String::new();
    child
        .stdout
        .take()
        .expect("stdout piped")
        .read_to_string(&mut stdout)
        .expect("read stdout");
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .expect("stderr piped")
        .read_to_string(&mut stderr)
        .expect("read stderr");
    (stdout, stderr)
}

#[test]
fn ctrl_c_cancels_an_inflight_request() {
    let (addr, accepted_rx) = silent_server();
    let dir = tempfile::tempdir().expect("temp dir");
    let mut child = spawn_qc(addr, dir.path(), &[]);

    accepted_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("qc never opened a connection");

    let signal = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .expect("send SIGINT");
    assert!(signal.success(), "kill -INT failed");

    let status = wait_for_exit(&mut child, Duration::from_secs(10));
    let (stdout, stderr) = drain(&mut child);

    assert_eq!(
        status.code(),
        Some(130),
        "unexpected exit; stderr:\n{stderr}"
    );
    assert!(
        stdout.contains(r#""type":"turn_ended""#),
        "no turn_ended event in:\n{stdout}"
    );
    assert!(
        stdout.contains(r#""status":"cancelled""#),
        "turn was not marked cancelled in:\n{stdout}"
    );
    assert!(
        stderr.contains("[cancelled]"),
        "missing cancellation notice in:\n{stderr}"
    );
}

#[test]
fn timeout_cancels_the_turn() {
    let (addr, accepted_rx) = silent_server();
    let dir = tempfile::tempdir().expect("temp dir");
    let started = Instant::now();
    let mut child = spawn_qc(addr, dir.path(), &["--timeout", "1"]);

    accepted_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("qc never opened a connection");

    let status = wait_for_exit(&mut child, Duration::from_secs(10));
    let elapsed = started.elapsed();
    let (stdout, stderr) = drain(&mut child);

    assert_eq!(
        status.code(),
        Some(124),
        "unexpected exit; stderr:\n{stderr}"
    );
    assert!(
        elapsed < Duration::from_secs(6),
        "timeout took {elapsed:?}; the deadline did not fire"
    );
    assert!(
        stdout.contains(r#""status":"cancelled""#),
        "turn was not marked cancelled in:\n{stdout}"
    );
    assert!(
        stderr.contains("[timeout]"),
        "missing timeout notice in:\n{stderr}"
    );
}
