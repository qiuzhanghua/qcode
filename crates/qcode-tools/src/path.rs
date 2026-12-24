//! Workspace-confined path resolution.
//!
//! Lexically normalizes `..`, then canonicalizes the deepest existing ancestor
//! so symlinks cannot escape the workspace either.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use qcode_core::task::{Root, RootAccess};
use qcode_core::tool::{ToolContext, ToolError};

pub fn resolve(workspace: &Path, requested: &str) -> Result<PathBuf, ToolError> {
    if requested.trim().is_empty() {
        return Err(ToolError::Invalid("path is empty".to_string()));
    }

    let workspace = workspace
        .canonicalize()
        .map_err(|_| ToolError::Invalid(format!("workspace not found: {}", workspace.display())))?;

    let raw = Path::new(requested);
    let absolute = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        workspace.join(raw)
    };
    let normalized = normalize(&absolute);

    let mut existing = normalized.clone();
    let mut suffix: Vec<OsString> = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name().map(OsString::from) else {
            return Err(ToolError::Invalid(format!(
                "cannot resolve path: {requested}"
            )));
        };
        suffix.push(name);
        existing = existing
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| ToolError::Invalid(format!("cannot resolve path: {requested}")))?;
    }

    let canonical = existing.canonicalize()?;
    if !canonical.starts_with(&workspace) {
        return Err(ToolError::PathEscape(requested.to_string()));
    }

    let mut resolved = canonical;
    for name in suffix.iter().rev() {
        resolved.push(name);
    }
    Ok(resolved)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
}

#[derive(Debug)]
pub struct Resolved<'a> {
    pub path: PathBuf,
    /// The root this path belongs to. `None` under 完全访问 for a path outside
    /// every root — the fence is off, so there is no root to attribute it to.
    pub root: Option<&'a Root>,
    /// `@label/path` form for tool output, or the absolute path when `root` is
    /// `None`.
    pub display: String,
}

/// The path as a diff header writes it: relative to its root and with `/`
/// separators, so the same patch reads the same on every platform.
pub fn diff_path(resolved: &Resolved<'_>) -> String {
    let Some(root) = resolved.root else {
        return resolved.path.display().to_string().replace('\\', "/");
    };
    let alias = format!("@{}/", root.label);
    let relative = resolved
        .display
        .strip_prefix(&alias)
        .unwrap_or(&resolved.display);
    relative.replace('\\', "/")
}

/// Resolve a path against a task's roots.
///
/// - `@label/path` selects a root explicitly.
/// - Relative paths use the primary root (or the first root if none is marked).
/// - Absolute paths must fall inside one root — unless the task is in 完全访问,
///   where any path resolves and roots only supply the `@label` display form.
pub fn resolve_ctx<'a>(
    ctx: &'a ToolContext,
    requested: &str,
    access: Access,
) -> Result<Resolved<'a>, ToolError> {
    if requested.trim().is_empty() {
        return Err(ToolError::Invalid("path is empty".to_string()));
    }
    // 一次性审批授权与完全访问一样拆掉本次调用的文件围栏：批准越界写之后
    // 执行层必须真的能写出去，否则审批只是走个过场。
    let unconfined = ctx.preset.is_full_access() || ctx.grant.allow_outside;
    if ctx.roots.is_empty() && !unconfined {
        return Err(ToolError::NoRoots);
    }

    if let Some((label, rest)) = split_alias(requested) {
        let root = ctx
            .roots
            .iter()
            .find(|root| root.label == label)
            .ok_or_else(|| ToolError::Invalid(format!("unknown root '@{label}'")))?;
        let raw = if rest.is_empty() {
            PathBuf::from(".")
        } else {
            PathBuf::from(rest)
        };
        return resolve_in_root(root, &raw, access, unconfined);
    }

    let raw = Path::new(requested);
    if raw.is_absolute() {
        let normalized = strip_verbatim(&normalize(raw));
        let owning = ctx
            .roots
            .iter()
            .filter_map(|root| {
                root.path
                    .canonicalize()
                    .ok()
                    .map(|canonical| (root, strip_verbatim(&canonical)))
            })
            .filter(|(_, canonical)| normalized.starts_with(canonical))
            .max_by_key(|(_, canonical)| canonical.as_os_str().len())
            .map(|(root, _)| root);
        if let Some(root) = owning {
            return resolve_in_root(root, raw, access, unconfined);
        }
        if unconfined {
            let resolved = canonicalize_existing(&normalized, raw)?;
            return Ok(Resolved {
                display: display_absolute(&resolved),
                path: resolved,
                root: None,
            });
        }
        return Err(ToolError::PathEscape(requested.to_string()));
    }

    let Some(root) = ctx
        .roots
        .iter()
        .find(|root| root.primary)
        .or_else(|| ctx.roots.first())
    else {
        // 完全访问 + 无根：绝对路径可用（见上），相对路径没有基准可依。
        return Err(ToolError::NoRoots);
    };
    resolve_in_root(root, raw, access, unconfined)
}

