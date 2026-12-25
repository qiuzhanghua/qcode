//! Transcript rendering: turn cards, blocks, reasoning/tool rows, markdown.
//!
//! Pure view code, split out of `lib.rs` (P0 refactor); it reads `Shell` state
//! but never mutates anything beyond the entity notifications the views do.

#![allow(dead_code)]

use crate::*;
use crate::{
    ANSWER_LINE, ANSWER_SIZE, BODY_LINE, BODY_SIZE, Backend, CAPTION_SIZE, CODE_LINE, CODE_SIZE,
    DisplayUnit, MAIN_PAD_L, MAIN_PAD_R, PROMPT_INSET, RESULT_LINE, RESULT_SIZE, SECONDARY_LINE,
    SECONDARY_SIZE, Shell, TRANSCRIPT_PAD_L, TRANSCRIPT_PAD_R, TURN_RAIL_WIDTH, TaskRow,
    context_label, is_send_shortcut, sp, tool_status,
};
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::assets::IconName;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::InteractiveElementExt as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::diff::Diff;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::message_scroller::MessageScroller;
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{Icon, Size, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::*;
use qcode_core::event::{ToolDiff, ToolStatus};
use qcode_core::task::RootState;
use qcode_ui_bridge::QueueOp;
use qcode_ui_state::{App, Block};

mod dialogs;
mod main;
pub(crate) mod rail;
mod schedule;
mod sidebar;
pub(crate) mod terminal_view;
mod transcript;

pub(crate) use sidebar::task_titles;
pub(crate) use transcript::*;

/// 卡片内容区的最大行数：正文按 `BODY_LINE` 的行高计，超出后先降一号字号，
/// 降号后仍超出再由纵向滚动容器展示（带滚动条），避免提问、报错、权限问询
/// 等卡片被超长内容撑出卡片/窗口。
const CARD_CONTENT_MAX_LINES: f32 = 12.0;

/// 卡片内容区的字号档位：正常 / 内容超长时的小一号。
#[derive(Clone, Copy)]
struct CardText {
    compact: bool,
}

impl CardText {
    /// 按估算的内容行数决定档位：超过 12 行降一号字号；降号后仍超过
    /// 12 行时由调用方的滚动容器提供纵向滚动条。
    fn from_lines(lines: usize) -> Self {
        Self {
            compact: lines > CARD_CONTENT_MAX_LINES as usize,
        }
    }

    /// 正文字号；`compact` 时小一号（减 1px，最小 10px）。
    fn size(self, base: f32) -> gpui_kit::Pixels {
        sp(if self.compact {
            (base - 1.0).max(10.0)
        } else {
            base
        })
    }

    /// 配套行高；`compact` 时随字号收紧（减 2px，最小 12px）。
    fn line(self, base: f32) -> gpui_kit::Pixels {
        sp(if self.compact {
            (base - 2.0).max(12.0)
        } else {
            base
        })
    }

    /// 卡片内容区最大高度：12 行正文（随当前档位的行高缩放）。
    fn max_h(self) -> gpui_kit::Pixels {
        self.line(BODY_LINE) * CARD_CONTENT_MAX_LINES
    }
}

/// 全角字符判定（与终端/转录列宽口径一致）。
fn is_wide_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x11FF
        | 0x2E80..=0x303F
        | 0x3040..=0x30FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xA000..=0xA4CF
        | 0xAC00..=0xD7AF
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x20000..=0x2FA1F
    )
}

/// 估算文本按 `font_size` 在 `width` 宽度内折行后的行数（全角按 1em、
/// 其余按 0.55em 估算），用于判断卡片内容是否需要降一号字号。
fn estimate_card_lines(text: &str, font_size: f32, width: f32) -> usize {
    let usable = width.max(1.0);
    let mut lines = 0usize;
    for line in text.split('\n') {
        if line.is_empty() {
            lines += 1;
            continue;
        }
        let mut used = 0.0f32;
        let mut count = 1usize;
        for ch in line.chars() {
            let w = if is_wide_char(ch) {
                font_size
            } else {
                font_size * 0.55
            };
            if used > 0.0 && used + w > usable {
                count += 1;
                used = w;
            } else {
                used += w;
            }
        }
        lines += count;
    }
    lines.max(1)
}

/// 卡片内容区的默认最大高度（未降字号时 12 行正文）。
fn card_content_max_h() -> gpui_kit::Pixels {
    sp(BODY_LINE) * CARD_CONTENT_MAX_LINES
}

/// The brand blue: the `QC` mark as the dock and tray show it.
///
/// `#2F6BFF` is `build-icons.sh`'s `BRAND_BLUE` — the colour `windows/qcode-tray.ico`
/// and the Linux `IconPixmap` are drawn in, chosen there because Windows and Linux
/// do not tint tray icons and it stays visible on light *and* dark taskbars.
/// **This constant must match that script**: the whole point of using it in the
/// window is that the mark beside the window title is visibly the same mark as
/// the one in the dock, and two hard-coded blues that drift apart would make the
/// change cosmetic-only.
const BRAND_BLUE: u32 = 0x2F6BFF;

/// Dark mode gets one step of lightness, same hue (`#6691FF`, L 59 % → 70 %).
///
/// Not because the hue is wrong on a dark background: it is the *surface* that
/// differs. A taskbar sits behind the tray icon, so `#2F6BFF` is read against a
/// panel; the sidebar header is read against the theme background itself. The
/// numbers, against this theme's own colours (`default-theme.json`: light is
/// white, dark is `neutral-950` = `#0a0a0a`):
///
/// | | brand blue | brightened |
/// |---|---|---|
/// | light background | 4.50:1 | — |
/// | dark background | 4.40:1 | 6.66:1 |
///
/// 4.40 clears the 3:1 floor for a graphic but sits well under the 19:1 the
/// product name beside it gets, so the mark reads as washed out while the text
/// stays crisp. 6.66 lands next to the muted foreground the rest of the UI uses
/// (~7.9:1). Both themes therefore stay *recognisably* the tray blue; only the
/// light theme is the tray's own value — and even that arrives one 8-bit step
/// off (`#2E6AFF`) because it has to pass through `Hsla` to satisfy
/// `text_color`, and that round trip floors. One step on two channels is well
/// under a just-noticeable difference; `tests` pins it at ≤1 rather than
/// asserting a byte identity the colour type cannot deliver.
pub(crate) fn brand_blue(mode: ThemeMode) -> Hsla {
    match mode {
        ThemeMode::Light => rgb(BRAND_BLUE).into(),
        ThemeMode::Dark => rgb(0x6691FF).into(),
    }
}

