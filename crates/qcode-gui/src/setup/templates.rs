//! The 管理模板 dialog (TEMPLATES.md §8): one modal shared by the Models
//! (LLM), the MCP and the Skills pages.
//!
//! Imported templates are listed on top with a per-item 删除 button; the
//! built-in ones sit below and cannot be deleted (they are embedded in the
//! binary). The dialog's own 导入模板 button is the single import entry point
//! in settings mode; the one-shot import buttons were replaced by it.

use super::*;
use crate::{CAPTION_SIZE, SECONDARY_SIZE, sp};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::ButtonVariants as _;
use qcode_kernel::template::Kind;

/// One row of the manager list: a title, an optional sub-line, and whether the
/// item can be deleted (only imported ones can).
struct TemplateItem {
    id: String,
    title: String,
    detail: String,
}

impl TemplateItem {
    /// A TOML template row: the `title` falls back to the id when a template
    /// ships without one, and the `summary` becomes the sub-line.
    fn of(template: &qcode_kernel::template::Template) -> Self {
        Self {
            id: template.id.clone(),
            title: if template.title.is_empty() {
                template.id.clone()
            } else {
                template.title.clone()
            },
            detail: template.summary.clone(),
        }
    }

    /// A skill package row: only the directory name is known.
    fn named(name: String) -> Self {
        Self {
            id: name.clone(),
            title: name,
            detail: String::new(),
        }
    }
}

impl SetupView {
    /// Open the 管理模板 dialog for `kind`. One dialog at a time; opening
    /// another resets the delete confirmation and the in-dialog notice.
    pub(crate) fn open_template_manager(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.template_manager = Some(kind);
        self.template_delete = None;
        self.template_notice = None;
        cx.notify();
    }

