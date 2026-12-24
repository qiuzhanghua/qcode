//! Task and root domain model.
//!
//! A Task is the user-visible top-level object; its Session is 1:1 and shares
//! the same id. Roots are directories mounted into the task with an access
//! mode. Existing workspace sessions migrate to a Task with one read-write
//! `workspace` root derived from `SessionStarted.cwd`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Maximum roots per task. Keeps sandbox profiles and the UI bounded.
pub const MAX_ROOTS: usize = 16;

/// 侧栏「在对话中创建定时任务」预填到输入框的引导文字。生成会话标题时要剥掉
/// 它，否则每条对话创建的会话 title 都以它开头（title 取第一条用户消息）。
/// 取当前语言下的引导文字。
///
/// 从 `const` 改成函数：译文来自运行期 locale。**预填与剥离必须取同一条 key**——
/// 见 [`strip_schedule_prefill`]。
pub fn schedule_draft_prefill() -> String {
    qcode_i18n::tr("core.prefill.schedule_draft").to_string()
}

/// 去掉第一条用户消息里的引导前缀，供会话标题使用（见 [`SCHEDULE_DRAFT_PREFILL`]）。
pub fn strip_schedule_prefill(text: &str) -> String {
    let text = text.trim();
    // 前缀用**当前语言**的引导文字，与预填同一个来源。写死字面量的话，界面语言
    // 一变剥离就静默失效，会话标题会被这句引导语顶满。
    let prefill = schedule_draft_prefill();
    text.strip_prefix(prefill.as_str())
        .map(|rest| rest.trim().to_string())
        .unwrap_or_else(|| text.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RootAccess {
    ReadOnly,
    ReadWrite,
}

/// The label a migrated session gives its only root. Kept in one place so the
/// legacy path is easy to find and easy to delete later.
pub const LEGACY_ROOT_LABEL: &str = "workspace";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Root {
    /// Stable identity; never derive access or ownership from `path`.
    pub id: String,
    /// Task-local alias used as `@label/path`.
    pub label: String,
    pub path: PathBuf,
    pub access: RootAccess,
    /// At most one root is the shell cwd.
    pub primary: bool,
}

/// Whether a root's directory is usable right now.
///
/// This is derived from the filesystem instead of stored with the task: a
/// directory can disappear between two turns, and persisting the state would
/// create a second truth that goes stale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootState {
    Ready,
    /// The directory is gone (moved, deleted, or on an unmounted drive). The
    /// task needs a relink before file tools can use it again.
    Missing,
}

impl Root {
    /// Check the filesystem for this root's directory.
    pub fn state(&self) -> RootState {
        if self.path.is_dir() {
            RootState::Ready
        } else {
            RootState::Missing
        }
    }
}
/// The task's standing permission preset: how far file writes, shell
/// confinement and approval prompts reach for this task.
///
/// The preset is the authority; `approval_mode` and each root's `access` are
/// written through from it so an older reader still sees a consistent task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AccessPreset {
    /// Every directory is read-only; every Ask prompts.
    ReadOnly,
    /// Writes stay inside the task's roots; every Ask prompts.
    #[default]
    WorkspaceWrite,
    /// Writes stay inside the task's roots; an Ask is first reviewed by the
    /// LLM and only a dangerous one prompts.
    AutoJudge,
    /// No fence: file tools may write anywhere, `run_shell` runs unconfined,
    /// and an Ask is allowed silently — `deny` rules still win.
    FullAccess,
}

