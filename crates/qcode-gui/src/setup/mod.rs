use crate::forms::{self, FieldKind, FieldSpec, Page, TableSpec};
use crate::gui_prefs::GuiPreferences;
use crate::window_icon;
use gpui_kit::base::Selectable;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, TextareaState, WrappingIndent};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::text::TextView;
// `*` re-exports `gpui_macros::test` — a proc-macro attribute named `test`.
// Anything that globs this module (`use super::*` in a child, or a test module
// added straight to one of these files) resolves `#[test]` to that macro, whose
// expansion re-emits an unqualified `#[test]`: infinite recursion until the
// crate's `recursion_limit` trips. Test modules here must import names
// explicitly. See `models::label_tests`.
use gpui_kit::{div, prelude::*, *};
use qcode_core::event::Scope;
use qcode_core::policy::{Action, Rule};
use qcode_kernel::config::{self, Config, NetworkMode, ProviderConfig, UnknownHost};
use qcode_kernel::config_edit::ConfigEdit;
use qcode_tools::sandbox::SandboxMode;

use qcode_kernel::config::SandboxNetworkMode;
use qcode_tools::web_search::SearchBackend;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use qcode_tools::skills::{SkillIndex, SkillSummary};

mod credentials;
mod fields;
mod models;
mod render;
mod save;
mod skills;
mod tables;
mod templates;

#[cfg(test)]
mod tests;

pub(crate) use fields::*;
pub(crate) use skills::OpenSkill;
pub(crate) use tables::{is_commit_table, snapshot_of_row};

/// 表格行的两种状态（设置模式的三张表：MCP / 审批规则 / 计价）。
///
/// 查看态只显示已提交的文本（空值是 `—`）加一个「编辑」；编辑态是输入控件
/// 加「保存」/「取消」。同一张表同一时刻只有一行在编辑态（`SetupView::editing_row_in`），
/// 表与表之间互不影响。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowMode {
    View,
    Edit,
}

/// 一行「已提交」的值：查看态显示它，「取消」回到它。
///
/// 存的是字符串而不是控件句柄——查看态不该再去读 `Entity`，回滚也只是把
/// 字符串写回输入框。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RowSnapshot {
    pub(crate) cells: BTreeMap<&'static str, String>,
    pub(crate) textareas: BTreeMap<&'static str, String>,
    pub(crate) bools: BTreeMap<&'static str, bool>,
    pub(crate) selects: BTreeMap<&'static str, String>,
    /// Provider 行的模型目录：弹框里能加/删/改，「取消」要一起回滚。
    pub(crate) models: Vec<ModelSnapshot>,
}

/// 模型目录里的一行，存成文本（回滚时再造回输入控件）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ModelSnapshot {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) context_window: String,
    pub(crate) max_tokens: String,
}

/// One editable cell in a table row.
pub(crate) struct RowState {
    id: u64,
    /// Single-line cells. A value must never be a newline-joined list here:
    /// gpui-base's single-line inputs strip `\n`/`\r` on insert, which would
    /// glue the items together. Multi-line cells live in [`Self::textareas`].
    cells: BTreeMap<&'static str, Entity<InputState>>,
    /// Multi-line cells (`FieldKind::Lines`): newline-joined argv/path/host
    /// lists, one item per line. They must be edited with a multi-line input;
    /// a single-line Input would silently drop the newlines and corrupt the
    /// value on the next save.
    textareas: BTreeMap<&'static str, Entity<TextareaState>>,
    bools: BTreeMap<&'static str, bool>,
    selects: BTreeMap<&'static str, String>,
    /// The provider route's model catalog (U2), as editable draft rows. An
    /// empty list means "serve the catalog's built-in models".
    models: Vec<ModelRowState>,
    /// 查看态 / 编辑态。`providers` 行恒为查看态（设置模式的字段编辑在弹框里，
    /// 向导模式不区分）。
    mode: RowMode,
    /// 最后一次提交的值；`None` = 还没提交过（新加的行）。查看态显示它，
    /// 「取消」回到它，`None` 时「取消」等于把这一行丢掉。
    committed: Option<RowSnapshot>,
    /// 点「保存」没通过校验的原因，显示在该行按钮旁边（不占页面顶部的全局
    /// 错误位：那一条是给自动保存字段用的）。
    error: Option<String>,
}