/// The absolute form a root-less path is displayed as.
fn display_absolute(path: &Path) -> String {
    strip_verbatim(path).display().to_string()
}

fn split_alias(requested: &str) -> Option<(&str, &str)> {
    let rest = requested.strip_prefix('@')?;
    match rest.split_once('/') {
        Some((label, path)) => Some((label, path)),
        None => Some((rest, "")),
    }
}

/// Windows `canonicalize` returns `\\?\`-prefixed (verbatim) paths; the
/// model's absolute paths and the folder picker do not. Strip the prefix so
/// prefix-agnostic `starts_with` comparisons still match. On other platforms
/// this is the identity.
pub(crate) fn strip_verbatim(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        let stripped = text
            .strip_prefix(r"\\?\UNC\")
            .map(|rest| format!(r"\\{rest}"))
            .or_else(|| text.strip_prefix(r"\\?\").map(str::to_string));
        if let Some(stripped) = stripped {
            return PathBuf::from(stripped);
        }
    }
    path.to_path_buf()
}

/// Resolve `raw` against one root.
///
/// Under 完全访问 (`unconfined`) or a one-shot outside-write grant, the root is
/// only a base for relative paths and a source of the `@label/` display form: a
/// target that lands outside it resolves anyway, the root's read-only flag no
/// longer rejects a write, and a path outside every root loses its root
/// entirely.
fn resolve_in_root<'a>(
    root: &'a Root,
    raw: &Path,
    access: Access,
    unconfined: bool,
) -> Result<Resolved<'a>, ToolError> {
    let canonical_root = strip_verbatim(&root.path.canonicalize().map_err(|_| {
        // A vanished directory is a task- level problem, not a bad path: say
        // which root and what to do about it.
        ToolError::Invalid(format!(
            "root '@{}' is unavailable ({} is gone); relink the root before using it",
            root.label,
            root.path.display()
        ))
    })?);
    let absolute = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        root.path.join(raw)
    };
    let normalized = normalize(&absolute);
    let resolved = canonicalize_existing(&normalized, raw)?;
    if !resolved.starts_with(&canonical_root) {
        if !unconfined {
            return Err(ToolError::PathEscape(raw.display().to_string()));
        }
        return Ok(Resolved {
            display: display_absolute(&resolved),
            path: resolved,
            root: None,
        });
    }
    if access == Access::Write && root.access == RootAccess::ReadOnly && !unconfined {
        return Err(ToolError::ReadOnly(root.label.clone()));
    }
    let relative = resolved
        .strip_prefix(&canonical_root)
        .unwrap_or(Path::new(""));
    let display = if relative.as_os_str().is_empty() {
        format!("@{}", root.label)
    } else {
        format!("@{}/{}", root.label, relative.display())
    };
    Ok(Resolved {
        path: resolved,
        root: Some(root),
        display,
    })
}

fn canonicalize_existing(path: &Path, requested: &Path) -> Result<PathBuf, ToolError> {
    let mut existing = path.to_path_buf();
    let mut suffix: Vec<OsString> = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name().map(OsString::from) else {
            return Err(ToolError::Invalid(format!(
                "cannot resolve path: {}",
                requested.display()
            )));
        };
        suffix.push(name);
        existing = existing.parent().map(Path::to_path_buf).ok_or_else(|| {
            ToolError::Invalid(format!("cannot resolve path: {}", requested.display()))
        })?;
    }
    let mut resolved = strip_verbatim(&existing.canonicalize()?);
    for name in suffix.iter().rev() {
        resolved.push(name);
    }
    Ok(resolved)
}