/// The sidebar divider's resting hairline paints the sidebar surface, so the
/// seam between the task bar and the conversation is invisible. The drag band
/// and its resize cursor still work — only the resting line is dropped.
fn sidebar_handle() -> gpui_kit::base::ResizeHandleRenderer {
    std::rc::Rc::new(|handle, _window, cx| {
        let color = cx.theme().sidebar;
        Some(
            div()
                .flex_none()
                .flex()
                .bg(color)
                .map(|line| match handle.axis() {
                    Axis::Horizontal => line.w(px(1.0)).h_full(),
                    Axis::Vertical => line.h(px(1.0)).w_full(),
                })
                .into_any_element(),
        )
    })
}

/// 自绘工具栏高度。窗口控制按钮（最小化/最大化/关闭）宽 = 高 = 此值，做成
/// 正方形。设置窗口的自绘标题栏共用这个高度（`pub(crate)`）。
pub(crate) const TOOLBAR_H: f32 = 38.0;

/// 工具栏按钮的图标尺寸（折叠/搜索两个图形按钮）。
const TOOLBAR_GLYPH: f32 = 18.0;

/// 工具栏文字按钮（应用/编辑/查看）的字号，用 `px()` 与图标同单位
/// （`sp()` 会随字体缩放轴放大，与图标不一致）。
const TOOLBAR_TEXT: f32 = 14.0;

/// 工具栏下拉菜单（应用/编辑/查看）项正文字号：固定 `px`（不随全局缩放），
/// 所有菜单项统一从这里调。
const MENU_TEXT: f32 = 12.0;

