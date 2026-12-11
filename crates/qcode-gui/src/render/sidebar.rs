use super::*;
// `overflow_y_scrollbar`（列表的可见纵向滚动条）来自这个 trait。
use gpui_kit::component::scroll::ScrollableElement as _;

/// The app mark, as bytes. Same file the running row uses: it is already
/// `currentColor`, so the theme drives it and there is no second copy of the
/// artwork to keep in sync.
const QC_MARK: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../qcode/res/icons/src/qcode-mark-current.svg"
));

/// 目录编辑器里一行目录的高度。行内那三个按钮取 `Size::Small`（24px）正是
/// 为了对齐这个数：默认的 `Medium` 是 32px，而 `compact()` 只改内边距不动高度，
/// 于是按钮上下各溢出 8px、压到下一行上。
const ROOT_ROW_H: f32 = 24.0;

/// 定时任务列表的状态过滤选项（`None` = 全部）。
const SCHEDULE_FILTERS: [Option<qcode_core::schedule::TaskStatus>; 4] = [
    None,
    Some(qcode_core::schedule::TaskStatus::Active),
    Some(qcode_core::schedule::TaskStatus::Paused),
    Some(qcode_core::schedule::TaskStatus::Ended),
];

/// 状态标记槽的固定宽度（px）。
///
/// 统一固定，而不是跟随平台字体度量：状态标记是符号字形（● ▶ ⚠ ◉ ○ ■），
/// 宽度随平台回退字体走——Windows 的 Segoe UI Symbol 下约 0.7em，Ubuntu 的
/// Noto Sans Symbols 下接近整个 em（默认 14px 字号下约 14px）。槽宽不小于
/// 各平台默认字号下的最宽字形，标题列（= 各容器内缩 30px + 槽宽）才能在所有
/// 平台与缩放字号下完全一致。字形放不下槽时由 [`fit_marker_size`] 等比缩小，
/// 槽上再挂 `overflow_hidden` 兜底，标记永远不会溢出画到标题上。
const MARKER_SLOT_WIDTH: f32 = 16.0;

/// 把状态标记的字号缩放到恰好放进 [`MARKER_SLOT_WIDTH`] 槽（px）。
///
/// 标记字形宽度随平台回退字体走（`layout_width` 含字体回退，与绘制同一条
/// 排版路径），固定字号会在 Ubuntu 上溢出槽、压住标题；按实际宽度等比缩放
/// 后，任何平台、任何缩放字号下字形都停在槽内。`size` 是已经过 `sp` 缩放
/// 的目标字号，返回缩放后的字号（宽度超槽时才缩小，否则原样返回）。
fn fit_marker_size(cx: &Context<Shell>, size: Pixels, marker: &str) -> Pixels {
    let Some(ch) = marker.chars().next() else {
        return size;
    };
    let text_system = cx.text_system();
    let font = gpui_kit::Font {
        family: cx.theme().font_family.clone(),
        features: Default::default(),
        fallbacks: None,
        weight: gpui_kit::FontWeight::NORMAL,
        style: gpui_kit::FontStyle::Normal,
    };
    let font_id = text_system.resolve_font(&font);
    let measured = text_system.layout_width(font_id, size, ch);
    let slot = px(MARKER_SLOT_WIDTH);
    if measured > slot {
        px(size.as_f32() * slot.as_f32() / measured.as_f32())
    } else {
        size
    }
}

/// 过滤条件的标签。`Cow` 而不是 `&'static str`：译文来自运行期 locale。
fn schedule_filter_label(
    filter: Option<qcode_core::schedule::TaskStatus>,
) -> std::borrow::Cow<'static, str> {
    use qcode_i18n::tr;
    match filter {
        None => tr("gui.sidebar.schedule.all"),
        Some(qcode_core::schedule::TaskStatus::Active) => tr("gui.sidebar.schedule.status_active"),
        Some(qcode_core::schedule::TaskStatus::Paused) => tr("gui.sidebar.schedule.status_paused"),
        Some(qcode_core::schedule::TaskStatus::Ended) => tr("gui.sidebar.schedule.status_ended"),
    }
}

pub(crate) fn task_titles(
    tasks: &[TaskRow],
    backend: &dyn Backend,
) -> std::collections::BTreeMap<String, String> {
    tasks
        .iter()
        .filter_map(|row| {
            let title = row
                .task
                .title
                .clone()
                .or_else(|| backend.title(&row.task.id));
            title.map(|title| (row.task.id.clone(), title))
        })
        .collect()
}