    /// The manager's two sections: imported first, then built-in.
    fn template_items(&self, kind: Kind) -> (Vec<TemplateItem>, Vec<TemplateItem>) {
        match kind {
            Kind::Llm | Kind::Mcp => {
                let imported = qcode_kernel::template::imported_templates(kind, &self.data_dir)
                    .into_iter()
                    .map(|template| TemplateItem::of(&template))
                    .collect();
                let builtin = qcode_kernel::template::all()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|template| template.kind == kind)
                    .map(|template| TemplateItem::of(&template))
                    .collect();
                (imported, builtin)
            }
            Kind::Skill => (
                qcode_kernel::template::imported_skill_names(&self.data_dir)
                    .into_iter()
                    .map(TemplateItem::named)
                    .collect(),
                qcode_kernel::template::builtin_skill_names()
                    .into_iter()
                    .map(TemplateItem::named)
                    .collect(),
            ),
            // `security` templates are only reachable through `qc template`,
            // never through a settings page.
            Kind::Security => (Vec::new(), Vec::new()),
        }
    }

    /// The manager dialog: a 管理模板 header with the 导入模板 and 关闭 buttons,
    /// then the two sections in a scrollable body.
    pub(crate) fn render_template_manager(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.wizard {
            return div().into_any_element();
        }
        let Some(kind) = self.template_manager else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let (popover, popover_fg, muted, border) = (
            theme.popover,
            theme.popover_foreground,
            theme.muted_foreground,
            theme.border,
        );
        let (imported, builtin) = self.template_items(kind);

        let mut content = div()
            .id("template-manager-list")
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3();
        if let Some(notice) = &self.template_notice {
            content = content.child(
                div()
                    .text_size(sp(SECONDARY_SIZE))
                    .text_color(theme.success)
                    .child(notice.to_string()),
            );
        }
        content = content.child(
            div()
                .pt_1()
                .text_size(sp(SECONDARY_SIZE))
                .child(qcode_i18n::tr("gui.setup.template_imported")),
        );
        if imported.is_empty() {
            content = content.child(
                div()
                    .text_size(sp(CAPTION_SIZE))
                    .text_color(muted)
                    .child(qcode_i18n::tr("gui.setup.template_none")),
            );
        }
        for item in &imported {
            content = content.child(self.template_item_row(item, kind, true, cx));
        }
        content = content.child(
            div()
                .pt_1()
                .text_size(sp(SECONDARY_SIZE))
                .child(qcode_i18n::tr("gui.setup.template_builtin")),
        );
        if builtin.is_empty() {
            content = content.child(
                div()
                    .text_size(sp(CAPTION_SIZE))
                    .text_color(muted)
                    .child(qcode_i18n::tr("gui.setup.template_none")),
            );
        }
        for item in &builtin {
            content = content.child(self.template_item_row(item, kind, false, cx));
        }

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            // 遮罩必须吃下 mouse-down：没有监听的元素在 GPUI 命中测试里会被
            // 跳过，点击会穿透到背后页面（Models 页的「添加 Provider」按钮）
            // 并误触发。这里同时做「点击遮罩关闭」——与搜索弹框同一约定。
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.template_manager = None;
                    this.template_delete = None;
                    this.template_notice = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(px(600.0))
                    .max_h(relative(0.85))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(px(10.0))
                    .bg(popover)
                    .border_1()
                    .border_color(border)
                    .p_4()
                    .text_color(popover_fg)
                    // 点击弹窗内部不冒泡到遮罩，避免误关。
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _event, _window, cx| {
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_grow(1.0)
                                    .text_size(sp(18.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(qcode_i18n::tr("gui.setup.manage_template")),
                            )
                            .child(
                                Button::new("manage-template-import")
                                    .label(qcode_i18n::tr("gui.setup.import_template"))
                                    .on_click(cx.listener(move |this, _, _window, cx| {
                                        this.import_template_from_picker(kind, cx);
                                    })),
                            )
                            .child(
                                Button::new("manage-template-close")
                                    .label(qcode_i18n::tr("gui.setup.template_close"))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.template_manager = None;
                                        this.template_delete = None;
                                        this.template_notice = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(content),
            )
            .into_any_element()
    }

    /// One list row: the item's title and (when present) summary, plus the
    /// 删除 button on imported rows only. Built-in rows carry no button — they
    /// are embedded in the binary and cannot be deleted.
    fn template_item_row(
        &self,
        item: &TemplateItem,
        kind: Kind,
        deletable: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        // 每个条目是一个浅灰底、稍深灰描边的小卡片：它和上面的小节标题、
        // 旁边的「删除」按钮分开，长列表里一眼能数清有几条。
        let row_bg = cx.theme().muted;
        let row_border = cx.theme().border;
        let id = item.id.clone();
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .w_full()
            .px(px(10.0))
            .py(px(8.0))
            .rounded(px(6.0))
            .bg(row_bg)
            .border_1()
            .border_color(row_border)
            .child(
                div()
                    .flex_grow(1.0)
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().truncate().child(item.title.clone()))
                    .when(!item.detail.is_empty(), |row| {
                        row.child(
                            div()
                                .text_size(sp(CAPTION_SIZE))
                                .text_color(muted)
                                .truncate()
                                .child(item.detail.clone()),
                        )
                    }),
            )
            .when(deletable, |row| {
                row.child(
                    Button::new(format!("template-delete-{}-{id}", kind.as_str()))
                        .label(qcode_i18n::tr("ui.action.delete"))
                        .danger()
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            this.template_delete = Some((kind, id.clone()));
                            this.template_notice = None;
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }

    /// The delete confirmation for an imported template (only imported rows
    /// show a 删除 button, so only they can reach this).
    pub(crate) fn render_template_delete_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((kind, id)) = &self.template_delete else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let (popover, popover_fg, muted_color, border_color) = (
            theme.popover,
            theme.popover_foreground,
            theme.muted_foreground,
            theme.border,
        );
        let kind = *kind;
        let id = id.clone();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            // 同管理弹框：吃下 mouse-down 防穿透（背后是管理弹框的列表项，
            // 点击会误触发删除）；点击遮罩 = 取消删除。
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.template_delete = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(px(440.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(px(10.0))
                    .bg(popover)
                    .border_1()
                    .border_color(border_color)
                    .p_4()
                    .text_color(popover_fg)
                    // 点击弹窗内部不冒泡到遮罩，避免误取消。
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _event, _window, cx| {
                            cx.stop_propagation();
                        }),
                    )
                    .child(qcode_i18n::trp("gui.setup.delete_template_title", &[&id]))
                    .child(
                        div()
                            .text_size(sp(SECONDARY_SIZE))
                            .text_color(muted_color)
                            .child(qcode_i18n::trp("gui.setup.delete_template_body", &[&id])),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("cancel-template-delete")
                                    .label(qcode_i18n::tr("ui.action.cancel"))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        this.template_delete = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("confirm-template-delete")
                                    .label(qcode_i18n::tr("ui.action.delete"))
                                    .danger()
                                    .on_click(cx.listener(move |this, _, _window, cx| {
                                        this.delete_template(kind, &id, cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// Delete one imported template (TEMPLATES.md §8).
    ///
    /// For `Llm` the routes the deleted template contributed are dropped from
    /// the in-memory config too: imports only live in memory (they are never in
    /// the user's own `config.toml`), so without this the provider card list
    /// would keep showing a provider whose template is gone. For `Skill` the
    /// index is rebuilt so the deleted package disappears from the list.
    fn delete_template(&mut self, kind: Kind, id: &str, cx: &mut Context<Self>) {
        let contributed = if kind == Kind::Llm {
            qcode_kernel::template::imported_templates(Kind::Llm, &self.data_dir)
                .into_iter()
                .find(|template| template.id == id)
                .and_then(|template| template.config().ok())
                .map(|parsed| parsed.providers.keys().cloned().collect::<Vec<_>>())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let user_routes: Vec<String> = config::load(&self.path)
            .map(|config| config.providers.keys().cloned().collect())
            .unwrap_or_default();
        let notice =
            match qcode_kernel::template::delete_imported_template(kind, id, &self.data_dir) {
                Ok(()) => {
                    if kind == Kind::Llm {
                        for route in contributed {
                            if !user_routes.iter().any(|user| user == &route) {
                                self.config.providers.remove(&route);
                            }
                        }
                    }
                    if kind == Kind::Skill {
                        let (index, live) = SetupView::build_skill_index(
                            &self.config,
                            self.skills_workspace.clone(),
                            None,
                        );
                        self.skills = index;
                        self.skills_live = live;
                        self.skill_rows_revision = u64::MAX;
                    }
                    qcode_i18n::trp("gui.setup.deleted_template", &[id])
                }
                Err(error) => {
                    qcode_i18n::trp("gui.setup.import_error", &[error.to_string().as_str()])
                }
            };
        self.template_delete = None;
        self.template_notice = Some(notice);
        cx.notify();
    }

    /// The manager's 导入模板 action: one picker for every kind. Skills import
    /// a directory or an archive; the other kinds import a TOML/JSON template
    /// file. LLM templates are merged into the in-memory config so the provider
    /// card list refreshes right away, mirroring the load-time merge.
    fn import_template_from_picker(&mut self, kind: Kind, cx: &mut Context<Self>) {
        #[cfg(not(target_os = "windows"))]
        {
            let message = match crate::platform::pick_file() {
                Ok(Some(path)) if kind == Kind::Skill => {
                    let import = if path.is_dir() {
                        qcode_kernel::template::import_skill_dir(&path, &self.data_dir)
                    } else {
                        qcode_kernel::template::import_skill_archive(&path, &self.data_dir)
                    };
                    match import {
                        Ok(name) => {
                            let (index, live) = SetupView::build_skill_index(
                                &self.config,
                                self.skills_workspace.clone(),
                                None,
                            );
                            self.skills = index;
                            self.skills_live = live;
                            self.skill_rows_revision = u64::MAX;
                            qcode_i18n::trp("gui.setup.imported_skill", &[name.as_str()])
                        }
                        Err(error) => {
                            qcode_i18n::trp("gui.setup.import_error", &[error.to_string().as_str()])
                        }
                    }
                }
                Ok(Some(path)) => {
                    match qcode_kernel::template::import_template(&path, &self.data_dir) {
                        Ok(template) => {
                            if kind == Kind::Llm
                                && let Ok(parsed) = template.config()
                            {
                                for (route, entry) in parsed.providers {
                                    self.config.providers.entry(route).or_insert(entry);
                                }
                            }
                            qcode_i18n::trp(
                                "gui.setup.imported_template",
                                &[template.kind.as_str(), template.id.as_str()],
                            )
                        }
                        Err(error) => {
                            qcode_i18n::trp("gui.setup.import_error", &[error.to_string().as_str()])
                        }
                    }
                }
                Ok(None) => return,
                Err(error) => qcode_i18n::trp("gui.setup.import_error", &[error.as_str()]),
            };
            self.template_notice = Some(message);
            self.template_delete = None;
            cx.notify();
        }
        // Windows：GPUI 后台线程对话框，异步回传。
        #[cfg(target_os = "windows")]
        {
            let _ = self;
            let options = gpui_kit::PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: None,
            };
            let picked_rx = cx.prompt_for_paths(options);
            cx.spawn(async move |this, cx| {
                let picked = match picked_rx.await {
                    Ok(Ok(Some(mut paths))) => paths.drain(..).next(),
                    _ => None,
                };
                let _ = this.update(cx, |setup, cx| {
                    let Some(path) = picked else {
                        return;
                    };
                    let message = if kind == Kind::Skill {
                        let import = if path.is_dir() {
                            qcode_kernel::template::import_skill_dir(&path, &setup.data_dir)
                        } else {
                            qcode_kernel::template::import_skill_archive(&path, &setup.data_dir)
                        };
                        match import {
                            Ok(name) => {
                                let (index, live) = SetupView::build_skill_index(
                                    &setup.config,
                                    setup.skills_workspace.clone(),
                                    None,
                                );
                                setup.skills = index;
                                setup.skills_live = live;
                                setup.skill_rows_revision = u64::MAX;
                                qcode_i18n::trp("gui.setup.imported_skill", &[name.as_str()])
                            }
                            Err(error) => qcode_i18n::trp(
                                "gui.setup.import_error",
                                &[error.to_string().as_str()],
                            ),
                        }
                    } else {
                        match qcode_kernel::template::import_template(&path, &setup.data_dir) {
                            Ok(template) => {
                                if kind == Kind::Llm
                                    && let Ok(parsed) = template.config()
                                {
                                    for (route, entry) in parsed.providers {
                                        setup.config.providers.entry(route).or_insert(entry);
                                    }
                                }
                                qcode_i18n::trp(
                                    "gui.setup.imported_template",
                                    &[template.kind.as_str(), template.id.as_str()],
                                )
                            }
                            Err(error) => qcode_i18n::trp(
                                "gui.setup.import_error",
                                &[error.to_string().as_str()],
                            ),
                        }
                    };
                    setup.template_notice = Some(message);
                    setup.template_delete = None;
                    cx.notify();
                });
            })
            .detach();
        }
    }
}