/// 拖拽工具栏时的临时状态：macOS 手动 `start_window_move`；Windows 走
/// `HTCAPTION` 原生 caption，这个状态用不上。
struct TitleBarDrag {
    should_move: bool,
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.reload_on_config_change(cx);
        self.ui.sync_text_states(cx);
        // 用 `window_bounds()`（与恢复路径对称的 placement 矩形）而不是
        // `bounds()`：Windows 上 `bounds()` 是「外框左上角 + 客户区尺寸」的
        // 混搭，存进 gui.json 后再按客户区换算回外框恢复，每次启动都会把窗口
        // 再上移半个隐形边框的高度，反复启动就一路往上爬（工具栏跑到桌面外）。
        let bounds = window.window_bounds().get_bounds();
        let geometry = crate::gui_prefs::WindowGeometry {
            x: bounds.origin.x.as_f32(),
            y: bounds.origin.y.as_f32(),
            width: bounds.size.width.as_f32(),
            height: bounds.size.height.as_f32(),
        };
        if self.prefs.window_geometry.as_ref() != Some(&geometry) {
            self.prefs.window_geometry = Some(geometry.clone());
            // 几何是无主字段的“高频写入”，必须只写自己这一项：整份覆盖会把
            // 设置窗口/引擎刚写进 gui.json 的 `last_session` 冲回旧值。
            if let Err(error) = GuiPreferences::update(&self.data_dir, |prefs| {
                prefs.window_geometry = Some(geometry);
            }) {
                tracing::warn!(%error, "cannot save window geometry");
            }
        }
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .key_context(if self.ui.approvals.current().is_some() {
                "Approval"
            } else {
                "Chat"
            })
            // A no-op listener, kept deliberately: it was a `QCODE_GUI_KEY_DEBUG`
            // scaffold whose body only printed, and whether the root consumes
            // mouse-down affects focus and event bubbling. Deleting the print is
            // safe; deleting the registration is a behaviour change to input
            // handling that nothing here can verify, so it is not this ADR's
            // business.
            .on_mouse_down(MouseButton::Left, {
                let entity = cx.entity();
                move |_event, _window, cx| {
                    // 终端标签菜单打开时，左键点菜单外任意位置都要收起菜单；
                    // 菜单内的左键已在菜单自身上 stop_propagation，不会到这里。
                    entity.update(cx, |shell, cx| {
                        shell.terminal_tab_menu_dismissed_at = None;
                        if shell.terminal_tab_menu.is_some() {
                            shell.terminal_tab_menu = None;
                            cx.notify();
                        }
                    });
                }
            })
            // 右键：只在有文本选中时弹复制菜单（执行过程、执行结果都在
            // transcript 里，是窗口唯一的可选面）。无选中（侧栏/空白区）
            // 则关闭已有菜单，不误弹。选中文本的快照在按下时取，菜单项
            // 的复制动作由 `copy_selection` 读同一份选中。
            .on_mouse_down(MouseButton::Right, {
                let entity = cx.entity();
                move |event, window, cx| {
                    entity.update(cx, |shell, cx| {
                        // 终端标签菜单已打开时，右键菜单外任意位置（含标题栏）
                        // 只收起菜单，不再弹出新的菜单。`dismissed` 覆盖菜单
                        // 先被 on_mouse_down_out 收起的情况。
                        let was_dismissed = shell.terminal_tab_menu_just_dismissed();
                        shell.terminal_tab_menu_dismissed_at = None;
                        if shell.terminal_tab_menu.is_some() || was_dismissed {
                            shell.terminal_tab_menu = None;
                            shell.context_menu = None;
                            cx.notify();
                            return;
                        }
                        if gpui_kit::base::TextSelection::has_selection(window, cx) {
                            shell.context_menu = Some(crate::shell::ContextMenuState {
                                x: event.position.x.as_f32(),
                                y: event.position.y.as_f32(),
                            });
                        } else {
                            shell.context_menu = None;
                        }
                        cx.notify();
                    });
                }
            })
            .on_key_down({
                let entity = cx.entity();
                move |event, window, cx| {
                    if event.keystroke.key == "escape" {
                        entity.update(cx, |shell, cx| {
                            // The command-output card owns Esc while it is the
                            // front card: closing it has to put focus back in
                            // the composer (ADR-0087). When an earlier card is
                            // queued ahead of it, Esc does not steal the card.
                            if shell.front_card() == Some(crate::arbiter::AlertSlot::CommandOutput)
                            {
                                shell.close_command_output(window, cx);
                                return;
                            }
                            let open = shell.rename_task.is_some()
                                || shell.auth_key_dialog.is_some()
                                || shell.pending_root_delete.is_some()
                                || shell.pending_task_delete.is_some()
                                || shell.task_menu.is_some()
                                || shell.context_menu.is_some()
                                || shell.schedule_menu_open
                                || shell.schedule_form.is_some()
                                || shell.pending_quit
                                || shell.pending_terminal_paste.is_some()
                                || shell.terminal_limit_dialog.is_some()
                                || shell.terminal_tab_menu.is_some()
                                || shell.ui.diff_view.is_some()
                                || shell.search_open
                                || shell.apps_menu_open
                                || shell.edit_menu_open
                                || shell.view_menu_open
                                || shell.about_open
                                || shell.update_check.is_some();
                            if open {
                                shell.rename_task = None;
                                shell.auth_key_dialog = None;
                                shell.pending_root_delete = None;
                                shell.pending_task_delete = None;
                                shell.task_menu = None;
                                shell.context_menu = None;
                                shell.schedule_menu_open = false;
                                shell.schedule_form = None;
                                shell.pending_quit = false;
                                shell.pending_terminal_paste = None;
                                shell.terminal_limit_dialog = None;
                                shell.terminal_tab_menu = None;
                                shell.terminal_tab_menu_dismissed_at = None;
                                shell.close_diff_view(cx);
                                shell.search_open = false;
                                shell.apps_menu_open = false;
                                shell.edit_menu_open = false;
                                shell.view_menu_open = false;
                                shell.about_open = false;
                                shell.update_check = None;
                                cx.notify();
                            }
                        });
                    } else if is_send_shortcut(&event.keystroke) {
                        entity.update(cx, |shell, cx| {
                            shell.send_prompt(window, cx);
                        });
                    } else if is_copy_shortcut(&event.keystroke) {
                        copy_selection(window, cx);
                    } else if is_select_all_shortcut(&event.keystroke) {
                        // Only when there is text to select: the transcript is
                        // the only selectable surface in this window, and the
                        // composer's own Cmd+A never reaches here.
                        select_all_transcript(window, cx);
                    }
                }
            })
            .on_action(cx.listener(|this, _: &PasteImage, _window, cx| this.paste_clipboard(cx)))
            .on_action(
                cx.listener(|this, _: &ApproveOnce, _window, cx| this.answer(true, false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ApproveSession, _window, cx| this.answer(true, true, cx)),
            )
            .on_action(
                cx.listener(|this, _: &RejectApproval, _window, cx| this.answer(false, false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &NewSessionShortcut, window, cx| {
                    this.new_session(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &OpenTerminalShortcut, window, cx| {
                this.open_terminal(window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &OpenSettingsShortcut, _window, cx| this.open_settings(cx)),
            )
            .on_action(cx.listener(|this, _: &CloseWindowShortcut, window, cx| {
                if this.minimize_on_close {
                    // 关闭 = 隐藏到托盘：窗口从任务栏消失，只留托盘图标
                    // （ADR-0052）。最小化还会把图标留在任务栏。
                    // 动作回调持有 `&mut App`，用延迟版本避开重入借用。
                    tray::hide_window_later(window, cx);
                } else {
                    window.remove_window();
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebarShortcut, _window, cx| {
                this.toggle_sidebar(cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleThemeShortcut, _window, cx| {
                this.toggle_theme(cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomInShortcut, _window, cx| {
                this.zoom_font(1, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomOutShortcut, _window, cx| {
                this.zoom_font(-1, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomResetShortcut, _window, cx| {
                this.reset_zoom(cx);
            }))
            .on_action(
                cx.listener(|this, _: &SendMessage, window, cx| this.send_prompt(window, cx)),
            )
            .on_action(cx.listener(|this, _: &HistoryUp, window, cx| {
                this.prompt_history_step(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &HistoryDown, window, cx| {
                this.prompt_history_step(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &StopTurnShortcut, _window, cx| {
                this.stop();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PrevTurnShortcut, _window, cx| {
                this.step_turn(-1, cx);
            }))
            .on_action(cx.listener(|this, _: &NextTurnShortcut, _window, cx| {
                this.step_turn(1, cx);
            }))
            // 自绘标题栏：全宽的灰色工具栏（折叠/搜索/应用/编辑/查看 + 窗口
            // 控制按钮），替代系统标题栏（`TitlebarOptions.appears_transparent`）。
            // 底边框用侧栏同色，顶部三条分界线（工具栏下、任务栏右、任务栏下）
            // 全部隐身。
            .child(self.render_title_bar(window, cx))
            // Sidebar and conversation share the window through a resizable
            // panel group, so the divider between them can be dragged and both
            // sides clamp to their minimum widths. The wrapper is the sidebar
            // surface, so the conversation card's top-left margin reads as the
            // same gray field behind its rounded corner.
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .flex()
                    .flex_row()
                    .bg(cx.theme().sidebar)
                    .child({
                        // 对话卡片样式（圆角、底色、上左内缩）直接加在右侧
                        // resizable_panel 上（见下方两个分支），不额外包一层
                        // 容器，避免改变面板对内容尺寸的接管。
                        let main = match self.view {
                            crate::shell::MainView::Task => {
                                self.render_main(window, cx).into_any_element()
                            }
                            crate::shell::MainView::Schedule => {
                                self.render_schedule_view(cx).into_any_element()
                            }
                            crate::shell::MainView::Terminal => {
                                self.render_terminal_view(cx).into_any_element()
                            }
                        };
                        if self.sidebar_expanded {
                            h_resizable("root-layout")
                                .with_handle_appearance(sidebar_handle())
                                .child(
                                    resizable_panel()
                                        .size(px(240.0))
                                        .size_range(px(SIDEBAR_MIN_WIDTH)..px(SIDEBAR_MAX_WIDTH))
                                        .child(self.render_sidebar(cx).into_any_element()),
                                )
                                .child(
                                    resizable_panel()
                                        .size_range(px(MAIN_MIN_WIDTH)..Pixels::MAX)
                                        // 对话展示框：左上大圆角 + 上左内缩 4px
                                        // 露出灰色底，圆角切在灰色上（样式直接
                                        // 加在面板上，不改动内容树的尺寸结构）。
                                        .bg(cx.theme().background)
                                        .rounded_tl(px(12.0))
                                        .overflow_hidden()
                                        .mt(px(4.0))
                                        .ml(px(4.0))
                                        .child(main),
                                )
                                .into_any_element()
                        } else {
                            // The rail is a fixed width, not a resizable panel: there is
                            // nothing to drag at 48px, and a divider there would be a
                            // handle for a range with one value in it (ADR-0063 §1).
                            h_resizable("root-layout")
                                .with_handle_appearance(sidebar_handle())
                                .child(
                                    resizable_panel()
                                        .size(px(SIDEBAR_RAIL_WIDTH))
                                        .size_range(px(SIDEBAR_RAIL_WIDTH)..px(SIDEBAR_RAIL_WIDTH))
                                        .child(self.render_sidebar_rail(cx).into_any_element()),
                                )
                                .child(
                                    resizable_panel()
                                        .size_range(px(MAIN_MIN_WIDTH)..Pixels::MAX)
                                        // 同上：对话展示框的圆角与内缩。
                                        .bg(cx.theme().background)
                                        .rounded_tl(px(12.0))
                                        .overflow_hidden()
                                        .mt(px(4.0))
                                        .ml(px(4.0))
                                        .child(main),
                                )
                                .into_any_element()
                        }
                    }),
            )
            .child(self.render_delete_dialog(cx))
            .child(self.render_task_delete_dialog(cx))
            .child(self.render_full_access_dialog(cx))
            .child(self.render_terminal_paste_dialog(cx))
            .child(self.render_terminal_limit_dialog(cx))
            .child(self.render_rename_dialog(cx))
            .child(self.render_schedule_form_dialog(cx))
            .child(self.render_quit_dialog(cx))
            .child(self.render_about_dialog(cx))
            .child(self.render_update_check_dialog(cx))
            // 「配置API KEY」弹窗：主界面凭证卡片上的入口。
            .child(self.render_auth_key_dialog(cx))
            // 运行记录单条的详情浮窗（定时详情页里的「执行列表」项点击弹出）。
            .child(self.render_schedule_log_detail(cx))
            // 搜索弹窗放最后：盖在所有弹窗之上。
            .child(self.render_search_dialog(window, cx))
            // 右键复制菜单放最后：盖在搜索弹窗之上，跟随鼠标位置弹出。
            .child(self.render_context_menu(window, cx))
            // 终端标签右键菜单：同样跟随鼠标位置弹出。
            .child(self.render_terminal_tab_menu(window, cx))
    }
}

impl Shell {
    /// 对话展示框的右键复制菜单：复制选中文本 / 全选。只在文本选中时弹出
    /// （右键按下时由 `TextSelection` 快照），点击菜单外或 Esc 关闭。
    ///
    /// 菜单在窗口坐标系的 absolute 层里，锚点 = 右键按下时的鼠标位置；靠近
    /// 右缘时回收到窗口内，避免被边界截断。样式与标题栏下拉菜单同款。
    fn render_context_menu(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(menu) = self.context_menu else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let variant = |app: &gpui_kit::App| {
            ButtonCustomVariant::new(app)
                .color(app.theme().transparent)
                .hover(rgb(0x888888).opacity(0.2).into())
                .active(rgb(0x888888).opacity(0.45).into())
                .foreground(app.theme().popover_foreground)
        };
        let muted = theme.muted_foreground;
        type ContextMenuAction =
            Box<dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static>;
        let item = |id: &'static str,
                    label: std::borrow::Cow<'static, str>,
                    key: std::borrow::Cow<'static, str>,
                    action: ContextMenuAction| {
            Button::new(id)
                .custom(variant(cx))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(MENU_TEXT))
                                .child(label.into_owned()),
                        )
                        .child(
                            div()
                                .text_size(sp(CAPTION_SIZE))
                                .text_color(muted)
                                .child(key.into_owned()),
                        ),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.context_menu = None;
                    action(this, window, cx);
                    cx.notify();
                }))
                .into_any_element()
        };
        let width = 150.0_f32;
        let bounds = window.window_bounds().get_bounds();
        let x = menu
            .x
            .min((bounds.size.width.as_f32() - width - 8.0).max(0.0));
        div()
            .id("transcript-context-menu")
            // 点菜单项时，gpui-base 的窗口级选中会在左键按下（capture 阶段）
            // 清掉现有文本选中（prepare_for_mouse_down），菜单项的复制/全选
            // 于是读到空选中、什么都不做（键盘快捷键没有这次按下，所以没事）。
            // `keep_text_selection` 把整个菜单标记为「作用于选中」的区域：
            // 按在菜单上既不清选中也不开新选中，on_click 里仍能读到原选中。
            .keep_text_selection("ctx-menu-keep-region")
            .absolute()
            .left(px(x))
            .top(px(menu.y))
            .w(px(width))
            .flex()
            .flex_col()
            .gap_1()
            .rounded(px(8.0))
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .p_1()
            .text_color(theme.popover_foreground)
            // 弹层拦截自身区域内任意位置的左键点击，避免穿透到下层内容
            // （菜单项 Button 自身消费点击，这里兜底边距/间隙区域）。
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down_out(cx.listener(|this, _, _window, cx| {
                this.context_menu = None;
                cx.notify();
            }))
            .child(item(
                "ctx-copy",
                qcode_i18n::tr("gui.edit.menu.copy"),
                qcode_i18n::tr("gui.edit.menu.key_copy"),
                Box::new(|_this, window, cx| copy_selection(window, cx)),
            ))
            .child(item(
                "ctx-select-all",
                qcode_i18n::tr("gui.edit.menu.select_all"),
                qcode_i18n::tr("gui.edit.menu.key_select_all"),
                Box::new(|_this, window, cx| {
                    select_all_transcript(window, cx);
                }),
            ))
            .into_any_element()
    }

    /// 自绘标题栏：全宽灰色工具栏，替代系统标题栏（`appears_transparent`）。
    ///
    /// 左起：折叠侧栏、搜索、应用、编辑、查看（后四个先占位）；中间留白是
    /// 窗口拖拽区；右侧最小化/最大化/关闭是正方形按钮（宽=高=工具栏高，
    /// 图标 18px）。macOS 用系统 traffic lights，不画这三个按钮。底色与
    /// 侧栏一致（`sidebar` token）。
    fn render_title_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let variant = |app: &gpui_kit::App| {
            ButtonCustomVariant::new(app)
                .color(app.theme().transparent)
                .hover(rgb(0x888888).opacity(0.2).into())
                .active(rgb(0x888888).opacity(0.45).into())
                .foreground(rgb(0x606060).into())
        };
        let sidebar = cx.theme().sidebar;
        div()
            .id("app-title-bar")
            .flex_shrink_0()
            .h(px(TOOLBAR_H))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .bg(sidebar)
            // 不加底边框：同色边框只在 border-box 里把内容区底部挤掉 1px，
            // 让 h_full 的窗口按钮底边与工具栏底边之间多出 1px 空隙。
            .map(|this| {
                if cfg!(target_os = "macos") {
                    this.pl(px(80.0))
                } else {
                    // 让第一个图标（折叠）与展开态侧栏「我的任务」段头图标
                    // 对齐：段头图标左缘 = px_1(4) + px_2(8) + pl_1p5(6) = 18；
                    // 折叠按钮图标左缘 = pl + 按钮组 px_1(4) + 按钮内边距 10，
                    // 取 pl=4 时 4+4+10 = 18 对齐。
                    this.pl(px(4.0))
                }
            })
            .child(
                div()
                    // 撑满工具栏高度 + 纵向居中，避免内容视觉偏上。
                    .h(px(TOOLBAR_H))
                    // 左侧按钮组整体下移一点（配合外层 items_center 后净位移约 1px）。
                    .mt(px(2.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    // 功能按钮之间的横向间距放宽：gap_0p5(2) → gap_2(8)。
                    .gap_2()
                    .px_1()
                    .child(
                        // 按钮不撑满工具栏：恢复默认高度（Medium≈32px），由
                        // 外层 items_center 纵向居中，上下留对称间隙。按钮
                        // 在展开态折叠侧栏、收起态展开侧栏，提示语跟着翻。
                        Button::new("collapse-sidebar")
                            .tooltip(qcode_i18n::tr(if self.sidebar_expanded {
                                "gui.sidebar.rail.collapse"
                            } else {
                                "gui.sidebar.rail.expand"
                            }))
                            .accessibility_label(qcode_i18n::tr(if self.sidebar_expanded {
                                "gui.sidebar.rail.collapse"
                            } else {
                                "gui.sidebar.rail.expand"
                            }))
                            .custom(variant(cx))
                            .child(
                                Icon::new(IconName::PanelLeft)
                                    .with_size(Size::Size(px(TOOLBAR_GLYPH))),
                            )
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.toggle_sidebar(cx);
                            })),
                    )
                    .child(
                        Button::new("toolbar-search")
                            .tooltip(qcode_i18n::tr("gui.sidebar.toolbar.search"))
                            .custom(variant(cx))
                            .child(
                                Icon::new(IconName::Search)
                                    .with_size(Size::Size(px(TOOLBAR_GLYPH))),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_search(window, cx);
                            })),
                    )
                    .child(
                        div()
                            .relative()
                            .child(
                                Button::new("toolbar-edit")
                                    .accessibility_label(qcode_i18n::tr("gui.sidebar.toolbar.edit"))
                                    .tooltip(qcode_i18n::tr("gui.sidebar.toolbar.edit"))
                                    .custom(variant(cx))
                                    .child(
                                        div()
                                            .text_size(px(TOOLBAR_TEXT))
                                            .child(qcode_i18n::tr("gui.sidebar.toolbar.edit")),
                                    )
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.edit_menu_open = !this.edit_menu_open;
                                        cx.notify();
                                    })),
                            )
                            .when(self.edit_menu_open, |this| {
                                this.child(
                                    deferred(
                                        anchored()
                                            .anchor(Anchor::TopLeft)
                                            .offset(point(px(0.0), px(4.0)))
                                            .snap_to_window_with_margin(px(8.0))
                                            .child(self.render_edit_menu(cx)),
                                    )
                                    .with_priority(gpui_kit::base::POPUP_PRIORITY),
                                )
                            }),
                    )
                    .child(
                        div()
                            .relative()
                            .child(
                                Button::new("toolbar-view")
                                    .accessibility_label(qcode_i18n::tr("gui.sidebar.toolbar.view"))
                                    .tooltip(qcode_i18n::tr("gui.sidebar.toolbar.view"))
                                    .custom(variant(cx))
                                    .child(
                                        div()
                                            .text_size(px(TOOLBAR_TEXT))
                                            .child(qcode_i18n::tr("gui.sidebar.toolbar.view")),
                                    )
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.view_menu_open = !this.view_menu_open;
                                        cx.notify();
                                    })),
                            )
                            .when(self.view_menu_open, |this| {
                                this.child(
                                    deferred(
                                        anchored()
                                            .anchor(Anchor::TopLeft)
                                            .offset(point(px(0.0), px(4.0)))
                                            .snap_to_window_with_margin(px(8.0))
                                            .child(self.render_view_menu(cx)),
                                    )
                                    .with_priority(gpui_kit::base::POPUP_PRIORITY),
                                )
                            }),
                    )
                    .child(
                        // 应用/编辑/查看为文字按钮。不能走 Button::label()：
                        // 内部按 self.size 强制 text_sm()（14px）覆盖外层
                        // text_size，所以用自定义 child 直接指定字号。
                        // 字号用 px()（与图标同单位）而不是 sp()：sp 会随字体
                        // 缩放轴放大，px 与图标尺寸一致。
                        // 「应用」排最后：菜单在下方弹出，靠近窗口右缘。
                        div()
                            .relative()
                            .child(
                                Button::new("toolbar-apps")
                                    .accessibility_label(qcode_i18n::tr("gui.sidebar.toolbar.apps"))
                                    .tooltip(qcode_i18n::tr("gui.sidebar.toolbar.apps"))
                                    .custom(variant(cx))
                                    .child(
                                        div()
                                            .text_size(px(TOOLBAR_TEXT))
                                            .child(qcode_i18n::tr("gui.sidebar.toolbar.apps")),
                                    )
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.apps_menu_open = !this.apps_menu_open;
                                        cx.notify();
                                    })),
                            )
                            .when(self.apps_menu_open, |this| {
                                this.child(
                                    deferred(
                                        anchored()
                                            .anchor(Anchor::TopLeft)
                                            .offset(point(px(0.0), px(4.0)))
                                            .snap_to_window_with_margin(px(8.0))
                                            .child(self.render_apps_menu(cx)),
                                    )
                                    .with_priority(gpui_kit::base::POPUP_PRIORITY),
                                )
                            }),
                    ),
            )
            .child(
                // 中间留白 = 拖拽区：Windows 走 HTCAPTION 原生 caption，
                // macOS/Linux 走手动 `start_window_move`（`window_drag_region`）。
                window_drag_region(window, cx),
            )
            .child(self.render_window_controls(window, cx))
            .into_any_element()
    }

    /// 窗口控制按钮：最小化 / 最大化（还原）/ 关闭。Windows/Linux 自绘，
    /// macOS 用系统 traffic lights。仅主窗口用（设置窗口只自绘一个关闭
    /// 按钮，见 `setup::render`）。
    fn render_window_controls(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if cfg!(target_os = "macos") || cfg!(target_family = "wasm") {
            return div().id("window-controls").into_any_element();
        }
        #[cfg(target_os = "linux")]
        if !matches!(window.window_decorations(), Decorations::Client { .. }) {
            return div().id("window-controls").into_any_element();
        }
        let supported = window.window_controls();
        div()
            .id("window-controls")
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .h(px(TOOLBAR_H))
            .when(supported.minimize, |this| {
                this.child(window_control_button(
                    IconName::WindowMinimize,
                    WindowControlArea::Min,
                    false,
                    cx,
                ))
            })
            .when(supported.maximize, |this| {
                this.child(window_control_button(
                    if window.is_maximized() {
                        IconName::WindowRestore
                    } else {
                        IconName::WindowMaximize
                    },
                    WindowControlArea::Max,
                    false,
                    cx,
                ))
            })
            .child(window_control_button(
                IconName::WindowClose,
                WindowControlArea::Close,
                true,
                cx,
            ))
            .into_any_element()
    }

    /// 标题栏「应用」按钮的下拉菜单：关于QCode / 检查更新 / 退出。
    fn render_apps_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let variant = |app: &gpui_kit::App| {
            ButtonCustomVariant::new(app)
                .color(app.theme().transparent)
                .hover(rgb(0x888888).opacity(0.2).into())
                .active(rgb(0x888888).opacity(0.45).into())
                .foreground(app.theme().popover_foreground)
        };
        div()
            .id("apps-menu-popover")
            .w(px(168.0))
            .flex()
            .flex_col()
            .gap_1()
            .rounded(px(8.0))
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .p_1()
            .text_color(theme.popover_foreground)
            // 弹层盖在侧栏上方：拦截弹层内任意位置的点击，避免穿透到下层。
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down_out(cx.listener(|this, _, _window, cx| {
                this.apps_menu_open = false;
                cx.notify();
            }))
            .child(
                Button::new("apps-about")
                    .custom(variant(cx))
                    .child(
                        div()
                            .w_full()
                            .text_size(px(MENU_TEXT))
                            .child(qcode_i18n::tr("gui.apps.menu.about")),
                    )
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.open_about(cx);
                    })),
            )
            .child(
                Button::new("apps-update")
                    .custom(variant(cx))
                    .child(
                        div()
                            .w_full()
                            .text_size(px(MENU_TEXT))
                            .child(qcode_i18n::tr("gui.apps.menu.check_update")),
                    )
                    .on_click(cx.listener(|this, _, _window, cx| {
                        this.run_update_check(cx);
                    })),
            )
            // 灰线：把「退出」与上面两项隔开。
            .child(div().h(px(1.0)).w_full().bg(theme.border))
            .child(
                Button::new("apps-quit")
                    .custom(variant(cx))
                    .child(
                        div()
                            .w_full()
                            .text_size(px(MENU_TEXT))
                            .child(qcode_i18n::tr("gui.apps.menu.quit")),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.apps_menu_open = false;
                        this.request_quit(window, cx);
                    })),
            )
            .into_any_element()
    }

    /// 标题栏「编辑」按钮的下拉菜单：撤销 / 重做 / 剪切 / 复制 / 粘贴 / 删除 /
    /// 全选，左文字右快捷键，点击等价于按对应快捷键（dispatch 到输入框焦点）。
    fn render_edit_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        type EditMenuAction = Box<dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static>;
        let theme = cx.theme();
        let variant = |app: &gpui_kit::App| {
            ButtonCustomVariant::new(app)
                .color(app.theme().transparent)
                .hover(rgb(0x888888).opacity(0.2).into())
                .active(rgb(0x888888).opacity(0.45).into())
                .foreground(app.theme().popover_foreground)
        };
        let divider = || div().h(px(1.0)).w_full().bg(theme.border);
        // 每个菜单项：左文字 + 右快捷键，点击把对应 action dispatch 到输入框。
        let item = |id: &'static str,
                    label: std::borrow::Cow<'static, str>,
                    key: std::borrow::Cow<'static, str>,
                    action: EditMenuAction| {
            let muted = theme.muted_foreground;
            Button::new(id)
                .custom(variant(cx))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(MENU_TEXT))
                                .child(label.into_owned()),
                        )
                        .child(
                            div()
                                .text_size(sp(CAPTION_SIZE))
                                .text_color(muted)
                                .child(key.into_owned()),
                        ),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.edit_menu_open = false;
                    action(this, window, cx);
                    cx.notify();
                }))
                .into_any_element()
        };
        div()
            .id("edit-menu-popover")
            .w(px(140.0))
            .flex()
            .flex_col()
            .gap_1()
            .rounded(px(8.0))
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .p_1()
            .text_color(theme.popover_foreground)
            // 弹层盖在侧栏上方：拦截弹层内任意位置的点击，避免穿透到下层。
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down_out(cx.listener(|this, _, _window, cx| {
                this.edit_menu_open = false;
                cx.notify();
            }))
            // 撤销 / 重做。
            .child(item(
                "edit-undo",
                qcode_i18n::tr("gui.edit.menu.undo"),
                qcode_i18n::tr("gui.edit.menu.key_undo"),
                Box::new(|this, window, cx| {
                    let handle = this.ui.input.read(cx).focus_handle(cx);
                    handle.dispatch_action(&gpui_kit::base::input::Undo, window, cx);
                }),
            ))
            .child(item(
                "edit-redo",
                qcode_i18n::tr("gui.edit.menu.redo"),
                qcode_i18n::tr("gui.edit.menu.key_redo"),
                Box::new(|this, window, cx| {
                    let handle = this.ui.input.read(cx).focus_handle(cx);
                    handle.dispatch_action(&gpui_kit::base::input::Redo, window, cx);
                }),
            ))
            .child(divider())
            // 剪切 / 复制 / 粘贴 / 删除。
            .child(item(
                "edit-cut",
                qcode_i18n::tr("gui.edit.menu.cut"),
                qcode_i18n::tr("gui.edit.menu.key_cut"),
                Box::new(|this, window, cx| {
                    let handle = this.ui.input.read(cx).focus_handle(cx);
                    handle.dispatch_action(&gpui_kit::base::input::Cut, window, cx);
                }),
            ))
            .child(item(
                "edit-copy",
                qcode_i18n::tr("gui.edit.menu.copy"),
                qcode_i18n::tr("gui.edit.menu.key_copy"),
                Box::new(|this, window, cx| {
                    let handle = this.ui.input.read(cx).focus_handle(cx);
                    handle.dispatch_action(&gpui_kit::base::input::Copy, window, cx);
                }),
            ))
            .child(item(
                "edit-paste",
                qcode_i18n::tr("gui.edit.menu.paste"),
                qcode_i18n::tr("gui.edit.menu.key_paste"),
                Box::new(|this, window, cx| {
                    let handle = this.ui.input.read(cx).focus_handle(cx);
                    handle.dispatch_action(&gpui_kit::base::input::Paste, window, cx);
                }),
            ))
            .child(item(
                "edit-delete",
                qcode_i18n::tr("gui.edit.menu.delete"),
                qcode_i18n::tr("gui.edit.menu.key_delete"),
                Box::new(|this, window, cx| {
                    let handle = this.ui.input.read(cx).focus_handle(cx);
                    handle.dispatch_action(&gpui_kit::base::input::Delete, window, cx);
                }),
            ))
            .child(divider())
            // 全选。
            .child(item(
                "edit-select-all",
                qcode_i18n::tr("gui.edit.menu.select_all"),
                qcode_i18n::tr("gui.edit.menu.key_select_all"),
                Box::new(|this, window, cx| {
                    let handle = this.ui.input.read(cx).focus_handle(cx);
                    handle.dispatch_action(&gpui_kit::base::input::SelectAll, window, cx);
                }),
            ))
            .into_any_element()
    }

    /// 标题栏「查看」按钮的下拉菜单：放大 / 缩小 / 重置缩放，左文字右快捷键，
    /// 点击直接调整字体缩放轴（等价按对应快捷键）。
    fn render_view_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        type ViewMenuAction = Box<dyn Fn(&mut Shell, &mut Context<Shell>) + 'static>;
        let theme = cx.theme();
        let variant = |app: &gpui_kit::App| {
            ButtonCustomVariant::new(app)
                .color(app.theme().transparent)
                .hover(rgb(0x888888).opacity(0.2).into())
                .active(rgb(0x888888).opacity(0.45).into())
                .foreground(app.theme().popover_foreground)
        };
        let item = |id: &'static str,
                    label: std::borrow::Cow<'static, str>,
                    key: std::borrow::Cow<'static, str>,
                    action: ViewMenuAction| {
            let muted = theme.muted_foreground;
            Button::new(id)
                .custom(variant(cx))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(MENU_TEXT))
                                .child(label.into_owned()),
                        )
                        .child(
                            div()
                                .text_size(sp(CAPTION_SIZE))
                                .text_color(muted)
                                .child(key.into_owned()),
                        ),
                )
                .on_click(cx.listener(move |this, _, _window, cx| {
                    this.view_menu_open = false;
                    action(this, cx);
                    cx.notify();
                }))
                .into_any_element()
        };
        div()
            .id("view-menu-popover")
            .w(px(140.0))
            .flex()
            .flex_col()
            .gap_1()
            .rounded(px(8.0))
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .p_1()
            .text_color(theme.popover_foreground)
            // 弹层盖在侧栏上方：拦截弹层内任意位置的点击，避免穿透到下层
            // （如「我的任务」段头）。菜单项 Button 自身消费点击，这里兜底
            // 边距 / 间隙区域。
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down_out(cx.listener(|this, _, _window, cx| {
                this.view_menu_open = false;
                cx.notify();
            }))
            .child(item(
                "view-zoom-in",
                qcode_i18n::tr("gui.view.menu.zoom_in"),
                qcode_i18n::tr("gui.view.menu.key_zoom_in"),
                Box::new(|this, cx| this.zoom_font(1, cx)),
            ))
            .child(item(
                "view-zoom-out",
                qcode_i18n::tr("gui.view.menu.zoom_out"),
                qcode_i18n::tr("gui.view.menu.key_zoom_out"),
                Box::new(|this, cx| this.zoom_font(-1, cx)),
            ))
            .child(item(
                "view-zoom-reset",
                qcode_i18n::tr("gui.view.menu.reset_zoom"),
                qcode_i18n::tr("gui.view.menu.key_zoom_reset"),
                Box::new(|this, cx| this.reset_zoom(cx)),
            ))
            .into_any_element()
    }
}

