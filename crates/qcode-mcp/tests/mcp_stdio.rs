//! End-to-end tests against `tests/support/mcp_stub.rs`, a real child process
//! speaking newline-delimited JSON-RPC over stdio.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use qcode_core::event::ToolStatus;
use qcode_core::tool::{ApprovalClass, Tool, ToolContext};
use qcode_mcp::{McpConfig, McpServerConfig, connect_all};
use serde_json::json;
use tempfile::TempDir;

const STUB: &str = env!("CARGO_BIN_EXE_mcp-stub");

fn config(name: &str) -> McpServerConfig {
    McpServerConfig {
        name: name.to_string(),
        command: Some(STUB.to_string()),
        timeout_secs: 10,
        ..Default::default()
    }
}

/// Wrap a list of servers the way the config file would.
fn mcp(servers: Vec<McpServerConfig>) -> McpConfig {
    McpConfig {
        servers,
        ..Default::default()
    }
}

/// The stub advertises optional capabilities from `MCP_STUB_CAPS`, which is
/// exactly what proves `env` reaches the child process.
fn config_with_env(name: &str, env: &[(&str, &str)]) -> McpServerConfig {
    McpServerConfig {
        env: env
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        ..config(name)
    }
}

async fn connect(config: McpServerConfig) -> (TempDir, Vec<Arc<dyn Tool>>) {
    let dir = tempfile::tempdir().unwrap();
    let tools = connect_all(&mcp(vec![config]), dir.path(), dir.path(), &[]).await;
    (dir, tools)
}

fn find<'a>(tools: &'a [Arc<dyn Tool>], name: &str) -> &'a Arc<dyn Tool> {
    tools
        .iter()
        .find(|tool| tool.name() == name)
        .unwrap_or_else(|| panic!("missing tool {name}; have {:?}", names(tools)))
}

fn names(tools: &[Arc<dyn Tool>]) -> Vec<&str> {
    tools.iter().map(|tool| tool.name()).collect()
}

#[tokio::test]
async fn lists_tools_with_server_prefix_and_schema() {
    let (dir, tools) = connect(config("stub")).await;
    assert_eq!(tools.len(), 7, "got {:?}", names(&tools));
    assert!(names(&tools).contains(&"mcp__stub__echo"));

    let echo = find(&tools, "mcp__stub__echo");
    let spec = echo.spec();
    assert_eq!(spec.name, "mcp__stub__echo");
    assert!(spec.description.contains("Echo the message"));
    assert_eq!(spec.parameters["type"], "object");

    // MCP tools are external code: the default is ask, never allow.
    let context = ToolContext::for_test(dir.path());
    assert_eq!(echo.approval(&context, &json!({})), ApprovalClass::External);
}

#[tokio::test]
async fn calls_a_tool_and_renders_text() {
    let (dir, tools) = connect(config("stub")).await;
    let echo = find(&tools, "mcp__stub__echo").clone();
    let context = ToolContext::for_test(dir.path());

    let output = echo
        .execute(&context, json!({"message": "hello"}))
        .await
        .unwrap();
    assert_eq!(output.status, ToolStatus::Ok);
    assert_eq!(output.output, "[mcp:stub]\nhello");
}

#[tokio::test]
async fn tool_error_flag_becomes_error_status() {
    let (dir, tools) = connect(config("stub")).await;
    let fail = find(&tools, "mcp__stub__fail").clone();
    let context = ToolContext::for_test(dir.path());

    let output = fail.execute(&context, json!({})).await.unwrap();
    assert_eq!(output.status, ToolStatus::Error);
    assert!(output.output.contains("boom"));
}

#[tokio::test]
async fn large_output_is_truncated() {
    let (dir, tools) = connect(config("stub")).await;
    let big = find(&tools, "mcp__stub__big").clone();
    let context = ToolContext::for_test(dir.path());

    let output = big.execute(&context, json!({})).await.unwrap();
    assert_eq!(output.status, ToolStatus::Ok);
    assert!(output.metadata.truncated);
    assert!(output.output.contains("truncated"));
    assert!(output.output.len() < 33 * 1024);
}

#[tokio::test]
async fn server_crash_becomes_a_tool_error() {
    let (dir, tools) = connect(config("stub")).await;
    let crash = find(&tools, "mcp__stub__crash").clone();
    let context = ToolContext::for_test(dir.path());

    let output = crash.execute(&context, json!({})).await.unwrap();
    assert_eq!(output.status, ToolStatus::Error);
    assert!(output.output.contains("failed"));
}