impl Shell {
    pub(crate) fn render_task_menu(
        &self,
        task_id: &str,
        title: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let running = self.task_running(task_id);
        // 点击菜单外的任意位置（含其它任务行、空白区）关闭菜单；菜单内
        // 的按钮命中菜单 bounds，不会触发。
        let task_id_for_close = task_id.to_string();
        div()
            .id(format!("task-menu-popover-{task_id}"))
            .w(px(120.0))
            .flex()
            .flex_col()
            .gap_1()
            .rounded(px(8.0))
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .p_1()
            .text_color(theme.popover_foreground)
            .on_mouse_down_out(cx.listener(move |this, _, _window, cx| {
                // 点击「…」触发按钮时（所在行的 hover 仍指向本任务）不在此
                // 关闭，交给按钮的 on_click toggle；点击其它任意位置（其它
                // 任务行、空白区、主区域）则关闭菜单。
                if this.task_menu.as_deref() == Some(task_id_for_close.as_str())
                    && this.hovered_task.as_deref() != Some(task_id_for_close.as_str())
                {
                    this.task_menu = None;
                    cx.notify();
                }
            }))
            .child(
                Button::new(format!("task-stop-{task_id}"))
                    .label(qcode_i18n::tr("gui.sidebar.menu.stop"))
                    .disabled(!running)
                    .tooltip(if running {
                        qcode_i18n::tr("gui.sidebar.menu.stop_tip_running")
                    } else {
                        qcode_i18n::tr("gui.sidebar.menu.stop_tip_idle")
                    })
                    // 菜单项无边框：常态透明，悬浮/按下灰色底；字重保持常规。
                    .font_weight(FontWeight::NORMAL)
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .color(cx.theme().transparent)
                            .hover(rgb(0x888888).opacity(0.2).into())
                            .active(rgb(0x888888).opacity(0.45).into())
                            .foreground(cx.theme().popover_foreground),
                    )
                    .on_click(cx.listener({
                        let task_id = task_id.to_string();
                        move |this, _, _window, cx| {
                            cx.stop_propagation();
                            this.task_menu = None;
                            this.stop_task(&task_id, cx);
                        }
                    })),
            )
            .child(
                Button::new(format!("task-rename-{task_id}"))
                    .label(qcode_i18n::tr("gui.sidebar.menu.rename"))
                    .tooltip(if running {
                        qcode_i18n::tr("gui.sidebar.menu.rename_tip_running")
                    } else {
                        qcode_i18n::tr("gui.sidebar.menu.rename_tip")
                    })
                    // 菜单项无边框：常态透明，悬浮/按下灰色底；字重保持常规。
                    .font_weight(FontWeight::NORMAL)
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .color(cx.theme().transparent)
                            .hover(rgb(0x888888).opacity(0.2).into())
                            .active(rgb(0x888888).opacity(0.45).into())
                            .foreground(cx.theme().popover_foreground),
                    )
                    .on_click(cx.listener({
                        let task_id = task_id.to_string();
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_rename_task(&task_id, window, cx);
                        }
                    })),
            )
            .child(
                Button::new(format!("task-delete-{task_id}"))
                    .label(qcode_i18n::tr("gui.sidebar.menu.delete"))
                    .disabled(running)
                    .tooltip(if running {
                        qcode_i18n::tr("gui.sidebar.menu.delete_tip_running")
                    } else {
                        qcode_i18n::tr("gui.sidebar.menu.delete")
                    })
                    // 菜单项无边框：常态透明，悬浮/按下灰色底；字重保持常规，
                    // 文字用危险红。
                    .font_weight(FontWeight::NORMAL)
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .color(cx.theme().transparent)
                            .hover(rgb(0x888888).opacity(0.2).into())
                            .active(rgb(0x888888).opacity(0.45).into())
                            .foreground(cx.theme().danger),
                    )
                    .on_click(cx.listener({
                        let task_id = task_id.to_string();
                        let title = title.to_string();
                        move |this, _, _window, cx| {
                            cx.stop_propagation();
                            this.request_delete_task(&task_id, title.clone(), cx);
                        }
                    })),
            )
            .into_any_element()
    }
    /// One action button on a root row, sized to that row.
    ///
    /// `Size::Small` is 24px — exactly `ROOT_ROW_H`. The default `Medium` is
    /// 32px, and `compact()` does not change height (it only trims padding and
    /// sets a 32px min width), so a `Medium` button overflowed 8px above and
    /// below a 24px row and pressed into the next one.
    ///
    /// Borderless like the section-header `+`: these sit on every row, so at
    /// rest they must not compete with the label.
    fn root_action(cx: &Context<Self>, id: String, icon: IconName, tooltip: String) -> Button {
        Button::new(id)
            .icon(icon)
            .tooltip(tooltip)
            .with_size(Size::Small)
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(cx.theme().transparent)
                    .hover(rgb(0x888888).opacity(0.2).into())
                    .active(rgb(0x888888).opacity(0.45).into())
                    .foreground(cx.theme().muted_foreground),
            )
    }

    pub(crate) fn render_task_roots(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let row = self.active_task_row()?;
        let task_id = row.task.id.clone();
        let roots = self.task_roots_for_edit(&task_id);
        let pending = self.pending_roots.contains_key(&task_id);
        // 没有目录也没有待添加目录时，不推入空块：否则选中行下方会凭空
        // 多出一段间距（目录编辑区的 pt_1 + 列表 gap）。
        if roots.is_empty() && !pending {
            return None;
        }
        // 目录行与任务标题左缘对齐：容器 px_1(4) + 列表 px_2(8) = 12px 基础
        // 缩进，标题在 12 + 6(行内 pl) + 16(圆点槽) + 4(gap) = 46px，这里用
        // pl(34) 补到 46px——不再与圆点/图标对齐。
        let mut section = div().flex().flex_col().gap_1().pl(px(34.0)).pt_1();
        for root in roots {
            let label = root.label.clone();
            let path = root.path.display().to_string();
            let missing = root.state() == RootState::Missing;
            let primary = if root.primary {
                IconName::StarFill
            } else {
                IconName::Star
            };
            let mut line = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .w_full()
                .h(px(ROOT_ROW_H))
                .child(
                    Button::new(format!("root-alias-{task_id}-{label}"))
                        .text()
                        .compact()
                        .label(label.clone())
                        .tooltip(path.clone()),
                );
            if missing {
                line = line.child(
                    div()
                        .text_size(sp(CAPTION_SIZE))
                        .text_color(rgb(0xd06060))
                        .child(qcode_i18n::tr("gui.sidebar.root.missing")),
                );
            }
            let line = line
                .child(
                    Self::root_action(
                        cx,
                        format!("root-primary-{task_id}-{label}"),
                        primary,
                        qcode_i18n::tr("gui.sidebar.root.set_primary").to_string(),
                    )
                    .on_click({
                        let task_id = task_id.clone();
                        let label = label.clone();
                        cx.listener(move |this, _, _window, cx| {
                            this.set_task_primary_root(&task_id, &label, cx);
                        })
                    }),
                )
                .child(
                    Self::root_action(
                        cx,
                        format!("root-relink-{task_id}-{label}"),
                        IconName::FolderSymlink,
                        qcode_i18n::tr("gui.sidebar.root.relink").to_string(),
                    )
                    .on_click({
                        let task_id = task_id.clone();
                        let label = label.clone();
                        cx.listener(move |this, _, _window, cx| {
                            this.relink_task_root(&task_id, &label, cx);
                        })
                    }),
                )
                .child(
                    Self::root_action(
                        cx,
                        format!("root-remove-{task_id}-{label}"),
                        IconName::X,
                        qcode_i18n::tr("gui.sidebar.root.remove").to_string(),
                    )
                    .on_click({
                        let task_id = task_id.clone();
                        let label = label.clone();
                        cx.listener(move |this, _, _window, cx| {
                            this.request_remove_task_root(&task_id, &label, path.clone(), cx);
                        })
                    }),
                );
            section = section.child(line);
        }
        if pending {
            section = section.child(
                div()
                    .text_size(sp(CAPTION_SIZE))
                    .text_color(rgb(0x888888))
                    .child(qcode_i18n::tr("gui.sidebar.root.pending")),
            );
        }
        section.into_any_element().into()
    }

    /// The expanded sidebar: header, two independently folding sections, footer
    /// (ADR-0063). Each section header toggles only its own section: both can be
    /// open at once, both can be collapsed.
    pub(crate) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let tasks_open = self.tasks_section_open;

        // Three fixed zones around one scrolling one: the header never moves, the
        // two section headers never move, and only the open section's list scrolls.
        // Making the whole column scrollable (which this was before v0.8.0) pushed
        // the bottom rows out of view exactly when the list got long.
        div()
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .id("task-sidebar")
            // 内容与侧边栏框边之间再留一点空白：各子元素自带 px_2(8px)，
            // 这里加 px_1(4px) 让整体内缩，避免内容贴边框太近。
            .px_1()
            // Sidebar sits on the base `sidebar` token, one step lighter than the
            // row hover (`sidebar_accent` at reduced opacity), so the list reads as
            // a surface and the hovered row still stands out.
            .bg(cx.theme().sidebar)
            // 侧栏头部保留 logo + 产品名；折叠按钮已移入顶部工具栏
            // （`render_title_bar`），此处只显示品牌标记。
            .child(self.render_sidebar_header(cx))
            .child(self.render_section_header(
                SidebarSection::Tasks,
                qcode_i18n::tr("gui.sidebar.section.tasks").to_string(),
                Some((
                    "new-task",
                    "+".to_string(),
                    qcode_i18n::tr("gui.sidebar.section.new_task").to_string(),
                    // 新建任务只从展开态的段头进入：图标轨里没有 `+`
                    // （ADR-0063 §1、§4）。A2 的代价就是这个，用户已确认。
                    SidebarAction::NewTask,
                )),
                tasks_open,
                cx,
            ))
            .when(tasks_open, |this| this.child(self.render_task_list(cx)))
            .child(self.render_schedule_section_header(cx))
            .when(self.schedule_section_open, |this| {
                this.child(self.render_driver_notice(cx))
                    .child(self.render_schedule_list(cx))
            })
            // Fixed at the bottom, separated from the list by a hairline: above is
            // content, below is tools. `mt_auto` pins it to the bottom even when
            // both sections are collapsed and no `flex_1` list is there to push it.
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_2()
                    .pt_2()
                    .pb_2()
                    .mt_auto()
                    .border_t_1()
                    // 分界线隐身：与侧栏背景同色，任务栏下边框不再可见。
                    .border_color(cx.theme().sidebar)
                    .child(
                        Button::new("open-terminal")
                            .icon(IconName::SquareTerminal)
                            .accessibility_label(qcode_i18n::tr("gui.sidebar.section.terminal"))
                            // 按钮内容默认居中（`h_flex().size_full().justify_center()`），
                            // 所以一个裸文字子元素会把图标拉到中间。撑成整行才让图标贴左，
                            // 与下面「设置」那行对齐——它本来就是因为徽标需要整行才左对齐的。
                            .child(
                                div()
                                    .w_full()
                                    .text_size(sp(14.0))
                                    .child(qcode_i18n::tr("gui.sidebar.section.terminal")),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_terminal_view(window, cx);
                            })),
                    )
                    .child(
                        Button::new("open-settings")
                            .icon(IconName::Settings)
                            // The badge says "this one opens a separate window":
                            // 终端 switches the main view, 设置 opens a window of its
                            // own. Side by side at the bottom, they would otherwise
                            // read as the same kind of thing.
                            .tooltip(qcode_i18n::tr("gui.sidebar.section.settings_tooltip"))
                            .accessibility_label(qcode_i18n::tr(
                                "gui.sidebar.section.settings_aria",
                            ))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    // 汉字比按钮默认字号（14px）大两档，随全局字号缩放联动。
                                    .child(
                                        div()
                                            .text_size(sp(14.0))
                                            .child(qcode_i18n::tr("gui.setup.window_title")),
                                    )
                                    .child(
                                        Icon::new(IconName::ExternalLink)
                                            .with_size(Size::Small)
                                            .text_color(muted),
                                    ),
                            )
                            .on_click(cx.listener(|this, _, _window, cx| this.open_settings(cx))),
                    ),
            )
    }

    /// One element per task row, plus the roots editor under the active one.
    fn render_task_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let row_hover = cx.theme().sidebar_accent.opacity(0.55);
        // 选中行背景：比 hover 略深、但比原来的整块 sidebar_accent 浅一档。
        // 定时任务列表的选中行沿用同一配色（见 `render_schedule_list`）。
        let row_active = cx.theme().sidebar_accent.opacity(0.7);
        let mut rows: Vec<AnyElement> = Vec::new();
        for row in &self.tasks {
            let id = row.task.id.clone();
            let active = self.active.as_deref() == Some(row.task.id.as_str());
            // The row is the only place the window can show what a task that is
            // *not* on screen is doing (ADR-0058 §7). The active row keeps its
            // filled dot, since it is on screen and its state is right there.
            let state = self.task_state(&row.task.id);
            let marker = if active {
                "●"
            } else {
                match state {
                    TaskState::Running => "▶",
                    TaskState::WaitingApproval => "⚠",
                    TaskState::Unread => "◉",
                    TaskState::Idle => "○",
                }
            };
            let full_title = self
                .titles
                .get(&row.task.id)
                .cloned()
                .unwrap_or_else(|| qcode_i18n::tr("gui.task.new_title").to_string());
            let title = full_title.clone();
            // A task with a vanished directory is broken until it is relinked,
            // so say so in the row itself instead of hiding it behind the
            // expanded root editor.
            let missing = row
                .task
                .roots
                .iter()
                .filter(|root| root.state() == RootState::Missing)
                .count();
            let wonky = if missing > 0 {
                qcode_i18n::tr("gui.sidebar.row.missing_root").to_string()
            } else if !active && state == TaskState::WaitingApproval {
                qcode_i18n::tr("gui.sidebar.row.waiting_approval").to_string()
            } else if let Some(hint) = self.schedule_hints.get(&id) {
                format!(" · {hint}")
            } else {
                String::new()
            };
            let label = format!("{title}{wonky}");
            let menu_open = self.task_menu.as_deref() == Some(id.as_str());
            let show_actions = self.hovered_task.as_deref() == Some(id.as_str()) || menu_open;
            // 操作按钮组的底色：行背景是半透明色（0.55 / 0.7），直接拿来当底
            // 色的话标题文字还会透出来。这里用 Hsla::blend 把行背景合成到
            // sidebar 基色上，得到与所在行外观一致但**不透明**的等效色——完全
            // 盖住底下的文字，按钮自身保持清晰。
            let controls_bg = if active {
                cx.theme().sidebar.blend(row_active)
            } else {
                cx.theme().sidebar.blend(row_hover)
            };
            let hover_id = id.clone();
            let mut task_row = div()
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .w_full()
                .h(px(32.0))
                .px_2()
                .rounded(px(6.0))
                .cursor_pointer()
                .when(active, |this| this.bg(row_active))
                .when(!active, |this| this.hover(|style| style.bg(row_hover)))
                // 行距收紧：每行 mt(6) → mt(2)，配合容器 gap_0p5，行间距
                // 从 8px 缩到 4px。
                .when(!rows.is_empty(), |this| this.mt(px(2.0)))
                .id(format!("task-row-{}", row.task.id))
                .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                    if *hovered {
                        this.hovered_task = Some(hover_id.clone());
                    } else if this.hovered_task.as_deref() == Some(hover_id.as_str()) {
                        // 移出本行时清除，避免操作按钮残留在行尾；移到别的
                        // 行时由新行的进入事件接管，不在此处误清。
                        this.hovered_task = None;
                    }
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.task_menu = None;
                    this.resume(id.clone(), window, cx)
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .overflow_hidden()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        // 标题与段头文字对齐：容器 px_1(4) + 列表 px_2(8) +
                        // 行 px_2(8) = 20px 起，再加 6px 左内边距，圆点在 26px；
                        // 标题紧贴圆点，落在圆点槽(16) + gap(4) 之后 = 46px，
                        // 与段头文字同列。定时任务的时钟跟在标题后面，不挤占
                        // 圆点/标题的固定起点。
                        // 运行中的 ▶ 字形偏大，字号略调小；其余标记
                        // 保持标题字号。
                        //
                        // 槽宽统一固定为 MARKER_SLOT_WIDTH：符号字形宽度随平台
                        // 回退字体走（Windows 的 Segoe UI Symbol 窄、Ubuntu 的
                        // Noto Sans Symbols 宽），固定 10px 会在 Ubuntu 上溢出、
                        // 压住标题。字形放不下槽时由 `fit_marker_size` 等比缩小，
                        // `overflow_hidden` 兜底——任何平台/缩放字号下标记都只
                        // 会停在槽内，标题列完全一致。
                        .pl(px(6.0))
                        .child(
                            div()
                                .w(px(MARKER_SLOT_WIDTH))
                                .flex_shrink_0()
                                .overflow_hidden()
                                .flex()
                                .items_center()
                                // 右对齐而不是默认左对齐：窄字形的平台（如
                                // Windows 的 Segoe UI Symbol，约 0.7em）槽内会
                                // 留白，圆点看起来离标题远；贴槽右缘后圆点只
                                // 剩 gap(4) 与标题相隔。槽宽 / fit_marker_size /
                                // overflow_hidden 都保留，Ubuntu 的宽字形占满
                                // 槽、行为不变——不复发圆点压标题的排版问题。
                                .justify_end()
                                .text_size(fit_marker_size(
                                    cx,
                                    if state == TaskState::Running && !active {
                                        sp(12.5)
                                    } else {
                                        sp(14.0)
                                    },
                                    marker,
                                ))
                                .whitespace_nowrap()
                                .child(marker),
                        )
                        .child(div().text_size(sp(14.0)).whitespace_nowrap().child(label))
                        .when(row.has_scheduled, |this| {
                            this.child(
                                Icon::new(IconName::CalendarClock)
                                    .with_size(Size::Small)
                                    .text_color(cx.theme().muted_foreground),
                            )
                        }),
                );
            // 「任务操作」按钮；弹出菜单挂在按钮自己的 relative 容器上，与
            // 定时任务段头按钮同款：基准点 = 紧跟按钮之后（按钮底部），
            // 向下 4px 弹出。
            let mut task_menu_wrapper = div().relative().child(
                Button::new(format!("task-menu-{}", row.task.id))
                    .compact()
                    .icon(IconName::Ellipsis)
                    .tooltip(qcode_i18n::tr("gui.sidebar.menu.actions"))
                    // 透明背景：常态字体灰，悬浮/按下变黑。Custom 变体的
                    // foreground 决定悬浮文字色，调用层 text_color 只是
                    // 常态底色（悬浮时被覆盖）。
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .color(cx.theme().transparent)
                            .hover(cx.theme().transparent)
                            .active(cx.theme().transparent)
                            .foreground(cx.theme().foreground),
                    )
                    .text_color(cx.theme().muted_foreground)
                    .on_click(cx.listener({
                        let task_id = row.task.id.clone();
                        move |this, _, _window, cx| {
                            cx.stop_propagation();
                            this.task_menu = if this.task_menu.as_deref() == Some(task_id.as_str())
                            {
                                None
                            } else {
                                Some(task_id.clone())
                            };
                            cx.notify();
                        }
                    })),
            );
            if menu_open {
                task_menu_wrapper = task_menu_wrapper.child(
                    deferred(
                        anchored()
                            .anchor(Anchor::TopLeft)
                            .offset(point(px(0.0), px(4.0)))
                            .snap_to_window_with_margin(px(8.0))
                            .child(self.render_task_menu(&row.task.id, &full_title, cx)),
                    )
                    .with_priority(gpui_kit::base::POPUP_PRIORITY),
                );
            }
            let controls = div()
                .id(format!("task-actions-{}", row.task.id))
                .absolute()
                .right_1()
                .top_0()
                .h(px(30.0))
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                // 整块底色 + 与行同款圆角：按钮悬浮出现时盖住底下透出来的标题，
                // 宽度只包住两个按钮，不与行背景形成可察觉的接缝。
                .rounded(px(6.0))
                .bg(controls_bg)
                .invisible()
                .when(show_actions, |this| this.visible())
                .child(task_menu_wrapper)
                .child(
                    Button::new(format!("task-add-dir-{}", row.task.id))
                        .compact()
                        .icon(IconName::FolderPlus)
                        .tooltip(qcode_i18n::tr("gui.sidebar.menu.add_dir"))
                        // 与「任务操作」按钮一致：透明背景，常态灰色、悬浮黑色。
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .color(cx.theme().transparent)
                                .hover(cx.theme().transparent)
                                .active(cx.theme().transparent)
                                .foreground(cx.theme().foreground),
                        )
                        .text_color(cx.theme().muted_foreground)
                        .on_click(cx.listener({
                            let task_id = row.task.id.clone();
                            move |this, _, _window, cx| {
                                cx.stop_propagation();
                                this.task_menu = None;
                                this.add_task_root(&task_id, cx);
                            }
                        })),
                );
            task_row = task_row.child(controls);
            rows.push(task_row.into_any_element());
            if active {
                // 无目录时返回 `None`：不推空块，避免选中行下方凭空多出间距。
                if let Some(section) = self.render_task_roots(cx) {
                    rows.push(section);
                }
            }
        }
        rows
    }

    /// Top row: mark + product name. The collapse button moved to the top
    /// toolbar (`render_title_bar`); this header only shows the brand mark.
    ///
    /// The mark is the same `currentColor` svg the running row uses, so it follows
    /// the theme without a second copy of the artwork.
    fn render_sidebar_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .px_2()
            // LOGO 上下的留白放大一倍：pt_2(8) → pt_4(16)、pb_1(4) → pb_2(8)。
            .pt_4()
            .pb_2()
            .gap_2()
            .child(
                // 与下面的段头、以及底部两行按钮共用同一个左内缩 `px_2p5`：
                // `Button` 在 `Size::Medium` 下自己带这个内缩，非按钮行必须补上，
                // 否则图标左沿差 10px。
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .min_w(px(0.0))
                    .pl_2p5()
                    .child(
                        Icon::default()
                            .data(QC_MARK)
                            // 高度再放大一档：21.6 → 24。
                            .size(px(24.0))
                            // The dock/tray blue rather than the theme foreground:
                            // this is the product's mark, and it should be the same
                            // mark as the one next to the app in the dock. See
                            // [`brand_blue`] for why dark mode brightens it a step.
                            .text_color(brand_blue(cx.theme().mode)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            // 与前面「QCode」的距离多一个空白符（gap_1 → gap_2）。
                            .gap_2()
                            .min_w(px(0.0))
                            .child(
                                div()
                                    // QCode 稍放大：14 → 15。
                                    .text_size(sp(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .child("QCode"),
                            )
                            .child(
                                // 黑底白字的「AI 工具」徽标：给文字留足内边距
                                //（左右 4px、上下 2px），避免文字压到框边。
                                div()
                                    .bg(rgb(0x000000))
                                    .text_color(rgb(0xffffff))
                                    .text_size(sp(10.0))
                                    .px(px(4.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .whitespace_nowrap()
                                    .child(qcode_i18n::tr("gui.sidebar.product_name")),
                            ),
                    ),
            )
    }

    /// One accordion header. `action` is the段头 button (only 我的任务 has one).
    fn render_section_header(
        &self,
        section: SidebarSection,
        label: String,
        action: Option<(&'static str, String, String, SidebarAction)>,
        open: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let foreground = cx.theme().foreground;
        let section_for_click = section;
        let section_for_hover = section;
        div()
            .id(("sidebar-section", section as usize))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .px_2()
            // 段头上方留白加大（pt_2 → pt_3）：与上方 logo/列表的距离更宽松。
            .pt_3()
            .pb_1()
            .cursor_pointer()
            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                if *hovered {
                    this.hovered_section = Some(section_for_hover);
                } else if this.hovered_section == Some(section_for_hover) {
                    this.hovered_section = None;
                }
                cx.notify();
            }))
            .child(
                div()
                    // The left cluster must be the one that gives way when the
                    // sidebar is too narrow. Without `flex_1` both children are
                    // content-sized, so a header wider than the panel pushes the
                    // trailing buttons outside it — at a large `font_size` the
                    // 定时任务 header needs more than `SIDEBAR_MIN_WIDTH` (200)
                    // and `…` fell past the edge. Same treatment as a task row
                    // (`:484`): shrink the label, never the controls.
                    .flex_1()
                    .min_w(px(0.0))
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    // 段头文字左缘 = 16px 图标槽起 + pl(12)：与任务/定时列表的
                    // 标题列（30px 内缩 + 16px 标记槽）对齐到同一根竖线。
                    .pl(px(12.0))
                    .child(
                        // 默认显示段图标（任务/定时），鼠标悬浮段头时换成折叠
                        // 箭头：既保留「这是哪一段」的识别，又把「可点击」的
                        // 提示留在悬浮态。固定宽度槽避免图标切换时标签跳动。
                        div()
                            .w(px(16.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(if self.hovered_section == Some(section) {
                                Icon::new(if open {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .with_size(Size::Small)
                                .text_color(foreground)
                            } else {
                                Icon::new(match section {
                                    SidebarSection::Tasks => IconName::FolderKanban,
                                    SidebarSection::Schedule => IconName::CalendarClock,
                                })
                                .with_size(Size::Medium)
                                .text_color(foreground)
                            }),
                    )
                    .child(
                        div()
                            .text_size(sp(14.0))
                            .text_color(foreground)
                            // Icons are fixed pixels while text scales with
                            // `font_size`, so a long label is the only part that
                            // can yield. It is clipped rather than ellipsized
                            // (`.truncate()` would add the …; not done here) —
                            // either way the buttons keep their place.
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(label),
                    ),
            )
            .when_some(action, |this, (id, _label, tooltip, kind)| {
                let kind_for_click = kind;
                this.child(
                    Button::new(id)
                        .icon(IconName::CirclePlus)
                        .tooltip(tooltip)
                        // 控件不让宽：`flex_shrink` 默认 1.0，不加这一句它会和
                        // 左簇分空间、把自己压窄。
                        .flex_shrink(0.0)
                        // 无边框圆钮：常态透明，悬浮/按下加深灰色底（自定义变体
                        // 不画边框，见 gpui-component button.rs）。
                        .custom(
                            ButtonCustomVariant::new(cx)
                                .color(cx.theme().transparent)
                                .hover(rgb(0x888888).opacity(0.2).into())
                                .active(rgb(0x888888).opacity(0.45).into())
                                .foreground(cx.theme().button_foreground),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            // The `+` sits inside a clickable header; without this
                            // the row would also toggle the section.
                            cx.stop_propagation();
                            match kind_for_click {
                                SidebarAction::NewTask => {
                                    // 「我的任务」可能是收起态：先把它打开，
                                    // 否则任务建出来了、行却在另一个段后面。
                                    this.open_sidebar_section(SidebarSection::Tasks, cx);
                                    this.new_session(window, cx);
                                }
                            }
                        })),
                )
            })
            .on_click(cx.listener(move |this, _, _window, cx| {
                this.toggle_sidebar_section(section_for_click, cx);
            }))
            .into_any_element()
    }

    /// The open section's list: the only scrolling zone in the sidebar.
    ///
    /// `min_h(0)` lets it shrink below its content; without it the flex item
    /// refuses to and the footer is pushed off-screen. `.id()` is required, not
    /// decorative: `overflow_y_scroll` lives on `StatefulInteractiveElement`.
    fn render_task_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("task-list")
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .gap_0p5()
            .px_2()
            // 纵向滚动：id 让容器成为 stateful 元素（overflow 才可用），
            // scrollbar 显式显示，条数超出时按可用高度滚动而不是挤压行宽。
            .overflow_y_scrollbar()
            .children(self.render_task_rows(cx))
    }

    /// The collapsed sidebar: four icon slots (ADR-0063 §4).
    ///
    /// All four functional icons only switch the main view — none of them changes
    /// the sidebar's width, so they stay uniform. Crossing 任务/定时任务 also expands
    /// the corresponding section; the other section keeps its own state.
    pub(crate) fn render_sidebar_rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        div()
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .pb_2()
            .gap_1()
            .id("task-sidebar-rail")
            .bg(cx.theme().sidebar)
            // 右侧对话卡片有 ml(4) 内缩，卡片左侧露出 4px 灰底，导致 rail 的
            // 灰色视觉上延伸到卡片左缘；按钮在 48px rail 里居中会显得偏左 2px。
            // 用 ml(2) 把内容整体右移，让按钮中心对准灰色区域的几何中心。
            .ml(px(2.0))
            .child(
                // 顶部品牌图标：比展开态头部 logo（24px）更小一档（16px），
                // 并稍微下移（pt_2 → pt_4），避免在 48px 窄轨里显得过大、
                // 顶得太高。
                div().pt_4().child(
                    Icon::default()
                        .data(QC_MARK)
                        .size(px(16.0))
                        .text_color(brand_blue(cx.theme().mode)),
                ),
            )
            // 功能图标全部靠下：任务/定时/终端、分隔线、设置依次排在底部。
            .child(div().flex_1())
            .child(self.rail_button(
                "rail-tasks",
                IconName::FolderKanban,
                qcode_i18n::tr("gui.sidebar.rail.tasks").to_string(),
                self.view == MainView::Task,
                self.task_badge(),
                cx,
            ))
            .child(self.rail_button(
                "rail-schedule",
                IconName::CalendarClock,
                qcode_i18n::tr("gui.sidebar.rail.schedule").to_string(),
                self.view == MainView::Schedule,
                self.schedule_badge(),
                cx,
            ))
            .child(self.rail_button(
                "rail-terminal",
                IconName::SquareTerminal,
                qcode_i18n::tr("gui.sidebar.section.terminal").to_string(),
                self.view == MainView::Terminal,
                None,
                cx,
            ))
            .child(div().w(px(24.0)).border_t_1().border_color(border).my_1())
            .child(self.rail_button(
                "rail-settings",
                IconName::Settings,
                qcode_i18n::tr("gui.sidebar.section.settings_tooltip").to_string(),
                false,
                None,
                cx,
            ))
    }

    fn rail_button(
        &self,
        id: &'static str,
        icon: IconName,
        label: String,
        active: bool,
        badge: Option<bool>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let foreground = cx.theme().foreground;
        let accent = cx.theme().info;
        // 顺带修掉一处重复：这里原先连着两次 `.tooltip(label)`，第二次纯属覆盖，
        // 是 `String` 化之前 `&'static str` 能被复制才没报错的遗留。
        let button = Button::new(id)
            .icon(icon)
            .tooltip(label.clone())
            .accessibility_label(label)
            .cursor_pointer();

        let button = if active {
            button.text_color(foreground)
        } else {
            button.text_color(muted)
        };
        let target = match id {
            "rail-tasks" => RailAction::Tasks,
            "rail-schedule" => RailAction::Schedule,
            "rail-terminal" => RailAction::Terminal,
            _ => RailAction::Settings,
        };
        let button = button.on_click(cx.listener(move |this, _, window, cx| match target {
            RailAction::Tasks => {
                this.show_main_view(MainView::Task, Some(SidebarSection::Tasks), window, cx)
            }
            RailAction::Schedule => this.show_main_view(
                MainView::Schedule,
                Some(SidebarSection::Schedule),
                window,
                cx,
            ),
            RailAction::Terminal => this.show_main_view(MainView::Terminal, None, window, cx),
            RailAction::Settings => this.open_settings(cx),
        }));
        if badge == Some(true) {
            // A dot, not a count: 48px cannot hold a legible number, and the two
            // signals (approval/未读 vs 定时 problems) mean the same thing to the
            // reader — "there is something in here" (ADR-0063 §6).
            //
            // 叠在按钮右上角，而不是塞进按钮内容里：rail 只有 48px，塞进去会把
            // 图标挤偏；而 zero-size 的锚点会被按钮裁掉（之前那颗点根本看不见）。
            div()
                .relative()
                .child(button)
                .child(
                    div()
                        .absolute()
                        .top(px(2.0))
                        .right(px(2.0))
                        .w(px(6.0))
                        .h(px(6.0))
                        .rounded(px(3.0))
                        .bg(accent),
                )
                .into_any_element()
        } else {
            button.into_any_element()
        }
    }

    /// 定时任务段的段头：左侧与其它段头同构（chevron + 图标 + 名称），右侧
    /// 是「⋮」菜单（按状态过滤）。创建定时任务统一走对话：模型经
    /// `schedule_create` 工具向用户补全缺失项，界面不再提供「＋」或手动创建入口。
    fn render_schedule_section_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let foreground = cx.theme().foreground;
        let open = self.schedule_section_open;
        let mut menu_wrapper = div().relative().child(
            Button::new("schedule-menu")
                .compact()
                .icon(IconName::Ellipsis)
                .tooltip(qcode_i18n::tr("gui.sidebar.schedule.filter"))
                // 无边框透明：常态无底，悬浮/按下灰色。
                .custom(
                    ButtonCustomVariant::new(cx)
                        .color(cx.theme().transparent)
                        .hover(rgb(0x888888).opacity(0.2).into())
                        .active(rgb(0x888888).opacity(0.45).into())
                        .foreground(cx.theme().button_foreground),
                )
                .on_click(cx.listener(|this, _, _window, cx| {
                    cx.stop_propagation();
                    this.toggle_schedule_menu(cx);
                })),
        );
        if self.schedule_menu_open {
            menu_wrapper = menu_wrapper.child(
                deferred(
                    anchored()
                        // 块级容器里 absolute 弹层的基准点 = 紧跟按钮之后（按钮
                        // 底部），偏移只留 4px 间距即可，不再加整个按钮高。
                        .anchor(Anchor::TopLeft)
                        .offset(point(px(0.0), px(4.0)))
                        .snap_to_window_with_margin(px(8.0))
                        .child(self.render_schedule_menu(cx)),
                )
                .with_priority(gpui_kit::base::POPUP_PRIORITY),
            );
        }
        div()
            .id(("sidebar-section", SidebarSection::Schedule as usize))
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .px_2()
            // 段头上方留白加大（pt_2 → pt_3）：与上方 logo/列表的距离更宽松。
            .pt_3()
            .pb_1()
            .cursor_pointer()
            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                if *hovered {
                    this.hovered_section = Some(SidebarSection::Schedule);
                } else if this.hovered_section == Some(SidebarSection::Schedule) {
                    this.hovered_section = None;
                }
                cx.notify();
            }))
            .child(
                div()
                    // Same as `render_section_header`: the label gives way, the
                    // controls never do. This header is the wider of the two at
                    // any `font_size` (two trailing buttons), so it is the one
                    // that overflowed first.
                    .flex_1()
                    .min_w(px(0.0))
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    // 段头文字左缘 = 16px 图标槽起 + pl(12)：与任务/定时列表的
                    // 标题列（30px 内缩 + 16px 标记槽）对齐到同一根竖线。
                    .pl(px(12.0))
                    .child(
                        // 默认显示日历图标，悬浮时换成折叠箭头（同任务段头）。
                        div()
                            .w(px(16.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(if self.hovered_section == Some(SidebarSection::Schedule) {
                                Icon::new(if open {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .with_size(Size::Small)
                                .text_color(foreground)
                            } else {
                                Icon::new(IconName::CalendarClock)
                                    .with_size(Size::Medium)
                                    .text_color(foreground)
                            }),
                    )
                    .child(
                        div()
                            .text_size(sp(14.0))
                            .text_color(foreground)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(qcode_i18n::tr("gui.sidebar.section.schedule")),
                    ),
            )
            .child(
                div()
                    // Controls never shrink: `flex_shrink` defaults to 1.0, so
                    // without this they would lose width to the label instead of
                    // keeping their own. Buttons keep their hit area.
                    .flex_shrink(0.0)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_0p5()
                    .child(self.render_daemon_toggle(cx))
                    .child(menu_wrapper),
            )
            .on_click(cx.listener(move |this, _, _window, cx| {
                this.toggle_sidebar_section(SidebarSection::Schedule, cx);
            }))
            .into_any_element()
    }

    /// 驱动不在时那句「为什么这些任务不会响」（ADR-0098 §1 的代价，§4 的补偿）。
    ///
    /// 不画提示音、不弹窗：定时任务错过本来就是静默的（ADR-0059 的不补跑语义）。
    /// 但**静默不等于不说**——它必须在用户看得见的地方写清楚，否则「装了不用的人」
    /// 永远不会知道自己的任务没跑。文案复用 `driver_footer`，两处各写一份迟早会
    /// 有一份说「会触发」另一份说「不会」。
    fn render_driver_notice(&self, cx: &mut Context<Self>) -> AnyElement {
        let tone = self.driver_tone();
        // 在跑就不占地方：那是最常见也最不需要解释的状态。
        if tone == crate::shell::daemon::DriverTone::Live {
            return div().into_any_element();
        }
        let color: gpui_kit::Hsla = match tone {
            crate::shell::daemon::DriverTone::Drowsy => rgb(0xca8a04).into(),
            _ => cx.theme().muted_foreground,
        };
        div()
            .px_2()
            .pb_1()
            .text_size(sp(CAPTION_SIZE))
            .text_color(color)
            .child(crate::shell::daemon::status_sentence(
                self.driver_watch.as_ref(),
            ))
            .into_any_element()
    }

    /// 定时任务段头那颗图标：**启动 / 停止常驻驱动**（ADR-0100）。
    ///
    /// 一个图标，不是一段文字。之前这里是「启动」「停止」「窗口」这类两三个字的
    /// 标签，占掉了段头一半的宽度，而侧栏只有 200 多像素——那三个字既挤掉了标题，
    /// 又说不出「这是按键」。
    ///
    /// **亮度只回答一个问题：`qcd` 这个进程在不在跑。** 在跑 = 正常色，不在 = 与
    /// 「定时任务」整段一起变灰。它与段落那层灰是两件事，别混：
    ///
    /// - 段落灰 = 「这些任务到点不会自己响」（数据目录级的驱动状态）；
    /// - 图标灰 = 「那个常驻进程没在跑」（每用户一个）。
    ///
    /// 所以「窗口正驱动 + 没有 daemon」那一格是**段落不灰、图标灰**——那不是矛盾，
    /// 那正是需要被看见的状态：任务会响，但窗口一关就不响了。
    ///
    /// 图标本身用 `gpui-kit` 内置的 Lucide 集（ISC，见 `gpui-kit-assets/LICENSE-LUCIDE`）：
    /// 不下载、不新增资产、不留署名义务。`Ghost` 是 Unix「守护进程」那个谱系的形象
    /// （daemon = 守护精灵），比 `PawPrint`（只表达「爪子」，不表达「在不在跑」）
    /// 和 `Power`（像电源开关，会让人以为点它是关整个应用）都更贴这一点。
    fn render_daemon_toggle(&self, cx: &mut Context<Self>) -> AnyElement {
        let button = self.daemon_button();
        let running = button.qcd_running();
        // **用颜色而不是明暗**（ADR-0100 §4）。灰/亮那套要靠对比才读得出，而侧栏
        // 上还有别的灰：图标灰与段落灰挨在一起时，「哪一层是什么意思」全凭猜。
        // 绿/灰是两回事——绿只可能有一个意思，而这个意思正是用户问的那件事
        // （「它在跑吗」）。
        //
        // 睡着（`Held`）仍不在这里表达：图标只回答「进程在不在」，而「心跳过期」
        // 是另一件事，它的黄字在下面那行说明里（`render_driver_notice`）。一个图标
        // 承担两个含义，就等于两个都没说清。
        let color: gpui_kit::Hsla = if running {
            rgb(0x16a34a).into()
        } else {
            cx.theme().muted_foreground
        };
        Button::new("schedule-daemon-toggle")
            .compact()
            // 过渡态画转圈：按下去到状态跟上之间有个空档，空档里必须看得出「我知道
            // 你点了」。`loading(true)` 会把图标临时换成 `gpui-kit` 自带的动画转圈，
            // 也是唯一不额外分支的写法（`ButtonIcon` 是私有类型，两种图标混在一个
            // `match` 里编不过）。
            .loading(matches!(
                button,
                crate::shell::daemon::DaemonButton::Busy(_)
            ))
            // 过渡态不许再点：连点两次 start 会在锁上排两个 qcd。`loading` 已经让
            // 指针不响应，`disabled` 再把「不可点」这件事告诉无障碍层——两个都要，
            // 它们说的不是同一个通道。
            .disabled(!button.actionable())
            .icon(IconName::Ghost)
            .tooltip(button.tooltip())
            .accessibility_label(qcode_i18n::trp(
                "gui.sidebar.schedule.driver_aria",
                &[button.state_word().as_ref()],
            ))
            .font_weight(FontWeight::NORMAL)
            .text_color(color)
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(cx.theme().transparent)
                    .hover(rgb(0x888888).opacity(0.2).into())
                    .active(rgb(0x888888).opacity(0.45).into())
                    // 悬浮不变色：亮度是状态，不该被指针位置改写。
                    .foreground(color),
            )
            .on_click(cx.listener(move |this, _, _window, cx| {
                // 段头本身点击 = 折叠/展开；这一颗按钮不能触发那个。
                cx.stop_propagation();
                this.toggle_daemon(cx);
            }))
            .into_any_element()
    }

    /// 定时任务段头「⋮」的弹出菜单：按状态过滤（全部 / 已开启 / 已暂停 /
    /// 已结束）。创建定时任务已并入对话，由模型调 `schedule_create` 完成。
    fn render_schedule_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        div()
            .id("schedule-menu-popover")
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
            .on_mouse_down_out(cx.listener(|this, _, _window, cx| {
                this.schedule_menu_open = false;
                cx.notify();
            }))
            .child(
                // 按状态过滤：原段头的过滤按钮移到这里，功能保持不变。
                div()
                    .border_t_1()
                    .border_color(theme.border)
                    .mt_1()
                    .pt_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(sp(CAPTION_SIZE))
                            .text_color(theme.muted_foreground)
                            .px_1()
                            .child(qcode_i18n::tr("gui.sidebar.schedule.filter_by_status")),
                    )
                    .children(SCHEDULE_FILTERS.iter().enumerate().map(|(index, filter)| {
                        let selected = *filter == self.schedule_filter;
                        let label = schedule_filter_label(*filter);
                        Button::new(("schedule-filter-option", index))
                            .label(if selected {
                                format!("{label} ✓")
                            } else {
                                label.to_string()
                            })
                            // 菜单项无边框：常态透明，悬浮/按下灰色底。
                            .custom(
                                ButtonCustomVariant::new(cx)
                                    .color(cx.theme().transparent)
                                    .hover(rgb(0x888888).opacity(0.2).into())
                                    .active(rgb(0x888888).opacity(0.45).into())
                                    .foreground(cx.theme().popover_foreground),
                            )
                            .on_click(cx.listener(move |this, _, _window, cx| {
                                cx.stop_propagation();
                                this.set_schedule_filter(*filter, cx);
                            }))
                    })),
            )
            .into_any_element()
    }

    /// The open schedule section's list: one line per runtime task.
    ///
    /// The sidebar is 240px wide by default; a card per entry would repeat the
    /// name, the cron and the status in a column too narrow for any of them. The
    /// detail + run log lives in the content area (`render_schedule_view`); this
    /// is the index, and clicking a line goes there.
    fn render_schedule_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let filter = self.schedule_filter;
        // 按状态过滤后的任务行：`None`（全部）不过滤。
        let matched = self
            .schedule_tasks
            .iter()
            .filter(|task| filter.is_none_or(|status| task.status == status))
            .collect::<Vec<_>>();
        div()
            .id("schedule-list")
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            // 行距靠行内 min_h 控制（无 gap），行高收紧见行内 min_h(28)。
            .px_2()
            // 同任务列表：id 使滚动可用，scrollbar 显式显示。
            .overflow_y_scrollbar()
            .when(self.schedule_tasks.is_empty(), |this| {
                this.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_size(sp(CAPTION_SIZE))
                        .text_color(muted)
                        .child(qcode_i18n::tr("gui.sidebar.schedule.empty")),
                )
            })
            .when(
                !self.schedule_tasks.is_empty() && matched.is_empty(),
                |this| {
                    this.child(
                        div()
                            .px_2()
                            .py_1()
                            .text_size(sp(CAPTION_SIZE))
                            .text_color(muted)
                            .child(qcode_i18n::trp(
                                "gui.sidebar.schedule.empty_filtered",
                                &[schedule_filter_label(filter).as_ref()],
                            )),
                    )
                },
            )
            .children(matched.iter().map(|task| {
                let marker = match task.status {
                    qcode_core::schedule::TaskStatus::Active => "●",
                    qcode_core::schedule::TaskStatus::Paused => "●",
                    qcode_core::schedule::TaskStatus::Ended => "■",
                };
                // 状态圆点配色：已开启=绿，已暂停=黄，已结束=深灰。
                let dot = match task.status {
                    qcode_core::schedule::TaskStatus::Active => rgb(0x16a34a),
                    qcode_core::schedule::TaskStatus::Paused => rgb(0xca8a04),
                    qcode_core::schedule::TaskStatus::Ended => rgb(0x6b7280),
                };
                let next = task
                    .next_fire_at
                    .map_or_else(String::new, |at| format!(" · {}", at.time()));
                let task_id = task.id.clone();
                // 选中行背景与任务列表保持一致（浅灰，见 `render_task_rows`）。
                let row_hover = cx.theme().sidebar_accent.opacity(0.55);
                let row_active = cx.theme().sidebar_accent.opacity(0.7);
                let selected = self.schedule_detail.as_deref() == Some(task.id.as_str());
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .w_full()
                    // 行高 32 → 28：内容单行，高度收紧让列表更紧凑。
                    .min_h(px(28.0))
                    .px_2()
                    .rounded(px(6.0))
                    .id(format!("schedule-row-{}", task.id))
                    .cursor_pointer()
                    .when(selected, |this| this.bg(row_active))
                    .when(!selected, |this| this.hover(|style| style.bg(row_hover)))
                    .when(
                        task.status == qcode_core::schedule::TaskStatus::Ended,
                        |this| this.opacity(0.55),
                    )
                    // 驱动不在跑：整行变灰（ADR-0098 §4）。**灰不是禁用**——点击、
                    // 打开详情、编辑、删除全部照旧，因为登记不需要驱动
                    // （ADR-0090）。把 opacity 当「不可交互」用会毁掉那个前提。
                    .when(
                        self.driver_tone() == crate::shell::daemon::DriverTone::Dormant,
                        |this| this.opacity(0.45),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            // 标题与段头文字对齐：容器 px_1(4) + 列表 px_2(8) +
                            // 行 px_2(8) = 20px 起，再加 6px 左内边距，圆点在
                            // 26px；标题紧贴圆点，落在圆点槽(16) + gap(4) 之后
                            // = 46px，与段头文字同列。
                            .pl(px(6.0))
                            .child(
                                div()
                                    // 状态点槽同任务行：固定 MARKER_SLOT_WIDTH，
                                    // 放不下时 `fit_marker_size` 等比缩小（见
                                    // `render_task_rows` 的说明）。内容右对齐，
                                    // 窄字形平台下圆点贴向标题（同任务行）。
                                    .w(px(MARKER_SLOT_WIDTH))
                                    .flex_shrink_0()
                                    .overflow_hidden()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .text_size(fit_marker_size(cx, sp(14.0), marker))
                                    .text_color(dot)
                                    .child(marker),
                            )
                            .child(
                                div()
                                    .text_size(sp(14.0))
                                    .whitespace_nowrap()
                                    .child(format!("{}{next}", task.title)),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.open_schedule_detail(&task_id, cx);
                    }))
                    .into_any_element()
            }))
    }

    /// Whether the 任务 icon should show a dot: anything on screen or behind it
    /// wants attention (待审批 / 未读 / 后台在跑), ADR-0063 §6.
    fn task_badge(&self) -> Option<bool> {
        let any = !self.unread.is_empty()
            || self.ui.turn_in_flight
            || self
                .dormant
                .values()
                .any(|dormant| dormant.running || !dormant.approvals.is_empty());
        Some(any)
    }

    /// Whether the 定时任务 icon should show a dot: any entry that says something
    /// is wrong (bad cron, orphaned, missed windows, failed). Same source as the
    /// per-task hints, so the two can never disagree (ADR-0059 §3).
    fn schedule_badge(&self) -> Option<bool> {
        Some(
            self.schedule_rows
                .iter()
                .any(|row| row.broken.is_some() || row.hint().is_some()),
        )
    }
}

/// What a rail icon does. A named enum keeps the click handler one closure
/// instead of five copies of the same shape.
#[derive(Clone, Copy)]
enum RailAction {
    Tasks,
    Schedule,
    Terminal,
    Settings,
}

/// The section-header action button, when there is one.
#[derive(Clone, Copy)]
enum SidebarAction {
    NewTask,
}