/// 自绘标题栏的拖拽区：标题栏中间的空白段，按下左键移动窗口。
///
/// Windows 走 `HTCAPTION` 原生 caption；macOS/Linux 由这里手动
/// `start_window_move`（Linux 的 X11/Wayland 没有系统级 caption 命中）。
/// 主窗口与设置窗口共用。
pub(crate) fn window_drag_region(window: &mut Window, cx: &mut gpui_kit::App) -> AnyElement {
    let drag_state = window.use_state(cx, |_, _| TitleBarDrag { should_move: false });
    div()
        .id("title-bar-drag")
        .flex_1()
        .min_w(px(0.0))
        .h(px(TOOLBAR_H))
        .window_control_area(WindowControlArea::Drag)
        .on_double_click(|_, window, _| window.zoom_window())
        .on_mouse_down_out(window.listener_for(&drag_state, |state, _, _, _| {
            state.should_move = false;
        }))
        .on_mouse_down(
            MouseButton::Left,
            window.listener_for(&drag_state, |state, _, window, cx| {
                state.should_move = !window.default_prevented();
                gpui_kit::base::TextSelection::end(window, cx);
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            window.listener_for(&drag_state, |state, _, _, _| {
                state.should_move = false;
            }),
        )
        .on_mouse_move(window.listener_for(
            &drag_state,
            |state, event: &MouseMoveEvent, window, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    state.should_move = false;
                    return;
                }
                if state.should_move {
                    state.should_move = false;
                    cx.stop_active_drag(window);
                    window.start_window_move();
                }
            },
        ))
        .into_any_element()
}

