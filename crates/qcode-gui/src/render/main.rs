use super::*;
use gpui_kit::base::actions::{Confirm, SelectDown, SelectUp};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::popover::{Popover, PopoverState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::v_flex;

use crate::questions::QuestionInputState;

/// 按搜索词过滤模型分组：仅匹配模型名（大小写不敏感子串匹配），过滤后
/// 为空的 Provider 组整组剔除；搜索词为空时返回全量分组。
fn filter_model_groups(
    groups: &[(String, String, Vec<String>)],
    query: &str,
) -> Vec<(String, String, Vec<String>)> {
    let q = query.trim().to_lowercase();
    groups
        .iter()
        .map(|(route, label, models)| {
            (
                route.clone(),
                label.clone(),
                models
                    .iter()
                    .filter(|model| model.to_lowercase().contains(&q))
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        })
        .filter(|(_, _, models)| q.is_empty() || !models.is_empty())
        .collect()
}

/// 键盘可导航的扁平模型行（route, model）：按分组顺序展开；若内核当前
/// provider 不在配置里（恢复的会话 / 命令行传入），追加兜底组模型作为
/// 最后一行，保证键盘能选中它。
fn flat_model_rows(
    groups: &[(String, String, Vec<String>)],
    query: &str,
    current: &(String, String),
) -> Vec<(String, String)> {
    let filtered = filter_model_groups(groups, query);
    let mut flat: Vec<(String, String)> = filtered
        .iter()
        .flat_map(|(route, _, models)| models.iter().map(move |m| (route.clone(), m.clone())))
        .collect();
    if !groups.iter().any(|(route, _, _)| route == &current.0) {
        flat.push((current.0.clone(), current.1.clone()));
    }
    flat
}

impl Shell {
    /// Provider/Model 选择弹层：顶部搜索框实时过滤模型（仅匹配模型名，
    /// 大小写不敏感），列表最多显示 10 行、超出出现纵向滚动条，保留
    /// ↑↓ 移动高亮 / Enter 选中 / Esc 关闭的键盘操作。
    /// 弹层从输入框发送按钮左侧（窗口底部）向上展开：`Anchor::BottomLeft`
    /// 让弹层从触发器上方展开，避免超出窗口。
    fn render_model_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let provider = self.ui.app.status.provider.clone();
        let model = self.ui.app.status.model.clone();
        let shell = cx.entity().downgrade();
        let search_input = self.model_search_input.clone();
        let search_focus = search_input.read(cx).focus_handle(cx);
        // 渲染快照：搜索输入 → Change → 整棵树重渲染，闭包重建拿到新值。
        let query = self.model_search_query.clone();
        let index = self.model_search_index;
        // 分组来自 `model_groups` 缓存（弹层打开时由 `on_open_change`
        // 重新计算），渲染路径不读配置、不做端点探测。
        let groups = self.model_groups.clone();
        let current = (provider.clone(), model.clone());

        // 弹层 id 与 trigger Button 的 "model-menu" 区分开，避免 GPUI
        // element state（keyed state / 按钮状态）串用。
        // 按钮显示 provider 的**显示名**（中文），而 `current` / 切换仍用 route：
        // 显示名与 route 是两回事，混用正是「列表中文、按钮英文」的来源。
        let provider_label = qcode_kernel::config::provider_display_label(&provider);
        // 触发按钮按当前 Provider 的安全级别着色（级别是内生字段，见
        // `config::security_level`）：安全 = 浅绿、较安全 = 浅黄、国外 = 浅粉。
        // `ButtonCustomVariant::color` 常态按 20% 透明度渲染（light 主题下
        // 恰好呈浅色调），hover/active 全不透明度加深一档；深色文字在三种
        // 浅色底上都可读。
        let security = qcode_kernel::config::security_level(&provider);
        let (security_tint, security_tint_hover, security_tint_active) = match security {
            qcode_kernel::config::SecurityLevel::Safest => {
                (rgb(0x22C55E), rgb(0xBBF7D0), rgb(0x86EFAC))
            }
            qcode_kernel::config::SecurityLevel::Safe => {
                (rgb(0xEAB308), rgb(0xFDE68A), rgb(0xFCD34D))
            }
            qcode_kernel::config::SecurityLevel::Unsafe => {
                (rgb(0xEC4899), rgb(0xF9A8D4), rgb(0xF472B6))
            }
        };
        Popover::new("model-menu-popover")
            .anchor(Anchor::BottomLeft)
            .appearance(true)
            .overlay_closable(true)
            .trigger(
                Button::new("model-menu")
                    .label(format!("{provider_label} / {model}"))
                    .dropdown_caret(true)
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .color(security_tint.into())
                            .hover(security_tint_hover.into())
                            .active(security_tint_active.into())
                            .foreground(rgb(0x374151).into()),
                    ),
            )
            .track_focus(&search_focus)
            .on_open_change({
                let shell = cx.entity().downgrade();
                let search_input = self.model_search_input.clone();
                move |open, window, cx| {
                    // 重新打开菜单：清空搜索词与键盘高亮，并重算分组缓存
                    // （此刻才读配置 / 探测无密钥端点，离开每帧渲染路径）。
                    if *open {
                        search_input.update(cx, |state, cx| {
                            state.set_value("", window, cx);
                        });
                        if let Some(shell) = shell.upgrade() {
                            shell.update(cx, |shell, cx| {
                                shell.model_search_query.clear();
                                shell.model_search_index = 0;
                                shell.refresh_model_groups();
                                cx.notify();
                            });
                        }
                    }
                }
            })
            .content(move |_state, _window, cx| {
                let filtered = filter_model_groups(&groups, &query);
                let flat_len = filtered
                    .iter()
                    .map(|(_, _, models)| models.len())
                    .sum::<usize>();
                // 键盘高亮只落在配置内的模型行上；兜底组的行高亮单独按
                // `index == flat_len` 判断（见下方兜底组渲染）。
                let selected = (index < flat_len).then_some(index);
                let state_entity = cx.entity().downgrade();

                // 组标题行（灰色小字、不可点击）+ 模型行（可点击、高亮）。
                let mut rows = Vec::new();
                let mut flat_ix = 0usize;
                for (route, label, models) in &filtered {
                    rows.push(
                        div()
                            .h(px(26.))
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .items_center()
                            .px_2()
                            .child(label.clone())
                            .into_any_element(),
                    );
                    for model in models {
                        let ix = flat_ix;
                        flat_ix += 1;
                        let p = route.clone();
                        let m = model.clone();
                        let checked = current.0 == p && current.1 == m;
                        let highlighted = selected == Some(ix);
                        rows.push(
                            div()
                                .id(ix)
                                .h(px(26.))
                                .flex()
                                .flex_row()
                                .items_center()
                                .px_2()
                                .rounded(cx.theme().radius)
                                .gap_2()
                                .when(highlighted, |this| {
                                    this.bg(cx.theme().tokens.accent)
                                        .text_color(cx.theme().accent_foreground)
                                })
                                .on_hover({
                                    let shell = shell.clone();
                                    move |hovered, _window, cx| {
                                        // 鼠标悬停与键盘高亮共用同一个下标。
                                        if *hovered && let Some(shell) = shell.upgrade() {
                                            shell.update(cx, |shell, cx| {
                                                shell.model_search_index = ix;
                                                cx.notify();
                                            });
                                        }
                                    }
                                })
                                .on_click({
                                    let p = p.clone();
                                    let m = m.clone();
                                    let shell = shell.clone();
                                    let state_entity = state_entity.clone();
                                    move |_event, window, cx| {
                                        if let Some(shell) = shell.upgrade() {
                                            shell.update(cx, |shell, cx| {
                                                shell.switch_model(p.clone(), m.clone(), cx);
                                            });
                                        }
                                        if let Some(state) = state_entity.upgrade() {
                                            state.update(cx, |state, cx| {
                                                state.dismiss(window, cx);
                                            });
                                        }
                                    }
                                })
                                .child(div().flex_1().text_size(sp(13.0)).child(model.clone()))
                                .when(checked, |this| {
                                    this.child(
                                        Icon::new(IconName::Check)
                                            .xsmall()
                                            .text_color(cx.theme().accent_foreground),
                                    )
                                })
                                .into_any_element(),
                        );
                    }
                }
                // The kernel's provider may not be in the config (resumed
                // session or a model passed on the command line): keep it
                // reachable as its own group.
                if !groups.iter().any(|(route, _, _)| route == &current.0) {
                    rows.push(
                        div()
                            .h(px(26.))
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .items_center()
                            .px_2()
                            .child(qcode_kernel::config::provider_display_label(&current.0))
                            .into_any_element(),
                    );
                    let p = current.0.clone();
                    let m = current.1.clone();
                    rows.push(
                        div()
                            .id(flat_len)
                            .h(px(26.))
                            .flex()
                            .flex_row()
                            .items_center()
                            .px_2()
                            .rounded(cx.theme().radius)
                            .gap_2()
                            .when(index == flat_len, |this| {
                                this.bg(cx.theme().tokens.accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .on_click({
                                let p = p.clone();
                                let m = m.clone();
                                let shell = shell.clone();
                                let state_entity = state_entity.clone();
                                move |_event, window, cx| {
                                    if let Some(shell) = shell.upgrade() {
                                        shell.update(cx, |shell, cx| {
                                            shell.switch_model(p.clone(), m.clone(), cx);
                                        });
                                    }
                                    if let Some(state) = state_entity.upgrade() {
                                        state.update(cx, |state, cx| {
                                            state.dismiss(window, cx);
                                        });
                                    }
                                }
                            })
                            .child(div().flex_1().text_size(sp(15.0)).child(m.clone()))
                            .child(
                                Icon::new(IconName::Check)
                                    .xsmall()
                                    .text_color(cx.theme().accent_foreground),
                            )
                            .into_any_element(),
                    );
                }

                // 目录里没有的模型（新版本、网关别名）只能靠手输。搜索框里打字
                // 找不到任何条目时，这一行让用户直接用打进去的名字开跑，而不是
                // 以为「这个模型不能用」。它落在当前 provider 上——切换 provider
                // 是上面那几行的职责。
                let typed = query.trim().to_string();
                if !typed.is_empty() {
                    let already_listed = filtered
                        .iter()
                        .any(|(_, _, models)| models.iter().any(|model| model == &typed));
                    if !already_listed {
                        let p = current.0.clone();
                        let m = typed.clone();
                        let shell = shell.clone();
                        let state_entity = state_entity.clone();
                        rows.push(
                            div()
                                .id("model-menu-use-typed")
                                .h(px(26.))
                                .flex()
                                .flex_row()
                                .items_center()
                                .px_2()
                                .rounded(cx.theme().radius)
                                .gap_2()
                                .cursor_pointer()
                                .child(div().flex_1().text_size(sp(13.0)).child(qcode_i18n::trp(
                                    "gui.main.use_model",
                                    &[typed.as_str(), p.as_str()],
                                )))
                                .on_click(move |_event, window, cx| {
                                    if let Some(shell) = shell.upgrade() {
                                        shell.update(cx, |shell, cx| {
                                            shell.switch_model(p.clone(), m.clone(), cx);
                                        });
                                    }
                                    if let Some(state) = state_entity.upgrade() {
                                        state.update(cx, |state, cx| state.dismiss(window, cx));
                                    }
                                })
                                .into_any_element(),
                        );
                    }
                }

                let search_input = search_input.clone();
                v_flex()
                    .id("model-menu-content")
                    .key_context("ModelMenu")
                    // 键盘：↑↓ 移动高亮（跳过 Provider 标题行，标题行不在
                    // 扁平模型列表里）；Enter 选中当前高亮；Esc 由底层
                    // Popover 的 CONTENT_CONTEXT Cancel 处理并关闭。
                    .on_action(cx.listener({
                        let shell = shell.clone();
                        let current = current.clone();
                        move |_state: &mut PopoverState,
                              _event: &SelectUp,
                              _window: &mut Window,
                              cx: &mut Context<PopoverState>| {
                            if let Some(shell) = shell.upgrade() {
                                shell.update(cx, |shell, cx| {
                                    let groups = shell.model_groups.clone();
                                    let n = flat_model_rows(
                                        &groups,
                                        &shell.model_search_query,
                                        &current,
                                    )
                                    .len();
                                    if n > 0 {
                                        shell.model_search_index = if shell.model_search_index == 0
                                        {
                                            n - 1
                                        } else {
                                            shell.model_search_index - 1
                                        };
                                        cx.notify();
                                    }
                                });
                            }
                        }
                    }))
                    .on_action(cx.listener({
                        let shell = shell.clone();
                        let current = current.clone();
                        move |_state: &mut PopoverState,
                              _event: &SelectDown,
                              _window: &mut Window,
                              cx: &mut Context<PopoverState>| {
                            if let Some(shell) = shell.upgrade() {
                                shell.update(cx, |shell, cx| {
                                    let groups = shell.model_groups.clone();
                                    let n = flat_model_rows(
                                        &groups,
                                        &shell.model_search_query,
                                        &current,
                                    )
                                    .len();
                                    if n > 0 {
                                        shell.model_search_index =
                                            (shell.model_search_index + 1) % n;
                                        cx.notify();
                                    }
                                });
                            }
                        }
                    }))
                    .on_action(cx.listener({
                        let shell = shell.clone();
                        let current = current.clone();
                        move |state: &mut PopoverState,
                              _event: &Confirm,
                              window: &mut Window,
                              cx: &mut Context<PopoverState>| {
                            cx.stop_propagation();
                            if let Some(shell) = shell.upgrade() {
                                shell.update(cx, |shell, cx| {
                                    let groups = shell.model_groups.clone();
                                    let flat = flat_model_rows(
                                        &groups,
                                        &shell.model_search_query,
                                        &current,
                                    );
                                    if let Some((p, m)) = flat.get(shell.model_search_index) {
                                        shell.switch_model(p.clone(), m.clone(), cx);
                                    } else {
                                        // 列表为空（目录里没有这个模型）时 Enter 直接
                                        // 用它打进去的名字，与下面那一行「使用「x」」
                                        // 同义：手输的模型不该只能点鼠标。
                                        let typed = shell.model_search_query.trim().to_string();
                                        let provider = shell.ui.app.status.provider.clone();
                                        if !typed.is_empty() {
                                            shell.switch_model(provider, typed, cx);
                                        }
                                    }
                                });
                                state.dismiss(window, cx);
                            }
                        }
                    }))
                    .child(
                        Input::new(&search_input)
                            .w(px(240.))
                            .h(px(28.))
                            .focus_bordered(true),
                    )
                    .child(
                        // 列表区域：最多 10 行（26px × 10），超出后纵向滚动。
                        v_flex()
                            .w_full()
                            .mt_1()
                            .gap_y_0p5()
                            .max_h(px(260.))
                            .overflow_y_scrollbar()
                            .children(rows),
                    )
            })
            .into_any_element()
    }

    /// The task's permission preset: 仅可读取 / 工作区可写 / 自动审批 / 完全访问.
    /// 切换对整任务生效；完全访问拆掉围栏，所以走确认框而不是直接生效。
    /// 按钮位于输入框「选择文件」右侧（窗口底部），弹层向上弹出：
    /// `Anchor::BottomLeft` 让菜单从触发器上方展开。任务没有目录时按钮隐藏，
    /// 不渲染空状态。
    fn render_sandbox_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        // 无活动任务或任务没有目录时隐藏按钮。
        let Some(task_id) = self.active.clone() else {
            return div().into_any_element();
        };
        let roots = self.task_roots_for_edit(&task_id);
        if roots.is_empty() {
            return div().into_any_element();
        }
        use qcode_core::task::AccessPreset;
        // 预设是权威：不再靠 `all_ro` 与 `approval_mode` 推导，四态互斥由它保证。
        let current = self.task_preset(&task_id);
        let current_ro = current == AccessPreset::ReadOnly;
        let current_rw = current == AccessPreset::WorkspaceWrite;
        let current_auto = current == AccessPreset::AutoJudge;
        let current_full = current == AccessPreset::FullAccess;
        let label = match current {
            AccessPreset::ReadOnly => qcode_i18n::tr("gui.main.sandbox_read_only"),
            AccessPreset::WorkspaceWrite => qcode_i18n::tr("gui.main.sandbox_write"),
            AccessPreset::AutoJudge => qcode_i18n::tr("gui.main.sandbox_auto_judge"),
            AccessPreset::FullAccess => qcode_i18n::tr("gui.main.sandbox_full_access"),
        };
        let icon = match current {
            // 黑线条机器人：表示由 AI 审核。
            AccessPreset::AutoJudge => IconName::Bot,
            // 盾牌断开：围栏已拆掉。
            AccessPreset::FullAccess => IconName::ShieldOff,
            AccessPreset::ReadOnly | AccessPreset::WorkspaceWrite => IconName::Shield,
        };
        let shell = cx.entity().downgrade();
        // 两行菜单项：图标由菜单在左侧渲染，这里排名称+说明，并在最右端
        // 固定预留对钩位（未选中也占位），保证切换选项时列表宽度不变。
        let item_content = |checked: bool, title: String, desc: String| -> AnyElement {
            div()
                .flex()
                .flex_row()
                .flex_1()
                .items_center()
                .py_1()
                .gap_x_2()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap_0p5()
                        .child(
                            div()
                                .text_size(sp(13.0))
                                .text_color(rgb(0x000000))
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(sp(12.0))
                                .text_color(rgb(0x666666))
                                .child(desc),
                        ),
                )
                .child(
                    div()
                        .w(px(18.0))
                        .flex()
                        .justify_end()
                        .when(checked, |this| {
                            this.child(
                                Icon::new(IconName::Check)
                                    .xsmall()
                                    .text_color(rgb(0x000000)),
                            )
                        }),
                )
                .into_any_element()
        };
        Button::new("sandbox-menu")
            .label(label)
            .icon(icon)
            .dropdown_caret(true)
            .tooltip(qcode_i18n::tr("gui.main.sandbox_menu_tip"))
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _window, _cx| {
                // 工作区可写排第一（默认预设），其后按「窄 → 宽」：
                // 工作区可写 / 仅可读取 / 自动审批 / 完全访问。
                menu.item({
                    let shell = shell.clone();
                    let task_id = task_id.clone();
                    PopupMenuItem::element(move |_window, _cx| {
                        item_content(
                            current_rw,
                            qcode_i18n::tr("gui.main.sandbox_write").into_owned(),
                            qcode_i18n::tr("gui.main.sandbox_write_desc").into_owned(),
                        )
                    })
                    .icon(Icon::new(IconName::Folder).with_size(gpui_kit::component::Size::Medium))
                    .on_click(move |_, _, cx| {
                        if let Some(shell) = shell.upgrade() {
                            shell.update(cx, |shell, cx| {
                                shell.set_task_preset(
                                    &task_id,
                                    qcode_core::task::AccessPreset::WorkspaceWrite,
                                    cx,
                                );
                            });
                        }
                    })
                })
                .item({
                    let shell = shell.clone();
                    let task_id = task_id.clone();
                    PopupMenuItem::element(move |_window, _cx| {
                        item_content(
                            current_ro,
                            qcode_i18n::tr("gui.main.sandbox_read_only").into_owned(),
                            qcode_i18n::tr("gui.main.sandbox_read_only_desc").into_owned(),
                        )
                    })
                    .icon(Icon::new(IconName::Lock).with_size(gpui_kit::component::Size::Medium))
                    .on_click(move |_, _, cx| {
                        if let Some(shell) = shell.upgrade() {
                            shell.update(cx, |shell, cx| {
                                shell.set_task_preset(
                                    &task_id,
                                    qcode_core::task::AccessPreset::ReadOnly,
                                    cx,
                                );
                            });
                        }
                    })
                })
                .item({
                    let shell = shell.clone();
                    let task_id = task_id.clone();
                    PopupMenuItem::element(move |_window, _cx| {
                        item_content(
                            current_auto,
                            qcode_i18n::tr("gui.main.sandbox_auto_judge").into_owned(),
                            qcode_i18n::tr("gui.main.sandbox_auto_judge_desc").into_owned(),
                        )
                    })
                    .icon(Icon::new(IconName::Bot).with_size(gpui_kit::component::Size::Medium))
                    .on_click(move |_, _, cx| {
                        if let Some(shell) = shell.upgrade() {
                            shell.update(cx, |shell, cx| {
                                shell.set_task_preset(
                                    &task_id,
                                    qcode_core::task::AccessPreset::AutoJudge,
                                    cx,
                                );
                            });
                        }
                    })
                })
                .item({
                    let shell = shell.clone();
                    let task_id = task_id.clone();
                    PopupMenuItem::element(move |_window, _cx| {
                        item_content(
                            current_full,
                            qcode_i18n::tr("gui.main.sandbox_full_access").into_owned(),
                            qcode_i18n::tr("gui.main.sandbox_full_access_desc").into_owned(),
                        )
                    })
                    .icon(
                        Icon::new(IconName::ShieldOff).with_size(gpui_kit::component::Size::Medium),
                    )
                    .on_click(move |_, _, cx| {
                        if let Some(shell) = shell.upgrade() {
                            shell.update(cx, |shell, cx| {
                                // 拆围栏必须确认一次：不直接生效，先开确认框。
                                shell.request_full_access(&task_id, cx);
                            });
                        }
                    })
                })
            })
            .into_any_element()
    }

    /// The pending queue dock above the composer: each queued message shows
    /// its preview plus steer / move / remove actions.
    /// Steer is only offered while a turn is running.
    pub(crate) fn render_queue_dock(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let border = theme.border;
        let running = self.ui.turn_in_flight;
        // 已推送的消息不再出现在 dock：推送即提交，问题已按已发送样式
        // 上屏在对话流里，无需撤回。dock 只管理还没推送的排队消息。
        let mut rows = Vec::with_capacity(self.ui.queue.len());
        for item in &self.ui.queue {
            let id = item.id.clone();
            let preview: String = item.text.replace('\n', " ").chars().take(48).collect();
            let mut row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(px(6.0))
                .bg(rgba(0x7f7f7f14))
                .child(
                    div()
                        .flex_1()
                        .text_size(sp(CAPTION_SIZE))
                        .text_color(theme.muted_foreground)
                        .child(preview),
                );
            if running {
                let steer_id = id.clone();
                row = row.child(
                    Button::new(format!("queue-steer-{steer_id}"))
                        .label(qcode_i18n::tr("gui.main.push"))
                        .on_click(cx.listener(move |this, _, _, _| {
                            this.backend.queue_op(steer_id.clone(), QueueOp::Steer);
                        })),
                );
            }
            let up_id = id.clone();
            row = row.child(
                Button::new(format!("queue-up-{up_id}"))
                    .label("↑")
                    .on_click(cx.listener(move |this, _, _, _| {
                        this.backend.queue_op(up_id.clone(), QueueOp::MoveUp);
                    })),
            );
            let down_id = id.clone();
            row = row.child(
                Button::new(format!("queue-down-{down_id}"))
                    .label("↓")
                    .on_click(cx.listener(move |this, _, _, _| {
                        this.backend.queue_op(down_id.clone(), QueueOp::MoveDown);
                    })),
            );
            let remove_id = id.clone();
            row = row.child(
                Button::new(format!("queue-remove-{remove_id}"))
                    .label("×")
                    .on_click(cx.listener(move |this, _, _, _| {
                        this.backend.queue_op(remove_id.clone(), QueueOp::Remove);
                    })),
            );
            rows.push(row.into_any_element());
        }
        div()
            .flex()
            .flex_col()
            .gap_1()
            .w_full()
            .rounded(px(10.0))
            .border_1()
            .border_color(border)
            .bg(rgba(0x7f7f7f0a))
            .px_2()
            .py_1()
            .children(rows)
            .into_any_element()
    }
    /// Thumbnails for the images waiting in the composer. Each one is already
    /// in the attachment store, so `img()` only needs the path.
    pub(crate) fn render_attachment_strip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let border = cx.theme().border;
        let mut strip = div().flex().flex_row().flex_wrap().items_start().gap_2();
        for (index, pending) in self.ui.attachments.iter().enumerate() {
            let remove_entity = entity.clone();
            let label = if pending.label.chars().count() > 10 {
                let head: String = pending.label.chars().take(9).collect();
                format!("{head}…")
            } else {
                pending.label.clone()
            };
            strip = strip.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .relative()
                            .w(px(64.0))
                            .h(px(64.0))
                            .rounded(px(8.0))
                            .overflow_hidden()
                            .border_1()
                            .border_color(border)
                            .child(
                                img(pending.preview.clone())
                                    .object_fit(ObjectFit::Cover)
                                    .w_full()
                                    .h_full(),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top(px(2.0))
                                    .right(px(2.0))
                                    .w(px(16.0))
                                    .h(px(16.0))
                                    .rounded(px(8.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .bg(rgba(0x000000a6))
                                    .text_size(sp(11.0))
                                    .text_color(rgb(0xffffff))
                                    .id(format!("attachment-remove-{index}"))
                                    .hover(|style| style.bg(rgba(0x000000cc)))
                                    .on_click(move |_, _, cx| {
                                        remove_entity.update(cx, |shell, cx| {
                                            shell.remove_attachment(index, cx);
                                        });
                                    })
                                    .child("×"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(sp(10.0))
                            .text_color(rgb(0x888888))
                            .child(label),
                    ),
            );
        }
        strip
    }

    /// 提问面板的手动输入区：只有下边框的输入框（默认一行，超长自动换行；
    /// 换行后仍只保留下边框）。自由文本题与「其他」题共用。工作目录类提问
    /// 在输入框上方放「选择目录」按钮。`state` 为空（输入框未创建）时不渲染。
    fn render_question_input(
        &self,
        cx: &mut Context<Self>,
        state: Option<&QuestionInputState>,
        pick_directory: bool,
    ) -> AnyElement {
        let Some(state) = state else {
            return div().into_any_element();
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_1()
            // 工作目录类提问：输入框上方放「选择目录」按钮，弹系统对话框。
            .when(pick_directory, |this| {
                this.child(
                    div().flex().flex_row().justify_start().child(
                        Button::new("question-pick-dir")
                            .label(qcode_i18n::tr("gui.main.question.pick_dir"))
                            .on_click(cx.listener(|this, _event, window, cx| {
                                this.question_pick_directory(window, cx);
                            })),
                    ),
                )
            })
            .child(
                div()
                    .w_full()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    // appearance(false)：去掉输入框自己的白底，否则悬浮时
                    // 外层「其他」单元的灰色会被它盖住。
                    .child(
                        Textarea::new(&state.input)
                            .bordered(false)
                            .appearance(false),
                    ),
            )
            .into_any_element()
    }

    /// 选项行前的标记：单选画圆点（●/○），多选画一个小方框（选中打勾，不
    /// 填色——对钩本身就够标识）。用固定尺寸的图形而不是字体字符——`☑`/`☐`
    /// 这类字符在字体回退时字形度量会把行高撑高（多选选中后行变高的根因），
    /// 画出来的方框既小又稳。
    pub(crate) fn render_question_marker(
        &self,
        multi_select: bool,
        selected: bool,
    ) -> impl IntoElement {
        let mark_color = rgb(0x9ca3af);
        if multi_select {
            div()
                .w(px(10.0))
                .h(px(10.0))
                .rounded(px(3.0))
                .border_1()
                .border_color(if selected { rgb(0x000000) } else { mark_color })
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_size(sp(10.0))
                        .line_height(sp(12.0))
                        .text_color(rgb(0x000000))
                        .child(if selected { "✓" } else { "" }),
                )
        } else {
            div()
                .w(px(18.0))
                .h(px(18.0))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_size(sp(14.0))
                        .line_height(sp(18.0))
                        .text_color(if selected { rgb(0x000000) } else { mark_color })
                        .child(if selected { "●" } else { "○" }),
                )
        }
    }

    /// 成本已达上限卡（max_cost_usd 暂停）的数值。忽略判定用
    /// `dismissed_cost_limit`（成本卡自己的字段，独立于轮数墙/长对话卡）。
    fn cost_limit_value(&self) -> Option<qcode_core::event::BudgetHint> {
        if self
            .active
            .as_ref()
            .is_some_and(|id| self.cost_limit_dismissed_tasks.contains(id))
        {
            return None;
        }
        let index = self.ui.app.paused_turn_index()?;
        if index + 1 != self.ui.app.turns.len() {
            return None;
        }
        let pause = self.ui.app.turns[index].pause.as_ref()?;
        match pause.limit {
            // 纯成本上限没有「轮」可数：`limit_line` 对 0 跳过轮数段。
            qcode_core::event::PauseLimit::Usd(max) => Some(qcode_core::event::BudgetHint {
                turns: pause.used.turns,
                max_turns: 0,
                cost_usd: pause.used.cost_usd,
                max_cost_usd: Some(max),
                window: pause.window,
            }),
            _ => None,
        }
    }

    /// 单条消息轮数墙卡（回合内跑超 max_turns 暂停）的数值。被忽略（卡片 A
    /// 的「忽略」按钮，持久化 `dismissed_turn_limit`；旧字段兼容）后不再提示。
    fn turn_limit_value(&self) -> Option<qcode_core::event::BudgetHint> {
        if self
            .active
            .as_ref()
            .is_some_and(|id| self.turn_limit_dismissed_tasks.contains(id))
        {
            return None;
        }
        let index = self.ui.app.paused_turn_index()?;
        if index + 1 != self.ui.app.turns.len() {
            return None;
        }
        let pause = self.ui.app.turns[index].pause.as_ref()?;
        match pause.limit {
            qcode_core::event::PauseLimit::Turns(max) => Some(qcode_core::event::BudgetHint {
                turns: pause.used.turns,
                max_turns: max,
                cost_usd: pause.used.cost_usd,
                max_cost_usd: None,
                window: pause.window,
            }),
            _ => None,
        }
    }

    /// 长对话超限卡（累计用户消息/轮数 ≥ max_turns，纯提醒不暂停）的数值。
    /// 被忽略（卡片 B 的「忽略」按钮，持久化 `dismissed_conversation_limit`；
    /// 旧字段兼容）后不再提示。
    fn conversation_limit_value(&self) -> Option<qcode_core::event::BudgetHint> {
        if self
            .active
            .as_ref()
            .is_some_and(|id| self.conversation_limit_dismissed_tasks.contains(id))
        {
            return None;
        }
        // 长对话提示：对话轮数（用户消息条数）达到配置的
        // `[agent] max_messages`（满值才提醒，不提前预告）。
        let turns = self.ui.app.turns.len() as u32;
        if turns >= self.conversation_message_limit {
            return Some(qcode_core::event::BudgetHint {
                turns,
                max_turns: self.conversation_message_limit,
                cost_usd: self.ui.app.status.cost_usd,
                max_cost_usd: None,
                window: 1,
            });
        }
        None
    }

    fn cost_limit_visible(&self) -> bool {
        self.cost_limit_value().is_some()
    }

    fn turn_limit_visible(&self) -> bool {
        self.turn_limit_value().is_some()
    }

    fn conversation_limit_visible(&self) -> bool {
        self.conversation_limit_value().is_some()
    }

    /// 估算卡片内容区可用的文字宽度：卡片宽是主列的 0.9，扣掉左右内边距
    /// 与纵向滚动条占位；首帧测量尚未就绪时退回常见列宽。
    pub(crate) fn card_content_width(&self) -> f32 {
        let measured = self.transcript_width.get();
        let column = if measured > 0.0 {
            measured + TURN_RAIL_WIDTH + TRANSCRIPT_PAD_L + TRANSCRIPT_PAD_R
                - MAIN_PAD_L
                - MAIN_PAD_R
        } else {
            760.0
        };
        (column * 0.9 - 34.0).max(160.0)
    }

    /// 三张超限卡的公共骨架：黄色 header + 内容区（用量行 + 正文 + 可选暂停
    /// 说明）。按钮行由调用方按槽位追加——三张卡的按钮不同（新建任务 /
    /// 暂停会话 / 新建会话 + 各自的忽略）。
    fn limit_card_body(
        &self,
        title: String,
        body: String,
        pause_hint: bool,
        value: Option<&qcode_core::event::BudgetHint>,
    ) -> impl IntoElement {
        let width = self.card_content_width();
        let limit_text = limit_line(value);
        let pause_text = qcode_i18n::tr("gui.main.limit_body_pauses");
        let lines = estimate_card_lines(&limit_text, 15.0, width)
            + estimate_card_lines(&body, 15.0, width)
            + if pause_hint {
                estimate_card_lines(&pause_text, 15.0, width)
            } else {
                0
            };
        let card_text = CardText::from_lines(lines);
        div()
            .child(
                div()
                    .rounded_tl(px(10.0))
                    .rounded_tr(px(10.0))
                    .bg(rgb(0xfacc15))
                    .px_3()
                    .py_1()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(
                        div()
                            .text_size(sp(16.0))
                            .line_height(sp(26.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(0x000000))
                            .child(title),
                    ),
            )
            .child(
                div()
                    .px_3()
                    .py_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    // 内容区最多 12 行正文：超长先降一号字号，仍超出再纵向滚动。
                    .child(
                        div()
                            .id("limit-card-content")
                            .h_auto()
                            .max_h(card_text.max_h())
                            .overflow_y_scrollbar()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(card_text.size(15.0))
                                    .line_height(card_text.line(24.0))
                                    .text_color(rgb(0x000000))
                                    .child(limit_text),
                            )
                            .child(
                                div()
                                    .text_size(card_text.size(15.0))
                                    .line_height(card_text.line(24.0))
                                    .text_color(rgb(0x000000))
                                    .child(body),
                            )
                            .children(pause_hint.then(|| {
                                div()
                                    .text_size(card_text.size(15.0))
                                    .line_height(card_text.line(24.0))
                                    .text_color(rgb(0x666666))
                                    .child(pause_text)
                            })),
                    ),
            )
    }

    /// The budget card's value: the engine's one-off 75% cost warning. Hidden
    /// once the turn paused — the "limit reached" card and the transcript's
    /// pause card take over from there.
    fn budget_hint_value(&self) -> Option<qcode_core::event::BudgetHint> {
        if self.ui.app.paused_turn().is_some() {
            return None;
        }
        self.ui.app.budget_hint.clone()
    }

    fn budget_hint_visible(&self) -> bool {
        self.budget_hint_value().is_some()
    }

    /// 当前应显示哪张提醒卡片：九类卡片各报「现在有没有内容」，仲裁器挑出
    /// 到达序号最小的那张（其余排队）。供 composer 渲染与全局 Esc 共用。
    pub(crate) fn front_card(&self) -> Option<crate::arbiter::AlertSlot> {
        self.ui.arbiter.front([
            !self.ui.approvals.is_empty(),
            self.ui.question.is_some(),
            self.ui.error_banner.is_some(),
            self.budget_hint_visible(),
            self.cost_limit_visible(),
            self.turn_limit_visible(),
            self.conversation_limit_visible(),
            self.ui.command_output.is_some(),
            self.ui.restoring.is_some(),
        ])
    }

    pub(crate) fn render_main(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // 引擎事件由常驻 ticker 排空（`Shell::start_poll_ticker`），不在
        // render 里：窗口最小化时也要处理 TurnFinished 与审批（ADR-0058 §5）。
        // 执行中且输入框有内容时，发送按钮应保持可用（发送进排队队列）；
        // 只有执行中且输入框为空时，按钮才变成停止红点。
        let composer_has_draft = !self.ui.input.read(cx).value().trim().is_empty()
            || !self.ui.attachments.is_empty()
            || !self.ui.files.is_empty();
        // 任务累计 token 用量：汇总所有 turn 的输入/输出/缓存 token。
        let total_tokens: u64 = self
            .ui
            .app
            .turns
            .iter()
            .flat_map(|turn| {
                [
                    turn.usage.input_tokens,
                    turn.usage.output_tokens,
                    turn.usage.cache_read_tokens,
                    turn.usage.cache_write_tokens,
                ]
                .into_iter()
                .flatten()
            })
            .sum();
        // 三张超限卡各自的数值：成本已达上限（max_cost_usd 暂停）、单条消息
        // 轮数墙（回合内跑超 max_turns 暂停）、长对话提醒（累计用户消息
        // ≥ 配置的 max_messages，纯提醒）。回放一个几天前暂停过的会话会把旧的
        // 「已用 N/M 轮」挂在界面上——现状保留。
        let cost_limit = self.cost_limit_value();
        let turn_limit = self.turn_limit_value();
        let conversation_limit = self.conversation_limit_value();
        // 数值来自暂停还是长对话：第三行「暂停行为」的说明只在真的暂停时显示。
        let pause_hint = self
            .ui
            .app
            .paused_turn_index()
            .is_some_and(|index| index + 1 == self.ui.app.turns.len());
        // 成本跨过 75% 预算的预告：引擎写一次 `budget_hint` 事件，预算卡显示
        // 到回合结束为止——撞满值暂停后由「已达上限」卡与对话流暂停框接管。
        let budget_hint = self.budget_hint_value();
        // 七类提醒卡片一次只显示一张、其余按到达顺序排队：仲裁器给出当前应
        // 显示的那张，下面的各段卡片都按它门控。
        let front = self.front_card();
        if self.ui.app.status.running && !self.ui.waiting_ticker {
            self.ui.waiting_ticker = true;
            self.tick_waiting(cx);
        }
        if self.ui.question.is_some() && !self.ui.question_ticker {
            self.ui.question_ticker = true;
            self.tick_question(cx);
        }
        // 提问面板需要输入框：自由文本题与带选项题都要（带选项题的输入框
        // 常驻在「其他」行下面，不点「其他」也直接可用）；周期题
        // （`schedule_rule`）走结构化选择器，不需要输入框。实体按
        // 「面板 call_id + 题目序号」懒创建，面板换题或关闭时丢弃重建（输入框
        // 跟着题目走，不串题）。
        let input_need = self.ui.question.as_ref().map(|panel| {
            (
                panel.view.call_id.clone(),
                panel.index,
                !panel.current().schedule_rule,
            )
        });
        if let Some((call_id, index, true)) = &input_need
            && self
                .ui
                .question_input
                .as_ref()
                .map(|state| (&state.call_id, state.index))
                != Some((call_id, *index))
        {
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    // 默认一行，输入超长后自动换行（1..6 行），换行后仍只有下边框。
                    .auto_grow(1, 6)
                    .placeholder(qcode_i18n::tr("gui.main.answer_placeholder").to_string())
            });
            let subscription = cx.subscribe(&input, |shell, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    if let Some(panel) = shell.ui.question.as_mut() {
                        panel.set_custom(text);
                    }
                    cx.notify();
                }
            });
            let focus = input.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            self.ui.question_input = Some(QuestionInputState {
                input,
                call_id: call_id.clone(),
                index: *index,
                _subscription: subscription,
            });
        } else if self
            .ui
            .question
            .as_ref()
            .is_none_or(|panel| panel.current().schedule_rule)
        {
            self.ui.question_input = None;
        }
        // 周期题的选择器状态：按「call_id + 题目序号」懒创建。翻到别的题目时
        // 保留（回到周期题时选择还在），换批（新 call_id）才重建。
        let rule_need = self.ui.question.as_ref().map(|panel| {
            (
                panel.view.call_id.clone(),
                panel.index,
                panel.current().schedule_rule,
            )
        });
        if let Some((call_id, index, true)) = &rule_need
            && self
                .ui
                .question
                .as_ref()
                .and_then(|panel| panel.rule.as_ref())
                .map(|rule| (&rule.call_id, rule.index))
                != Some((call_id, *index))
        {
            let rule = self.new_question_rule(window, cx, call_id, *index);
            if let Some(panel) = self.ui.question.as_mut() {
                panel.rule = Some(rule);
            }
        }
        if self.pending_send {
            self.pending_send = false;
            self.send_prompt(window, cx);
        }
        let entity = cx.entity();
        let drop_entity = cx.entity();
        // 对话展示框列（transcript-scroll）的窗口 bounds。滚轮事件落在
        // rail / 浮动按钮 / 输入框等非对话区时，会冒泡到右侧内容区容器；
        // 这里记录对话列的 bounds，用于把这些滚轮事件转发回对话内容。
        let transcript_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>> =
            std::rc::Rc::new(std::cell::Cell::new(None));
        let tb_for_prepaint = transcript_bounds.clone();
        let tb_for_scroll = transcript_bounds.clone();
        // 前台卡片（提问 / 报错 / 权限问询等）的 bounds。鼠标落在卡片内部时，
        // 滚轮只交给卡片自身的滚动容器，不再转发去滚动对话展示框。
        let card_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>> =
            std::rc::Rc::new(std::cell::Cell::new(None));
        let cb_for_prepaint = card_bounds.clone();
        let cb_for_scroll = card_bounds.clone();
        let theme = cx.theme();
        let popover = theme.popover;
        let border = theme.border;
        let running_color = theme.muted_foreground;
        let running_mark = brand_blue(theme.mode);
        let running_divider = border;
        let list = MessageScroller::new("transcript", self.ui.scroller.clone(), {
            let entity = entity.clone();
            move |index, _window, cx| {
                let shell = entity.read(cx);
                let row = unit_row(
                    index,
                    shell,
                    &entity,
                    running_mark,
                    running_color,
                    running_divider,
                );
                // 行宽钉成像素值：宽度取上一帧 prepaint 到的对话列宽，减去列自身
                // 左右内边距（TRANSCRIPT_PAD_L/R）和 MessageScroller 行包装的
                // px_3；两趟布局量出同一个宽度。
                let column_width = shell.transcript_width.get();
                let pinned_width = (column_width > 0.0)
                    .then_some(column_width - TRANSCRIPT_PAD_L - TRANSCRIPT_PAD_R - 24.0);
                let mut wrapper = div().w_full();
                if let Some(width) = pinned_width {
                    wrapper = wrapper.w(px(width));
                }
                wrapper.child(row).into_any_element()
            }
        })
        .scrollbar(false)
        .jump_button(false)
        // The scroller applies its own top/bottom padding to the virtual list.
        // That padding is included in the list's internal scroll extent but
        // not in `max_offset_for_scrollbar`, so the wheel clamp (`content_size
        // - viewport`) stops a few pixels short of the real end and never
        // re-engages tail follow. Keep the list itself unpadded and hold the
        // breathing room on the surrounding container instead.
        .with_list_style(StyleRefinement::default().py(px(0.0)));

        // Header label: the session title when the task has one (first user
        // message), else 「新任务」——一个还没有第一条消息的任务就是新任务，
        // 不展示不可识别的原始 session id。
        let header_label = self
            .active
            .as_deref()
            .and_then(|id| self.titles.get(id))
            .cloned()
            .unwrap_or_else(|| qcode_i18n::tr("gui.main.new_task").to_string());

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_2()
            .py_4()
            .child(
                div()
                    .text_size(sp(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(header_label.clone()),
            )
            // 页头时钟标记：当前会话被某个定时任务盯着时，显示下次触发时刻。
            .when_some(self.schedule_clock_hint(), |this, hint| {
                this.child(
                    div()
                        .text_size(sp(CAPTION_SIZE))
                        .text_color(cx.theme().muted_foreground)
                        .child(hint),
                )
            })
            .child(div().flex_grow(1.0));

        div()
            .flex()
            .flex_col()
            .flex_grow(1.0)
            .min_w_0()
            .pl(px(MAIN_PAD_L))
            .pr(px(MAIN_PAD_R))
            // 整个右侧内容区绑定滚轮事件：wheel 落在 rail / 浮动按钮 /
            // 输入框等任何区域时，事件冒泡到这里（对话展示框自己的滚轮
            // 由 MessageScroller 处理并停止冒泡，不会到达这里）。响应的
            // 是对话内容：把滚轮事件转发到对话展示框列内，让 MessageScroller
            // 滚动对话内容。
            .on_scroll(move |event, window, _cx| {
                let Some(bounds) = tb_for_scroll.get() else {
                    return;
                };
                // 卡片内部有独立的纵向滚动容器：鼠标在卡片内时滚轮只响应
                // 卡片内容，不再同时滚动对话展示框。
                if cb_for_scroll
                    .get()
                    .is_some_and(|card| card.contains(&event.position))
                {
                    return;
                }
                // 对话展示框在顶部/底部到顶时会「放弃认领」该方向的滚轮，事件
                // 继续冒泡到这里；若不甄别来源，把它再转回展示框中心，就会形成
                // 每帧一次的重新派发回路——顶部/底部滚轮要滚一段才真的滚、点击
                // 还会把正在做的选中一路拉长。只转发真正落在对话列之外
                // （rail / 浮动按钮 / 输入框）的滚轮，展示框自己的边缘事件不碰。
                if bounds.contains(&event.position) {
                    return;
                }
                let forwarded = ScrollEvent {
                    position: bounds.center(),
                    delta: event.delta,
                    modifiers: event.modifiers,
                    touch_phase: event.touch_phase,
                    source: event.source,
                };
                window.refresh();
                window.on_next_frame(move |window, cx| {
                    window.dispatch_event(PlatformInput::Scroll(forwarded), cx);
                });
            })
            .child(header)
            .child({
                let rail = self.render_turn_rail(window, cx);
                let measured = self.transcript_height.clone();
                let measured_width = self.transcript_width.clone();
                // The measurement is the *transcript* height; the command-output
                // card now lives in the composer instead of replacing the
                // transcript, so the scroll column is always the transcript and
                // always measured.
                div()
                    .relative()
                    .flex()
                    .flex_row()
                    .flex_grow(1.0)
                    .min_h_0()
                    // The rail popover sizes itself against the transcript, not
                    // the window: "half the main area" must exclude the composer
                    // and the status bar. First child is the scroll column.
                    .on_children_prepainted(move |bounds, _window, _cx| {
                        if let Some(scroll) = bounds.first() {
                            measured.set(scroll.size.height.as_f32());
                            measured_width.set(scroll.size.width.as_f32());
                            tb_for_prepaint.set(Some(*scroll));
                        }
                    })
                    .child(
                        div()
                            .id("transcript-scroll")
                            .flex()
                            .flex_col()
                            .flex_grow(1.0)
                            .min_h_0()
                            .pl(px(TRANSCRIPT_PAD_L))
                            .pr(px(TRANSCRIPT_PAD_R))
                            .pt(px(8.0))
                            .pb(px(32.0))
                            // gpui-base 1.0 的窗口级选中在边缘拖拽时靠合成 ScrollEvent
                            // 做 auto-scroll；这里再挂一个 on_scroll→clear 会把正在做的
                            // 选中清掉（滚动到顶部/底部时选中失灵）。1.0 的选中系统
                            // 自己处理滚动与选中的关系（只在拖拽中扩展选中，完成的
                            // 选中不会被滚动扭曲），这个 pre-1.0 时代的防御已不再需要。
                            // 见 ADR-0051 2026-12-21 注记附近的排查记录。
                            .child(list)
                            .into_any_element(),
                    )
                    .child(rail)
                    .child(self.render_floating_actions(cx))
            })
            .children(self.ui.diff_view.as_ref().map(|state| {
                div()
                    .flex()
                    .flex_col()
                    .h(px(480.0))
                    .border_t_1()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .px_6()
                            .py_1()
                            .child(
                                div()
                                    .text_size(sp(CAPTION_SIZE))
                                    .opacity(0.6)
                                    .child(qcode_i18n::tr("gui.main.diff")),
                            )
                            .child(
                                Button::new("close-diff")
                                    .label(qcode_i18n::tr("gui.main.close"))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.close_diff_view(cx);
                                    })),
                            ),
                    )
                    .child(Diff::new(state))
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pl(px(MAIN_PAD_L))
                    .pr(px(MAIN_PAD_R))
                    .pb_2()
                    .on_children_prepainted(move |bounds, _window, _cx| {
                        cb_for_prepaint.set(bounds.first().copied());
                    })
                    .children(
                        // 七类卡片按仲裁器前端门控：只有序号最小的那张渲染。
                        (front == Some(crate::arbiter::AlertSlot::BudgetHint)).then(|| {
                                let width = self.card_content_width();
                                let limit_text = limit_line(budget_hint.as_ref());
                                let more_text = qcode_i18n::tr("gui.main.budget_body_more");
                                let pauses_text = qcode_i18n::tr("gui.main.budget_body_pauses");
                                let lines = estimate_card_lines(&limit_text, 15.0, width)
                                    + estimate_card_lines(&more_text, 15.0, width)
                                    + estimate_card_lines(&pauses_text, 15.0, width);
                                let card_text = CardText::from_lines(lines);
                                // 和权限问询同款卡片：黄色 title「预算接近上限」，
                                // 内容区为当前用量，两个按钮：新建任务 / 忽略。
                                // 与提问 / 报错框统一宽度（比满宽窄 1/10）。
                                div()
                                    .w(relative(0.9))
                                    .mx_auto()
                                    .rounded_t(px(10.0))
                                    .border_1()
                                    .border_color(border)
                                    .bg(rgb(0xffffff))
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .rounded_tl(px(10.0))
                                            .rounded_tr(px(10.0))
                                            .bg(rgb(0xfacc15))
                                            .px_3()
                                            .py_1()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .child(
                                                div()
                                                    .text_size(sp(16.0))
                                                    .line_height(sp(26.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(0x000000))
                                                    .child(qcode_i18n::tr(
                                                        "gui.main.budget_title",
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .px_3()
                                            .py_2()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            // 内容区最多 12 行正文：超长先降一号字号，
                                            // 仍超出再纵向滚动；按钮行固定在底部。
                                            .child(
                                                div()
                                                    .id("budget-hint-content")
                                                    .h_auto()
                                                    .max_h(card_text.max_h())
                                                    .overflow_y_scrollbar()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .text_size(card_text.size(15.0))
                                                            .line_height(card_text.line(24.0))
                                                            .text_color(rgb(0x000000))
                                                            .child(limit_text),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(card_text.size(15.0))
                                                            .line_height(card_text.line(24.0))
                                                            .text_color(rgb(0x000000))
                                                            .child(more_text),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(card_text.size(15.0))
                                                            .line_height(card_text.line(24.0))
                                                            .text_color(rgb(0x666666))
                                                            .child(pauses_text),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .pt_1()
                                                    .flex()
                                                    .flex_row()
                                                    .justify_end()
                                                    .gap_2()
                                                    .child(
                                                        Button::new("budget-hint-new-task")
                                                            .label(qcode_i18n::tr(
                                                                "gui.main.new_task",
                                                            ))
                                                            .on_click(cx.listener(
                                                                |this, _, window, cx| {
                                                                    this.new_session(window, cx);
                                                                },
                                                            )),
                                                    )
                                                    .child(
                                                        Button::new("budget-hint-ignore")
                                                            .label(qcode_i18n::tr(
                                                                "gui.main.ignore",
                                                            ))
                                                            .on_click(cx.listener(
                                                                |this, _, _window, cx| {
                                                                    // 预算卡只是预告：关掉它
                                                                    // 不产生任何动作（没有暂停
                                                                    // 回合可继续）。
                                                                    this.ui.arbiter.clear(
                                                                        crate::arbiter::AlertSlot::BudgetHint,
                                                                    );
                                                                    cx.notify();
                                                                },
                                                            )),
                                                    ),
                                            ),
                                    )
                            })
                            // 和权限框 / 报错框同样的内缩量，三者宽度一致。
                            .map(|hint| {
                                div()
                                    .w_full()
                                    .pl(px(PROMPT_INSET))
                                    .pr(px(PROMPT_INSET))
                                    .child(hint)
                            }),
                    )
                    .children(
                        // 三张超限卡按仲裁器前端门控：只有序号最小的那张渲染。
                        // - RoundHint（成本已达上限）：新建任务 / 忽略
                        // - TurnLimit（单条消息轮数墙）：暂停会话 / 忽略
                        // - ConversationLimit（长对话提醒）：新建会话 / 忽略
                        // 三张卡文案不同（拆分设计，不再共用一张卡）。
                        (front == Some(crate::arbiter::AlertSlot::RoundHint)).then(|| {
                            div()
                                .w(relative(0.9))
                                .mx_auto()
                                .rounded_t(px(10.0))
                                .border_1()
                                .border_color(border)
                                .bg(rgb(0xffffff))
                                .flex()
                                .flex_col()
                                .child(self.limit_card_body(
                                    qcode_i18n::tr("gui.main.limit_title").to_string(),
                                    qcode_i18n::tr("gui.main.limit_body_more").to_string(),
                                    pause_hint,
                                    cost_limit.as_ref(),
                                ))
                                .child(
                                    div()
                                        .px_3()
                                        .pb_2()
                                        .flex()
                                        .flex_row()
                                        .justify_end()
                                        .gap_2()
                                        .child(
                                            Button::new("round-hint-new-task")
                                                .label(qcode_i18n::tr("gui.main.new_task"))
                                                .on_click(cx.listener(
                                                    |this, _, window, cx| {
                                                        this.new_session(window, cx);
                                                    },
                                                )),
                                        )
                                        .child(
                                            Button::new("round-hint-ignore")
                                                .label(qcode_i18n::tr("gui.main.ignore"))
                                                .on_click(cx.listener(
                                                    |this, _, _window, cx| {
                                                        // 每个任务各自记住忽略状态，
                                                        // 并持久化到 state.json（合并写，
                                                        // 不覆盖其它忽略字段），重启后
                                                        // 同一会话也不再弹。
                                                        if let Some(id) = this.active.clone() {
                                                            this.cost_limit_dismissed_tasks
                                                                .insert(id.clone());
                                                            let mut state = this
                                                                .backend
                                                                .session_state(&id);
                                                            state.dismissed_cost_limit = true;
                                                            let _ = this
                                                                .backend
                                                                .set_session_state(&id, state);
                                                        }
                                                        this.ui.arbiter.clear(
                                                            crate::arbiter::AlertSlot::RoundHint,
                                                        );
                                                        // 成本撞上限暂停：忽略 = 收起提示
                                                        // 并继续运行（对话流暂停框另有
                                                        // 继续/收尾按钮）。
                                                        if this.ui.app.paused_turn().is_some() {
                                                            this.continue_paused_turn(cx);
                                                        } else {
                                                            cx.notify();
                                                        }
                                                    },
                                                )),
                                        ),
                                )
                        })
                            // 和权限框 / 报错框同样的内缩量，三者宽度一致。
                            .map(|hint| {
                                div()
                                    .w_full()
                                    .pl(px(PROMPT_INSET))
                                    .pr(px(PROMPT_INSET))
                                    .child(hint)
                            }),
                    )
                    // 轮数墙卡（卡片 A）：单条消息内跑超 max_turns 暂停。
                    // 按钮：暂停会话 / 忽略（忽略 = 豁免并立即继续当前回合）。
                    // 和权限框 / 报错框同样的内缩量，三者宽度一致。
                    .children(
                        (front == Some(crate::arbiter::AlertSlot::TurnLimit))
                            .then(|| {
                                    div()
                                        .w(relative(0.9))
                                        .mx_auto()
                                        .rounded_t(px(10.0))
                                        .border_1()
                                        .border_color(border)
                                        .bg(rgb(0xffffff))
                                        .flex()
                                        .flex_col()
                                        .child(self.limit_card_body(
                                            qcode_i18n::tr("gui.main.limit_turn_title")
                                                .to_string(),
                                            qcode_i18n::tr("gui.main.limit_turn_body")
                                                .to_string(),
                                            false,
                                            turn_limit.as_ref(),
                                        ))
                                        .child(
                                            div()
                                                .px_3()
                                                .pb_2()
                                                .flex()
                                                .flex_row()
                                                .justify_end()
                                                .gap_2()
                                                .child(
                                                    Button::new("turn-limit-pause")
                                                        .label(qcode_i18n::tr(
                                                            "gui.main.pause_session",
                                                        ))
                                                        .on_click(cx.listener(
                                                            |this, _, _window, cx| {
                                                                // 暂停会话：收起卡片、回合
                                                                // 保持暂停（引擎已暂停），
                                                                // 用户输入新消息即继续跑。
                                                                this.ui.arbiter.clear(
                                                                    crate::arbiter::AlertSlot::TurnLimit,
                                                                );
                                                                this.dismiss_pause();
                                                                cx.notify();
                                                            },
                                                        )),
                                                )
                                                .child(
                                                    Button::new("turn-limit-ignore")
                                                        .label(qcode_i18n::tr("gui.main.ignore"))
                                                        .on_click(cx.listener(
                                                            |this, _, _window, cx| {
                                                                // 豁免并立即继续（设计：
                                                                // 忽略 = 本会话以后不再因
                                                                // max_turns 暂停）。
                                                                if let Some(id) =
                                                                    this.active.clone()
                                                                {
                                                                    this.turn_limit_dismissed_tasks
                                                                        .insert(id.clone());
                                                                    let mut state = this
                                                                        .backend
                                                                        .session_state(&id);
                                                                    state.dismissed_turn_limit =
                                                                        true;
                                                                    let _ = this
                                                                        .backend
                                                                        .set_session_state(&id, state);
                                                                }
                                                                this.ui.arbiter.clear(
                                                                    crate::arbiter::AlertSlot::TurnLimit,
                                                                );
                                                                this.continue_paused_turn(cx);
                                                            },
                                                        )),
                                                ),
                                        )
                                })
                                .map(|hint| {
                                    div()
                                        .w_full()
                                        .pl(px(PROMPT_INSET))
                                        .pr(px(PROMPT_INSET))
                                        .child(hint)
                                }),
                        )
                        // 长对话卡（卡片 B）：累计用户消息 ≥ max_turns，纯提醒。
                        // 按钮：新建会话 / 忽略（只收起提醒，不豁免引擎）。
                        .children(
                            (front == Some(crate::arbiter::AlertSlot::ConversationLimit))
                                .then(|| {
                                    div()
                                        .w(relative(0.9))
                                        .mx_auto()
                                        .rounded_t(px(10.0))
                                        .border_1()
                                        .border_color(border)
                                        .bg(rgb(0xffffff))
                                        .flex()
                                        .flex_col()
                                        .child(self.limit_card_body(
                                            qcode_i18n::tr(
                                                "gui.main.limit_conversation_title",
                                            )
                                            .to_string(),
                                            qcode_i18n::tr(
                                                "gui.main.limit_conversation_body",
                                            )
                                            .to_string(),
                                            false,
                                            conversation_limit.as_ref(),
                                        ))
                                        .child(
                                            div()
                                                .px_3()
                                                .pb_2()
                                                .flex()
                                                .flex_row()
                                                .justify_end()
                                                .gap_2()
                                                .child(
                                                    Button::new("conversation-limit-new-task")
                                                        .label(qcode_i18n::tr(
                                                            "gui.main.new_task",
                                                        ))
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                this.new_session(window, cx);
                                                            },
                                                        )),
                                                )
                                                .child(
                                                    Button::new("conversation-limit-ignore")
                                                        .label(qcode_i18n::tr(
                                                            "gui.main.ignore",
                                                        ))
                                                        .on_click(cx.listener(
                                                            |this, _, _window, cx| {
                                                                // 只收起提醒、不豁免引擎：
                                                                // 长对话卡是纯提醒，没有暂停。
                                                                if let Some(id) =
                                                                    this.active.clone()
                                                                {
                                                                    this.conversation_limit_dismissed_tasks
                                                                        .insert(id.clone());
                                                                    let mut state = this
                                                                        .backend
                                                                        .session_state(&id);
                                                                    state.dismissed_conversation_limit =
                                                                        true;
                                                                    let _ = this
                                                                        .backend
                                                                        .set_session_state(&id, state);
                                                                }
                                                                this.ui.arbiter.clear(
                                                                    crate::arbiter::AlertSlot::ConversationLimit,
                                                                );
                                                                cx.notify();
                                                            },
                                                        )),
                                                ),
                                        )
                                })
                                .map(|hint| {
                                    div()
                                        .w_full()
                                        .pl(px(PROMPT_INSET))
                                        .pr(px(PROMPT_INSET))
                                        .child(hint)
                                }),
                        )
                    .children(
                        // 权限问询：有问询时以提示卡片占位展示（输入框隐藏），
                        // 避免输入框自身的边框/圆角从提示框背后透出来。
                        self.ui
                            .approvals
                            .current()
                            .filter(|_| front == Some(crate::arbiter::AlertSlot::Approval))
                            .map(|view| {
                            let kind: String = match view.tool.as_str() {
                                "run_shell" | "shell" => {
                                    qcode_i18n::tr("gui.main.approval.kind_shell").to_string()
                                }
                                "read_file" | "write_file" | "edit_file" | "apply_patch"
                                | "list_dir" | "glob" | "read" | "write" | "edit"
                                | "search" => {
                                    qcode_i18n::tr("gui.main.approval.kind_files").to_string()
                                }
                                _ => tool_label(&view.tool),
                            };
                            // 引擎给的 `reason` 是英文关键字，**匹配串不能跟着翻译**
                            // （它是引擎的字符串，不是我们的），只把查到的这句话翻译。
                            let reason_cn = match view.reason.as_str() {
                                reason if reason.contains("process execution") => {
                                    qcode_i18n::tr("gui.main.approval.reason_process")
                                }
                                reason if reason.contains("sandbox escalation") => {
                                    qcode_i18n::tr("gui.main.approval.reason_sandbox_escalation")
                                }
                                reason if reason.contains("write outside workspace") => {
                                    qcode_i18n::tr("gui.main.approval.reason_outside_workspace")
                                }
                                reason if reason.contains("multi-file write") => {
                                    qcode_i18n::tr("gui.main.approval.reason_multi_file")
                                }
                                reason if reason.contains("external tool") => {
                                    qcode_i18n::tr("gui.main.approval.reason_external_tool")
                                }
                                reason if reason.contains("network access") => {
                                    qcode_i18n::tr("gui.main.approval.reason_network")
                                }
                                reason if reason.contains("matched rule") => {
                                    qcode_i18n::tr("gui.main.approval.reason_rule")
                                }
                                reason => std::borrow::Cow::Borrowed(reason),
                            };
                            // 用这次调用自己的 cwd / 任务根目录，而不是 GUI 启动时
                            // 所在目录（`self.cwd`）：后者是 qc 被拉起的地方，和任务
                            // 实际选的工作目录无关。
                            let dir = view
                                .cwd
                                .clone()
                                .or_else(|| view.workspace_roots.first().cloned())
                                .filter(|dir| !dir.is_empty())
                                .unwrap_or_else(|| {
                                    if self.cwd.is_empty() {
                                        qcode_i18n::tr("gui.main.approval.current_dir").to_string()
                                    } else {
                                        self.cwd.clone()
                                    }
                                });
                            // 只有「越界写入 / 沙箱提权」才是被写权限拦下、需要提权；
                            // 其他原因（如 AI 预审退回、外部工具、规则）不该说成
                            // 「无法写入目录」。
                            let needs_write = view.reason.contains("write outside workspace")
                                || view.reason.contains("sandbox escalation");
                            // 第一部分：说明文案（黑字）；第二部分：具体的执行
                            // 内容（灰字），字体都比此前略大。
                            let explain = if needs_write {
                                qcode_i18n::trp(
                                    "gui.main.approval.explain",
                                    &[
                                        kind.as_str(),
                                        view.summary.as_str(),
                                        reason_cn.as_ref(),
                                        dir.as_str(),
                                    ],
                                )
                            } else {
                                qcode_i18n::trp(
                                    "gui.main.approval.explain_confirm",
                                    &[
                                        kind.as_str(),
                                        view.summary.as_str(),
                                        reason_cn.as_ref(),
                                    ],
                                )
                            };
                            let width = self.card_content_width();
                            let summary_text = format!("> {}", view.summary);
                            let judge_text = view.judged.then(|| {
                                match view
                                    .judge_reason
                                    .as_deref()
                                    .filter(|reason| !reason.trim().is_empty())
                                {
                                    Some(reason) => qcode_i18n::trp(
                                        "gui.main.approval.judge_reason",
                                        &[reason],
                                    )
                                    .to_string(),
                                    None => qcode_i18n::tr(
                                        "gui.main.approval.judge_unavailable",
                                    )
                                    .to_string(),
                                }
                            });
                            let escalate_text = view.requested_scope.as_ref().map(|scope| {
                                qcode_i18n::trp(
                                    "gui.main.approval.escalate",
                                    &[
                                        scope.as_str(),
                                        view.justification.as_deref().unwrap_or(
                                            qcode_i18n::tr(
                                                "gui.main.approval.no_reason",
                                            )
                                            .as_ref(),
                                        ),
                                    ],
                                )
                                .to_string()
                            });
                            let mut lines = estimate_card_lines(&explain, 15.0, width)
                                + estimate_card_lines(&summary_text, 15.0, width - 20.0);
                            if let Some(text) = judge_text.as_deref() {
                                lines += estimate_card_lines(text, 13.0, width - 20.0);
                            }
                            if let Some(text) = escalate_text.as_deref() {
                                lines += estimate_card_lines(text, 13.0, width - 20.0);
                            }
                            let card_text = CardText::from_lines(lines);
                            div()
                                // 与报错 / 提示框统一宽度：比满宽窄 1/10。
                                .w(relative(0.9))
                                .mx_auto()
                                .rounded_t(px(10.0))
                                .border_1()
                                .border_color(border)
                                .bg(rgb(0xffffff))
                                .flex()
                                .flex_col()
                                // 整卡一圈边框、上两角圆角；title 是黄色色块，
                                // 内容区无独立边框（自然没有上边框）、四角直角。
                                .child(
                                    div()
                                        .rounded_tl(px(10.0))
                                        .rounded_tr(px(10.0))
                                        .bg(rgb(0xfacc15))
                                        .px_3()
                                        .py_1()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_size(sp(16.0))
                                                .line_height(sp(26.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(0x000000))
                                                .child(qcode_i18n::tr("gui.main.approval.title")),
                                        ),
                                )
                                .child(
                                    div()
                                        .px_3()
                                        .pb_2()
                                        .flex()
                                        .flex_col()
                                        .gap_2()
                                        // 说明/命令/预审/提权理由最多 12 行正文：
                                        // 超长先降一号字号，仍超出再纵向滚动；
                                        // 按钮行固定在底部。
                                        .child(
                                            div()
                                                .id("approval-card-content")
                                                .h_auto()
                                                .max_h(card_text.max_h())
                                                .overflow_y_scrollbar()
                                                .flex()
                                                .flex_col()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .text_size(card_text.size(15.0))
                                                        .line_height(card_text.line(24.0))
                                                        .text_color(rgb(0x000000))
                                                        .child(explain),
                                                )
                                                .child(
                                                    div()
                                                        .pl(px(20.0))
                                                        .text_size(card_text.size(15.0))
                                                        .line_height(card_text.line(24.0))
                                                        .text_color(rgb(0x666666))
                                                        .child(summary_text),
                                                )
                                                .children(judge_text.as_ref().map(|text| {
                                                    div()
                                                        .pl(px(20.0))
                                                        .text_size(card_text.size(13.0))
                                                        .line_height(card_text.line(22.0))
                                                        .text_color(rgb(0x666666))
                                                        .child(text.clone())
                                                }))
                                                .children(escalate_text.as_ref().map(|text| {
                                                    // 提权请求（SANDBOX-MODE.md）：把
                                                    // 模型申请的范围和理由直接摆给用户。
                                                    div()
                                                        .pl(px(20.0))
                                                        .text_size(card_text.size(13.0))
                                                        .line_height(card_text.line(22.0))
                                                        .text_color(rgb(0xb45309))
                                                        .child(text.clone())
                                                })),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .justify_end()
                                                .gap_2()
                                                .child(
                                                    Button::new("allow").label(qcode_i18n::tr("gui.main.approval.allow"))
                                                        .on_click(cx.listener(
                                                            |this, _, _window, cx| {
                                                                this.answer(true, false, cx);
                                                            },
                                                        )),
                                                )
                                                .child(
                                                    Button::new("allow-session")
                                                        .label(qcode_i18n::tr("gui.main.approval.allow_always"))
                                                        .on_click(cx.listener(
                                                            |this, _, _window, cx| {
                                                                this.answer(true, true, cx);
                                                            },
                                                        )),
                                                )
                                                .child(
                                                    Button::new("deny").label(qcode_i18n::tr("gui.main.approval.deny"))
                                                        .on_click(cx.listener(
                                                            |this, _, _window, cx| {
                                                                this.answer(false, false, cx);
                                                            },
                                                        )),
                                                ),
                                        ),
                                )
                        }),
                    )
                    .children(
                        // 提问面板：模型在 ask_user 工具里向用户提问。一次一
                        // 题、分页器切换；选项是左对齐的无边框行（单选=radio，
                        // 多选=checkbox 语义）；超时后翻为 continued，回答改走
                        // 消息通道。
                        self.ui
                            .question
                            .as_ref()
                            .filter(|_| front == Some(crate::arbiter::AlertSlot::Question))
                            .map(|panel| {
                            let question = panel.current();
                            let count = panel.view.questions.len();
                            let index = panel.index;
                            let is_last = index + 1 == count;
                            let continued = panel.continued;
                            let state_input = self.ui.question_input.as_ref();
                            let header_color = if continued {
                                rgb(0x94a3b8)
                            } else {
                                // title 的浅蓝：比原来的 0x38bdf8 调浅一档。
                                rgb(0x7dd3fc)
                            };
                            let width = self.card_content_width();
                            let type_label = qcode_i18n::tr(if question.multi_select {
                                "gui.main.question.multi"
                            } else {
                                "gui.main.question.single"
                            });
                            // 题面（类型标签 + 问题正文）单独限高 12 行。
                            let question_lines =
                                estimate_card_lines(&type_label, 15.0, width - 48.0)
                                    + estimate_card_lines(&question.question, 15.0, width - 48.0);
                            let question_text = CardText::from_lines(question_lines);
                            // 选项区（选项 / 其他输入 / 自由输入 / 周期选择器）另行
                            // 限高 12 行，不并入题面的行数。
                            let mut option_lines = 0usize;
                            for option in &question.options {
                                option_lines +=
                                    estimate_card_lines(&option.label, 14.0, width - 56.0);
                            }
                            if !question.options.is_empty() && !question.schedule_rule {
                                option_lines += 1;
                                if let Some(state) = state_input {
                                    let input = state.input.read(cx).value();
                                    if !input.trim().is_empty() {
                                        option_lines +=
                                            estimate_card_lines(&input, 14.0, width - 80.0)
                                                .min(6);
                                    }
                                }
                            } else if question.options.is_empty() && !question.schedule_rule {
                                // 自由文本输入框按两行预留。
                                option_lines += 2;
                            }
                            if question.schedule_rule {
                                // 周期选择器（类型下拉 + 参数）按两行预留。
                                option_lines += 2;
                            }
                            let options_text = CardText::from_lines(option_lines);
                            div()
                                // 左右各收窄 5%，整体比满宽窄 1/10。
                                .w(relative(0.9))
                                .mx_auto()
                                .rounded_t(px(10.0))
                                .border_1()
                                .border_color(border)
                                .bg(rgb(0xffffff))
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .rounded_tl(px(10.0))
                                        .rounded_tr(px(10.0))
                                        .bg(header_color)
                                        .px_3()
                                        .py_1()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_size(sp(16.0))
                                                .line_height(sp(26.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(0x000000))
                                                .child(qcode_i18n::tr("gui.main.question.title")),
                                        ),
                                )
                                .child(
                                    div()
                                        .px_3()
                                        .pb_2()
                                        .pt_2()
                                        .flex()
                                        .flex_col()
                                        .gap_2()
                                        // 题面单独成区，最多 12 行正文：超长先降一号
                                        // 字号，仍超出再纵向滚动；选项区与按钮行各自
                                        // 独立占高，不计入这里的 12 行。
                                        .child(
                                            div()
                                                .id("question-card-question")
                                                .h_auto()
                                                .max_h(question_text.max_h())
                                                .overflow_y_scrollbar()
                                                .flex()
                                                .flex_row()
                                                .gap_1()
                                                .text_size(question_text.size(15.0))
                                                .line_height(question_text.line(24.0))
                                                // 模型填的 header / detail 是「开场问题」、
                                                // 「随便选一项…」这类客套话，不展示；题号/
                                                // 进度挪到左下角。
                                                // 题目前面标注类型：单选 / 多选。
                                                .child(
                                                    div()
                                                        .text_color(rgb(0x888888))
                                                        .child(type_label),
                                                )
                                                .child(
                                                    div()
                                                        // flex_1 + min_w_0：题目超长时在
                                                        // 剩余宽度内换行，而不是画出卡片。
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_color(rgb(0x000000))
                                                        .child(question.question.clone()),
                                                ),
                                        )
                                        // 选项区独立成区，最多 12 行正文：超长先降一号
                                        // 字号，仍超出再纵向滚动；滚轮只滚动选项区。
                                        .child(
                                            div()
                                                .id("question-card-options")
                                                .h_auto()
                                                .max_h(options_text.max_h())
                                                .overflow_y_scrollbar()
                                                .flex()
                                                .flex_col()
                                                .gap_2()
                                                .children(question.options.iter().enumerate().map(
                                            |(i, option)| {
                                                let selected = panel.is_selected(i);
                                                // 选项做成左对齐行：无边框、悬浮变
                                                // 灰，选中靠前面的标记区分，字号比按钮
                                                // 大一号。
                                                div()
                                                    .id(format!("question-option-row-{i}"))
                                                    .w_full()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_1()
                                                    .px_2()
                                                    .py_1()
                                                    .rounded(px(6.0))
                                                    .cursor_pointer()
                                                    .text_size(options_text.size(14.0))
                                                    .line_height(options_text.line(22.0))
                                                    .hover(|style| {
                                                        style.bg(rgb(0x888888).opacity(0.2))
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, _window, cx| {
                                                            this.question_toggle(i, cx);
                                                        },
                                                    ))
                                                    .child(self.render_question_marker(
                                                        question.multi_select,
                                                        selected,
                                                    ))
                                                    // flex_1 + min_w_0：选项文字超长时在
                                                    // 剩余宽度内换行，而不是画出卡片。
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .child(option.label.clone()),
                                                    )
                                            },
                                        ))
                                        // 每个带选项的题都多一个「其他」：用户可以不
                                        // 选 LLM 给的选项，自己输入回答（单选时输入
                                        // 覆盖选项，多选时作为补充）。只有下边框的
                                        // 输入框和「其他」文字保持在同一行（常驻显示，
                                        // 不是点「其他」才弹出来）。
                                        .children(
                                            (!question.options.is_empty()
                                                && !question.schedule_rule)
                                            .then(|| {
                                                let other = panel.is_other();
                                                // 「其他」+ 同一行的输入框合成一个悬浮
                                                // 单元：鼠标停在任一处（含输入框），整个
                                                // 单元一起变灰，不再只亮行不亮框。
                                                div()
                                                    .id("question-option-other")
                                                    .w_full()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap_1()
                                                    .px_2()
                                                    .py_1()
                                                    .rounded(px(6.0))
                                                    .hover(|style| {
                                                        style.bg(rgb(0x888888).opacity(0.2))
                                                    })
                                                    .child(
                                                        div()
                                                            .id("question-option-other-toggle")
                                                            .flex()
                                                            .flex_row()
                                                            .items_center()
                                                            .gap_1()
                                                            .cursor_pointer()
                                                            .text_size(options_text.size(14.0))
                                                            .line_height(options_text.line(22.0))
                                                            .on_click(cx.listener(
                                                                |this, _, _window, cx| {
                                                                    this.question_toggle_other(cx);
                                                                },
                                                            ))
                                                            .child(self.render_question_marker(
                                                                question.multi_select,
                                                                other,
                                                            ))
                                                            .child(div().child(qcode_i18n::tr(
                                                                "gui.main.question.other",
                                                            ))),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .border_b_1()
                                                            .border_color(border)
                                                            .when_some(state_input, |this, state| {
                                                                this.child(
                                                                    Textarea::new(&state.input)
                                                                        .bordered(false)
                                                                        // appearance(false)：不画
                                                                        // 白底，悬浮灰才能透过来。
                                                                        .appearance(false),
                                                                )
                                                            }),
                                                    )
                                            }),
                                        )
                                        // 自由文本题：题目下方直接放输入框。
                                        .children(
                                            (question.options.is_empty()
                                                && !question.schedule_rule)
                                            .then(|| {
                                                self.render_question_input(
                                                    cx,
                                                    state_input,
                                                    question.pick_directory,
                                                )
                                            }),
                                        )
                                        // 周期题：结构化选择器（类型下拉 + 参数），
                                        // 与定时任务编辑表单的周期区同构。
                                        .children(question.schedule_rule.then(|| {
                                            self.render_question_rule_picker(cx)
                                        })),
                                        )
                                        // 底行：题号/进度在左下角，动作按钮在右下角。
                                        // 上间距在 gap_2（8px）基础上收紧 60%（约 3.2px），
                                        // 避免最后一个选项与提交按钮之间留白过大。
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_2()
                                                .mt(px(-4.8))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .text_size(sp(12.0))
                                                        .line_height(sp(20.0))
                                                        .text_color(rgb(0x888888))
                                                        .child(qcode_i18n::trp(
                                                            "gui.main.question.progress",
                                                            // 题号从 1 起算，不是 0。
                                                            &[
                                                                (index + 1).to_string(),
                                                                count.to_string(),
                                                            ],
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_row()
                                                        .gap_2()
                                                        .children((index > 0).then(|| {
                                                            Button::new("question-back")
                                                                .label(qcode_i18n::tr("gui.main.question.back"))
                                                                .on_click(cx.listener(|this, _, _window, cx| {
                                                                    this.question_back(cx);
                                                                }))
                                                        }))
                                                        .child(
                                                            Button::new("question-skip")
                                                                .label(qcode_i18n::tr("gui.main.question.skip"))
                                                                .on_click(cx.listener(|this, _, _window, cx| {
                                                                    this.question_skip(cx);
                                                                })),
                                                        )
                                                        .child(if is_last {
                                                            Button::new("question-submit")
                                                                .label(qcode_i18n::tr("gui.main.question.submit"))
                                                                .on_click(cx.listener(|this, _, _window, cx| {
                                                                    this.question_submit(cx);
                                                                }))
                                                        } else {
                                                            Button::new("question-next")
                                                                .label(qcode_i18n::tr("gui.main.question.next"))
                                                                .on_click(cx.listener(|this, _, _window, cx| {
                                                                    this.question_next(cx);
                                                                }))
                                                        }),
                                                ),
                                        ),
                                )
                        }),
                    )
                    .children(
                        // 凭证卡片（打开 qcode / 切 provider / 切对话时检查）：
                        // 缺 API 密钥是红标题 + 「配置API KEY」，太极内网 /
                        // OAuth2 的 token 无效是黄标题 + 「登录」。只在没有别的
                        // 前台卡片时显示（与下面的卡片同一列、同一形状）。
                        self.auth_card
                            .clone()
                            .filter(|_| front.is_none())
                            .map(|card| {
                                use crate::auth::{AuthCardKind, TokenKind};
                                let (title_color, title) = match card.kind {
                                    AuthCardKind::MissingKey => (
                                        rgb(0xe8463a),
                                        qcode_i18n::tr("gui.auth.key_title").to_string(),
                                    ),
                                    AuthCardKind::InvalidToken(_) => (
                                        rgb(0xfacc15),
                                        qcode_i18n::tr("gui.auth.token_title").to_string(),
                                    ),
                                };
                                let body = match card.kind {
                                    AuthCardKind::MissingKey => qcode_i18n::trp(
                                        "gui.auth.key_body",
                                        &[card.label.as_str()],
                                    ),
                                    AuthCardKind::InvalidToken(_) => qcode_i18n::trp(
                                        "gui.auth.token_body",
                                        &[card.label.as_str()],
                                    ),
                                };
                                let card_text = CardText::from_lines(estimate_card_lines(
                                    &body,
                                    15.0,
                                    self.card_content_width(),
                                ));
                                div()
                                    .w(relative(0.9))
                                    .mx_auto()
                                    .rounded_t(px(10.0))
                                    .border_1()
                                    .border_color(border)
                                    .bg(rgb(0xffffff))
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .rounded_tl(px(10.0))
                                            .rounded_tr(px(10.0))
                                            .bg(title_color)
                                            .px_3()
                                            .py_1()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .child(
                                                div()
                                                    .text_size(sp(16.0))
                                                    .line_height(sp(26.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(0x000000))
                                                    .child(title),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .px_3()
                                            .pb_2()
                                            .flex()
                                            .flex_col()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .id("auth-card-content")
                                                    .h_auto()
                                                    .max_h(card_text.max_h())
                                                    .overflow_y_scrollbar()
                                                    .child(
                                                        div()
                                                            .text_size(card_text.size(15.0))
                                                            .line_height(card_text.line(24.0))
                                                            .text_color(rgb(0x000000))
                                                            .child(body),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .justify_end()
                                                    .gap_2()
                                                    .child(match card.kind {
                                                        AuthCardKind::MissingKey => {
                                                            Button::new("configure-auth-key")
                                                                .label(qcode_i18n::tr(
                                                                    "gui.auth.configure_key",
                                                                ))
                                                                .on_click(cx.listener(
                                                                    |this, _, window, cx| {
                                                                        this.open_auth_key_dialog(
                                                                            window, cx,
                                                                        );
                                                                    },
                                                                ))
                                                        }
                                                        AuthCardKind::InvalidToken(TokenKind::Tj) => {
                                                            Button::new("auth-card-tj-login")
                                                                .label(
                                                                    crate::shell::auth::login_button_label(
                                                                        TokenKind::Tj,
                                                                        self.tj_login_pending,
                                                                    ),
                                                                )
                                                                .disabled(self.tj_login_pending)
                                                                .on_click(cx.listener(
                                                                    |this, _, _window, cx| {
                                                                        this.auth_card_tj_login(cx);
                                                                    },
                                                                ))
                                                        }
                                                        AuthCardKind::InvalidToken(
                                                            TokenKind::OAuth2,
                                                        ) => {
                                                            Button::new("auth-card-oauth2-login")
                                                                .label(
                                                                    crate::shell::auth::login_button_label(
                                                                        TokenKind::OAuth2,
                                                                        self.oauth2_login_pending,
                                                                    ),
                                                                )
                                                                .disabled(self.oauth2_login_pending)
                                                                .on_click(cx.listener(
                                                                    |this, _, _window, cx| {
                                                                        this.auth_card_oauth2_login(
                                                                            cx,
                                                                        );
                                                                    },
                                                                ))
                                                        }
                                                    })
                                                    .child(
                                                        Button::new("dismiss-auth-card")
                                                            .label(qcode_i18n::tr("gui.main.close"))
                                                            .on_click(cx.listener(
                                                                |this, _, _window, cx| {
                                                                    this.dismiss_auth_card(cx);
                                                                },
                                                            )),
                                                    ),
                                            ),
                                    )
                            }),
                    )
                    .children(
                        // 报错提示：同款卡片，红色 title，单「关闭」按钮。当前
                        // provider 是太极内网 / OAuth2 统一认证、报错又是「未登录」
                        // 的 401 时，旁边多一个「登录」按钮（点击先刷新、失败再登录）。
                        self.ui
                            .error_banner
                            .clone()
                            .filter(|_| front == Some(crate::arbiter::AlertSlot::Error))
                            .map(|message| {
                            // 401 的「未登录」文案：`ProviderError::Auth` 的 Display
                            // 结果按界面语言生成，这里用同一组 key 算一遍再比对，
                            // 中英文界面都能对上。
                            let tj_not_signed_in = qcode_i18n::trp(
                                "core.err.provider.auth",
                                &[qcode_i18n::tr("provider.tj.not_signed_in")],
                            );
                            let show_tj_login =
                                qcode_kernel::providers::tj::is_tj_route(
                                    &self.ui.app.status.provider,
                                ) && message == tj_not_signed_in;
                            let oauth2_not_signed_in = qcode_i18n::trp(
                                "core.err.provider.auth",
                                &[qcode_i18n::tr("provider.oauth2.not_signed_in")],
                            );
                            let show_oauth2_login =
                                qcode_kernel::providers::oauth2::is_oauth2_route(
                                    &self.ui.app.status.provider,
                                ) && message == oauth2_not_signed_in;
                            let card_text = CardText::from_lines(estimate_card_lines(
                                &message,
                                15.0,
                                self.card_content_width(),
                            ));
                            div()
                                // 与提问面板同宽：比满宽窄 1/10，居中。
                                .w(relative(0.9))
                                .mx_auto()
                                .rounded_t(px(10.0))
                                .border_1()
                                .border_color(border)
                                .bg(rgb(0xffffff))
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .rounded_tl(px(10.0))
                                        .rounded_tr(px(10.0))
                                        .bg(rgb(0xe8463a))
                                        .px_3()
                                        .py_1()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_size(sp(16.0))
                                                .line_height(sp(26.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(0x000000))
                                                .child(qcode_i18n::tr("gui.main.error_banner")),
                                        ),
                                )
                                .child(
                                    div()
                                        .px_3()
                                        .pb_2()
                                        .flex()
                                        .flex_col()
                                        .gap_2()
                                        .child(
                                            div()
                                                .id("error-card-content")
                                                .h_auto()
                                                .max_h(card_text.max_h())
                                                .overflow_y_scrollbar()
                                                .child(
                                                    div()
                                                        .text_size(card_text.size(15.0))
                                                        .line_height(card_text.line(24.0))
                                                        .text_color(rgb(0x000000))
                                                        .child(message),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .justify_end()
                                                .gap_2()
                                                .children(show_tj_login.then(|| {
                                                    Button::new("tj-login")
                                                        .label(if self.tj_login_pending {
                                                            qcode_i18n::tr(
                                                                "gui.main.tj_login_pending",
                                                            )
                                                        } else {
                                                            qcode_i18n::tr("gui.main.tj_login")
                                                        })
                                                        .disabled(self.tj_login_pending)
                                                        .on_click(cx.listener(
                                                            |this, _, _window, cx| {
                                                                this.tj_login(cx);
                                                            },
                                                        ))
                                                }))
                                                .children(show_oauth2_login.then(|| {
                                                    Button::new("oauth2-login")
                                                        .label(if self.oauth2_login_pending {
                                                            qcode_i18n::tr(
                                                                "gui.main.oauth2_login_pending",
                                                            )
                                                        } else {
                                                            qcode_i18n::tr(
                                                                "gui.main.oauth2_login",
                                                            )
                                                        })
                                                        .disabled(self.oauth2_login_pending)
                                                        .on_click(cx.listener(
                                                            |this, _, _window, cx| {
                                                                this.oauth2_login(cx);
                                                            },
                                                        ))
                                                }))
                                                .child(
                                                    Button::new("dismiss-error")
                                                        .label(qcode_i18n::tr("gui.main.close"))
                                                        .on_click(cx.listener(
                                                            |this, _, _window, cx| {
                                                                this.ui.clear_error_banner();
                                                                cx.notify();
                                                            },
                                                        )),
                                                ),
                                        ),
                                )
                        }),
                    )
                    .children(
                        self.ui
                            .restoring
                            .as_ref()
                            .filter(|_| front == Some(crate::arbiter::AlertSlot::Restoring))
                            .map(|_| {
                                let text = qcode_i18n::tr("gui.main.submitted");
                                let card_text = CardText::from_lines(estimate_card_lines(
                                    &text,
                                    SECONDARY_SIZE,
                                    self.card_content_width(),
                                ));
                                div()
                                    .w_full()
                                    .rounded(px(10.0))
                                    .border_1()
                                    .border_color(border)
                                    .bg(rgb(0xffffff))
                                    .px_3()
                                    .py_2()
                                    .child(
                                        div()
                                            .id("restoring-card-content")
                                            .h_auto()
                                            .max_h(card_text.max_h())
                                            .overflow_y_scrollbar()
                                            .text_size(card_text.size(SECONDARY_SIZE))
                                            .line_height(card_text.line(SECONDARY_LINE))
                                            .text_color(rgb(0x777777))
                                            .child(text),
                                    )
                            }),
                    )
                    .children(
                        // 斜杠命令输出（ADR-0087）：同款卡片，绿色 title，
                        // 内容区固定高度 + 滚动，关掉露出下一张排队卡。
                        self.ui
                            .command_output
                            .as_ref()
                            .filter(|_| front == Some(crate::arbiter::AlertSlot::CommandOutput))
                            .map(|text| {
                                let card_text = CardText::from_lines(estimate_card_lines(
                                    text,
                                    14.0,
                                    self.card_content_width() - 8.0,
                                ));
                                div()
                                    .w(relative(0.9))
                                    .mx_auto()
                                    .rounded_t(px(10.0))
                                    .border_1()
                                    .border_color(border)
                                    .bg(rgb(0xffffff))
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .rounded_tl(px(10.0))
                                            .rounded_tr(px(10.0))
                                            .bg(rgb(0x2f6f4f))
                                            .px_3()
                                            .py_1()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_size(sp(16.0))
                                                    .line_height(sp(26.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(0xffffff))
                                                    .child(qcode_i18n::tr(
                                                        "gui.main.command_output",
                                                    )),
                                            )
                                            .child(
                                                Button::new("dismiss-command-output")
                                                    .label(qcode_i18n::tr("gui.main.close"))
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.close_command_output(window, cx);
                                                        },
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div().px_4().py_2().child(
                                            div()
                                                .id("command-output-scroll")
                                                .h_auto()
                                                .max_h(card_text.max_h())
                                                .overflow_y_scrollbar()
                                                .child(
                                                    div()
                                                        .text_size(card_text.size(14.0))
                                                        .line_height(card_text.line(24.0))
                                                        .text_color(rgb(0x000000))
                                                        .child(text.clone()),
                                                ),
                                        ),
                                    )
                            }),
                    )
                    .when(
                        // 前端无卡时输入框正常显示；有卡（任意一张，含凭证
                        // 卡片）时输入框隐藏，卡片落在输入框处。
                        front.is_none() && self.auth_card.is_none(),
                        |this| {
                            this.child(
                                div()
                                    .relative()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .w_full()
                                    .rounded(px(10.0))
                            .bg(popover)
                            .border_1()
                            .border_color(border)
                            .px_3()
                            .py_2()
                            // Files dropped anywhere on the composer take the
                            // same route as the picker: images become
                            // thumbnails, everything else a path reference.
                            .on_drop::<ExternalPaths>({
                                let entity = drop_entity.clone();
                                move |paths: &ExternalPaths, _window, cx| {
                                    let paths =
                                        paths.0.iter().cloned().collect::<Vec<_>>();
                                    entity.update(cx, |shell, cx| shell.add_paths(paths, cx));
                                }
                            })
                            .child({
                let entity = cx.entity();
                let mut input_box = div()
                    .flex()
                    .flex_col()
                    .gap_1();
                // Pending follow-up queue shown above the input; each row can
                // steer into the running turn, move, or drop. 已推送的消息
                // 不在这里展示（推送即提交），所以只按 queue 判断显隐，
                // 否则推送后只剩 steering 时会渲染一个空灰框。
                if !self.ui.queue.is_empty() {
                    input_box = input_box.child(self.render_queue_dock(cx));
                }
                // Images pasted / picked / dropped since the last send, as
                // thumbnails read straight from the store.
                if !self.ui.attachments.is_empty() {
                    input_box = input_box.child(self.render_attachment_strip(cx));
                }
                // Pending file references shown as removable chips above the
                // input, aligned to its left edge; wraps once too wide.
                if !self.ui.files.is_empty() {
                    let mut chips = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_1();
                    for (index, pending) in self.ui.files.iter().enumerate() {
                        let name = pending.file.name.clone();
                        let size = pending.file.bytes;
                        let remove_entity = entity.clone();
                        chips = chips.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .rounded(px(4.0))
                                .bg(rgba(0x7f7f7f14))
                                .px_2()
                                .py_1()
                                .child(div().text_size(sp(CAPTION_SIZE)).child(name))
                                .child(
                                    div()
                                        .text_size(sp(CAPTION_SIZE))
                                        .text_color(rgb(0x999999))
                                        .child(crate::render::transcript::human_bytes(size)),
                                )
                                .child(
                                    div()
                                        .id(("file-remove", index))
                                        .cursor_pointer()
                                        .text_color(rgb(0xe8463a))
                                        .on_click(move |_, _, cx| {
                                            remove_entity.update(cx, |shell, cx| {
                                                shell.remove_file(index, cx);
                                            });
                                        })
                                        .child("×"),
                                ),
                        );
                    }
                    input_box = input_box.child(chips);
                }
                input_box
                    .on_key_down(move |event, window, cx| {
                                        tracing::debug!(
                                            key = %event.keystroke.key,
                                            platform = event.keystroke.modifiers.platform,
                                            secondary = event.keystroke.modifiers.secondary(cx),
                                            shift = event.keystroke.modifiers.shift,
                                            "key"
                                        );
                                        if is_send_shortcut(&event.keystroke) {
                                            entity.update(cx, |shell, cx| {
                                                shell.send_prompt(window, cx);
                                            });
                                        }
                                    })
                                    .child(
                                        Textarea::new(&self.ui.input)
                                            .bordered(false)
                                            // Shared with the terminal: see
                                            // `COMPOSER_TEXT_SIZE`.
                                            .text_size(crate::composer_text_size())
                                            .aria_label(qcode_i18n::tr("gui.composer.message_qcode")),
                                    )
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                Button::new("upload")
                                                    .label(qcode_i18n::tr("gui.main.upload"))
                                                    .icon(IconName::Plus)
                                                    .on_click(cx.listener(|this, _, _window, cx| {
                                                        this.upload_file(cx)
                                                    })),
                                            )
                                            .child(self.render_sandbox_menu(cx)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap_2()
                                            .child(self.render_model_menu(cx))
                                            .child(
                                                // Round action button: a blue up-arrow sends
                                                // (queueing while a turn runs), a red dot
                                                // interrupts the running turn — shown only
                                                // when the turn is running and the draft is
                                                // empty, so a draft always keeps Send.
                                                if self.ui.app.status.running && !composer_has_draft {
                                                    div()
                                                        .w(px(36.0))
                                                        .h(px(36.0))
                                                        .rounded(px(18.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .bg(rgba(0x0000000d))
                                                .hover(|style| style.bg(rgba(0x0000001a)))
                                                .id("interrupt")
                                                .on_click(cx.listener(|this, _, _window, cx| {
                                                    this.stop();
                                                    cx.notify();
                                                }))
                                                .child(
                                                    div()
                                                        .w(px(12.0))
                                                        .h(px(12.0))
                                                        .rounded(px(6.0))
                                                        .bg(rgb(0xe8463a)),
                                                )
                                        } else {
                                            div()
                                                .w(px(36.0))
                                                .h(px(36.0))
                                                .rounded(px(18.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .bg(rgb(0x3b82f6))
                                                .hover(|style| style.bg(rgb(0x2563eb)))
                                                .id("send")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.send_prompt(window, cx)
                                                }))
                                                .child(
                                                    Icon::new(IconName::ArrowUp)
                                                        .with_size(Size::Small)
                                                        .text_color(rgb(0xffffff)),
                                                )
                                        },
                                    ),
                            )
                    )
                    )
                        }
                    ),
            )
            .child(
                div()
                    .pl(px(MAIN_PAD_L))
                    .pr(px(MAIN_PAD_R))
                    .pb_2()
                    .child(
                        div()
                            .rounded(px(8.0))
                            .bg(popover)
                            .border_1()
                            .border_color(border)
                            .child(
                                StatusBar::new()
                                    .left(self.ui.notice.clone().unwrap_or_default())
                                    .left(status_counts(&self.ui.app, total_tokens))
                                    .right(sandbox_status(&self.ui.app.sandbox)),
                            ),
                    ),
            )
    }
}