/// One model row of a provider's catalog: id/name plus the two capacities,
/// all held as text inputs so the form owns the keystrokes.
pub(crate) struct ModelRowState {
    pub(crate) id: u64,
    pub(crate) model_id: Entity<InputState>,
    pub(crate) name: Entity<InputState>,
    pub(crate) context_window: Entity<InputState>,
    pub(crate) max_tokens: Entity<InputState>,
}

pub(crate) struct TableState {
    rows: Vec<RowState>,
}

/// What a settings-mode auto save writes. Scalar keys go through the kernel's
/// `set_scalar` (config.toml) or `GuiPreferences::update` (`gui.*` → gui.json);
/// tables are rebuilt from the form state like `save()` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AutoSaveKind {
    Scalar(&'static [&'static str]),
    Tables,
}

/// Which surface an in-flight model probe serves: the editing provider's row,
/// or the custom declaration card's drafts. The candidate picker adopts into
/// that surface; the poll loop drops results once the surface closes or
/// switches (the editor, the custom card and the add-model dialog are open one
/// at a time).
#[derive(Clone, PartialEq)]
pub(crate) enum ProbeSurface {
    Provider(String),
    Custom,
}

pub struct SetupView {
    path: PathBuf,
    data_dir: PathBuf,
    wizard: bool,
    config: Config,
    prefs: GuiPreferences,
    edit: ConfigEdit,
    page: usize,
    inputs: BTreeMap<String, Entity<InputState>>,
    /// Multi-line scalar fields (`FieldKind::Lines`), e.g. `network.allow` or
    /// `search.api_key_command`: one item per line. Kept separate from
    /// [`Self::inputs`] because a single-line Input strips newlines.
    textareas: BTreeMap<String, Entity<TextareaState>>,
    bools: BTreeMap<String, bool>,
    selects: BTreeMap<String, String>,
    tables: BTreeMap<String, TableState>,
    next_row_id: u64,
    error: Option<String>,
    info: Option<String>,
    repair: Option<String>,
    saved: bool,
    /// Model-probe (`探测模型`) output: "探测中…" while in flight, then the
    /// discovered model ids (one per line) or the error text.
    probe_result: Option<String>,
    /// Channel the probe thread reports through; drained while rendering.
    probe_rx: Option<
        std::sync::mpsc::Receiver<Result<Vec<qcode_providers::discovery::ModelCandidate>, String>>,
    >,
    /// `试一次` for the shell environment (ADR-0064): the summary line, then
    /// the channel the worker thread reports through.
    shell_probe_note: Option<String>,
    shell_probe_rx: Option<std::sync::mpsc::Receiver<String>>,
    /// Models-section state (settings mode, provider card list).
    /// The route whose edit dialog is open; one provider at a time.
    editing_provider: Option<String>,
    /// Provider 编辑弹框打开那一刻的行值：弹框的「取消」按它回滚。没有它，
    /// 取消掉的草稿会留在行里，被下一次表格写盘一起带进 config.toml。
    provider_editor_snapshot: Option<RowSnapshot>,
    /// 编辑已有 Provider 时锁定套餐：从卡片「编辑」进入的编辑页不允许切换
    /// 套餐（一个 Provider 的套餐在添加时确定）；picker 添加流程不受限。
    editing_package_locked: bool,
    /// The edit dialog's "更多配置" section is collapsed by default: the API
    /// key is the only field shown first, the fixed config values and the
    /// model catalog appear after expanding.
    editor_expanded: bool,
    /// 编辑对话框内的一行小字错误（如 API 密钥判空）：显示在对话框内部，
    /// 不占设置页顶部标题下方的全局错误位。
    provider_error: Option<String>,
    /// 编辑对话框内的一行蓝色小字成功提示（如密钥已存入钥匙串），同样
    /// 只显示在对话框内部。
    provider_notice: Option<String>,
    /// Route awaiting the delete-confirmation dialog.
    delete_target: Option<String>,
    /// "已保存 {provider}。" status line; cleared by the next edit gesture.
    saved_notice: Option<String>,
    /// Whether the custom-provider declaration card is open.
    declaring: bool,
    /// Whether the provider-picker overlay (「添加模型」→ 选择 Provider) is open.
    /// The picker only selects; picking a route opens the edit dialog.
    adding_provider: bool,
    /// 太极登录（设置页「登录」按钮）的结果通道：worker 线程回报
    /// `Result<(), String>`，前台轮询更新提示。
    tj_login_rx: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    /// 可配置 OAuth2 统一认证（设置页编辑弹框内的草稿）：登录模式 + 端点/客户端
    /// 标识。只有 route 为 oauth2 时创建；保存时写入 `providers.<route>.oauth2`。
    oauth2_mode: String,
    oauth2_client_id: Option<Entity<InputState>>,
    oauth2_client_secret: Option<Entity<InputState>>,
    oauth2_auth_url: Option<Entity<InputState>>,
    oauth2_token_url: Option<Entity<InputState>>,
    oauth2_scope: Option<Entity<InputState>>,
    /// 回调地址的**端口**（host 与路径固定为 `127.0.0.1:/oauth2/callback`）：
    /// loopback 监听永远绑 127.0.0.1（kernel loopback 模块），端口也是固定的
    /// （默认 [`LOOPBACK_PORT`]），**不可编辑**，只做展示；保存时拼回
    /// `http://127.0.0.1:{port}/oauth2/callback`。
    oauth2_redirect_port: String,
    /// OAuth2 登录（设置页「登录」按钮）的结果通道。
    oauth2_login_rx: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    /// Provider routes whose model list is expanded on the Models page (pure UI
    /// state, never persisted).
    expanded_routes: BTreeSet<String>,
    /// Route whose pure "add model" dialog is open (from the expanded model
    /// list's 「在此 Provider 添加模型」). Unlike the edit dialog this shows
    /// only the model catalog editor, no credentials/config/delete.
    adding_model_provider: Option<String>,
    /// Probe candidate model ids (U3): open while Some, adopted on confirm.
    probe_candidates: Option<Vec<qcode_providers::discovery::ModelCandidate>>,
    /// Probe candidates the user picked to adopt.
    probe_picked: HashSet<String>,
    /// Probe candidate search-box text.
    probe_query: String,
    /// The picker's search input (created while the picker is open).
    probe_search: Option<Entity<InputState>>,
    /// 计价表模型选择器的搜索框与当前搜索词（一次只开一个弹层，共用一份状态；
    /// 打开时清空，输入变化经订阅回到 `price_picker_query`）。
    price_picker_query: String,
    price_picker_search: Option<Entity<InputState>>,
    /// Which surface the in-flight probe serves (see [`ProbeSurface`]); the
    /// poll loop and the picker adoption read it to find the adoption target.
    probe_target: Option<ProbeSurface>,
    /// Custom-provider declaration card drafts (U4); all `Some` while open.
    custom_route: Option<Entity<InputState>>,
    custom_name: Option<Entity<InputState>>,
    custom_base_url: Option<Entity<InputState>>,
    custom_key_env: Option<Entity<InputState>>,
    /// Wire protocol chosen on the declaration card.
    custom_protocol: String,
    /// Model drafts on the declaration card (adopted only on create).
    custom_models: Vec<ModelRowState>,
    custom_error: Option<String>,
    /// A sandbox mode the user clicked but the machine cannot honour (e.g.
    /// `bwrap` without bubblewrap installed). While `Some`, a modal explains
    /// how to make it available; the selection is left unchanged.
    /// 沙箱不可用时要弹出的说明（已翻译）。
    ///
    /// 原先这里硬编码一段中文，英文用户会看到一整段中文——中文那条门禁把它当
    /// 「有意不翻」放行了，实际只是漏了。译文在这里就算好（`tr("…")` 的字面量
    /// 落在置值处，门禁 6 才看得见），渲染处直接用。
    sandbox_blocked_message: Option<std::borrow::Cow<'static, str>>,
    /// The help circle whose popover is open. Driven by hover: entering the
    /// circle sets it, mouse-out or the popover closing for another reason
    /// clears it. Kept as state because the popover is controlled (`open` +
    /// `on_open_change`), which is how hover becomes the trigger.
    hover_help: Option<String>,
    /// Set when the settings window is closing: background tasks (the model
    /// probe poll loop, auto-save debounce) short-circuit instead of touching
    /// the removed window, which GPUI would report as "window not found".
    pub(crate) closing: bool,
    /// Settings-mode auto save: the last change not yet flushed, and the
    /// generation of the trailing-debounce timer that flushes it (only the
    /// newest generation fires, so rapid typing coalesces into one write).
    pending_auto_save: Option<AutoSaveKind>,
    auto_save_generation: u64,
    /// A config write is in flight on the background executor. While true,
    /// further flushes queue into `pending_auto_save` and the completion
    /// callback re-flushes them, keeping writes strictly serial (two atomic
    /// writes racing would clobber each other's rename).
    auto_save_writing: bool,
    /// 「语言已保存，重启后生效」提示弹窗（ADR-0105 §9）：一次保存把
    /// `[ui] language` 改掉之后置真，用户点掉弹窗才清零。语言在进程启动那一刻
    /// 定死，运行期不重绘界面，设置页能做的只有告知。
    language_restart_hint: bool,
    /// One close attempt has already been refused because the last write failed.
    /// The next one goes through, so a read-only config cannot trap the user.
    close_after_save_error: bool,
    /// config watch ticker 已启动（幂等，避免每个渲染帧重复 spawn）。
    config_ticker_running: bool,
    /// Kept alive so text edits (which fire `InputEvent::Change` on the input
    /// entities, not on this view) can trigger auto saves. Wizard mode never
    /// subscribes.
    _input_subscriptions: Vec<gpui_kit::Subscription>,
    /// The 技能 list's data (ADR-0110 §2): the live session index in the GUI,
    /// a locally discovered one everywhere else.
    skills: Arc<SkillIndex>,
    /// Where project skill roots resolve. Only for display and for the local
    /// discovery fallback; a live index already did its own.
    skills_workspace: PathBuf,
    /// Whether [`Self::skills`] is the running session's index. When false the
    /// switches can only write the file — there is no kernel to tell.
    skills_live: bool,
    /// Rows for the list, rebuilt when the index revision moves.
    skill_rows: Vec<SkillSummary>,
    skill_rows_revision: u64,
    /// Which page of the 技能 list is showing (1-based; clamped on render).
    skill_page: usize,
    /// `[skills] disabled` entries that match nothing discovered.
    stale_skill_keys: Vec<String>,
    /// The content dialog (ADR-0110 §7).
    open_skill: Option<OpenSkill>,
    /// The 管理模板 dialog (TEMPLATES.md §8): which kind it manages — the
    /// Models page opens `Llm`, the MCP page `Mcp`, the Skills page `Skill`.
    /// One dialog at a time.
    template_manager: Option<qcode_kernel::template::Kind>,
    /// `(kind, id)` awaiting the delete confirmation inside the manager dialog.
    /// Only imported templates can be deleted; built-in ones never reach here.
    template_delete: Option<(qcode_kernel::template::Kind, String)>,
    /// One-line status inside the manager dialog (import/delete results).
    template_notice: Option<String>,
}