/// 一个窗口控制按钮：正方形（宽 = 工具栏高）、图标 18px，悬浮/按下配色与
/// `TitleBar` 组件一致（关闭键红色底）。
///
/// 动作本身走 `window_control_area` 的 hit-test，由平台后端执行（Windows 的
/// WM_NCHITTEST、macOS 的 traffic lights）。**Linux 例外**：X11/Wayland 后端
/// 不消费该 hit-test 回调（`on_hit_test_window_control` 置空），所以 Linux 上
/// 必须用显式 `on_click` 兜底——否则三个按钮点了没反应（与设置窗口关闭按钮
/// 的修复同一模式，见 `setup/render.rs`）。Windows/macOS 保留原生路径，不绑
/// on_click，避免一个动作被触发两次。
fn window_control_button(
    icon: IconName,
    area: WindowControlArea,
    is_close: bool,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let theme = cx.theme();
    let fg = theme.foreground;
    let hover_bg = if is_close {
        theme.danger
    } else {
        theme.secondary_hover
    };
    let hover_fg = if is_close {
        theme.danger_foreground
    } else {
        theme.secondary_foreground
    };
    let active_bg = if is_close {
        theme.danger_active
    } else {
        theme.secondary_active
    };
    let id = match area {
        WindowControlArea::Min => "window-control-min",
        WindowControlArea::Max => "window-control-max",
        WindowControlArea::Close => "window-control-close",
        _ => "window-control",
    };
    let button = div()
        .id(id)
        .flex()
        .w(px(TOOLBAR_H + 8.0))
        // 显式高度而不是 h_full：百分比高度链在嵌套 flex 里可能吃不到工具栏
        // 的确定高度，导致按钮底边与工具栏底边之间留缝。
        .h(px(TOOLBAR_H))
        .flex_shrink_0()
        .justify_center()
        .items_center()
        .text_color(fg)
        .hover(move |style| style.bg(hover_bg).text_color(hover_fg))
        .active(move |style| style.bg(active_bg))
        .window_control_area(area)
        .child(Icon::new(icon).with_size(Size::Size(px(TOOLBAR_GLYPH))));
    #[cfg(target_os = "linux")]
    let button = button.on_click(cx.listener(move |this, _, window, cx| {
        match area {
            WindowControlArea::Min => window.minimize_window(),
            WindowControlArea::Max => window.zoom_window(),
            WindowControlArea::Close => {
                if this.minimize_on_close {
                    // 关闭 = 隐藏到托盘（ADR-0052），与 `CloseWindowShortcut` 一致。
                    crate::tray::hide_window_later(window, cx);
                } else {
                    window.remove_window();
                }
            }
            _ => {}
        }
        cx.notify();
    }));
    button.into_any_element()
}

