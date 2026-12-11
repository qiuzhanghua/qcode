//! Workspace and user instructions (`AGENTS.md`).
//!
//! The files are untrusted input that ends up in the system prompt, so the
//! loader only accepts regular files, refuses symlinks (they could point
//! outside the workspace) and enforces a total size limit.
//!
//! Discovery order, weakest first:
//!
//! 1. `<config_dir>/AGENTS.md` — the user's own rules, one file for every
//!    project (the config directory, where `config.toml` lives);
//! 2. `<workspace>/AGENTS.md` — the project's rules;
//! 3. every directory between the workspace and the task's `cwd`
//!    (`<workspace>/a/b/AGENTS.md`) — sub-project rules, the closest to the
//!    work coming last and therefore taking precedence.
//!
//! Every present file is concatenated in that order. Missing or blank files
//! are skipped; when nothing remains the result is `None` and the base
//! behaviour guidance (`SYSTEM_PROMPT`) stands alone.

use std::path::{Path, PathBuf};

use thiserror::Error;

pub const FILE_NAME: &str = "AGENTS.md";
/// Total budget for the concatenated instructions, and the per-file ceiling
/// read in one go.
pub const MAX_BYTES: u64 = 32 * 1024;

#[derive(Debug, Error)]
pub enum AgentsError {
    #[error("{}", qcode_i18n::trp("core.err.agents.read", &[.path.display().to_string(), .source.to_string()]))]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{}", qcode_i18n::trp("core.err.agents.symlink", &[.path.display().to_string()]))]
    Symlink { path: PathBuf },
    #[error("{}", qcode_i18n::trp("core.err.agents.not_a_file", &[.path.display().to_string()]))]
    NotAFile { path: PathBuf },
    #[error("{}", qcode_i18n::trp("core.err.agents.too_large", &[.path.display().to_string(), .bytes.to_string(), MAX_BYTES.to_string()]))]
    TooLarge { path: PathBuf, bytes: u64 },
}

/// One candidate file: accepted regular file, read and trimmed, or `None`
/// when it is missing or blank.
fn read_checked(path: &Path) -> Result<Option<String>, AgentsError> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(AgentsError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    };

    if metadata.file_type().is_symlink() {
        return Err(AgentsError::Symlink {
            path: path.to_path_buf(),
        });
    }
    if !metadata.is_file() {
        return Err(AgentsError::NotAFile {
            path: path.to_path_buf(),
        });
    }
    if metadata.len() > MAX_BYTES {
        return Err(AgentsError::TooLarge {
            path: path.to_path_buf(),
            bytes: metadata.len(),
        });
    }

    let text = std::fs::read_to_string(path).map_err(|source| AgentsError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let trimmed = text.trim();
    Ok((!trimmed.is_empty()).then(|| trimmed.to_string()))
}

/// The directories strictly between `workspace` and `cwd`, ordered from the
/// workspace down to the closest one to `cwd`. Empty when `cwd` does not live
/// under the workspace (e.g. the GUI, whose task `cwd` is the workspace
/// itself).
fn nested_dirs(workspace: &Path, cwd: &Path) -> Vec<PathBuf> {
    let Ok(rel) = cwd.strip_prefix(workspace) else {
        return Vec::new();
    };
    let mut dirs = Vec::new();
    let mut current = workspace.to_path_buf();
    for component in rel.components() {
        current = current.join(component);
        dirs.push(current.clone());
    }
    dirs
}

/// Load and merge every `AGENTS.md` qcode should see for a task: the user's
/// global one (when `config_dir` is given), the project's, and the nested
/// ones between the workspace and `cwd`. Missing or blank files are skipped.
pub fn load(
    config_dir: Option<&Path>,
    workspace: &Path,
    cwd: &Path,
) -> Result<Option<String>, AgentsError> {
    let mut sections: Vec<String> = Vec::new();
    if let Some(dir) = config_dir
        && let Some(text) = read_checked(&dir.join(FILE_NAME))?
    {
        sections.push(text);
    }
    if let Some(text) = read_checked(&workspace.join(FILE_NAME))? {
        sections.push(text);
    }
    for dir in nested_dirs(workspace, cwd) {
        if let Some(text) = read_checked(&dir.join(FILE_NAME))? {
            sections.push(text);
        }
    }
    if sections.is_empty() {
        return Ok(None);
    }

    // The total stays within MAX_BYTES: nested files can crowd the weakest
    // (global) ones out of the window, so over-budget input is truncated with
    // a note instead of silently winning.
    let mut merged = String::new();
    for (index, section) in sections.iter().enumerate() {
        if index > 0 {
            merged.push('\n');
        }
        merged.push_str(section);
    }
    if merged.chars().count() > MAX_BYTES as usize {
        let mut clipped = merged.chars().take(MAX_BYTES as usize).collect::<String>();
        clipped.push_str(&qcode_i18n::trp(
            "core.err.agents.truncated",
            &[MAX_BYTES.to_string()],
        ));
        merged = clipped;
    }
    Ok(Some(merged.trim().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_files_are_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(None, dir.path(), dir.path()).unwrap(), None);
    }

    #[test]
    fn loads_and_trims_the_project_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE_NAME), "\n  use tabs; no TODOs  \n").unwrap();
        assert_eq!(
            load(None, dir.path(), dir.path()).unwrap().as_deref(),
            Some("use tabs; no TODOs")
        );
    }

    #[test]
    fn blank_file_is_none() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE_NAME), "  \n\n").unwrap();
        assert_eq!(load(None, dir.path(), dir.path()).unwrap(), None);
    }

    #[test]
    fn oversized_file_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(FILE_NAME),
            "x".repeat(MAX_BYTES as usize + 1),
        )
        .unwrap();
        assert!(matches!(
            load(None, dir.path(), dir.path()),
            Err(AgentsError::TooLarge { .. })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn symlink_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("outside.md"), "secret").unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("outside.md"),
            dir.path().join(FILE_NAME),
        )
        .unwrap();
        assert!(matches!(
            load(None, dir.path(), dir.path()),
            Err(AgentsError::Symlink { .. })
        ));
    }

    #[test]
    fn global_comes_first_then_project() {
        let dir = tempfile::tempdir().unwrap();
        let config_dir = tempfile::tempdir().unwrap();
        std::fs::write(config_dir.path().join(FILE_NAME), "global rules").unwrap();
        std::fs::write(dir.path().join(FILE_NAME), "project rules").unwrap();
        assert_eq!(
            load(Some(config_dir.path()), dir.path(), dir.path())
                .unwrap()
                .as_deref(),
            Some("global rules\nproject rules")
        );
    }

    #[test]
    fn nested_file_lands_between_workspace_and_cwd() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("a").join("b");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(dir.path().join(FILE_NAME), "root rules").unwrap();
        std::fs::write(nested.join(FILE_NAME), "sub rules").unwrap();
        let merged = load(None, dir.path(), &nested).unwrap().unwrap();
        let root = merged.find("root rules").unwrap();
        let sub = merged.find("sub rules").unwrap();
        assert!(
            root < sub,
            "root rules must come before sub rules: {merged}"
        );
    }
}