impl AccessPreset {
    /// Stable identifier used by the event log and the UI.
    pub fn label(self) -> &'static str {
        match self {
            Self::ReadOnly => "read-only",
            Self::WorkspaceWrite => "workspace-write",
            Self::AutoJudge => "auto-judge",
            Self::FullAccess => "full-access",
        }
    }

    /// The approval strategy this preset writes through.
    pub fn approval_mode(self) -> crate::approval::ApprovalMode {
        match self {
            Self::AutoJudge => crate::approval::ApprovalMode::AutoJudge,
            _ => crate::approval::ApprovalMode::Manual,
        }
    }

    /// The access every root carries while this preset is in force, or `None`
    /// when the preset does not constrain the roots at all.
    ///
    /// `FullAccess` returns `None` on purpose: rewriting a read-only root to
    /// read-write would silently destroy a per-root setting the user made, and
    /// the fence is gone anyway.
    pub fn root_access(self) -> Option<RootAccess> {
        match self {
            Self::ReadOnly => Some(RootAccess::ReadOnly),
            Self::WorkspaceWrite | Self::AutoJudge => Some(RootAccess::ReadWrite),
            Self::FullAccess => None,
        }
    }

    /// Does this preset drop the file fence and the approval gate?
    pub fn is_full_access(self) -> bool {
        self == Self::FullAccess
    }

    /// 当前预设对应的写入范围（`WriteScope` 阶梯）。
    pub fn write_scope(self) -> crate::write_scope::WriteScope {
        match self {
            Self::ReadOnly => crate::write_scope::WriteScope::ReadOnly,
            Self::WorkspaceWrite | Self::AutoJudge => {
                crate::write_scope::WriteScope::WorkspaceWrite
            }
            Self::FullAccess => crate::write_scope::WriteScope::FullAccess,
        }
    }

    /// The preset a legacy task maps to, given the fields an older log has.
    ///
    /// `FullAccess` is never inferred: only an explicit switch produces it.
    pub fn from_legacy(approval_mode: crate::approval::ApprovalMode, roots: &[Root]) -> Self {
        if approval_mode == crate::approval::ApprovalMode::AutoJudge {
            return Self::AutoJudge;
        }
        if !roots.is_empty() && roots.iter().all(|root| root.access == RootAccess::ReadOnly) {
            return Self::ReadOnly;
        }
        Self::WorkspaceWrite
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    /// Also the session id; Task:Session is 1:1.
    pub id: String,
    /// Explicit user title. `None` falls back to the first user message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub roots: Vec<Root>,
    /// 任务级审批策略（自动审批 = 目录全可写 + AutoJudge）。缺省 Manual，
    /// 老日志没有该字段也照常反序列化。
    #[serde(default)]
    pub approval_mode: crate::approval::ApprovalMode,
    /// 任务级权限预设（仅可读取 / 工作区可写 / 自动审批 / 完全访问）。
    /// 缺省为工作区可写；老日志没有该字段时按 `approval_mode` 与 roots 推断。
    #[serde(default)]
    pub preset: AccessPreset,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TaskError {
    #[error("{}", qcode_i18n::tr("core.err.task.empty_id"))]
    EmptyId,
    #[error("{}", qcode_i18n::trp("core.err.task.invalid_label", &[.0.as_str()]))]
    InvalidLabel(String),
    #[error("{}", qcode_i18n::trp("core.err.task.duplicate_label", &[.0.as_str()]))]
    DuplicateLabel(String),
    #[error("{}", qcode_i18n::trp("core.err.task.duplicate_root_id", &[.0.as_str()]))]
    DuplicateRootId(String),
    #[error("{}", qcode_i18n::trp("core.err.task.too_many_roots", &[.0.to_string(), MAX_ROOTS.to_string()]))]
    TooManyRoots(usize),
    #[error("{}", qcode_i18n::tr("core.err.task.multiple_primary"))]
    MultiplePrimary,
    #[error("{}", qcode_i18n::tr("core.err.task.empty_root_path"))]
    EmptyRootPath,
    #[error("{}", qcode_i18n::tr("core.err.task.empty_title"))]
    EmptyTitle,
    #[error("{}", qcode_i18n::trp("core.err.task.title_too_long", &[.0.to_string()]))]
    TitleTooLong(usize),
}

impl Task {
    pub fn new(id: impl Into<String>, roots: Vec<Root>) -> Result<Self, TaskError> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err(TaskError::EmptyId);
        }
        if roots.len() > MAX_ROOTS {
            return Err(TaskError::TooManyRoots(roots.len()));
        }
        let mut labels = std::collections::HashSet::new();
        let mut ids = std::collections::HashSet::new();
        let mut primary = 0;
        for root in &roots {
            if !is_slug(&root.label) {
                return Err(TaskError::InvalidLabel(root.label.clone()));
            }
            if !labels.insert(root.label.clone()) {
                return Err(TaskError::DuplicateLabel(root.label.clone()));
            }
            if root.id.trim().is_empty() || !ids.insert(root.id.clone()) {
                return Err(TaskError::DuplicateRootId(root.id.clone()));
            }
            if root.path.as_os_str().is_empty() {
                return Err(TaskError::EmptyRootPath);
            }
            primary += usize::from(root.primary);
        }
        if primary > 1 {
            return Err(TaskError::MultiplePrimary);
        }
        Ok(Self {
            id,
            title: None,
            roots,
            approval_mode: crate::approval::ApprovalMode::Manual,
            preset: AccessPreset::WorkspaceWrite,
        })
    }

    /// Migration only: a pre-Task session becomes a task whose single root is the
    /// directory it was started in.
    ///
    /// New tasks never get a label from this: they name their roots themselves.
    pub fn from_legacy_session(
        id: impl Into<String>,
        cwd: impl Into<PathBuf>,
    ) -> Result<Self, TaskError> {
        let id = id.into();
        let root = Root {
            id: format!("{id}-{LEGACY_ROOT_LABEL}"),
            label: LEGACY_ROOT_LABEL.to_string(),
            path: cwd.into(),
            access: RootAccess::ReadWrite,
            primary: true,
        };
        Self::new(id, vec![root])
    }

    pub fn session_id(&self) -> &str {
        &self.id
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Validate and set an explicit title.
    pub fn rename(&mut self, title: impl Into<String>) -> Result<(), TaskError> {
        let title = title.into();
        let title = title.trim();
        if title.is_empty() {
            return Err(TaskError::EmptyTitle);
        }
        let chars = title.chars().count();
        if chars > 80 {
            return Err(TaskError::TitleTooLong(chars));
        }
        self.title = Some(title.to_string());
        Ok(())
    }

    pub fn primary_root(&self) -> Option<&Root> {
        self.roots.iter().find(|root| root.primary)
    }

    pub fn root(&self, label: &str) -> Option<&Root> {
        self.roots.iter().find(|root| root.label == label)
    }
}

