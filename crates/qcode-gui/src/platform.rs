//! Native platform helpers: file/directory pickers with captions in the
//! machine's UI language.
//!
//! **这里的文案故意不进翻译表（I18N.md 的例外）。** 它们不是我们的界面，而是
//! 操作系统对话框里的一句提示：对话框自身的按钮、侧栏、树节点由系统按**机器显示
//! 语言**渲染，我们只补一句 prompt/caption。如果这句跟着 `QCODE_LANG` 走，那么在
//! 一台中文 macOS 上把 `QCODE_LANG=en` 的人会得到一个「英文 caption + 中文按钮」
//! 的半截对话框——比两边都用中文更糟。
//!
//! 所以判定用 [`native_ui_is_zh`]（读 `AppleLanguages` / `LANG`）。Windows 不再
//! 在这里弹对话框：它走 GPUI 自己的 `prompt_for_paths`（进程内 IFileOpenDialog，
//! 后台线程 + `DialogOwner`，对话框从属 qcode 且不单独出现在 Alt+Tab/任务栏）。
//! 这几条中文字面量因此会**永久留在门禁 2 的基线里**：基线只能表达「还存在」，
//! 不能表达「故意留着」，理由就写在这里。

use std::path::PathBuf;

use crate::shell::Shell;

/// Whether the machine's display language prefers Chinese captions for the
/// native pickers. The dialogs themselves stay native; only the caption text
/// switches between zh and en.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn native_ui_is_zh() -> bool {
    #[cfg(target_os = "macos")]
    {
        let Ok(output) = std::process::Command::new("defaults")
            .args(["read", "-g", "AppleLanguages"])
            .output()
        else {
            return false;
        };
        let text = String::from_utf8_lossy(&output.stdout);
        text.contains("\"zh")
    }
    #[cfg(target_os = "linux")]
    {
        std::env::var("LANG")
            .or_else(|_| std::env::var("LC_ALL"))
            .map(|lang| lang.starts_with("zh"))
            .unwrap_or(false)
    }
}

/// macOS / Linux directory picker (osascript / zenity). On Windows the folder
/// dialog goes through [`pick_path_into`] (GPUI `prompt_for_paths`), so this
/// function is not compiled there.
#[cfg(not(target_os = "windows"))]
pub(crate) fn pick_directory() -> Result<Option<PathBuf>, String> {
    #[cfg(target_os = "macos")]
    {
        let prompt = if native_ui_is_zh() {
            "打开文件夹"
        } else {
            "Open a folder"
        };
        let script = format!("POSIX path of (choose folder with prompt \"{prompt}\")");
        let output = std::process::Command::new("osascript")
            .arg("-e")
            .arg(script)
            .output()
            .map_err(|error| qcode_i18n::trp("gui.err.folder_picker", &[error.to_string()]))?;
        if !output.status.success() {
            // Cancel is a non-zero status with an AppleScript cancel message.
            return Ok(None);
        }
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if path.is_empty() {
            return Ok(None);
        }
        Ok(Some(PathBuf::from(path.trim_end_matches('/'))))
    }
    #[cfg(target_os = "linux")]
    {
        let title = if native_ui_is_zh() {
            "打开文件夹"
        } else {
            "Open a folder"
        };
        let output = std::process::Command::new("zenity")
            .arg("--file-selection")
            .arg("--directory")
            .arg(format!("--title={title}"))
            .output()
            .map_err(|error| qcode_i18n::trp("gui.err.folder_picker", &[error.to_string()]))?;
        if !output.status.success() {
            return Ok(None);
        }
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Ok((!path.is_empty()).then(|| PathBuf::from(path)))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = PathBuf::new();
        Err(qcode_i18n::tr("gui.err.no_native_folder_picker")
            .as_ref()
            .to_string())
    }
}