/// 把 `Switch` 放进一个**按内容取宽**的横向容器。
///
/// `Switch`（gpui-component）内部是 `h_flex()` 的块级盒子：直接放进块级或纵向
/// flex 容器里会被拉满整行宽，点击事件也跟着铺满整行——开关右边那段空白点一下
/// 也会切换。横向 flex 容器的子元素按内容取宽，点击区就只剩轨道本身。
pub(crate) fn switch_cell(switch: impl IntoElement) -> impl IntoElement {
    div().flex().child(switch)
}

/// Install the one close path every settings/setup window shares.
///
/// Three places open these windows (the wizard, `qcode settings`, and 设置 in the GUI)
/// and each used to spell out its own teardown. Spelling it out again for the save
/// flush is how one of them ends up without it, so the whole sequence — flush, mark
/// closing, hide-then-remove — lives here, and every opener calls this.
pub(crate) fn wire_close_handler(
    window: &mut Window,
    view: &gpui_kit::Entity<SetupView>,
    cx: &mut App,
) {
    let view = view.clone();
    window.on_window_should_close(cx, move |window, cx| {
        // Returns false when the last edit could not be written: the view puts the
        // reason on screen, and the window stays open so it is read.
        //
        // `update` returns a plain bool here (not a Result): the entity is alive by
        // construction — it is the window being processed.
        let may_close = view.update(cx, |view, cx| view.prepare_to_close(cx));
        if !may_close {
            return false;
        }
        close_settings_window(window, cx);
        false
    });
}

