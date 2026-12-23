/// The tools print paths with the platform separator, so expectations do too.
fn p(path: &str) -> String {
    path.replace('/', std::path::MAIN_SEPARATOR_STR)
}

use qcode_core::tool::{Tool, ToolContext};
use qcode_tools::search::{GlobTool, GrepTool};
use serde_json::json;

fn workspace() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::create_dir_all(dir.path().join("target")).unwrap();
    std::fs::create_dir_all(dir.path().join("ignored")).unwrap();
    std::fs::write(dir.path().join(".gitignore"), "target/\nignored/\n").unwrap();
    std::fs::write(
        dir.path().join("src/main.rs"),
        "fn main() {\n    let needle = 1;\n}\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), "pub fn helper() {}\n").unwrap();
    std::fs::write(dir.path().join("target/generated.rs"), "needle\n").unwrap();
    std::fs::write(dir.path().join("ignored/skip.rs"), "needle\n").unwrap();
    std::fs::write(dir.path().join("src/blob.bin"), b"needle\0binary").unwrap();
    dir
}

fn context(dir: &tempfile::TempDir) -> ToolContext {
    ToolContext::for_test(dir.path())
}

#[tokio::test]
async fn glob_respects_gitignore_and_build_dirs() {
    let dir = workspace();
    let ctx = context(&dir);

    let output = GlobTool
        .execute(&ctx, json!({"pattern": "**/*.rs"}))
        .await
        .unwrap();

    assert!(output.output.contains(&p("src/main.rs")));
    assert!(output.output.contains(&p("src/lib.rs")));
    assert!(!output.output.contains(&p("target/generated.rs")));
    assert!(!output.output.contains(&p("ignored/skip.rs")));
}

#[tokio::test]
async fn glob_without_slash_matches_basenames() {
    let dir = workspace();
    let ctx = context(&dir);

    let output = GlobTool
        .execute(&ctx, json!({"pattern": "*.rs"}))
        .await
        .unwrap();
    assert!(output.output.contains(&p("src/main.rs")));
}

#[tokio::test]
async fn grep_reports_path_and_line() {
    let dir = workspace();
    let ctx = context(&dir);

    let output = GrepTool
        .execute(&ctx, json!({"pattern": "needle"}))
        .await
        .unwrap();

    assert!(output.output.contains(&p("src/main.rs:2:")));
    assert!(!output.output.contains(&p("target/generated.rs")));
    assert!(!output.output.contains(&p("ignored/skip.rs")));
    assert!(!output.output.contains(&p("blob.bin")));
}

#[tokio::test]
async fn grep_supports_context_lines() {
    let dir = workspace();
    let ctx = context(&dir);

    let output = GrepTool
        .execute(&ctx, json!({"pattern": "needle", "context": 1}))
        .await
        .unwrap();

    assert!(output.output.contains(&p("src/main.rs:2:")));
    assert!(output.output.contains(&p("src/main.rs-1-fn main()")));
    assert!(output.output.contains(&p("src/main.rs-3-}")));
}

#[tokio::test]
async fn grep_filters_by_glob() {
    let dir = workspace();
    let ctx = context(&dir);

    let output = GrepTool
        .execute(&ctx, json!({"pattern": "needle", "glob": "**/main.rs"}))
        .await
        .unwrap();

    assert!(output.output.contains(&p("src/main.rs:2:")));
    assert!(!output.output.contains(&p("lib.rs")));
}

#[tokio::test]
async fn grep_reports_no_matches() {
    let dir = workspace();
    let ctx = context(&dir);

    let output = GrepTool
        .execute(&ctx, json!({"pattern": "definitely-not-here"}))
        .await
        .unwrap();
    assert!(output.metadata.no_matches);
    assert!(output.output.contains("`definitely-not-here`"));
    assert!(output.output.contains("Scanned"));
    assert!(output.output.contains("skipped"));
    assert!(output.output.contains(".gitignore"));
    assert!(output.output.contains("Try a shorter literal"));
}

#[tokio::test]
async fn grep_literal_matches_dots_verbatim() {
    let dir = workspace();
    let ctx = context(&dir);

    // `fn main() {` 在 `src/main.rs` 的第 1 行；`(` `)` `{` 作为正则元字符若不转义
    // 会变成分组与量词，`literal: true` 必须让它们按字面量匹配。
    let output = GrepTool
        .execute(&ctx, json!({"pattern": "fn main() {", "literal": true}))
        .await
        .unwrap();
    assert!(
        output.output.contains(&p("src/main.rs:1:")),
        "{}",
        output.output
    );
    assert!(!output.metadata.no_matches);
}

#[tokio::test]
async fn grep_files_only_lists_paths_once() {
    let dir = workspace();
    let ctx = context(&dir);

    let output = GrepTool
        .execute(&ctx, json!({"pattern": "needle", "files_only": true}))
        .await
        .unwrap();
    let lines: Vec<&str> = output.output.lines().collect();
    assert_eq!(lines, vec![p("@workspace/src/main.rs")]);
}
