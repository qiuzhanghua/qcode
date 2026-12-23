//! Search tools: glob and grep.
//!
//! Both walk with the `ignore` crate, so `.gitignore`, hidden files and the
//! usual build directories are respected without the model having to reason
//! about them.

use std::path::Path;

use async_trait::async_trait;
use globset::{Glob, GlobMatcher};
use ignore::WalkBuilder;
use qcode_core::event::{ToolMetadata, ToolStatus, Usage};
use qcode_core::provider::ToolSpec;
use qcode_core::tool::{ApprovalClass, Tool, ToolContext, ToolError, ToolOutput};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::path::{self, Access};
use qcode_core::task::Root;

const MAX_GLOB_RESULTS: usize = 1000;
const MAX_GREP_MATCHES: usize = 200;
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
const OUTPUT_LIMIT: usize = 32 * 1024;

/// How one hit is named in the output: `@label/relative` inside a root, and the
/// absolute path when 完全访问 let the walk land outside every root.
fn display_entry(root: Option<&Root>, path: &Path) -> String {
    match root {
        Some(root) => display_in(root, path),
        None => path.display().to_string(),
    }
}

/// The directory a walk's relative paths are measured from.
fn walk_base<'a>(root: Option<&'a Root>, resolved: &'a Path) -> &'a Path {
    root.map_or(resolved, |root| root.path.as_path())
}

fn display_in(root: &Root, path: &Path) -> String {
    let relative = path.strip_prefix(&root.path).unwrap_or(path);
    if relative.as_os_str().is_empty() {
        format!("@{}", root.label)
    } else {
        format!("@{}/{}", root.label, relative.display())
    }
}

fn spec(name: &str, description: &str, parameters: Value) -> ToolSpec {
    ToolSpec {
        name: name.to_string(),
        description: description.to_string(),
        parameters,
    }
}

fn parse<T: for<'de> Deserialize<'de>>(args: Value) -> Result<T, ToolError> {
    serde_json::from_value(args).map_err(|err| ToolError::Invalid(err.to_string()))
}

fn compile_glob(pattern: &str) -> Result<GlobMatcher, ToolError> {
    Glob::new(pattern)
        .map(|glob| glob.compile_matcher())
        .map_err(|err| ToolError::Invalid(format!("invalid glob: {err}")))
}

/// Patterns without a slash are matched against the basename too, so `*.rs`
/// behaves the way people expect instead of only matching the workspace root.
fn matches_glob(matcher: &GlobMatcher, relative: &Path) -> bool {
    if matcher.is_match(relative) {
        return true;
    }
    relative
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| matcher.is_match(name))
}

// ---------------------------------------------------------------------------
// glob
// ---------------------------------------------------------------------------

pub struct GlobTool;

#[derive(Deserialize)]
struct GlobArgs {
    pattern: String,
    path: Option<String>,
}

#[async_trait]
impl Tool for GlobTool {
    fn name(&self) -> &str {
        "glob"
    }

    fn spec(&self) -> ToolSpec {
        spec(
            "glob",
            "Find files by glob pattern inside the workspace. Use this to locate \
             files before shell directory listings (ls/Get-ChildItem/find); supports \
             `**` and basename patterns like `*.rs`. Respects .gitignore, skips \
             hidden/build directories, is sorted, and stops at 1000 files.",
            json!({
                "type": "object",
                "properties": {
                    "pattern": {"type": "string", "description": "e.g. **/*.rs"},
                    "path": {"type": "string", "description": "Directory to search, defaults to the workspace root"}
                },
                "required": ["pattern"]
            }),
        )
    }