/// A label is `[a-z0-9][a-z0-9-]*`, at most 32 bytes.
pub fn is_slug(label: &str) -> bool {
    let bytes = label.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 {
        return false;
    }
    let first = bytes[0];
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(label: &str, path: &str, primary: bool) -> Root {
        Root {
            id: format!("{label}-id"),
            label: label.to_string(),
            path: PathBuf::from(path),
            access: RootAccess::ReadWrite,
            primary,
        }
    }

    #[test]
    fn legacy_workspace_becomes_one_primary_root() {
        let task = Task::from_legacy_session("01ABC", "/repo").unwrap();
        assert_eq!(task.id, "01ABC");
        assert_eq!(task.session_id(), "01ABC");
        assert_eq!(task.roots.len(), 1);
        assert_eq!(task.roots[0].label, "workspace");
        assert_eq!(task.roots[0].path, PathBuf::from("/repo"));
        assert_eq!(task.roots[0].access, RootAccess::ReadWrite);
        assert!(task.roots[0].primary);
    }

    #[test]
    fn no_root_task_is_valid() {
        let task = Task::new("01ABC", vec![]).unwrap();
        assert!(task.roots.is_empty());
        assert!(task.primary_root().is_none());
    }

    #[test]
    fn labels_are_slugs_and_unique() {
        assert!(is_slug("code-2"));
        assert!(is_slug("2docs"));
        assert!(!is_slug("Docs"));
        assert!(!is_slug("参考"));
        assert!(!is_slug("code_2"));
        assert!(!is_slug("-code"));
        assert!(!is_slug("a".repeat(33).as_str()));

        let err = Task::new(
            "id",
            vec![root("code", "/a", false), root("code", "/b", false)],
        )
        .unwrap_err();
        assert_eq!(err, TaskError::DuplicateLabel("code".to_string()));
    }

    #[test]
    fn at_most_one_primary_and_sixteen_roots() {
        let err = Task::new("id", vec![root("a", "/a", true), root("b", "/b", true)]).unwrap_err();
        assert_eq!(err, TaskError::MultiplePrimary);

        let roots = (0..17)
            .map(|index| root(&format!("r{index}"), &format!("/r{index}"), false))
            .collect();
        assert!(matches!(
            Task::new("id", roots).unwrap_err(),
            TaskError::TooManyRoots(17)
        ));
    }

    #[test]
    fn a_root_reports_missing_when_its_directory_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let root = Root {
            id: "r1".to_string(),
            label: "docs".to_string(),
            path: dir.path().to_path_buf(),
            access: RootAccess::ReadWrite,
            primary: true,
        };
        assert_eq!(root.state(), RootState::Ready);
        std::fs::remove_dir_all(dir.path()).unwrap();
        assert_eq!(root.state(), RootState::Missing);
    }

    /// 预设写穿两层：审批策略与 roots 的读写标记。完全访问不覆写 roots，
    /// 否则会把用户逐个设的只读目录悄悄抹掉。
    #[test]
    fn a_preset_writes_through_to_approval_and_roots() {
        assert_eq!(
            AccessPreset::ReadOnly.approval_mode(),
            crate::approval::ApprovalMode::Manual
        );
        assert_eq!(
            AccessPreset::ReadOnly.root_access(),
            Some(RootAccess::ReadOnly)
        );
        assert_eq!(
            AccessPreset::WorkspaceWrite.root_access(),
            Some(RootAccess::ReadWrite)
        );
        assert_eq!(
            AccessPreset::AutoJudge.approval_mode(),
            crate::approval::ApprovalMode::AutoJudge
        );
        assert_eq!(
            AccessPreset::AutoJudge.root_access(),
            Some(RootAccess::ReadWrite)
        );
        assert_eq!(AccessPreset::FullAccess.root_access(), None);
        assert_eq!(
            AccessPreset::FullAccess.approval_mode(),
            crate::approval::ApprovalMode::Manual
        );
        assert!(AccessPreset::FullAccess.is_full_access());
        assert!(!AccessPreset::AutoJudge.is_full_access());
        // 四个标签是持久身份，改名会让老日志反序列化失败。
        assert_eq!(AccessPreset::ReadOnly.label(), "read-only");
        assert_eq!(AccessPreset::WorkspaceWrite.label(), "workspace-write");
        assert_eq!(AccessPreset::AutoJudge.label(), "auto-judge");
        assert_eq!(AccessPreset::FullAccess.label(), "full-access");
    }

    /// 老日志没有 `preset` 字段：从 `approval_mode` 与 roots 推断，且**绝不**
    /// 推断出完全访问——那是只能由用户显式切换产生的状态。
    #[test]
    fn a_legacy_task_never_infers_full_access() {
        use crate::approval::ApprovalMode;

        let read_only = Root {
            access: RootAccess::ReadOnly,
            ..root("docs", "/docs", true)
        };
        assert_eq!(
            AccessPreset::from_legacy(ApprovalMode::Manual, &[read_only]),
            AccessPreset::ReadOnly
        );
        assert_eq!(
            AccessPreset::from_legacy(ApprovalMode::AutoJudge, &[root("code", "/src", true)]),
            AccessPreset::AutoJudge
        );
        assert_eq!(
            AccessPreset::from_legacy(ApprovalMode::Manual, &[root("code", "/src", true)]),
            AccessPreset::WorkspaceWrite
        );
        // 没有 roots 的任务不能算「全只读」。
        assert_eq!(
            AccessPreset::from_legacy(ApprovalMode::Manual, &[]),
            AccessPreset::WorkspaceWrite
        );
    }
}