/// Close a settings/setup window without racing the platform's teardown.
///
/// On Windows the platform reports activation changes through a callback that
/// runs on a later main-thread tick. Removing the window synchronously makes
/// that callback target a window GPUI has already dropped, logging a spurious
/// "window not found": deactivating a window (hiding/minimizing it, or
/// destroying the active one) delivers WM_ACTIVATE, which spawns the
/// `active_status_change` callback on the executor, and that callback runs
/// after the window was removed.
///
/// So the close is split into posted/scheduled steps that keep the window
/// registered until the deactivation callback has run:
/// 1. The window is hidden right away (posted, never processed synchronously
///    inside this App update — a synchronous `ShowWindow` would re-enter the
///    window proc and dispatch input into the now-active main window while the
///    App is still borrowed, "RefCell already borrowed").
/// 2. On the next main-thread tick another window is activated via the raw
///    HWND *outside* any App update. That deactivates the settings window and
///    queues the `active_status_change` callback while it is still registered.
/// 3. The removal is enqueued after that callback, so it runs before the
///    window disappears.
///
/// `wire_close_handler` is the entry point that uses it; nothing else should call
/// this directly, or that caller would skip the auto-save flush.
pub(crate) fn close_settings_window(window: &mut Window, cx: &mut App) {
    // 这里始终处于 `on_window_should_close` 的 `cx.update` 内（持有
    // `&mut App`），所以隐藏必须推迟：macOS 的 `orderOut:` 会同步派发
    // `windowDidBecomeKey:` 并请求一帧，二次借用 App 会报
    // "RefCell already borrowed"。
    crate::tray::hide_window_later(window, cx);
    // The settings window is taken out of the window table while this update
    // runs, so any handle still listed belongs to another window.
    let handle = window.window_handle();
    #[cfg(target_os = "windows")]
    let other = cx.windows().into_iter().find(|h| *h != handle);
    // The only `&mut` use is the Windows-only activation below; elsewhere the
    // handle is just cloned, so keep the binding itself immutable.
    let async_cx = cx.to_async();
    let executor = cx.foreground_executor().clone();
    let removal_executor = executor.clone();
    executor
        .spawn(async move {
            #[cfg(target_os = "windows")]
            if let Some(other) = other {
                // Read the other window's raw HWND inside an App update (no
                // window messages are sent by that read), then deactivate the
                // settings window by activating it from outside any update.
                let mut async_cx = async_cx.clone();
                let other_hwnd = other
                    .update(&mut async_cx, |_, window, _| {
                        <Window as raw_window_handle::HasWindowHandle>::window_handle(window)
                            .ok()
                            .and_then(|handle| match handle.as_raw() {
                                raw_window_handle::RawWindowHandle::Win32(win32) => {
                                    Some(win32.hwnd.get())
                                }
                                _ => None,
                            })
                    })
                    .ok()
                    .flatten();
                if let Some(other_hwnd) = other_hwnd {
                    unsafe {
                        windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow(
                            other_hwnd as _,
                        );
                    }
                }
            }
            // Enqueue the removal only after the step above, so the
            // deactivation callback the platform queued runs first.
            let mut removal_cx = async_cx.clone();
            removal_executor
                .spawn(async move {
                    let _ = handle.update(&mut removal_cx, |_, window, _| window.remove_window());
                })
                .detach();
        })
        .detach();
}