/// `Cmd+C` over the transcript: whatever a drag selected, in plain text.
///
/// This is a key-down handler and not a [`KeyBinding`], and the reason is
/// precedence: GPUI ranks bindings by context depth first and by registration
/// order second, and a binding with no context predicate ties with every
/// predicate that matches at full depth. The app registers its keys after the
/// input components do, so a root `cmd-c` would outrank the composer's own
/// `Copy` and silently break copying inside a text field. A key-down listener
/// is only reached when no binding handled the keystroke, which is exactly the
/// case this shortcut is for.
///
/// Nothing happens without a selection: the alternative — clearing the
/// clipboard to "prove" the shortcut fired — destroys text the user copied a
/// moment ago from somewhere else.
fn copy_selection(window: &mut Window, cx: &mut gpui_kit::App) {
    if !gpui_kit::base::TextSelection::has_selection(window, cx) {
        return;
    }
    let text = gpui_kit::base::TextSelection::selected_text(window, cx);
    // The selection is the rendered text (`SelectionFormat::Plain`), so a drag
    // over a folded code block copies the twelve visible lines, not the whole
    // block. That is the price of "what you see is what you copy"; the code
    // block's own 复制 button is the way to get the full text.
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
    cx.stop_propagation();
}

/// 全选：把 `SelectAll` 动作派发到当前持有焦点的元素。
///
/// 拖选开始时 `TextView` 的 selection adapter 会把焦点交给起点所在的那段文字，
/// 所以「右键菜单 / 快捷键全选」里 `window.focused()` 拿到的正是刚被选中的那个
/// `TextView`，`SelectAll` 会选中它的全部文本。不再用 `TextSelection::select_all`：
/// 那只是给触摸长按产生的选区（`touch.active`）准备的，桌面鼠标拖选永远不会
/// 激活它，右键菜单里的「全选」因此什么都不做（ADR-0072 描述的窗口级全选在
/// gpui-base 1.0 里已不可达）。
fn select_all_transcript(window: &mut Window, cx: &mut gpui_kit::App) {
    if let Some(focus) = window.focused(cx) {
        focus.dispatch_action(&gpui_kit::base::input::SelectAll, window, cx);
    } else {
        gpui_kit::base::TextSelection::select_all(window, cx);
    }
}