/// Lexical normalization: resolves `.` and `..` without touching the filesystem.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_alias_read_and_write_inside_root() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("hello.txt");
        std::fs::write(&file, "hi").unwrap();
        let ctx = ToolContext::for_test(dir.path());
        let read = resolve_ctx(&ctx, "@workspace/hello.txt", Access::Read).unwrap();
        assert_eq!(read.path, strip_verbatim(&file.canonicalize().unwrap()));
        assert_eq!(read.display, "@workspace/hello.txt");

        let write = resolve_ctx(&ctx, "new.txt", Access::Write).unwrap();
        assert_eq!(
            write.path,
            strip_verbatim(&dir.path().canonicalize().unwrap()).join("new.txt")
        );
    }

    #[test]
    fn rejects_escape_unknown_alias_and_readonly_write() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret"), "x").unwrap();
        let ctx = ToolContext::for_test(dir.path());
        assert!(resolve_ctx(&ctx, "../secret", Access::Read).is_err());
        assert!(resolve_ctx(&ctx, "@nope/file", Access::Read).is_err());
        assert!(
            resolve_ctx(
                &ctx,
                outside.path().join("secret").to_str().unwrap(),
                Access::Read
            )
            .is_err()
        );

        let root = Root {
            id: "docs".into(),
            label: "docs".into(),
            path: outside.path().to_path_buf(),
            access: RootAccess::ReadOnly,
            primary: false,
        };
        let ctx = ctx.with_roots(vec![root]);
        assert!(matches!(
            resolve_ctx(&ctx, "@docs/secret", Access::Write),
            Err(ToolError::ReadOnly(_))
        ));
        assert!(resolve_ctx(&ctx, "@docs/secret", Access::Read).is_ok());
    }

    #[test]
    fn full_access_resolves_outside_every_root() {
        use qcode_core::task::AccessPreset;
        // 根是 `<base>/root`，`secret` 在它旁边的 `<base>/secret`：这样 `../secret`
        // 才真的落到根外的一个已存在文件上（两个平级 tempdir 做不到——`../` 只会走到
        // 共同的临时目录里）。期望值一律 `canonicalize()`：macOS 上 /var 是
        // /private/var 的符号链接，resolve 出来的路径是 canonical 的那一份。
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        let secret = base.path().join("secret");
        std::fs::write(&secret, "x").unwrap();
        let ctx = ToolContext::for_test(&root).with_preset(AccessPreset::FullAccess);

        // 越界的 ../ 与绝对路径都解析得开，落在所有 roots 之外时 root = None，
        // display 退化为绝对路径。
        let escaped = resolve_ctx(&ctx, "../secret", Access::Read).unwrap();
        assert!(escaped.root.is_none());
        assert_eq!(escaped.path, secret.canonicalize().unwrap());
        assert!(!escaped.display.starts_with('@'));

        let absolute = secret.to_str().unwrap().to_string();
        let resolved = resolve_ctx(&ctx, &absolute, Access::Write).unwrap();
        assert!(resolved.root.is_none());
        assert_eq!(resolved.path, secret.canonicalize().unwrap());

        // 同一个越界目标在非完全访问下仍是 PathEscape —— 完全访问才是唯一开关。
        let confined = ToolContext::for_test(&root);
        assert!(matches!(
            resolve_ctx(&confined, &absolute, Access::Read),
            Err(ToolError::PathEscape(_))
        ));
    }

    #[test]
    fn full_access_ignores_a_read_only_root_marker() {
        use qcode_core::task::AccessPreset;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.md"), "x").unwrap();
        let root = Root {
            id: "docs".into(),
            label: "docs".into(),
            path: dir.path().to_path_buf(),
            access: RootAccess::ReadOnly,
            primary: true,
        };
        let confined = ToolContext::for_roots(vec![root]);
        assert!(matches!(
            resolve_ctx(&confined, "@docs/notes.md", Access::Write),
            Err(ToolError::ReadOnly(_))
        ));
        // 围栏整体拆掉：RO 标记不再拦住写，但 roots 仍供 `@label` 显示。
        let unconfined = confined.with_preset(AccessPreset::FullAccess);
        let resolved = resolve_ctx(&unconfined, "@docs/notes.md", Access::Write).unwrap();
        assert_eq!(resolved.display, "@docs/notes.md");
        assert!(resolved.root.is_some());
    }

    #[test]
    fn full_access_without_roots_still_takes_absolute_paths() {
        use qcode_core::task::AccessPreset;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("rootless.txt");
        std::fs::write(&file, "x").unwrap();
        let ctx = ToolContext::for_roots(Vec::new()).with_preset(AccessPreset::FullAccess);
        assert!(
            resolve_ctx(&ctx, file.to_str().unwrap(), Access::Read).is_ok(),
            "完全访问 + 无 roots：绝对路径可用"
        );
        // 相对路径没有基准可依，仍然报错而不是瞎猜一个目录。
        assert!(matches!(
            resolve_ctx(&ctx, "rootless.txt", Access::Read),
            Err(ToolError::NoRoots)
        ));
    }

    #[test]
    fn no_roots_is_an_error() {
        let ctx = ToolContext::for_test("/tmp").with_roots(Vec::new());
        assert!(matches!(
            resolve_ctx(&ctx, "x", Access::Read),
            Err(ToolError::NoRoots)
        ));
    }

    #[test]
    fn normalizes_dot_segments() {
        let normalized = normalize(Path::new("/a/b/../c/./d"));
        assert_eq!(normalized, PathBuf::from("/a/c/d"));
    }
}
