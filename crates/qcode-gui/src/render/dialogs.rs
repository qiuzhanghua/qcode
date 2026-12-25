use super::*;
use crate::shell::UpdateCheckState;
use crate::shell::schedule::{ScheduleRuleKind, ScheduleTargetKind};
use gpui_kit::component::date_picker::DatePicker;
use gpui_kit::component::time_field::TimeField;

impl Shell {
    pub(crate) fn render_task_delete_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((task_id, title)) = self.pending_task_delete.clone() else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .w(px(440.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(px(10.0))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .p_4()
                    .text_color(theme.popover_foreground)
                    .child(qcode_i18n::trp(
                        "gui.schedule.dialog.delete_task.title",
                        &[&title],
                    ))
                    .child(
                        div()
                            .text_size(sp(SECONDARY_SIZE))
                            .text_color(theme.muted_foreground)
                            .child(qcode_i18n::tr("gui.schedule.dialog.delete_task.body")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("cancel-delete-task")
                                    .label(qcode_i18n::tr("gui.schedule.button.cancel"))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.pending_task_delete = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("confirm-delete-task")
                                    .label(qcode_i18n::tr("gui.schedule.button.delete"))
                                    .danger()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.pending_task_delete = None;
                                        this.delete_task_now(&task_id, window, cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
    /// 切到完全访问前的风险确认框：必须勾选「我已了解风险」才能确认。
    /// 完全访问拆掉文件边界与审批闸门，是唯一需要这一步的预设。
    pub(crate) fn render_full_access_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.pending_preset_confirm.is_none() {
            return div().into_any_element();
        }
        let theme = cx.theme();
        let acked = self.preset_confirm_ack;
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .w(px(460.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(px(10.0))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .p_4()
                    .text_color(theme.popover_foreground)
                    .child(qcode_i18n::tr("gui.main.full_access_confirm_title"))
                    .child(
                        div()
                            .text_size(sp(SECONDARY_SIZE))
                            .text_color(theme.muted_foreground)
                            .child(qcode_i18n::tr("gui.main.full_access_confirm_body")),
                    )
                    .child(
                        div()
                            .id("full-access-confirm-ack")
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _window, cx| {
                                this.toggle_preset_confirm_ack(cx);
                            }))
                            .child(self.render_question_marker(true, acked))
                            .child(
                                div()
                                    .text_size(sp(SECONDARY_SIZE))
                                    .child(qcode_i18n::tr("gui.main.full_access_confirm_ack")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("cancel-full-access")
                                    .label(qcode_i18n::tr("gui.main.full_access_confirm_cancel"))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.dismiss_preset_confirm(cx);
                                    })),
                            )
                            .child(
                                Button::new("confirm-full-access")
                                    .label(qcode_i18n::tr("gui.main.full_access_confirm_enable"))
                                    .danger()
                                    .disabled(!acked)
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.confirm_full_access(cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_rename_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = &self.rename_task else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let input = state.input.clone();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .w(px(420.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(px(10.0))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .p_4()
                    .text_color(theme.popover_foreground)
                    .child(qcode_i18n::tr("gui.schedule.dialog.rename.title"))
                    .child(Input::new(&input).w_full())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("cancel-rename-task")
                                    .label(qcode_i18n::tr("gui.schedule.button.cancel"))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.rename_task = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("confirm-rename-task")
                                    .label(qcode_i18n::tr("gui.schedule.button.save"))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.save_rename_task(cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// 「配置API KEY」弹窗：输入框 + 「存入钥匙串」。密钥只进系统钥匙串，与
    /// 设置页 provider 编辑框同一条路径（`keychain_store` → `api_key_command`）。
    pub(crate) fn render_auth_key_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(dialog) = self.auth_key_dialog.as_ref() else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let (popover, border, foreground, muted, danger) = (
            theme.popover,
            theme.border,
            theme.popover_foreground,
            theme.muted_foreground,
            rgb(0xe8463a),
        );
        let label = dialog.label.clone();
        let input = dialog.input.clone();
        let error = dialog.error.clone();
        let mut body = div()
            .w(px(440.0))
            .flex()
            .flex_col()
            .gap_3()
            .rounded(px(10.0))
            .bg(popover)
            .border_1()
            .border_color(border)
            .p_4()
            .text_color(foreground)
            .child(qcode_i18n::trp(
                "gui.auth.key_dialog_title",
                &[label.as_str()],
            ))
            .child(
                div()
                    .text_size(sp(CAPTION_SIZE))
                    .text_color(muted)
                    .child(qcode_i18n::tr("gui.setup.editor.api_key_hint")),
            )
            .child(
                Input::new(&input)
                    .w_full()
                    .aria_label(qcode_i18n::tr("ui.field.api_key")),
            );
        if let Some(error) = error {
            body = body.child(
                div()
                    .text_size(sp(CAPTION_SIZE))
                    .text_color(danger)
                    .child(error),
            );
        }
        let overlay = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055));
        let body = body.child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("cancel-auth-key")
                        .label(qcode_i18n::tr("ui.action.cancel"))
                        .on_click(cx.listener(|this, _, _window, cx| {
                            this.close_auth_key_dialog(cx);
                        })),
                )
                .child(
                    Button::new("store-auth-key")
                        .label(qcode_i18n::tr("gui.setup.editor.store_keychain"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.store_auth_key(window, cx);
                        })),
                ),
        );
        overlay.child(body).into_any_element()
    }

    /// 全局搜索弹窗：输入框 + 灰线 + 会话/任务结果区 + 定时任务结果区。
    ///
    /// 同时按名称（子串、大小写不敏感）搜索会话与定时任务；点击结果关闭弹窗
    /// 并定位到对应会话 / 定时任务。
    pub(crate) fn render_search_dialog(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.search_open {
            return div().into_any_element();
        }
        // 立刻解构为主题值（都是 Copy），结束对 `*cx` 的借用：后面
        // `search_result_row` 等辅助函数要拿 `&mut cx`，若还挂着 theme 的
        // 借用会冲突（同 render_schedule_form_dialog 的处理）。
        let popover = cx.theme().popover;
        let border = cx.theme().border;
        let popover_foreground = cx.theme().popover_foreground;
        let muted_foreground = cx.theme().muted_foreground;
        // 弹窗最高不超过主界面高度的 70%（超出时结果区滚动）。
        let max_h = px((window.bounds().size.height.as_f32() * 0.7).max(240.0));
        let input = self.search_input.clone();
        let query = self.search_query.trim().to_lowercase();
        let has_query = !query.is_empty();
        // 会话/任务：标题取 titles map（与侧栏显示一致，含乐观改名），缺失时兜底。
        let task_matches: Vec<(String, String)> = self
            .tasks
            .iter()
            .filter_map(|row| {
                let title = self
                    .titles
                    .get(&row.task.id)
                    .cloned()
                    .unwrap_or_else(|| qcode_i18n::tr("gui.task.new_title").to_string());
                title
                    .to_lowercase()
                    .contains(&query)
                    .then_some((row.task.id.clone(), title))
            })
            .collect();
        // 定时任务：按 ScheduledTask.title 匹配。
        let schedule_matches: Vec<(String, String)> = self
            .schedule_tasks
            .iter()
            .filter_map(|task| {
                task.title
                    .to_lowercase()
                    .contains(&query)
                    .then_some((task.id.clone(), task.title.clone()))
            })
            .collect();
        let empty = task_matches.is_empty() && schedule_matches.is_empty();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    // 点击遮罩（弹窗之外的任意位置）关闭。
                    this.search_open = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(px(560.0))
                    .max_h(max_h)
                    .flex()
                    .flex_col()
                    .rounded(px(10.0))
                    .bg(popover)
                    .border_1()
                    .border_color(border)
                    .p_4()
                    .text_color(popover_foreground)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _event, _window, cx| {
                            // 点击弹窗内部不冒泡到遮罩，避免误关。
                            cx.stop_propagation();
                        }),
                    )
                    // 无边框的搜索输入行：放大镜 + 输入框（有内容时右侧自带清除叉）。
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::Search)
                                    .with_size(Size::Size(px(14.0)))
                                    .text_color(muted_foreground),
                            )
                            .child(
                                div().flex_1().child(
                                    Input::new(&input)
                                        .w_full()
                                        .h(px(28.0))
                                        .appearance(false)
                                        .bordered(false)
                                        .focus_bordered(false)
                                        .cleanable(true),
                                ),
                            ),
                    )
                    // 输入框与结果之间的灰线。
                    .child(div().h(px(1.0)).w_full().mt_2().mb_2().bg(border))
                    .child(
                        div()
                            .id("search-results")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .gap_1()
                            // 结果超出弹窗高度时纵向滚动（弹窗高度上限 = 窗口 70%）。
                            .overflow_y_scroll()
                            .min_h(px(0.0))
                            .when(has_query && empty, |this| {
                                this.child(search_hint(
                                    qcode_i18n::tr("gui.search.no_results").to_string(),
                                    cx,
                                ))
                            })
                            .when(has_query && !task_matches.is_empty(), |this| {
                                this.child(search_section_header(
                                    qcode_i18n::tr("gui.sidebar.section.tasks").to_string(),
                                    cx,
                                ))
                                .children(
                                    task_matches.iter().map(|(id, title)| {
                                        let id = id.clone();
                                        let title = title.clone();
                                        // 闭包内要独占一份 id：传给行的 `&id` 还挂着借用。
                                        let nav_id = id.clone();
                                        search_result_row(
                                            "search-task",
                                            &id,
                                            &title,
                                            cx,
                                            move |this, window, cx| {
                                                // 必须先关弹窗：resume 末尾会 focus_composer。
                                                this.search_open = false;
                                                // 保证任务区段展开，侧栏能看到高亮行。
                                                this.open_sidebar_section(
                                                    SidebarSection::Tasks,
                                                    cx,
                                                );
                                                this.resume(nav_id.clone(), window, cx);
                                            },
                                        )
                                    }),
                                )
                            })
                            .when(has_query && !schedule_matches.is_empty(), |this| {
                                this.child(search_section_header(
                                    qcode_i18n::tr("gui.sidebar.section.schedule").to_string(),
                                    cx,
                                ))
                                .children(
                                    schedule_matches.iter().map(|(id, title)| {
                                        let id = id.clone();
                                        let title = title.clone();
                                        // 闭包内要独占一份 id：传给行的 `&id` 还挂着借用。
                                        let nav_id = id.clone();
                                        search_result_row(
                                            "search-schedule",
                                            &id,
                                            &title,
                                            cx,
                                            move |this, _window, cx| {
                                                this.search_open = false;
                                                // 保证定时任务区段展开，侧栏能看到高亮行。
                                                this.open_sidebar_section(
                                                    SidebarSection::Schedule,
                                                    cx,
                                                );
                                                this.open_schedule_detail(&nav_id, cx);
                                            },
                                        )
                                    }),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }
    /// 「关于 QCode」弹窗：版本、说明、配置路径、数据目录、默认模型、计数。
    pub(crate) fn render_about_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.about_open {
            return div().into_any_element();
        }
        let Some(summary) = &self.about_summary else {
            return div().into_any_element();
        };
        // 立刻解构为主题值（都是 Copy），结束对 `*cx` 的借用（同其它弹窗）。
        let popover = cx.theme().popover;
        let border = cx.theme().border;
        let popover_foreground = cx.theme().popover_foreground;
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    // 点击遮罩（弹窗之外）关闭。
                    this.about_open = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(px(600.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(px(10.0))
                    .bg(popover)
                    .border_1()
                    .border_color(border)
                    .p_4()
                    .text_color(popover_foreground)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _event, _window, cx| {
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_size(sp(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(qcode_i18n::tr("gui.apps.about.title")),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_size(sp(SECONDARY_SIZE))
                            .text_color(cx.theme().muted_foreground)
                            .child(qcode_i18n::tr("gui.apps.about.description")),
                    )
                    .child(div().h(px(1.0)).w_full().bg(border))
                    .child(about_value_row(
                        cx,
                        qcode_i18n::tr("gui.apps.about.version").into_owned(),
                        &summary.version,
                    ))
                    .child(about_value_row(
                        cx,
                        qcode_i18n::tr("gui.apps.about.config").into_owned(),
                        &summary.config_path,
                    ))
                    .child(about_value_row(
                        cx,
                        qcode_i18n::tr("gui.apps.about.data_dir").into_owned(),
                        &summary.data_dir,
                    ))
                    .child(about_value_row(
                        cx,
                        qcode_i18n::tr("gui.apps.about.default_model").into_owned(),
                        &summary.default_model,
                    ))
                    .child(about_value_row(
                        cx,
                        qcode_i18n::tr("gui.apps.about.counts").into_owned(),
                        &summary.counts,
                    ))
                    .child(
                        div().flex().flex_row().justify_end().child(
                            Button::new("close-about")
                                .label(qcode_i18n::tr("gui.main.close"))
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    this.about_open = false;
                                    cx.notify();
                                })),
                        ),
                    ),
            )
            .into_any_element()
    }

    /// 「检查更新」结果弹窗：一致 → 显示当前版本（只给关闭）；不一致 →
    /// 显示最新/本地版本，点「进行更新」才真正安装。
    pub(crate) fn render_update_check_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = &self.update_check else {
            return div().into_any_element();
        };
        // 立刻解构为主题值（都是 Copy），结束对 `*cx` 的借用（同其它弹窗）。
        let popover = cx.theme().popover;
        let border = cx.theme().border;
        let popover_foreground = cx.theme().popover_foreground;
        let muted = cx.theme().muted_foreground;
        // 两态内容：第一行结论，第二行版本号；`show_update` 控制是否给
        // 「进行更新」按钮。
        let (lines, show_update) = match state {
            UpdateCheckState::UpToDate { current } => (
                vec![
                    qcode_i18n::tr("gui.apps.update.up_to_date").into_owned(),
                    qcode_i18n::trp("gui.apps.update.current_version", &[current]),
                ],
                false,
            ),
            UpdateCheckState::Available { latest, current } => (
                vec![
                    qcode_i18n::trp("gui.apps.update.latest_version", &[latest]),
                    qcode_i18n::trp("gui.apps.update.local_version", &[current]),
                ],
                true,
            ),
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.update_check = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(px(280.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(px(10.0))
                    .bg(popover)
                    .border_1()
                    .border_color(border)
                    .p_4()
                    .text_color(popover_foreground)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _event, _window, cx| {
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_size(sp(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(qcode_i18n::tr("gui.apps.menu.check_update")),
                    )
                    .children(lines.into_iter().map(|line| {
                        div()
                            .w_full()
                            .text_size(sp(SECONDARY_SIZE))
                            .text_color(muted)
                            .child(line)
                            .into_any_element()
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("close-update-check")
                                    .label(qcode_i18n::tr("gui.main.close"))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.update_check = None;
                                        cx.notify();
                                    })),
                            )
                            .when(show_update, |this| {
                                this.child(
                                    Button::new("confirm-update")
                                        .label(qcode_i18n::tr("gui.apps.update.update_now"))
                                        .primary()
                                        .on_click(cx.listener(|this, _, _window, cx| {
                                            this.start_update_install(cx);
                                        })),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }
    /// 手动创建定时任务的表单弹窗：名称 / 内容 / 周期 / 目标 / 审批超时。
    ///
    /// 周期与目标不再是手写表达式，而是下拉菜单：周期先选类型（每天 / 每周 /
    /// 间隔 / 一次性 / 自定义 Cron），再填该类型自己的参数；目标选「新会话
    /// （复用 / 每次新建）」或「指定会话」，选会话时再下拉挑一个已有会话。
    pub(crate) fn render_schedule_form_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = &self.schedule_form else {
            return div().into_any_element();
        };
        // 立刻解构为主题值（都是 Copy），结束对 `*cx` 的借用：后面 `form_select`
        // 要拿 `&mut cx`，若还挂着 theme 的借用会冲突。
        let popover = cx.theme().popover;
        let border = cx.theme().border;
        let popover_foreground = cx.theme().popover_foreground;
        let accent = cx.theme().tokens.accent;
        let accent_foreground = cx.theme().accent_foreground;

        // 周期：类型下拉的菜单项与选中项。
        let rule_items: Vec<(String, String)> = ScheduleRuleKind::ALL
            .iter()
            .map(|kind| (kind.as_stored().to_string(), kind.label().to_string()))
            .collect();
        // 星期：0=周日，同 crontab。多选 pill 组按周一起始排列。
        let weekday_labels = weekday_labels();
        // 目标：类型下拉。
        let target_items: Vec<(String, String)> = ScheduleTargetKind::ALL
            .iter()
            .map(|kind| (kind.as_stored().to_string(), kind.label().to_string()))
            .collect();
        // 周期类型对应的参数行。
        let param_field: AnyElement = match state.rule_kind {
            ScheduleRuleKind::Daily | ScheduleRuleKind::Weekly => div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(sp(CAPTION_SIZE))
                        .text_color(cx.theme().muted_foreground)
                        .child(qcode_i18n::tr("gui.schedule.form.field.time")),
                )
                .child(TimeField::new(&state.time).w_full())
                .into_any_element(),
            ScheduleRuleKind::Monthly => {
                let day = state.monthly_day.clone();
                let time = state.time.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.form_field(
                        cx,
                        &qcode_i18n::tr("gui.schedule.form.field.monthly_day"),
                        &day,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(sp(CAPTION_SIZE))
                                    .text_color(cx.theme().muted_foreground)
                                    .child(qcode_i18n::tr("gui.schedule.form.field.time")),
                            )
                            .child(TimeField::new(&time).w_full()),
                    )
                    .into_any_element()
            }
            ScheduleRuleKind::Interval => self
                .form_field(
                    cx,
                    &qcode_i18n::tr("gui.schedule.form.field.interval_secs"),
                    &state.interval_secs,
                )
                .into_any_element(),
            ScheduleRuleKind::Once => {
                let picker = state.once_picker.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(sp(CAPTION_SIZE))
                            .text_color(cx.theme().muted_foreground)
                            .child(qcode_i18n::tr("gui.schedule.form.field.once_at")),
                    )
                    .child(DatePicker::new(&picker).w_full())
                    .into_any_element()
            }
            ScheduleRuleKind::Cron => self
                .form_field(
                    cx,
                    &qcode_i18n::tr("gui.schedule.form.field.cron"),
                    &state.cron_expr,
                )
                .into_any_element(),
        };
        // 只有「每周」才出现的星期多选（pill 组）；只有「指定会话」才出现的
        // 会话下拉。
        let weekday_pills = (state.rule_kind == ScheduleRuleKind::Weekly).then(|| {
            let weekdays = state.weekdays.clone();
            let shell = cx.entity().downgrade();
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(sp(CAPTION_SIZE))
                        .text_color(cx.theme().muted_foreground)
                        .child(qcode_i18n::tr("gui.schedule.form.field.weekdays")),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_1()
                        .children(
                            // 显示顺序：周一..周日（1..7，0=周日）。
                            [1u8, 2, 3, 4, 5, 6, 0].into_iter().map({
                                let shell = shell.clone();
                                let weekdays = weekdays.clone();
                                move |day| {
                                    let selected = weekdays.contains(&day);
                                    let shell = shell.clone();
                                    div()
                                        .id(format!("schedule-weekday-pill-{day}"))
                                        .flex_1()
                                        .h(px(30.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(6.0))
                                        .text_size(sp(12.0))
                                        .when(selected, |this| {
                                            this.bg(accent).text_color(accent_foreground)
                                        })
                                        .on_click(move |_event, _window, cx| {
                                            if let Some(shell) = shell.upgrade() {
                                                shell.update(cx, |shell, cx| {
                                                    if let Some(form) = shell.schedule_form.as_mut()
                                                    {
                                                        if form.weekdays.contains(&day) {
                                                            form.weekdays.retain(|d| d != &day);
                                                        } else {
                                                            form.weekdays.push(day);
                                                        }
                                                    }
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .child(weekday_labels[day as usize].clone())
                                }
                            }),
                        )
                        .into_any_element(),
                )
                .into_any_element()
        });

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    // 点击遮罩（弹窗之外的任意位置）关闭表单。
                    this.schedule_form = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(px(460.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(px(10.0))
                    .bg(popover)
                    .border_1()
                    .border_color(border)
                    .p_4()
                    .text_color(popover_foreground)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _event, _window, cx| {
                            // 点击弹窗内部不冒泡到遮罩，避免误关。
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .text_size(sp(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if state.editing.is_some() {
                                qcode_i18n::tr("gui.schedule.form.title.edit")
                            } else {
                                qcode_i18n::tr("gui.schedule.form.title.create")
                            }),
                    )
                    .child(self.form_field(
                        cx,
                        &qcode_i18n::tr("gui.schedule.form.field.name"),
                        &state.title,
                    ))
                    .child(self.form_field(
                        cx,
                        &qcode_i18n::tr("gui.schedule.form.field.prompt"),
                        &state.prompt,
                    ))
                    .child(self.workdir_field(cx))
                    .child(self.form_select(
                        cx,
                        &qcode_i18n::tr("gui.schedule.form.field.rule"),
                        "schedule-rule-kind",
                        state.rule_kind.label().to_string(),
                        state.rule_menu_open,
                        rule_items,
                        state.rule_kind.as_stored().to_string(),
                        |shell| {
                            if let Some(form) = shell.schedule_form.as_mut() {
                                form.rule_menu_open = !form.rule_menu_open;
                            }
                        },
                        |shell| {
                            if let Some(form) = shell.schedule_form.as_mut() {
                                form.rule_menu_open = false;
                            }
                        },
                        |shell, value| {
                            if let Some(form) = shell.schedule_form.as_mut() {
                                form.rule_kind = ScheduleRuleKind::from_stored(&value);
                                form.rule_menu_open = false;
                            }
                        },
                    ))
                    .when_some(weekday_pills, |this, field| this.child(field))
                    .child(param_field)
                    .child(self.form_select(
                        cx,
                        &qcode_i18n::tr("gui.schedule.form.field.target"),
                        "schedule-target-kind",
                        state.target_kind.label().to_string(),
                        state.target_menu_open,
                        target_items,
                        state.target_kind.as_stored().to_string(),
                        |shell| {
                            if let Some(form) = shell.schedule_form.as_mut() {
                                form.target_menu_open = !form.target_menu_open;
                            }
                        },
                        |shell| {
                            if let Some(form) = shell.schedule_form.as_mut() {
                                form.target_menu_open = false;
                            }
                        },
                        |shell, value| {
                            if let Some(form) = shell.schedule_form.as_mut() {
                                form.target_kind = ScheduleTargetKind::from_stored(&value);
                                form.target_menu_open = false;
                            }
                        },
                    ))
                    .child(self.form_field(
                        cx,
                        &qcode_i18n::tr("gui.schedule.form.field.approval_timeout"),
                        &state.timeout_secs,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("cancel-schedule-form")
                                    .label(qcode_i18n::tr("gui.schedule.button.cancel"))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.schedule_form = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("confirm-schedule-form")
                                    .label(if state.editing.is_some() {
                                        qcode_i18n::tr("gui.schedule.button.save")
                                    } else {
                                        qcode_i18n::tr("gui.schedule.button.create")
                                    })
                                    .primary()
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.submit_schedule_form(cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// 表单里的一行下拉选择：标签 + 触发按钮 +（展开时）锚定的菜单弹层。
    ///
    /// 与侧栏 ⋮ 菜单同一套弹层方案（`deferred(anchored())` + `POPUP_PRIORITY`）：
    /// 从触发按钮下方展开、点菜单外任意位置关闭；菜单项带当前选中的高亮勾选。
    /// 变更经 `toggle` / `close` / `pick` 三个纯闭包写回 `Shell`（弹层在独立
    /// 层里，不借用 `cx` 的 entity）。
    #[allow(clippy::too_many_arguments)]
    fn form_select(
        &self,
        cx: &mut Context<Self>,
        label: &str,
        id: &'static str,
        current: String,
        open: bool,
        items: Vec<(String, String)>,
        checked: String,
        toggle: impl Fn(&mut Shell) + 'static,
        close: impl Fn(&mut Shell) + 'static,
        pick: impl Fn(&mut Shell, String) + 'static,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let popover = theme.popover;
        let border = theme.border;
        let popover_foreground = theme.popover_foreground;
        let accent = theme.tokens.accent;
        let accent_foreground = theme.accent_foreground;
        let shell = cx.entity().downgrade();
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(sp(CAPTION_SIZE))
                    .text_color(theme.muted_foreground)
                    .child(label.to_string()),
            )
            .child(
                div().relative().child(
                    Button::new(id)
                        .w_full()
                        .label(current)
                        .dropdown_caret(true)
                        .on_click({
                            let shell = shell.clone();
                            move |_event, _window, cx| {
                                if let Some(shell) = shell.upgrade() {
                                    shell.update(cx, |shell, cx| {
                                        toggle(shell);
                                        cx.notify();
                                    });
                                }
                            }
                        }),
                ),
            )
            .when(open, |this| {
                this.child(
                    deferred(
                        anchored()
                            .anchor(Anchor::TopLeft)
                            .offset(point(px(0.0), px(30.0)))
                            .snap_to_window_with_margin(px(8.0))
                            .child(
                                div()
                                    .id(format!("{id}-popover"))
                                    .w(px(240.0))
                                    .max_h(px(240.0))
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .p_1()
                                    .rounded(px(8.0))
                                    .bg(popover)
                                    .border_1()
                                    .border_color(border)
                                    .text_color(popover_foreground)
                                    .on_mouse_down_out({
                                        let shell = shell.clone();
                                        move |_event, _window, cx| {
                                            if let Some(shell) = shell.upgrade() {
                                                shell.update(cx, |shell, cx| {
                                                    close(shell);
                                                    cx.notify();
                                                });
                                            }
                                        }
                                    })
                                    .children(items.into_iter().map({
                                        // `pick` 会被每个菜单项闭包各自调用，放进
                                        // Rc 让 FnMut 的 map 闭包可以克隆它。
                                        let shell = shell.clone();
                                        let pick = std::rc::Rc::new(pick);
                                        move |(value, item_label)| {
                                            let selected = checked == value;
                                            let shell = shell.clone();
                                            let pick = pick.clone();
                                            let value = value.clone();
                                            let item_label = item_label.clone();
                                            div()
                                                .id(value.clone())
                                                .h(px(30.0))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_2()
                                                .px_2()
                                                .rounded(px(6.0))
                                                .when(selected, |this| {
                                                    this.bg(accent).text_color(accent_foreground)
                                                })
                                                .on_click(move |_event, _window, cx| {
                                                    if let Some(shell) = shell.upgrade() {
                                                        shell.update(cx, |shell, cx| {
                                                            pick(shell, value.clone());
                                                            cx.notify();
                                                        });
                                                    }
                                                })
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .text_size(sp(12.0))
                                                        .child(item_label),
                                                )
                                                .when(selected, |this| {
                                                    this.child(Icon::new(IconName::Check).xsmall())
                                                })
                                                .into_any_element()
                                        }
                                    })),
                            ),
                    )
                    .with_priority(gpui_kit::base::POPUP_PRIORITY),
                )
            })
    }

    /// 表单里的一行：标签 + 输入框。
    fn form_field(
        &self,
        cx: &Context<Self>,
        label: &str,
        input: &Entity<InputState>,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(sp(CAPTION_SIZE))
                    .text_color(cx.theme().muted_foreground)
                    .child(label.to_string()),
            )
            .child(Input::new(input).w_full())
    }

    /// 与 [`Self::form_field`] 同构，但输入框只有下边框：提问面板里的手动
    /// 输入统一成这个样式（输入框自身的边框去掉，外框只保留下边框）。
    fn form_field_underline(
        &self,
        cx: &Context<Self>,
        label: &str,
        input: &Entity<InputState>,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(sp(CAPTION_SIZE))
                    .text_color(cx.theme().muted_foreground)
                    .child(label.to_string()),
            )
            .child(
                div()
                    .w_full()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(Input::new(input).bordered(false)),
            )
    }

    /// 提问面板里「周期」题的结构化选择器：类型下拉 + 各自参数，与定时任务
    /// 编辑表单的周期区同构。选择结果在提交时由 `RulePickerState::rule_text`
    /// 拼成规范表达式回填给 `schedule_create` 工具。
    pub(crate) fn render_question_rule_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let accent = theme.tokens.accent;
        let accent_foreground = theme.accent_foreground;
        let muted_foreground = theme.muted_foreground;
        let Some(panel) = self.ui.question.as_ref() else {
            return div().into_any_element();
        };
        let Some(rule) = panel.rule.as_ref() else {
            return div().into_any_element();
        };
        let rule_items: Vec<(String, String)> = ScheduleRuleKind::ALL
            .iter()
            .map(|kind| (kind.as_stored().to_string(), kind.label().to_string()))
            .collect();
        // 星期：0=周日，同 crontab。多选 pill 组按周一起始排列。
        let weekday_labels = weekday_labels();
        let shell = cx.entity().downgrade();

        // 周期类型对应的参数行。
        let param_field: AnyElement = match rule.kind {
            ScheduleRuleKind::Daily | ScheduleRuleKind::Weekly => div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(sp(CAPTION_SIZE))
                        .text_color(muted_foreground)
                        .child(qcode_i18n::tr("gui.schedule.form.field.time")),
                )
                .child(TimeField::new(&rule.time).w_full())
                .into_any_element(),
            ScheduleRuleKind::Monthly => {
                let day = rule.monthly_day.clone();
                let time = rule.time.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.form_field_underline(
                        cx,
                        &qcode_i18n::tr("gui.schedule.form.field.monthly_day"),
                        &day,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(sp(CAPTION_SIZE))
                                    .text_color(muted_foreground)
                                    .child(qcode_i18n::tr("gui.schedule.form.field.time")),
                            )
                            .child(TimeField::new(&time).w_full()),
                    )
                    .into_any_element()
            }
            ScheduleRuleKind::Interval => self
                .form_field_underline(
                    cx,
                    &qcode_i18n::tr("gui.schedule.form.field.interval_secs"),
                    &rule.interval_secs,
                )
                .into_any_element(),
            ScheduleRuleKind::Once => {
                let picker = rule.once_picker.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(sp(CAPTION_SIZE))
                            .text_color(muted_foreground)
                            .child(qcode_i18n::tr("gui.schedule.form.field.once_at")),
                    )
                    .child(DatePicker::new(&picker).w_full())
                    .into_any_element()
            }
            ScheduleRuleKind::Cron => self
                .form_field_underline(
                    cx,
                    &qcode_i18n::tr("gui.schedule.form.field.cron"),
                    &rule.cron_expr,
                )
                .into_any_element(),
        };

        // 只有「每周」才出现的星期多选（pill 组）。
        let weekday_pills = (rule.kind == ScheduleRuleKind::Weekly).then(|| {
            let weekdays = rule.weekdays.clone();
            let shell = shell.clone();
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(sp(CAPTION_SIZE))
                        .text_color(muted_foreground)
                        .child(qcode_i18n::tr("gui.schedule.form.field.weekdays")),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_1()
                        .children(
                            // 显示顺序：周一..周日（1..7，0=周日）。
                            [1u8, 2, 3, 4, 5, 6, 0].into_iter().map({
                                let shell = shell.clone();
                                let weekdays = weekdays.clone();
                                move |day| {
                                    let selected = weekdays.contains(&day);
                                    let shell = shell.clone();
                                    div()
                                        .id(format!("question-rule-weekday-{day}"))
                                        .flex_1()
                                        .h(px(30.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(6.0))
                                        .text_size(sp(12.0))
                                        .when(selected, |this| {
                                            this.bg(accent).text_color(accent_foreground)
                                        })
                                        .on_click(move |_event, _window, cx| {
                                            if let Some(shell) = shell.upgrade() {
                                                shell.update(cx, |shell, cx| {
                                                    if let Some(panel) = shell.ui.question.as_mut()
                                                        && let Some(rule) = panel.rule.as_mut()
                                                    {
                                                        if rule.weekdays.contains(&day) {
                                                            rule.weekdays.retain(|d| d != &day);
                                                        } else {
                                                            rule.weekdays.push(day);
                                                        }
                                                    }
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .child(weekday_labels[day as usize].clone())
                                        .into_any_element()
                                }
                            }),
                        )
                        .into_any_element(),
                )
                .into_any_element()
        });

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.form_select(
                cx,
                &qcode_i18n::tr("gui.schedule.form.field.rule"),
                "question-rule-kind",
                rule.kind.label().to_string(),
                rule.rule_menu_open,
                rule_items,
                rule.kind.as_stored().to_string(),
                |shell| {
                    if let Some(panel) = shell.ui.question.as_mut()
                        && let Some(rule) = panel.rule.as_mut()
                    {
                        rule.rule_menu_open = !rule.rule_menu_open;
                    }
                },
                |shell| {
                    if let Some(panel) = shell.ui.question.as_mut()
                        && let Some(rule) = panel.rule.as_mut()
                    {
                        rule.rule_menu_open = false;
                    }
                },
                |shell, value| {
                    if let Some(panel) = shell.ui.question.as_mut()
                        && let Some(rule) = panel.rule.as_mut()
                    {
                        rule.kind = ScheduleRuleKind::from_stored(&value);
                        rule.rule_menu_open = false;
                    }
                },
            ))
            .when_some(weekday_pills, |this, field| this.child(field))
            .child(param_field)
            .into_any_element()
    }

    /// 定时任务表单的工作目录行：显示当前值（或「未指定」）+「选择目录」按钮，
    /// 点击弹出系统目录选择对话框（`pick_directory`）；已选时多一个「清除」。
    fn workdir_field(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let popover = theme.popover;
        let border = theme.border;
        let muted_foreground = theme.muted_foreground;
        let shell = cx.entity().downgrade();
        let Some(state) = self.schedule_form.as_ref() else {
            return div();
        };
        let cwd = state.cwd.clone();
        let cwd_label = cwd
            .clone()
            .unwrap_or_else(|| qcode_i18n::tr("gui.schedule.form.workdir_unset").into_owned());
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(sp(CAPTION_SIZE))
                    .text_color(muted_foreground)
                    .child(qcode_i18n::tr("gui.schedule.form.field.workdir")),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .h(px(30.0))
                            .flex()
                            .items_center()
                            .px_2()
                            .rounded(px(6.0))
                            .bg(popover)
                            .border_1()
                            .border_color(border)
                            .text_size(sp(12.0))
                            .child(cwd_label),
                    )
                    .child(
                        Button::new("schedule-choose-cwd")
                            .label(qcode_i18n::tr("gui.schedule.button.choose_directory"))
                            .on_click({
                                let shell = shell.clone();
                                move |_event, _window, cx| {
                                    #[cfg(not(target_os = "windows"))]
                                    match crate::platform::pick_directory() {
                                        Ok(Some(path)) => {
                                            if let Some(shell) = shell.upgrade() {
                                                shell.update(cx, |shell, cx| {
                                                    if let Some(form) = shell.schedule_form.as_mut()
                                                    {
                                                        form.cwd = Some(path.display().to_string());
                                                    }
                                                    cx.notify();
                                                });
                                            }
                                        }
                                        // 用户在对话框里取消了：什么都不改。
                                        Ok(None) => {}
                                        Err(error) => {
                                            if let Some(shell) = shell.upgrade() {
                                                shell.update(cx, |shell, cx| {
                                                    shell.ui.app.push_notice(error);
                                                    cx.notify();
                                                });
                                            }
                                        }
                                    }
                                    // Windows：GPUI 后台线程对话框，异步回传。
                                    #[cfg(target_os = "windows")]
                                    {
                                        let options = gpui_kit::PathPromptOptions {
                                            files: false,
                                            directories: true,
                                            multiple: false,
                                            prompt: None,
                                        };
                                        let picked_rx = cx.prompt_for_paths(options);
                                        let shell_for_spawn = shell.clone();
                                        cx.spawn(async move |cx| {
                                            let picked = match picked_rx.await {
                                                Ok(Ok(Some(mut paths))) => paths.drain(..).next(),
                                                _ => None,
                                            };
                                            let Some(path) = picked else {
                                                return;
                                            };
                                            if let Some(shell) = shell_for_spawn.upgrade() {
                                                shell.update(cx, |shell, cx| {
                                                    if let Some(form) = shell.schedule_form.as_mut()
                                                    {
                                                        form.cwd = Some(path.display().to_string());
                                                    }
                                                    cx.notify();
                                                });
                                            }
                                        })
                                        .detach();
                                    }
                                }
                            }),
                    )
                    .when(cwd.is_some(), |this| {
                        this.child(
                            Button::new("schedule-clear-cwd")
                                .label(qcode_i18n::tr("gui.schedule.button.clear"))
                                .on_click({
                                    let shell = shell.clone();
                                    move |_event, _window, cx| {
                                        if let Some(shell) = shell.upgrade() {
                                            shell.update(cx, |shell, cx| {
                                                if let Some(form) = shell.schedule_form.as_mut() {
                                                    form.cwd = None;
                                                }
                                                cx.notify();
                                            });
                                        }
                                    }
                                }),
                        )
                    }),
            )
    }
    pub(crate) fn render_delete_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((task_id, label, path)) = self.pending_root_delete.clone() else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .w(px(420.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(px(10.0))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .p_4()
                    .text_color(theme.popover_foreground)
                    .child(qcode_i18n::trp(
                        "gui.schedule.dialog.remove_root.title",
                        &[&label],
                    ))
                    .child(
                        div()
                            .text_size(sp(SECONDARY_SIZE))
                            .text_color(theme.muted_foreground)
                            .child(qcode_i18n::trp(
                                "gui.schedule.dialog.remove_root.body",
                                &[&path],
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("cancel-remove-root")
                                    .label(qcode_i18n::tr("gui.schedule.button.cancel"))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.pending_root_delete = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("confirm-remove-root")
                                    .label(qcode_i18n::tr("gui.schedule.button.remove"))
                                    .danger()
                                    .on_click(cx.listener(move |this, _, _window, cx| {
                                        this.pending_root_delete = None;
                                        this.remove_task_root_now(&task_id, &label, cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// 退出确认：只在任务运行中或等待审批时出现。
    pub(crate) fn render_quit_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.pending_quit {
            return div().into_any_element();
        }
        let theme = cx.theme();
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .w(px(440.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(px(10.0))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .p_4()
                    .text_color(theme.popover_foreground)
                    .child(qcode_i18n::tr("gui.schedule.dialog.quit.title"))
                    .child(
                        div()
                            .text_size(sp(SECONDARY_SIZE))
                            .text_color(theme.muted_foreground)
                            .child(qcode_i18n::tr("gui.schedule.dialog.quit.body")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("cancel-quit")
                                    .label(qcode_i18n::tr("gui.schedule.button.cancel"))
                                    .on_click(
                                        cx.listener(|this, _, _window, cx| this.cancel_quit(cx)),
                                    ),
                            )
                            .child(
                                Button::new("confirm-quit")
                                    .label(qcode_i18n::tr("gui.schedule.button.quit"))
                                    .danger()
                                    .on_click(
                                        cx.listener(|this, _, _window, cx| this.confirm_quit(cx)),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Shell {
    /// 终端数量达到上限时的提示弹窗。
    pub(crate) fn render_terminal_limit_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(message) = self.terminal_limit_dialog.clone() else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.terminal_limit_dialog = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(px(420.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(px(10.0))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .p_4()
                    .text_color(theme.popover_foreground)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _event, _window, cx| {
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_size(sp(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(qcode_i18n::tr("gui.terminal.limit.title")),
                    )
                    .child(
                        div()
                            .text_size(sp(SECONDARY_SIZE))
                            .text_color(theme.muted_foreground)
                            .child(message),
                    )
                    .child(
                        div().flex().flex_row().justify_end().child(
                            Button::new("terminal-limit-ok")
                                .label(qcode_i18n::tr("gui.main.close"))
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    this.terminal_limit_dialog = None;
                                    cx.notify();
                                })),
                        ),
                    ),
            )
            .into_any_element()
    }

    /// A paste that would run more than one command asks first (ADR-0062 §5).
    pub(crate) fn render_terminal_paste_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((_, lines)) = self.pending_terminal_paste.clone() else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .w(px(420.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(px(10.0))
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .p_4()
                    .text_color(theme.popover_foreground)
                    .child(qcode_i18n::trp(
                        "gui.schedule.dialog.paste.title",
                        &[lines.to_string()],
                    ))
                    .child(
                        div()
                            .text_size(sp(SECONDARY_SIZE))
                            .text_color(theme.muted_foreground)
                            .child(qcode_i18n::tr("gui.schedule.dialog.paste.body")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("terminal-paste-cancel")
                                    .label(qcode_i18n::tr("gui.schedule.button.cancel"))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.pending_terminal_paste = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("terminal-paste-ok")
                                    .label(qcode_i18n::tr("gui.schedule.button.paste"))
                                    .primary()
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.confirm_terminal_paste(cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}

/// 七天的短名。**函数而不是 const**：`tr` 是运行期查表，`const` 里调不了。
fn weekday_labels() -> [std::borrow::Cow<'static, str>; 7] {
    [
        qcode_i18n::tr("gui.schedule.weekday.sun"),
        qcode_i18n::tr("gui.schedule.weekday.mon"),
        qcode_i18n::tr("gui.schedule.weekday.tue"),
        qcode_i18n::tr("gui.schedule.weekday.wed"),
        qcode_i18n::tr("gui.schedule.weekday.thu"),
        qcode_i18n::tr("gui.schedule.weekday.fri"),
        qcode_i18n::tr("gui.schedule.weekday.sat"),
    ]
}

/// 全局搜索弹窗里的提示文案行（空查询引导 / 无结果）。
fn search_hint(text: String, cx: &mut Context<Shell>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    div()
        .text_size(sp(SECONDARY_SIZE))
        .text_color(muted)
        .child(text)
        .into_any_element()
}

/// 关于弹窗的一行「键：值」（键固定宽，值占满剩余宽度并允许长串断行）。
fn about_value_row(cx: &mut Context<Shell>, label: String, value: &str) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    div()
        .flex()
        .flex_row()
        .items_baseline()
        .gap_2()
        .text_size(sp(SECONDARY_SIZE))
        .child(div().w(px(96.0)).text_color(muted).child(label))
        .child(div().flex_1().min_w(px(0.0)).child(value.to_string()))
        .into_any_element()
}

/// 全局搜索弹窗的区段小标题（会话 / 定时任务）。
fn search_section_header(text: String, cx: &mut Context<Shell>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    div()
        .pt_1()
        .text_size(sp(CAPTION_SIZE))
        .text_color(muted)
        .child(text)
        .into_any_element()
}

/// 全局搜索弹窗的一行结果：点击后调用 `on_click` 完成定位与关窗。
fn search_result_row(
    id_prefix: &'static str,
    id: &str,
    title: &str,
    cx: &mut Context<Shell>,
    on_click: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> AnyElement {
    let sidebar_accent = cx.theme().sidebar_accent;
    div()
        .id(format!("{id_prefix}-{id}"))
        .h(px(30.0))
        .px_2()
        .rounded(px(6.0))
        .flex()
        .items_center()
        .text_size(sp(SECONDARY_SIZE))
        .overflow_hidden()
        .whitespace_nowrap()
        .hover(move |style| style.bg(sidebar_accent.opacity(0.55)))
        .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
        .child(title.to_string())
        .into_any_element()
}