#[tokio::test]
async fn request_timeout_becomes_a_tool_error() {
    let mut config = config("stub");
    config.timeout_secs = 1;
    let (dir, tools) = connect(config).await;
    let hang = find(&tools, "mcp__stub__hang").clone();
    let context = ToolContext::for_test(dir.path());

    let started = Instant::now();
    let output = hang.execute(&context, json!({})).await.unwrap();
    assert_eq!(output.status, ToolStatus::Error);
    assert!(output.output.contains("timed out"));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn cancellation_becomes_cancelled_without_responses() {
    let mut config = config("stub");
    config.timeout_secs = 30;
    let (dir, tools) = connect(config).await;
    let hang = find(&tools, "mcp__stub__hang").clone();
    let cancel = tokio_util::sync::CancellationToken::new();
    let canceller = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        canceller.cancel();
    });
    let context = ToolContext::for_test(dir.path()).with_cancel(cancel);

    let output = hang.execute(&context, json!({})).await.unwrap();
    assert_eq!(output.status, ToolStatus::Cancelled);
}

#[tokio::test]
async fn malformed_result_is_an_error_not_a_hang() {
    let mut config = config("stub");
    config.timeout_secs = 2;
    let (dir, tools) = connect(config).await;
    let bad = find(&tools, "mcp__stub__badresult").clone();
    let context = ToolContext::for_test(dir.path());

    let started = Instant::now();
    let output = bad.execute(&context, json!({})).await.unwrap();
    assert_eq!(output.status, ToolStatus::Error);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn disabled_and_missing_servers_degrade_to_no_tools() {
    let dir = tempfile::tempdir().unwrap();

    let mut disabled = config("off");
    disabled.enabled = false;
    let missing = McpServerConfig {
        name: "missing".to_string(),
        command: Some(dir.path().join("does-not-exist").display().to_string()),
        timeout_secs: 2,
        ..Default::default()
    };

    let tools = connect_all(&mcp(vec![disabled, missing]), dir.path(), dir.path(), &[]).await;
    assert!(tools.is_empty(), "got {:?}", names(&tools));
    assert!(Path::new(STUB).exists());
}

#[tokio::test]
async fn a_confine_decides_how_the_server_is_started() {
    let dir = tempfile::tempdir().unwrap();
    let seen = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let recorder = seen.clone();
    let confine: Box<qcode_mcp::Confine> = Box::new(move |program, args, cwd, _grant| {
        recorder.lock().unwrap().push(format!(
            "{} {:?} {}",
            program.to_string_lossy(),
            args,
            cwd.display()
        ));
        let mut command = std::process::Command::new(program);
        command.args(args).current_dir(cwd);
        Ok(command)
    });
    let tools = qcode_mcp::connect_all_with(
        &mcp(vec![config("stub")]),
        dir.path(),
        dir.path(),
        &[],
        qcode_mcp::ConnectOptions::with_confine(confine.as_ref()),
    )
    .await;

    assert_eq!(tools.len(), 7, "got {:?}", names(&tools));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(seen[0].starts_with(STUB), "{seen:?}");
}

/// `[mcp] sandbox = "off"` is the crate-wide default, so a server left on
/// `inherit` must start unconfined, while one that spells out `confine` still
/// goes through the sandbox.
#[tokio::test]
async fn the_global_sandbox_default_reaches_a_server_that_inherits() {
    let dir = tempfile::tempdir().unwrap();
    let seen = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let recorder = seen.clone();
    let confine: Box<qcode_mcp::Confine> = Box::new(move |program, args, cwd, _grant| {
        recorder
            .lock()
            .unwrap()
            .push(program.to_string_lossy().into_owned());
        let mut command = std::process::Command::new(program);
        command.args(args).current_dir(cwd);
        Ok(command)
    });
    let mut explicit = config("explicit");
    explicit.sandbox = Some(qcode_mcp::McpSandboxMode::Confine);

    let mut global_off = mcp(vec![config("inherit"), explicit]);
    global_off.sandbox = qcode_mcp::McpSandboxMode::Off;
    let tools = qcode_mcp::connect_all_with(
        &global_off,
        dir.path(),
        dir.path(),
        &[],
        qcode_mcp::ConnectOptions::with_confine(confine.as_ref())
            .with_sandbox_default(global_off.sandbox),
    )
    .await;

    assert_eq!(tools.len(), 14, "got {:?}", names(&tools));
    assert_eq!(
        seen.lock().unwrap().len(),
        1,
        "only the server that says `confine` may go through the sandbox"
    );
}

#[tokio::test]
async fn a_confine_that_refuses_the_server_skips_it() {
    let dir = tempfile::tempdir().unwrap();
    let refuse: Box<qcode_mcp::Confine> = Box::new(|_, _, _, _| Err("no sandbox here".to_string()));
    let tools = qcode_mcp::connect_all_with(
        &mcp(vec![config("stub")]),
        dir.path(),
        dir.path(),
        &[],
        qcode_mcp::ConnectOptions::with_confine(refuse.as_ref()),
    )
    .await;
    assert!(tools.is_empty());
}

#[tokio::test]
async fn a_server_without_resources_or_prompts_gets_no_extra_tools() {
    let (_, tools) = connect(config("stub")).await;
    assert_eq!(tools.len(), 7, "got {:?}", names(&tools));
    assert!(!names(&tools).contains(&"mcp__stub__list_resources"));
}

#[tokio::test]
async fn env_reaches_the_server_and_unlocks_resources_and_prompts() {
    let server = config_with_env("stub", &[("MCP_STUB_CAPS", "tools,resources,prompts")]);
    let (dir, tools) = connect(server).await;
    let names = names(&tools);
    for expected in [
        "mcp__stub__list_resources",
        "mcp__stub__read_resource",
        "mcp__stub__list_prompts",
        "mcp__stub__get_prompt",
    ] {
        assert!(
            names.contains(&expected),
            "missing {expected}; have {names:?}"
        );
    }

    let context = ToolContext::for_test(dir.path());
    let read = find(&tools, "mcp__stub__read_resource").clone();
    let output = read
        .execute(&context, json!({"uri": "file:///notes.md"}))
        .await
        .unwrap();
    assert_eq!(output.status, ToolStatus::Ok);
    assert!(output.output.contains("from the stub"), "{}", output.output);

    // A missing uri is a tool error, not a panic or a silent empty result.
    let output = read.execute(&context, json!({})).await.unwrap();
    assert_eq!(output.status, ToolStatus::Error);
    assert!(output.output.contains("uri"), "{}", output.output);

    let prompt = find(&tools, "mcp__stub__get_prompt").clone();
    let output = prompt
        .execute(&context, json!({"name": "greet"}))
        .await
        .unwrap();
    assert_eq!(output.status, ToolStatus::Ok);
    assert!(
        output.output.contains("hello from greet"),
        "{}",
        output.output
    );
}

/// ADR-0108 §2: the skills declaration is read from the handshake, and only
/// servers that made it show up.
///
/// The point of asserting on `skill_servers` rather than on the raw
/// capabilities is that the caller needs the *name*, and the name must be the
/// config's (`stub`), never the server's self-reported `serverInfo.name`
/// (`mcp-stub`, which the stub sends deliberately differently).
#[tokio::test]
async fn a_server_that_declares_skills_is_named_by_its_config_label() {
    let dir = tempfile::tempdir().unwrap();
    let connection = qcode_mcp::connect_detailed(
        &mcp(vec![
            config_with_env("stub", &[("MCP_STUB_CAPS", "tools,skills")]),
            config("plain"),
        ]),
        dir.path(),
        dir.path(),
        &[],
        qcode_mcp::ConnectOptions::default(),
    )
    .await;

    assert_eq!(
        connection.skill_servers,
        vec!["stub".to_string()],
        "only the declaring server, labelled the way the config names it"
    );
    assert!(
        !connection
            .skill_servers
            .iter()
            .any(|name| name == "mcp-stub"),
        "the server's own serverInfo.name must never become the label"
    );
}

#[tokio::test]
async fn no_declaration_means_no_skill_servers() {
    let dir = tempfile::tempdir().unwrap();
    let connection = qcode_mcp::connect_detailed(
        &mcp(vec![config("plain")]),
        dir.path(),
        dir.path(),
        &[],
        qcode_mcp::ConnectOptions::default(),
    )
    .await;
    assert!(connection.skill_servers.is_empty());
}