#[cfg(test)]
mod tests {
    // Narrow imports on purpose: `use super::*` here globs the crate root, and
    // that is enough extra name resolution to push this crate's `#[test]`
    // expansion past the recursion limit (same note as `window_icon.rs`).
    use super::BRAND_BLUE;
    use super::brand_blue;
    use gpui_kit::Rgba;
    use gpui_kit::component::ThemeMode;

    /// `BRAND_BLUE` is a second copy of a value that already exists in
    /// `build-icons.sh`, so it needs the same anchor `boot.rs` uses for the
    /// `.desktop` marker: assert the constant *is* the script's value.
    ///
    /// Why this matters: the point of tinting the sidebar mark is that it is
    /// visibly the same mark as the dock/tray one. If someone re-brands the icon
    /// set and only edits the script, the window keeps the old blue — and that
    /// failure is invisible in every test that only checks rendering, because in
    /// isolation both colours just look like "the brand colour".
    #[test]
    fn the_window_brand_blue_is_the_icon_sets_blue() {
        let script = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../qcode/res/icons/build-icons.sh"
        ));
        let expected = format!("BRAND_BLUE='#{BRAND_BLUE:06X}'");
        assert!(
            script.contains(&expected),
            "build-icons.sh must define {expected}; the window and the tray \
             would otherwise be two different blues"
        );
    }

    /// Light mode is the tray blue. Not byte-identical: `brand_blue` must hand
    /// back an `Hsla`, and `rgb(..) -> Hsla -> Rgba` floors, so `#2F6BFF` comes
    /// back as `#2E6AFF`, 1/255 low on red and green. That is what the colour
    /// type can promise, so this asserts a one-step tolerance instead of an
    /// equality that would fail on correct code.
    #[test]
    fn light_mode_is_the_brand_blue_to_within_one_step() {
        let rgba = Rgba::from(brand_blue(ThemeMode::Light));
        let packed = u32::from(rgba);
        // gpui packs as r<<24 | g<<16 | b<<8 | a.
        let (r, g, b) = (
            (packed >> 24) & 0xFF,
            (packed >> 16) & 0xFF,
            (packed >> 8) & 0xFF,
        );
        let (want_r, want_g, want_b) = (
            (BRAND_BLUE >> 16) & 0xFF,
            (BRAND_BLUE >> 8) & 0xFF,
            BRAND_BLUE & 0xFF,
        );
        assert!(
            r.abs_diff(want_r) <= 1 && g.abs_diff(want_g) <= 1 && b.abs_diff(want_b) <= 1,
            "light mode must stay within one 8-bit step of #{BRAND_BLUE:06X}, \
             got #{r:02X}{g:02X}{b:02X}"
        );
        assert_eq!(packed & 0xFF, 0xFF, "the mark must be fully opaque");
    }

    /// Dark mode brightens rather than switching hue: same hue, more lightness.
    /// If a future edit makes it a different blue outright, this catches it.
    #[test]
    fn dark_mode_brightens_the_same_hue() {
        let light = brand_blue(ThemeMode::Light);
        let dark = brand_blue(ThemeMode::Dark);
        assert!(
            (dark.h - light.h).abs() < 0.02,
            "dark mode must keep the hue: light {} vs dark {}",
            light.h,
            dark.h
        );
        assert!(
            dark.l > light.l,
            "dark mode must be lighter: light {} vs dark {}",
            light.l,
            dark.l
        );
    }
}