/// Open the first-run/setup wizard. Returns when the user saves (which quits
/// the GPUI app) or closes the window.
pub fn run_setup(path: PathBuf, data_dir: PathBuf) {
    // 与 `run` 同一条路：语言在窗口建起来之前定。首次运行的向导此时配置还不存在，
    // `configured_language` 会返回 `None`，于是走环境变量/系统 —— 正是要的行为。
    let language = qcode_kernel::configured_language(
        Some(path.clone()),
        &std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    );
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        // 框架自带文案（剪贴板 Copy、日历周标题、表格分页…）一直停在默认 `en`，
        // 因为这里从来没设过语言 —— 那是 ADR-0105 §1 记的既有 bug。gpui-kit 与
        // 我们用的是**同一份** rust-i18n，所以这一次 `init` 两边一起生效。
        qcode_i18n::init(language.as_deref());
        let options = window_icon::attach(WindowOptions::default());
        // gpui-kit 0.13: open_window 异步化，builder 必须是 'static 的 move 闭包，
        // 结果不再同步返回；失败只会记日志（原 expect panic 不再成立）。
        gpui_kit::open_window(options, cx, move |window, cx| {
            window_icon::identify(window);
            window.activate_window();
            let view = cx.new(|cx| SetupView::new(path, data_dir, true, None, window, cx));
            wire_close_handler(window, &view, cx);
            view
        })
        .detach_and_log_err(cx);
    });
}