    fn approval(&self, _ctx: &ToolContext, _args: &Value) -> ApprovalClass {
        ApprovalClass::Read
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let args: GlobArgs = parse(args)?;
        let matcher = compile_glob(&args.pattern)?;
        let resolved = path::resolve_ctx(ctx, args.path.as_deref().unwrap_or("."), Access::Read)?;

        let search_path = resolved.path.clone();
        let root = resolved.root.cloned();
        let walk_path = search_path.clone();
        let walk_root = root.clone();
        let (matches, scanned, limit_reached) = tokio::task::spawn_blocking(move || {
            let root = walk_root;
            let search_path = walk_path;
            let base = walk_base(root.as_ref(), &search_path).to_path_buf();
            let mut matches = Vec::new();
            let mut scanned = 0u32;
            let mut limit_reached = false;
            for entry in WalkBuilder::new(&search_path).require_git(false).build() {
                let Ok(entry) = entry else {
                    continue;
                };
                if !entry.file_type().is_some_and(|kind| kind.is_file()) {
                    continue;
                }
                scanned += 1;
                let relative = entry.path().strip_prefix(&base).unwrap_or(entry.path());
                if matches_glob(&matcher, relative) {
                    matches.push(display_entry(root.as_ref(), entry.path()));
                    if matches.len() >= MAX_GLOB_RESULTS {
                        limit_reached = true;
                        break;
                    }
                }
            }
            (matches, scanned, limit_reached)
        })
        .await
        .map_err(|err| ToolError::Io(std::io::Error::other(err)))?;
        let mut matches = matches;
        matches.sort();

        if matches.is_empty() {
            let under = display_in_option(root.as_ref(), &search_path);
            let output = format!(
                "No files matched pattern `{}` under {under}.\n\
                 Scanned {scanned} files; .gitignore, hidden files and build \
                 directories are excluded.\n\
                 Try a broader pattern (e.g. `**/*`), or check the path.",
                args.pattern
            );
            let bytes = output.len() as u64;
            return Ok(ToolOutput {
                status: ToolStatus::Ok,
                output,
                metadata: ToolMetadata {
                    bytes,
                    no_matches: true,
                    ..ToolMetadata::default()
                },
                usage: Usage::default(),
                cost_usd: 0.0,
                full_output: None,
                images: Vec::new(),
                diff: None,
            });
        }

        let mut joined = matches.join("\n");
        if limit_reached {
            joined.push_str(&format!(
                "\n... results truncated at {MAX_GLOB_RESULTS} files \
                 (narrow pattern or path to see more)"
            ));
        }
        let bytes = joined.len() as u64;
        let (output, truncated) = crate::truncate(&joined, OUTPUT_LIMIT);
        Ok(ToolOutput {
            status: ToolStatus::Ok,
            output,
            metadata: ToolMetadata {
                truncated,
                bytes,
                limit_reached,
                ..ToolMetadata::default()
            },
            usage: Usage::default(),
            cost_usd: 0.0,
            full_output: truncated.then(|| joined.clone()),
            images: Vec::new(),
            diff: None,
        })
    }
}

fn display_in_option(root: Option<&Root>, path: &Path) -> String {
    match root {
        Some(root) => display_in(root, path),
        None => path.display().to_string(),
    }
}

/// A shorter token from the pattern to suggest when nothing matched, so a long
/// regex or dotted identifier does not send the model into another round of
/// equally specific probes.
fn suggest_shorter(pattern: &str) -> Option<String> {
    let token = pattern
        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
        .rfind(|part| part.len() >= 3)?;
    (token != pattern).then(|| token.to_string())
}

// ---------------------------------------------------------------------------
// grep
// ---------------------------------------------------------------------------

pub struct GrepTool;

#[derive(Deserialize)]
struct GrepArgs {
    pattern: String,
    path: Option<String>,
    glob: Option<String>,
    context: Option<usize>,
    files_only: Option<bool>,
    literal: Option<bool>,
}

#[async_trait]
impl Tool for GrepTool {
    fn name(&self) -> &str {
        "grep"
    }

    fn spec(&self) -> ToolSpec {
        spec(
            "grep",
            "Search file contents with a Rust regular expression. Searches the \
             workspace root by default, respects .gitignore, skips binary files, \
             and returns `path:line:text` matches (at most 200). Use `files_only` \
             to list matching file paths, `literal` for plain text instead of \
             regex, `glob` to filter files, and `path` to narrow the directory.",
            json!({
                "type": "object",
                "properties": {
                    "pattern": {"type": "string", "description": "Rust regex syntax, or plain text when literal is true"},
                    "path": {"type": "string", "description": "Directory to search, defaults to the workspace root"},
                    "glob": {"type": "string", "description": "Only search files matching this glob, e.g. **/*.rs"},
                    "context": {"type": "integer", "minimum": 0, "maximum": 5, "description": "Context lines around each match"},
                    "files_only": {"type": "boolean", "description": "Return only matching file paths, without lines"},
                    "literal": {"type": "boolean", "description": "Treat pattern as literal text instead of a regex"}
                },
                "required": ["pattern"]
            }),
        )
    }