/// 状态栏左段：轮数 / token / 上下文，外加两个「无人工问询」的放行计数。
/// 两个计数分开显示：自动审批是 LLM 预审放行，完全访问是预设直接放行。
fn status_counts(app: &qcode_ui_state::App, total_tokens: u64) -> String {
    let mut segments = vec![
        format!("{} turn(s)", app.status.turn),
        format!("{total_tokens} token(s)"),
    ];
    if app.ai_allowed > 0 {
        segments.push(qcode_i18n::trp(
            "gui.main.ai_allowed",
            &[app.ai_allowed.to_string()],
        ));
    }
    if app.preset_allowed > 0 {
        segments.push(qcode_i18n::trp(
            "gui.main.preset_allowed",
            &[app.preset_allowed.to_string()],
        ));
    }
    segments.join(" - ") + "     " + &context_label(app)
}

/// `无沙箱` when no OS sandbox is assembled, otherwise `landlock沙箱`-style —
/// the status bar reads as a fact about what the current kernel confines with,
/// not as a bare identifier.
fn sandbox_status(sandbox: &str) -> String {
    if sandbox.is_empty() || sandbox == "none" {
        qcode_i18n::tr("gui.main.sandbox_none").to_string()
    } else {
        qcode_i18n::trp("gui.main.sandbox_backend", &[sandbox])
    }
}

/// `已用 64/64 轮 · $0.83 / $5.00 · 第 2 个窗口` — the limit that paused the
/// turn, filled in from the pause itself.
fn limit_line(hint: Option<&qcode_core::event::BudgetHint>) -> String {
    let Some(hint) = hint else {
        return String::new();
    };
    let mut segments: Vec<String> = Vec::new();
    // 纯成本上限（撞钱用尽暂停）没有「轮」可数：跳过轮数段。
    if hint.max_turns > 0 {
        segments.push(qcode_i18n::trp(
            "ui.pause.turns_used",
            &[hint.turns.to_string(), hint.max_turns.to_string()],
        ));
    }
    if let Some(max_cost) = hint.max_cost_usd {
        segments.push(format!("${:.2} / ${max_cost:.2}", hint.cost_usd));
    }
    if hint.window > 1 {
        segments.push(qcode_i18n::trp(
            "ui.pause.window",
            &[hint.window.to_string()],
        ));
    }
    segments.join(" · ")
}