/// Open the same form pages as a settings window (no wizard restart).
pub fn run_settings(path: PathBuf, data_dir: PathBuf) {
    // 与 `run` 同一条路：语言在窗口建起来之前定。首次运行的向导此时配置还不存在，
    // `configured_language` 会返回 `None`，于是走环境变量/系统 —— 正是要的行为。
    let language = qcode_kernel::configured_language(
        Some(path.clone()),
        &std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    );
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        // 框架自带文案（剪贴板 Copy、日历周标题、表格分页…）一直停在默认 `en`，
        // 因为这里从来没设过语言 —— 那是 ADR-0105 §1 记的既有 bug。gpui-kit 与
        // 我们用的是**同一份** rust-i18n，所以这一次 `init` 两边一起生效。
        qcode_i18n::init(language.as_deref());
        let options = window_icon::attach(WindowOptions::default());
        gpui_kit::open_window(options, cx, move |window, cx| {
            window_icon::identify(window);
            window.activate_window();
            let view = cx.new(|cx| SetupView::new(path, data_dir, false, None, window, cx));
            wire_close_handler(window, &view, cx);
            view
        })
        .detach_and_log_err(cx);
    });
}

impl SetupView {
    pub(crate) fn new(
        path: PathBuf,
        data_dir: PathBuf,
        wizard: bool,
        // `(live index, workspace)`: `None` means "no kernel yet", and the view
        // discovers skills itself (ADR-0110 §2).
        skills: Option<(Arc<SkillIndex>, PathBuf)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let loaded = config::load(&path);
        let repair = if path.exists() {
            loaded.as_ref().err().map(ToString::to_string)
        } else {
            None
        };
        let mut config = loaded.unwrap_or_else(|_| Config::default());
        // 与 kernel `load_config` 一致：导入的 provider 模板合并进有效配置
        // （user > imported > catalog）。GUI 不合并的话，导入的 provider 会在
        // 任何一次从磁盘重载配置/重开设置窗口时消失——模板文件还在（管理模板
        // 页仍显示），只是内存配置里没了它。
        qcode_kernel::template::merge_imported_providers(&mut config, &data_dir);
        let prefs = GuiPreferences::load(&data_dir);
        let edit = ConfigEdit::open(&path).unwrap_or_else(|_| ConfigEdit::empty(&path));
        let (live_index, workspace) = match skills {
            Some((index, workspace)) => (Some(index), workspace),
            None => (
                None,
                std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            ),
        };
        let (skill_index, skills_live) =
            SetupView::build_skill_index(&config, workspace.clone(), live_index);
        let mut view = Self {
            path,
            data_dir,
            wizard,
            config: config.clone(),
            prefs: prefs.clone(),
            edit,
            page: if wizard { 0 } else { 1 },
            inputs: BTreeMap::new(),
            textareas: BTreeMap::new(),
            bools: BTreeMap::new(),
            selects: BTreeMap::new(),
            tables: BTreeMap::new(),
            next_row_id: 0,
            error: None,
            info: None,
            repair,
            saved: false,
            probe_result: None,
            probe_rx: None,
            shell_probe_note: None,
            shell_probe_rx: None,
            editing_provider: None,
            provider_editor_snapshot: None,
            editing_package_locked: false,
            editor_expanded: false,
            provider_error: None,
            provider_notice: None,
            delete_target: None,
            saved_notice: None,
            declaring: false,
            adding_provider: false,
            tj_login_rx: None,
            oauth2_mode: "pkce".to_string(),
            oauth2_client_id: None,
            oauth2_client_secret: None,
            oauth2_auth_url: None,
            oauth2_token_url: None,
            oauth2_scope: None,
            oauth2_redirect_port: String::new(),
            oauth2_login_rx: None,
            expanded_routes: BTreeSet::new(),
            adding_model_provider: None,
            probe_candidates: None,
            probe_picked: HashSet::new(),
            probe_query: String::new(),
            price_picker_query: String::new(),
            price_picker_search: None,
            probe_target: None,
            probe_search: None,
            custom_route: None,
            custom_name: None,
            custom_base_url: None,
            custom_key_env: None,
            custom_protocol: "openai".to_string(),
            custom_models: Vec::new(),
            custom_error: None,
            sandbox_blocked_message: None,
            hover_help: None,
            closing: false,
            close_after_save_error: false,
            language_restart_hint: false,
            config_ticker_running: false,
            pending_auto_save: None,
            auto_save_generation: 0,
            auto_save_writing: false,
            _input_subscriptions: Vec::new(),
            skills: skill_index,
            skills_workspace: workspace,
            skills_live,
            skill_rows: Vec::new(),
            skill_rows_revision: u64::MAX,
            skill_page: 1,
            stale_skill_keys: Vec::new(),
            open_skill: None,
            template_manager: None,
            template_delete: None,
            template_notice: None,
        };
        for field in forms::FIELDS {
            let key = field.path.join(".");
            match field.kind {
                FieldKind::Bool => {
                    view.bools.insert(key, scalar_bool(&config, field.path));
                }
                FieldKind::Select(options) => {
                    view.selects
                        .insert(key, scalar_string(&config, field.path, options));
                }
                FieldKind::Lines => {
                    // 多行字段（每行一项）用多行输入框承载：单行 Input 会把
                    // 换行剥掉，导致保存时项被粘成一项（见 is_lines_cell）。
                    let textarea_entity = textarea(
                        window,
                        cx,
                        scalar_string(&config, field.path, &[]),
                        &qcode_i18n::tr(field.label),
                    );
                    if !wizard {
                        let path: &'static [&'static str] = field.path;
                        let subscription = cx.subscribe(
                            &textarea_entity,
                            move |view, _input, event: &InputEvent, cx| {
                                if matches!(event, InputEvent::Change) {
                                    view.auto_save(cx, AutoSaveKind::Scalar(path), true);
                                }
                            },
                        );
                        view._input_subscriptions.push(subscription);
                    }
                    view.textareas.insert(key, textarea_entity);
                }
                _ => {
                    let input_entity = input(
                        window,
                        cx,
                        scalar_string(&config, field.path, &[]),
                        &qcode_i18n::tr(field.label),
                    );
                    if !wizard {
                        // Text edits fire on the input entity, not this view;
                        // the subscription turns each change into a debounced
                        // auto save of that one key.
                        let path: &'static [&'static str] = field.path;
                        let subscription = cx.subscribe(
                            &input_entity,
                            move |view, _input, event: &InputEvent, cx| {
                                if matches!(event, InputEvent::Change) {
                                    view.auto_save(cx, AutoSaveKind::Scalar(path), true);
                                }
                            },
                        );
                        view._input_subscriptions.push(subscription);
                    }
                    view.inputs.insert(key, input_entity);
                }
            }
        }
        for field in forms::GUI_FIELDS {
            let key = field.path.join(".");
            match field.kind {
                FieldKind::Select(options) => {
                    view.selects
                        .insert(key, gui_string(&prefs, field.path, options));
                }
                _ => {
                    let input_entity = input(
                        window,
                        cx,
                        gui_string(&prefs, field.path, &[]),
                        &qcode_i18n::tr(field.label),
                    );
                    if !wizard {
                        let path: &'static [&'static str] = field.path;
                        let subscription = cx.subscribe(
                            &input_entity,
                            move |view, _input, event: &InputEvent, cx| {
                                if matches!(event, InputEvent::Change) {
                                    view.auto_save(cx, AutoSaveKind::Scalar(path), true);
                                }
                            },
                        );
                        view._input_subscriptions.push(subscription);
                    }
                    view.inputs.insert(key, input_entity);
                }
            }
        }
        for table in forms::TABLES {
            let key = table.path.join(".");
            view.tables.insert(key, TableState { rows: Vec::new() });
            view.seed_table(table, window, cx);
        }
        view
    }

    /// 幂等地启动 config mtime 检测 ticker（约每 500ms）。主窗口模型菜单的
    /// 「切即默认」会直接写 config.toml；检测到外部写入就把 `self.config`
    /// 刷新到磁盘现值，Provider 列表的默认绿点/「设为默认」按钮与主窗口保持
    /// 同步。本窗口自己的写盘路径（auto-save / pin_default）也会改 mtime，
    /// 刷新读到的是刚写的内容，无副作用；关闭时退出循环。
    fn start_config_ticker(&mut self, cx: &mut Context<Self>) {
        self.config_ticker_running = true;
        let path = self.path.clone();
        let mut last = std::fs::metadata(&path)
            .ok()
            .and_then(|meta| meta.modified().ok());
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(500))
                    .await;
                let alive = this.update(cx, |view, cx| {
                    if view.closing {
                        return false;
                    }
                    let now = std::fs::metadata(&path)
                        .ok()
                        .and_then(|meta| meta.modified().ok());
                    if now.is_some() && now != last {
                        last = now;
                        if let Ok(mut loaded) = qcode_kernel::config::load(&path) {
                            // 磁盘重载同样要合入导入模板，否则一次外部写盘
                            // （主窗口「切即默认」）就把导入的 provider 刷掉。
                            qcode_kernel::template::merge_imported_providers(
                                &mut loaded,
                                &view.data_dir,
                            );
                            view.config = loaded;
                        }
                        cx.notify();
                    }
                    true
                });
                if !alive.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Cmd+= / Cmd+- on macOS, Ctrl+= / Ctrl+- elsewhere: the same zoom the main
    /// window offers. `FONT_SIZE_PX` is the single source of truth; the global
    /// fallback listener may already have applied the step (making this a
    /// no-op). The settings window keeps its own handler so the Font size form
    /// field stays in sync when the zoom is applied while it has focus.
    pub(crate) fn zoom_font(&mut self, delta: i32, window: &mut Window, cx: &mut Context<Self>) {
        let current = crate::FONT_SIZE_PX.load(std::sync::atomic::Ordering::Relaxed) as i32;
        let next = (current + delta).clamp(
            crate::gui_prefs::FONT_SIZE_MIN as i32,
            crate::gui_prefs::FONT_SIZE_MAX as i32,
        ) as u32;
        if next == current as u32 {
            return;
        }
        self.prefs.font_size = next;
        crate::FONT_SIZE_PX.store(next, std::sync::atomic::Ordering::Relaxed);
        if let Err(error) = GuiPreferences::update(&self.data_dir, |prefs| prefs.font_size = next) {
            tracing::warn!(%error, "cannot save gui.json");
        }
        self.prefs.apply(cx);
        // Keep the form's Font size field in sync so a later edit of another
        // field doesn't leave it showing a stale value.
        if let Some(input) = self.inputs.get("gui.font_size") {
            input.update(cx, |state, cx| {
                state.set_value(next.to_string(), window, cx);
            });
        }
        cx.notify();
    }
}