    fn approval(&self, _ctx: &ToolContext, _args: &Value) -> ApprovalClass {
        ApprovalClass::Read
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let args: GrepArgs = parse(args)?;
        let pattern_text = args.pattern.clone();
        let glob_text = args.glob.clone();
        let files_only = args.files_only.unwrap_or(false);
        let regex_source = if args.literal.unwrap_or(false) {
            regex::escape(&pattern_text)
        } else {
            pattern_text.clone()
        };
        let regex = Regex::new(&regex_source)
            .map_err(|err| ToolError::Invalid(format!("invalid regex: {err}")))?;
        let glob_filter = args.glob.as_deref().map(compile_glob).transpose()?;
        let context = args.context.unwrap_or(0).min(5);
        let resolved = path::resolve_ctx(ctx, args.path.as_deref().unwrap_or("."), Access::Read)?;

        let search_path = resolved.path.clone();
        let root = resolved.root.cloned();
        let walk_path = search_path.clone();
        let walk_root = root.clone();
        // (path, line number, text, is_match)
        let (results, stats, limit_reached) = tokio::task::spawn_blocking(move || {
            let root = walk_root;
            let search_path = walk_path;
            let mut results: Vec<(String, usize, String, bool)> = Vec::new();
            let mut matched = 0;
            let mut scanned = 0u32;
            let mut binary = 0u32;
            let mut large = 0u32;
            let mut unreadable = 0u32;
            let mut limit_reached = false;
            let base = walk_base(root.as_ref(), &search_path).to_path_buf();

            'walk: for entry in WalkBuilder::new(&search_path).require_git(false).build() {
                let Ok(entry) = entry else {
                    continue;
                };
                if !entry.file_type().is_some_and(|kind| kind.is_file()) {
                    continue;
                }

                let path = entry.path();
                let relative = path.strip_prefix(&base).unwrap_or(path);
                if glob_filter
                    .as_ref()
                    .is_some_and(|matcher| !matches_glob(matcher, relative))
                {
                    continue;
                }
                scanned += 1;

                let metadata = match entry.metadata() {
                    Ok(metadata) => metadata,
                    Err(_) => {
                        unreadable += 1;
                        continue;
                    }
                };
                if metadata.len() > MAX_FILE_BYTES {
                    large += 1;
                    continue;
                }

                let bytes = match std::fs::read(path) {
                    Ok(bytes) => bytes,
                    Err(_) => {
                        unreadable += 1;
                        continue;
                    }
                };
                if bytes.iter().take(8192).any(|byte| *byte == 0) {
                    binary += 1;
                    continue; // binary
                }

                let display = display_entry(root.as_ref(), path);
                if files_only {
                    let text = String::from_utf8_lossy(&bytes);
                    if text.lines().any(|line| regex.is_match(line)) {
                        matched += 1;
                        results.push((display, 0, String::new(), true));
                        if matched >= MAX_GREP_MATCHES {
                            limit_reached = true;
                            break 'walk;
                        }
                    }
                    continue;
                }

                let text = String::from_utf8_lossy(&bytes);
                let lines: Vec<&str> = text.lines().collect();

                for (index, line) in lines.iter().enumerate() {
                    if !regex.is_match(line) {
                        continue;
                    }
                    matched += 1;

                    let start = index.saturating_sub(context);
                    let end = (index + context + 1).min(lines.len());
                    for (context_index, context_line) in
                        lines.iter().enumerate().take(end).skip(start)
                    {
                        results.push((
                            display.clone(),
                            context_index + 1,
                            context_line.to_string(),
                            context_index == index,
                        ));
                    }

                    if matched >= MAX_GREP_MATCHES {
                        limit_reached = true;
                        break 'walk;
                    }
                }
            }
            (results, (scanned, binary, large, unreadable), limit_reached)
        })
        .await
        .map_err(|err| ToolError::Io(std::io::Error::other(err)))?;
        let mut results = results;

        // Deterministic order; at equal line numbers prefer the actual match.
        results.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(b.3.cmp(&a.3)));
        results.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);

        if results.is_empty() {
            let (scanned, binary, large, unreadable) = stats;
            let under = display_in_option(root.as_ref(), &search_path);
            let glob = glob_text.as_deref().unwrap_or("none");
            let suggestion = suggest_shorter(&pattern_text);
            let hint = match suggestion {
                Some(shorter) => format!(
                    "Try a shorter literal (e.g. `{shorter}`), narrow the path, \
                     or use glob to locate files first."
                ),
                None => "Try a shorter literal, narrow the path, or use glob to \
                         locate files first."
                    .to_string(),
            };
            let output = format!(
                "No matches for pattern `{pattern_text}` under {under} (glob: {glob}).\n\
                 Scanned {scanned} files; skipped {binary} binary, {large} larger than \
                 4 MiB, {unreadable} unreadable.\n\
                 Note: .gitignore, hidden files and build directories are excluded.\n\
                 {hint}"
            );
            let bytes = output.len() as u64;
            return Ok(ToolOutput {
                status: ToolStatus::Ok,
                output,
                metadata: ToolMetadata {
                    bytes,
                    no_matches: true,
                    ..ToolMetadata::default()
                },
                usage: Usage::default(),
                cost_usd: 0.0,
                full_output: None,
                images: Vec::new(),
                diff: None,
            });
        }

        let mut raw = String::new();
        if files_only {
            for (display, _, _, _) in results {
                raw.push_str(&display);
                raw.push('\n');
            }
        } else {
            for (display, line, text, is_match) in results {
                let separator = if is_match { ':' } else { '-' };
                raw.push_str(&format!(
                    "{display}{separator}{line}{separator}{}\n",
                    text.trim_end()
                ));
            }
        }
        if limit_reached {
            let unit = if files_only { "files" } else { "matches" };
            raw.push_str(&format!(
                "... results truncated at {MAX_GREP_MATCHES} {unit} \
                 (narrow path/glob to see more)\n"
            ));
        }

        let bytes = raw.len() as u64;
        let (output, truncated) = crate::truncate(&raw, OUTPUT_LIMIT);
        Ok(ToolOutput {
            status: ToolStatus::Ok,
            output,
            metadata: ToolMetadata {
                truncated,
                bytes,
                limit_reached,
                ..ToolMetadata::default()
            },
            usage: Usage::default(),
            cost_usd: 0.0,
            full_output: truncated.then(|| raw.clone()),
            images: Vec::new(),
            diff: None,
        })
    }
}