/// macOS / Linux file picker (osascript / zenity). On Windows the file dialog
/// goes through [`pick_path_into`] (GPUI `prompt_for_paths`), so this function
/// is not compiled there.
#[cfg(not(target_os = "windows"))]
pub(crate) fn pick_file() -> Result<Option<PathBuf>, String> {
    #[cfg(target_os = "macos")]
    {
        let prompt = if native_ui_is_zh() {
            "选择文件"
        } else {
            "Choose a file"
        };
        let script = format!("POSIX path of (choose file with prompt \"{prompt}\")");
        let output = std::process::Command::new("osascript")
            .arg("-e")
            .arg(script)
            .output()
            .map_err(|error| qcode_i18n::trp("gui.err.file_picker", &[error.to_string()]))?;
        if !output.status.success() {
            return Ok(None);
        }
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Ok((!path.is_empty()).then(|| PathBuf::from(path)))
    }
    #[cfg(target_os = "linux")]
    {
        let title = if native_ui_is_zh() {
            "选择文件"
        } else {
            "Choose a file"
        };
        let output = std::process::Command::new("zenity")
            .arg("--file-selection")
            .arg(format!("--title={title}"))
            .output()
            .map_err(|error| qcode_i18n::trp("gui.err.file_picker", &[error.to_string()]))?;
        if !output.status.success() {
            return Ok(None);
        }
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Ok((!path.is_empty()).then(|| PathBuf::from(path)))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = PathBuf::new();
        Err(qcode_i18n::tr("gui.err.no_native_file_picker")
            .as_ref()
            .to_string())
    }
}

/// What kind of native path picker to open.
#[derive(Copy, Clone, PartialEq, Eq)]
pub(crate) enum PickKind {
    File,
    Directory,
}

/// Open a path picker and feed the single chosen path (or `None` on cancel)
/// into `on_picked` on the UI thread.
///
/// Windows uses GPUI's own `prompt_for_paths`: the IFileOpenDialog runs on a
/// background thread under the active window's `DialogOwner`, so the dialog is
/// owned by qcode (it stays above qcode across Alt+Tab and never shows up as a
/// separate switching target), and the modal loop never touches GPUI state —
/// no window message can re-enter an event callback and double-borrow `App`.
/// The result is relayed asynchronously.
///
/// Other platforms keep the child-process dialogs (osascript / zenity); those
/// cannot re-enter qcode with window messages, so they complete synchronously
/// inside the spawned task for a uniform async shape.
pub(crate) fn pick_path_into(
    cx: &mut gpui_kit::Context<Shell>,
    kind: PickKind,
    on_picked: impl FnOnce(&mut Shell, &mut gpui_kit::Context<Shell>, Option<PathBuf>) + 'static,
) {
    #[cfg(target_os = "windows")]
    {
        let options = gpui_kit::PathPromptOptions {
            files: kind == PickKind::File,
            directories: kind == PickKind::Directory,
            multiple: false,
            prompt: None,
        };
        let picked_rx = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            let picked = match picked_rx.await {
                Ok(Ok(Some(mut paths))) => paths.drain(..).next(),
                Ok(Err(error)) => {
                    // 对话框自身失败：最常见是选中「此电脑」/库/网络位置等
                    // 虚拟项，`SIGDN_FILESYSPATH` 取不到路径（gpui-pre-windows
                    // 的 file_open_dialog）。不能静默当取消——记日志并提示，
                    // 让「没选上」与「没显示」可区分。
                    tracing::warn!(%error, "native path picker failed");
                    let _ = this.update(cx, |shell, _cx| {
                        shell.ui.app.push_notice(qcode_i18n::trp(
                            "gui.notice.picker_failed",
                            &[error.to_string()],
                        ));
                    });
                    None
                }
                // 用户取消（空结果）静默；Receiver 被 drop 几乎不发生，也静默。
                _ => None,
            };
            let _ = this.update(cx, |shell, cx| on_picked(shell, cx, picked));
        })
        .detach();
    }
    #[cfg(not(target_os = "windows"))]
    {
        cx.spawn(async move |this, cx| {
            let picked = match kind {
                PickKind::File => pick_file(),
                PickKind::Directory => pick_directory(),
            };
            let _ = this.update(cx, |shell, cx| {
                if let Err(error) = &picked {
                    tracing::warn!(%error, "native path picker failed");
                    shell.ui.app.push_notice(qcode_i18n::trp(
                        "gui.notice.picker_failed",
                        std::slice::from_ref(error),
                    ));
                }
                on_picked(shell, cx, picked.ok().flatten());
            });
        })
        .detach();
    }
}
