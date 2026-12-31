use super::*;
use crate::CloseSettingsShortcut;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::popover::Popover;

/// The hoverable field label that triggers the help popover. A plain
/// stateful div is not [`Selectable`], which is the contract [`Popover`]
/// triggers require, so it is wrapped here.
struct HelpTrigger(Stateful<Div>);

impl Selectable for HelpTrigger {
    fn selected(self, _selected: bool) -> Self {
        self
    }

    fn is_selected(&self) -> bool {
        false
    }
}

impl IntoElement for HelpTrigger {
    type Element = <Stateful<Div> as IntoElement>::Element;

    fn into_element(self) -> Self::Element {
        self.0.into_element()
    }
}

impl Render for SetupView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 主窗口模型菜单「切即默认」会直接写 config.toml；本窗口没有自己的
        // 事件流，在这里幂等地起一个低频 mtime ticker，检测到外部写入就刷新
        // 内存 config，让默认 Provider 的标记与主窗口保持同步（render 至少会
        // 跑一次，ticker 只 spawn 一次）。
        if !self.config_ticker_running {
            self.start_config_ticker(cx);
        }
        let page = Page::ALL[self.page];
        // w_full：正文宽度固定为滚动区宽度，长文本（如 MCP 说明）才能自动换行，
        // 否则按内容自然宽度排布会把设置框撑大。
        let mut body = div().flex().flex_col().gap_3().p_8().w_full();
        if page == Page::Welcome {
            body = body
                .child(TextView::markdown(
                    "setup-welcome",
                    "# Welcome to qcode\n\nThis wizard creates the config file and keeps every setting editable later.",
                ))
                .child(format!("Config: {}", self.path.display()))
                .child(format!("Data dir: {}", self.data_dir.display()));
            if let Some(repair) = &self.repair {
                body = body
                    .child(format!(
                        "existing config could not be parsed: {repair}\nSaving will keep a .bak backup before replacing it."
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(
                                Button::new("repair-editor")
                                    .label(qcode_i18n::tr("gui.setup.open_in_editor"))
                                    .on_click(cx.listener(|this, _, _window, cx| {
                                        if let Err(error) = open_in_editor(&this.path) {
                                            this.error = Some(error);
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                Button::new("repair-quit")
                                    .label(qcode_i18n::tr("gui.setup.action.quit"))
                                    .on_click(cx.listener(|_this, _, _window, cx| cx.quit())),
                            ),
                    );
            }
        } else if page == Page::Review && !self.wizard {
            body = body
                .child(TextView::markdown(
                    "settings-about",
                    "## About\n\nqcode desktop. Saving applies to the open window when every session \
                     is idle: the kernel is rebuilt in place, no restart and no second window. A \
                     turn that is still running finishes first.",
                ))
                .child(format!("qcode {}", env!("CARGO_PKG_VERSION")))
                .child(format!("Config: {}", self.path.display()))
                .child(format!("Data dir: {}", self.data_dir.display()));
            match self.build_config(cx, false) {
                Ok(config) => {
                    body = body
                        .child(format!(
                            "default model: {} · {}",
                            config.default_model.provider.as_deref().unwrap_or("(none)"),
                            config
                                .default_model
                                .model
                                .as_deref()
                                .unwrap_or("(provider default)")
                        ))
                        .child(format!(
                            "providers: {} · pricing: {} · approval rules: {} · MCP servers: {}",
                            config.providers.len(),
                            config.pricing.len(),
                            config.approval.rules.len(),
                            config.mcp.servers.len()
                        ));
                }
                Err(error) => body = body.child(format!("cannot read config: {error}")),
            }
            if let Some(repair) = &self.repair {
                body = body.child(format!("config warning: {repair}"));
            }
            if let Some(error) = &self.error {
                body = body.child(format!("error: {error}"));
            }
            if let Some(info) = &self.info {
                body = body.child(format!("info: {info}"));
            }
        } else if page == Page::Review {
            body = body
                .child(TextView::markdown(
                    "setup-review",
                    "## Review\n\nSave to write the config atomically. A `.bak` backup is kept when the file already exists.",
                ))
                .child(format!("Config: {}", self.path.display()))
                .child(format!("Data dir: {}", self.data_dir.display()))
                .child(format!("Saved: {}", self.saved));
            match self.build_config(cx, false) {
                Ok(config) => {
                    body = body
                        .child(format!(
                            "default model: {} · {}",
                            config.default_model.provider.as_deref().unwrap_or("(none)"),
                            config
                                .default_model
                                .model
                                .as_deref()
                                .unwrap_or("(provider default)")
                        ))
                        .child(format!(
                            "providers: {} · pricing: {} · approval rules: {} · MCP servers: {}",
                            config.providers.len(),
                            config.pricing.len(),
                            config.approval.rules.len(),
                            config.mcp.servers.len()
                        ))
                        .child(format!(
                            "sandbox: {:?} · network: {:?}",
                            config.sandbox.mode, config.network.mode
                        ));
                }
                Err(error) => body = body.child(format!("cannot preview config: {error}")),
            }
            if let Some(repair) = &self.repair {
                body = body.child(format!("repair warning: {repair}"));
            }
            if let Some(error) = &self.error {
                body = body.child(format!("error: {error}"));
            }
            if let Some(info) = &self.info {
                body = body.child(format!("info: {info}"));
            }
        } else {
            if !self.wizard {
                body = body.child(TextView::markdown(
                    "settings-section",
                    format!("## {}\n\n{}", page.title(), section_intro(page)),
                ));
            }
            if page == Page::Models && !self.wizard {
                // Models section (settings mode): the default-model summary
                // line then the provider card list with one inline editor at a
                // time. The three legacy default text fields were removed in
                // V2.1: the default is pinned per card via "设为默认".
                body = body.child(self.render_models_providers(cx));
            } else {
                if page == Page::Models {
                    // Read-only catalog directory (wizard mode keeps the
                    // original table form): every route the resolver knows,
                    // its wire protocol, whether a profile is configured and
                    // its credential state (key stored / missing / keyless).
                    let directory = qcode_kernel::provider_registry::ProviderRegistry::new(None)
                        .list_configurable_providers(&self.config);
                    body = body.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div().child(qcode_i18n::tr("gui.setup.provider_directory.title")),
                            )
                            .children(directory.into_iter().map(|row| {
                                // 凭证三态复用 `gui.setup.credential.*`：这里原先是
                                // 「已存 / 缺失 / 无需 key」的短说法，与 Provider 卡片上
                                // 的「凭证已配置 / 凭证缺失 / 无需密钥」是**同一个概念**。
                                // 留着两套只会让英文也分叉两次，所以统一到一套。
                                let credential =
                                    super::models::credential_text(row.credential_state);
                                let profile = if row.configured {
                                    qcode_i18n::tr("gui.setup.provider_directory.state.configured")
                                } else {
                                    qcode_i18n::tr(
                                        "gui.setup.provider_directory.state.catalog_default",
                                    )
                                };
                                qcode_i18n::trp(
                                    "gui.setup.provider_directory.line",
                                    &[
                                        row.route.as_str(),
                                        row.display_name.as_str(),
                                        row.protocol.as_str(),
                                        profile.as_ref(),
                                        credential.as_ref(),
                                    ],
                                )
                            })),
                    );
                }
                // Network & Sandbox 页分两段排布：沙箱（含审批）在上、网络出口
                // 在下，中间一条横线隔开。其余页面仍按 FIELDS 的定义顺序平铺。
                if page == Page::NetworkSandbox {
                    // 「网络出口」组随 `sandbox.network` 变化：只有代理启动
                    // （proxy/strict）时白名单、私有网段、未知主机策略和审计才有
                    // 执行者；off 由沙箱直接断网、open 直连裸网络，整组换成一行
                    // 说明，免得把死配置展示成可调项。旧写法 `[network] mode` /
                    // `enabled` 不展示：老文件的兼容由加载逻辑推导，保存不改写它们。
                    let network = self
                        .selects
                        .get("sandbox.network")
                        .cloned()
                        .unwrap_or_default();
                    body = body.child(group_heading(qcode_i18n::tr("gui.setup.group.sandbox")));
                    for path in forms::NETWORK_SANDBOX_SANDBOX_GROUP {
                        let Some(field) = forms::field_at(path) else {
                            continue;
                        };
                        body = body.child(self.render_field(field, cx));
                    }
                    body = body.child(div().h(px(1.0)).w_full().my_1().bg(cx.theme().border));
                    body = body.child(group_heading(qcode_i18n::tr("gui.setup.group.network")));
                    let egress = forms::network_egress_fields(&network);
                    if egress.is_empty() {
                        let reason = if network == "open" {
                            qcode_i18n::tr("gui.setup.network.open_note")
                        } else {
                            qcode_i18n::tr("gui.setup.network.off_note")
                        };
                        body = body.child(
                            div()
                                .py_1()
                                .text_size(crate::sp(crate::CAPTION_SIZE))
                                .text_color(cx.theme().muted_foreground)
                                .child(reason),
                        );
                    } else {
                        for path in egress {
                            let Some(field) = forms::field_at(path) else {
                                continue;
                            };
                            body = body.child(self.render_field(field, cx));
                        }
                    }
                } else {
                    for field in forms::fields_for(page) {
                        body = body.child(self.render_field(field, cx));
                        // web_search 已启用但缺必填项：警示紧跟在「搜索后端」切换
                        // 下面，避免沉在页面底部（下面还有密钥/命令/URL 三组输入）
                        // 被滚出视线。内核每次重建都会在日志里 WARN「the tool is
                        // not registered」，这里直接说清还缺什么；向导模式下
                        // `validate_page` 还会拦下「下一步」。
                        if field.path == ["search", "backend"] && page == Page::Search {
                            let (enabled, backend, api_key_env, api_key_command, base_url) =
                                search_form_values(self, cx);
                            if enabled
                                && !search_usable(
                                    backend,
                                    &api_key_env,
                                    &api_key_command,
                                    &base_url,
                                    &|key| std::env::var(key).ok(),
                                )
                            {
                                body = body.child(
                                    div()
                                        .w_full()
                                        .text_size(crate::sp(crate::CAPTION_SIZE))
                                        .text_color(cx.theme().danger)
                                        .child(search_missing_message(backend)),
                                );
                            }
                        }
                    }
                }
                for table in forms::tables_for(page) {
                    body = body.child(self.render_table(table, window, cx));
                }
            }
            for field in forms::GUI_FIELDS.iter().filter(|field| field.page == page) {
                body = body.child(self.render_field(field, cx));
            }
            // ADR-0110 §1: the 技能 page lists what was discovered, under the
            // three switches that decide where discovery looks. Settings mode
            // only — the wizard has no index yet.
            if !self.wizard && page == Page::Skills {
                body = body.child(self.render_skill_list(cx));
            }
            if !self.wizard && page == Page::Appearance {
                body = body.child(self.render_shell_environment_probe(cx));
            }
            if !self.wizard && matches!(page, Page::NetworkSandbox) {
                // ADR-0103 §3：措辞是事实，不是期望。换配置要重建整个 kernel，
                // 而重建只在所有会话空闲时发生（`shell/mod.rs` 的 `pending_rebuild`），
                // 所以「立即生效」从来不成立；原句是这么写的，已改。
                //
                // 另半句来自 ADR-0103 §4：即使换进去了，也是**对下一个进程**生效——
                // Landlock 是进程级不可逆降权，已经在跑的 `run_shell` 及其子孙不会
                // 因为这次收紧而失去已有权限。不说清这点，用户会以为「点了就安全了」。
                body = body.child(
                    "Sandbox and network settings are saved as you change them, and take effect \
                     once every session is idle — the kernel is rebuilt then, never mid-turn. \
                     Confinement applies to processes started after that: a `run_shell` already \
                     running keeps the grants it started with.",
                );
                // ADR-0104 §7: `strict` is the one combination that can never
                // assemble outside macOS. The select hides it for other backends,
                // but a file written before this rule could still carry it —
                // say so instead of letting assembly fail with a bare error.
                let mode = self
                    .selects
                    .get("sandbox.mode")
                    .cloned()
                    .unwrap_or_default();
                let network = self
                    .selects
                    .get("sandbox.network")
                    .cloned()
                    .unwrap_or_default();
                if network == "strict" && mode != "sandbox-exec" {
                    body = body.child(
                        div()
                            .text_size(crate::sp(crate::CAPTION_SIZE))
                            .text_color(cx.theme().muted_foreground)
                            .child(qcode_i18n::trp("gui.setup.network.strict_mode", &[&mode])),
                    );
                }
            }
        }

        let mut footer = div().flex().flex_row().gap_2().p_4();
        if self.wizard {
            footer = footer
                .child(
                    Button::new("setup-back")
                        .label(qcode_i18n::tr("gui.setup.action.back"))
                        .on_click(cx.listener(|this, _, _window, cx| this.back(cx))),
                )
                .child(
                    Button::new("setup-next")
                        .label(qcode_i18n::tr("gui.setup.action.next"))
                        .on_click(cx.listener(|this, _, _window, cx| this.next(cx))),
                )
                .child(
                    Button::new("setup-save")
                        .label(qcode_i18n::tr("gui.setup.save_and_start"))
                        .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                );
        } else {
            // Settings mode saves every change as it happens (per-section auto
            // save, design SETTINGS-UI-V2 §4.5); no Save button. 说明文字用小号
            // 灰色，弱化它是状态提示而不是可操作项。
            footer = footer.child(
                div()
                    .flex()
                    .items_center()
                    .text_size(crate::sp(crate::CAPTION_SIZE))
                    .text_color(cx.theme().muted_foreground)
                    .child(qcode_i18n::tr("gui.setup.autosave")),
            );
        }

        let mut steps = div().w(px(200.0)).h_full().flex().flex_col().gap_1().p_4();
        if self.wizard {
            for (index, item) in Page::ALL.iter().enumerate() {
                let marker = if index == self.page {
                    "▶"
                } else if index < self.page {
                    "✓"
                } else {
                    "·"
                };
                steps = steps.child(
                    Button::new(format!("setup-step-{index}"))
                        .label(format!("{marker} {index}. {}", item.title()))
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            this.page = index;
                            this.error = None;
                            cx.notify();
                        })),
                );
            }
        }
        let scroll = div()
            .flex()
            .flex_col()
            .flex_grow(1.0)
            .min_h_0()
            .min_w_0()
            .id(if self.wizard {
                "setup-scroll"
            } else {
                "settings-scroll"
            })
            .overflow_y_scroll()
            .child(body);
        let content = if self.wizard {
            div()
                .flex()
                .flex_row()
                .flex_grow(1.0)
                .min_h_0()
                .child(steps)
                .child(scroll)
                .into_any_element()
        } else {
            // Settings mode: a left nav rail (each page once; Welcome is
            // wizard-only, Review shows as About) next to the scrolling body.
            // Borderless ghost buttons: unselected on the window's own white
            // fill, selected with the grey active tint — no leading dots.
            // 左导航轨固定 180px 宽。`flex_shrink` 默认 1.0，不带这一句时，
            // 右侧正文内容一宽（Network & Sandbox 的宽输入框、About 的长行）
            // 就会把 rail 压缩变窄——正文可以收缩（scroll 有 min_w_0），
            // 导航轨不该跟着缩。
            let mut rail = div()
                .w(px(180.0))
                .h_full()
                .flex()
                .flex_shrink(0.0)
                .flex_col()
                .gap_1()
                .p_4();
            for (index, item) in Page::ALL.iter().enumerate() {
                if *item == Page::Welcome {
                    continue;
                }
                // 设置模式（非向导）里最后一页讲的是「关于本程序」，不是向导的
                // 「检查一遍」。文案另立 key：它和 `Page::Review` 的向导名字不同义。
                let title = if *item == Page::Review {
                    qcode_i18n::tr("gui.setup.page.about")
                } else {
                    item.title()
                };
                rail = rail.child(
                    Button::new(format!("settings-page-{index}"))
                        // 菜单项跟 `Ctrl+= / Ctrl+-` 缩放（`sp` 随全局字号轴放大），
                        // 与设置页其它文字保持一致；此前固定 `px` 导致缩放时
                        // 只有导航菜单不变。
                        .child(
                            div()
                                .min_w_0()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(crate::sp(13.0))
                                .child(title),
                        )
                        .ghost()
                        .h(px(36.0))
                        .selected(index == self.page)
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            this.page = index;
                            this.error = None;
                            cx.notify();
                        })),
                );
            }
            div()
                .flex()
                .flex_row()
                .flex_grow(1.0)
                .min_h_0()
                .child(rail)
                .child(scroll)
                .into_any_element()
        };

        // 设置模式的标题栏比主窗口高 10px，给「设置」标题上方多留一些空白；
        // 向导保持与主窗口同高（`TOOLBAR_H`）。
        let toolbar_h = if self.wizard {
            crate::render::TOOLBAR_H
        } else {
            crate::render::TOOLBAR_H + 10.0
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            // Escape closes the window, but only in settings mode: the wizard's Escape
            // would mean "cancel setup", which nobody asked for, so it gets no key
            // context and keeps the platform's default behaviour.
            .when(!self.wizard, |this| {
                this.key_context("Settings").on_action(cx.listener(
                    |this, _: &CloseSettingsShortcut, window, cx| {
                        // ADR-0110 §7: Escape steps out one layer. With the skill
                        // panel open it closes the panel and nothing else —
                        // 「Escape goes back」 is the gesture the user meant, and
                        // this is the only handler both hosts share (`run.rs`
                        // binds the key for the GUI's settings window; the
                        // wizard's own `run` binds nothing).
                        if this.dismiss_open_skill(cx) {
                            return;
                        }
                        // Same path as the X button: flush the pending edit first, and
                        // stay open (with the reason on screen) if the write failed.
                        if !this.prepare_to_close(cx) {
                            return;
                        }
                        crate::setup::close_settings_window(window, cx);
                    },
                ))
            })
            .child(
                // 自绘标题栏：与主窗口同高（`TOOLBAR_H`），去掉系统标题栏后由
                // 这里承担拖动与关闭。左侧标题（设置/向导页码），中间留白是
                // 拖拽区，右上角一个关闭按钮（macOS 左侧 pl(80) 给 traffic
                // lights 让位）。
                div()
                    .w_full()
                    .flex_shrink_0()
                    .h(px(toolbar_h))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_4()
                    // 设置模式用顶部内边距把整行内容（标题、按钮、关闭）一起下移，
                    // 保持三者垂直居中对齐，同时保留「设置」上方较大的留白。
                    .when(!self.wizard, |this| this.pt(px(8.0)))
                    .when(cfg!(target_os = "macos"), |this| this.pl(px(80.0)))
                    .child(if self.wizard {
                        div().text_size(crate::sp(18.0)).child(format!(
                            "Setup {}/{}",
                            self.page + 1,
                            Page::ALL.len()
                        ))
                    } else {
                        // 设置窗口标题固定为「设置」，不再跟随左侧导航动态切换。
                        // 比向导头部小一档，并向右让出一点间距。
                        div()
                            .text_size(crate::sp(16.0))
                            .pl_3()
                            .child(qcode_i18n::tr("gui.setup.window_title"))
                    })
                    .child(if self.wizard { page.title() } else { "".into() })
                    .child(crate::render::window_drag_region(window, cx))
                    .when(!self.wizard, |this| {
                        this.child(
                            Button::new("settings-open-config")
                                .label(qcode_i18n::tr("gui.setup.open_config_file"))
                                .outline()
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    if let Err(error) = open_in_editor(&this.path) {
                                        this.error = Some(error);
                                        cx.notify();
                                    }
                                })),
                        )
                    })
                    .child({
                        // 右上角关闭按钮。用显式 `on_click` 而不是只靠
                        // `window_control_area`：Linux 的 X11/Wayland 后端把
                        // hit-test 回调置空（`on_hit_test_window_control` 不消费），
                        // 只靠 window_control_area 的关闭按钮在 Linux 上点了没
                        // 反应。统一走应用的关闭路径（flush 待保存 → 隐藏后移除）。
                        let theme = cx.theme();
                        let fg = theme.foreground;
                        let danger = theme.danger;
                        let danger_foreground = theme.danger_foreground;
                        let danger_active = theme.danger_active;
                        div()
                            .id("window-control-close")
                            .flex()
                            .w(px(crate::render::TOOLBAR_H + 8.0))
                            .h(px(crate::render::TOOLBAR_H))
                            .flex_shrink_0()
                            .justify_center()
                            .items_center()
                            .text_color(fg)
                            .hover(move |style| style.bg(danger).text_color(danger_foreground))
                            .active(move |style| style.bg(danger_active))
                            .on_click(cx.listener(|_, _, window, cx| {
                                crate::setup::close_settings_window(window, cx);
                            }))
                            .child(
                                gpui_kit::component::Icon::new(
                                    gpui_kit::assets::IconName::WindowClose,
                                )
                                .with_size(gpui_kit::component::Size::Size(px(18.0))),
                            )
                            .into_any_element()
                    }),
            )
            .children(
                self.error
                    .as_ref()
                    .map(|error| div().px_4().child(format!("error: {error}"))),
            )
            .children(
                self.info
                    .as_ref()
                    .map(|info| div().px_4().child(format!("info: {info}"))),
            )
            .child(content)
            .child(footer)
            // Modal overlays (settings mode only): the provider edit dialog,
            // the 「添加模型」provider picker, the custom-provider declaration
            // dialog, the probe candidate picker and the delete confirmation.
            .child(self.render_provider_dialog(cx))
            .child(self.render_mcp_dialog(cx))
            .child(self.render_add_model_dialog(cx))
            .child(self.render_provider_picker(cx))
            .child(self.render_custom_card(cx))
            .child(self.render_probe_picker(window, cx))
            .child(self.render_delete_dialog(cx))
            .child(self.render_sandbox_blocked_dialog(cx))
            .child(self.render_language_restart_dialog(cx))
            // ADR-0110 §7: the skill content panel. Hangs here with the other
            // overlays so it covers the whole window.
            .child(self.render_open_skill_dialog(cx))
            // TEMPLATES.md §8: the 管理模板 dialog (imported on top with delete
            // buttons, built-in below) and its delete confirmation.
            .child(self.render_template_manager(cx))
            .child(self.render_template_delete_dialog(cx))
            // Ctrl+= / Ctrl+- (Cmd+= / Cmd+- on macOS) zoom the whole UI's text
            // while this window has focus; the key bindings are app-global, the
            // handlers are per-window (see `SetupView::zoom_font`).
            .on_action(cx.listener(|this, _: &crate::ZoomInShortcut, window, cx| {
                this.zoom_font(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::ZoomOutShortcut, window, cx| {
                this.zoom_font(-1, window, cx);
            }))
    }
}

/// One-line intro under the `## {title}` section header, shown for every
/// settings section (settings mode only).
fn section_intro(page: Page) -> std::borrow::Cow<'static, str> {
    use qcode_i18n::tr;
    match page {
        Page::Models => tr("gui.setup.section_intro.models"),
        Page::Agent => tr("gui.setup.section_intro.agent"),
        Page::NetworkSandbox => tr("gui.setup.section_intro.network_sandbox"),
        Page::Search => tr("gui.setup.section_intro.search"),
        Page::Mcp => tr("gui.setup.section_intro.mcp"),
        Page::Skills => tr("gui.setup.section_intro.skills"),
        Page::ApprovalPricing => tr("gui.setup.section_intro.approval_pricing"),
        Page::Appearance => tr("gui.setup.section_intro.appearance"),
        Page::Update => tr("gui.setup.section_intro.update"),
        // 欢迎页与确认页的标题下不写引言，不是「空字符串译文」。
        Page::Welcome | Page::Review => "".into(),
    }
}

/// 设置页分组的小标题（Network & Sandbox 用）：secondary 字号、半粗，
/// 与页头 `## 标题` 拉开层级。
fn group_heading(title: impl Into<gpui::SharedString>) -> Div {
    div()
        .pt_1()
        .text_size(crate::sp(crate::SECONDARY_SIZE))
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.into())
}

/// 字段标签的悬浮帮助 popover：标签文字本身就是 trigger（`hover_help` 受控），
/// 移开/Esc/点外部关闭。`help` 是**已翻译**的文本（数据表是 `const`，译不了
/// 语言，翻译在构造时做）。
fn help_popover(
    entity: Entity<SetupView>,
    key: String,
    label: std::borrow::Cow<'static, str>,
    help: std::borrow::Cow<'static, str>,
    open: bool,
) -> Popover {
    let open_entity = entity.clone();
    let hover_entity = entity.clone();
    let hover_key = key.clone();
    let id = format!("help-{key}");
    let trigger_id = format!("help-trigger-{key}");
    Popover::new(id)
        // 气泡在标签的下方、向右展开（`TopLeft` 把气泡左上角贴在 trigger
        // 左下角）：贴着文字读，不盖住字段控件。
        .anchor(Anchor::TopLeft)
        .offset(px(1.5))
        .appearance(false)
        .open(open)
        .on_open_change(move |open, _window, cx| {
            let entity = open_entity.clone();
            entity.update(cx, |view, cx| {
                if !*open {
                    view.hover_help = None;
                    cx.notify();
                }
            });
        })
        .trigger(HelpTrigger(
            div()
                .id(trigger_id)
                .w_full()
                .on_hover(move |hovered, _window, cx| {
                    let entity = hover_entity.clone();
                    let key = hover_key.clone();
                    entity.update(cx, |view, cx| {
                        if *hovered {
                            view.hover_help = Some(key.clone());
                        } else if view.hover_help.as_deref() == Some(key.as_str()) {
                            view.hover_help = None;
                        }
                        cx.notify();
                    });
                })
                .child(
                    TextView::markdown(format!("label-{key}"), label.clone())
                        .selectable(false)
                        .w_full(),
                ),
        ))
        .content(move |_state, _window, cx| {
            // 自绘提示框，不用 Tooltip 组件：它自带 `.m_3()`（12px margin，
            // tooltip.rs:118），那正是「offset 调成 0 仍有距离」的来源。正文
            // 用 caption 字号 + muted 灰，长文本在 max_w 内换行，不溢出右边框。
            div()
                .max_w(px(420.0))
                .bg(cx.theme().popover)
                .text_color(cx.theme().muted_foreground)
                .border_1()
                .border_color(cx.theme().border)
                .rounded(cx.theme().radius)
                .px_2()
                .py_1()
                .text_size(crate::sp(crate::CAPTION_SIZE))
                .child(help.clone())
                .into_any_element()
        })
}

impl SetupView {
    pub(crate) fn render_field(
        &self,
        field: &'static FieldSpec,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = field.path.join(".");
        let control = match field.kind {
            FieldKind::Bool => switch_cell(
                Switch::new(format!("switch-{key}"))
                    .checked(self.bools.get(&key).copied().unwrap_or(false))
                    .on_change({
                        let key = key.clone();
                        let entity = cx.entity();
                        move |checked, _window, cx| {
                            entity.update(cx, |view, cx| {
                                view.bools.insert(key.clone(), *checked);
                                view.auto_save(cx, AutoSaveKind::Scalar(field.path), false);
                                cx.notify();
                            });
                        }
                    }),
            )
            .into_any_element(),
            FieldKind::Select(_) => {
                let current = self.selects.get(&key).cloned().unwrap_or_default();
                // 候选可能依赖本机状态（`[terminal] shell` 要知道装了哪些
                // shell），所以由 `forms::select_options` 现算一份。
                let mut options = forms::select_options(field, &current);
                let entity = cx.entity();
                // ADR-0104 §7: `strict` needs `sandbox-exec` — the only backend
                // with a hard egress. Offering it for landlock/bwrap/… lets a
                // user pick a combination that fails at assembly, which is the
                // very thing the ADR exists to prevent, so it is hidden unless
                // the mode that can honour it is selected.
                if (field.path == ["sandbox", "network"] || field.path == ["network", "mode"])
                    && !forms::network_strict_allowed(
                        self.selects
                            .get("sandbox.mode")
                            .map(String::as_str)
                            .unwrap_or_default(),
                    )
                {
                    options.retain(|option| option.value != "strict");
                }
                let mut row = div().flex().flex_row().gap_1();
                for option in options.iter() {
                    let marker = if current == option.value {
                        "●"
                    } else {
                        "○"
                    };
                    let key = key.clone();
                    let value = option.value.clone();
                    let entity = entity.clone();
                    let mut button = Button::new(format!("select-{key}-{value}"))
                        .label(format!("{marker} {}", option.label));
                    // 悬停才给出完整路径：选项上写着 `zsh`，鼠标移上去才知道
                    // 它是哪一个 `zsh`（以及「自动探测」此刻会用到什么）。
                    if let Some(hint) = option.hint.clone() {
                        button = button.tooltip(hint);
                    }
                    row = row.child(button.on_click(move |_, _, cx| {
                        entity.update(cx, |view, cx| {
                            // `bwrap` needs bubblewrap installed: picking it
                            // without the package would fail at assembly
                            // with a bare error. Say so now, and leave the
                            // selection untouched until it is available.
                            if key == "sandbox.mode"
                                && value == "bwrap"
                                && !qcode_tools::sandbox::bwrap_installed()
                            {
                                view.sandbox_blocked_message =
                                    Some(qcode_i18n::tr("gui.setup.sandbox.bwrap_missing"));
                                cx.notify();
                                return;
                            }
                            view.selects.insert(key.clone(), value.clone());
                            view.auto_save(cx, AutoSaveKind::Scalar(field.path), false);
                            cx.notify();
                        });
                    }));
                }
                row.into_any_element()
            }
            FieldKind::Lines => {
                let Some(textarea) = self.textareas.get(&key) else {
                    return div().into_any_element();
                };
                Textarea::new(textarea)
                    .h(px(72.0))
                    .aria_label(qcode_i18n::tr(field.label))
                    .into_any_element()
            }
            _ => {
                let Some(input) = self.inputs.get(&key) else {
                    return div().into_any_element();
                };
                Input::new(input)
                    .aria_label(qcode_i18n::tr(field.label))
                    .into_any_element()
            }
        };
        // 全页统一的字段行：标签文字本身就是帮助气泡的 trigger，鼠标悬停
        // 弹出原来的帮助文案。不再有行内的问号圆圈。
        // 不能是 flex 容器：TextView 作为 flex 子项按内容宽度布局、不收缩
        // 换行。普通块级容器会让 TextView 填满标签列宽（行宽的 16%）并换行。
        let open = self.hover_help.as_deref() == Some(key.as_str());
        let help = help_popover(
            cx.entity(),
            key.clone(),
            qcode_i18n::tr(field.label),
            qcode_i18n::tr(field.help),
            open,
        );
        let label_block = div().w(relative(0.16)).flex_shrink(0.0).child(help);
        let control_block = div().flex_1().min_w_0().child(control);
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap_6()
            .py_1()
            .child(label_block)
            .child(control_block)
            .into_any_element()
    }

    /// A sandbox mode the machine cannot honour (e.g. `bwrap` without
    /// bubblewrap): a modal explains how to make it available, and the
    /// selection stays put. The modal is deliberately a plain overlay like the
    /// delete confirmation — the whole point is that the click changed nothing.
    pub(crate) fn render_sandbox_blocked_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(message) = self.sandbox_blocked_message.clone() else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let (popover, popover_fg, muted_color, border_color) = (
            theme.popover,
            theme.popover_foreground,
            theme.muted_foreground,
            theme.border,
        );
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            // 遮罩吃下 mouse-down，防点击穿透到背后页面；说明弹框不随遮罩
            // 点击关闭（要读完），关闭走弹框内按钮。
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _event, _window, _cx| {}))
            .child(
                div()
                    .w(px(520.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(px(10.0))
                    .bg(popover)
                    .border_1()
                    .border_color(border_color)
                    .p_4()
                    .text_color(popover_fg)
                    // 点击弹窗内部不冒泡到遮罩。
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _event, _window, cx| {
                            cx.stop_propagation();
                        }),
                    )
                    .child(qcode_i18n::tr("gui.setup.sandbox.unavailable"))
                    .child(
                        div()
                            .text_size(crate::sp(crate::SECONDARY_SIZE))
                            .text_color(muted_color)
                            .child(message),
                    )
                    .child(
                        div().flex().flex_row().justify_end().gap_2().child(
                            Button::new("close-sandbox-blocked")
                                .label(qcode_i18n::tr("gui.setup.sandbox.dismiss"))
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    this.sandbox_blocked_message = None;
                                    cx.notify();
                                })),
                        ),
                    ),
            )
            .into_any_element()
    }

    /// 「语言已保存，重启后生效」提示（ADR-0105 §9）：语言在进程启动那一刻定死，
    /// 运行期不重绘界面，所以切了 `[ui] language` 之后只能这样告知。
    pub(crate) fn render_language_restart_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.language_restart_hint {
            return div().into_any_element();
        }
        let theme = cx.theme();
        let (popover, popover_fg, muted_color, border_color) = (
            theme.popover,
            theme.popover_foreground,
            theme.muted_foreground,
            theme.border,
        );
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            // 遮罩吃下 mouse-down，防点击穿透到背后页面；关闭走弹框内按钮。
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _event, _window, _cx| {}))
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
                    // 点击弹窗内部不冒泡到遮罩。
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _event, _window, cx| {
                            cx.stop_propagation();
                        }),
                    )
                    .child(qcode_i18n::tr("gui.setup.language_restart.title"))
                    .child(
                        div()
                            .text_size(crate::sp(crate::SECONDARY_SIZE))
                            .text_color(muted_color)
                            .child(qcode_i18n::tr("gui.setup.language_restart.body")),
                    )
                    .child(
                        div().flex().flex_row().justify_end().gap_2().child(
                            Button::new("close-language-restart-hint")
                                .label(qcode_i18n::tr("gui.setup.language_restart.dismiss"))
                                .on_click(cx.listener(|this, _, _window, cx| {
                                    this.language_restart_hint = false;
                                    cx.notify();
                                })),
                        ),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_table(
        &mut self,
        table: &'static TableSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if table.grid {
            return self.render_grid_table(table, window, cx);
        }
        let key = table.path.join(".");
        // 设置模式下 MCP 是一行一台服务器的列表（`mcp_list_row`），字段在浮窗里
        // 改（`render_mcp_dialog`）；审批与计价是表格样式，在 `render_grid_table`
        // 里各自分查看态 / 编辑态。同一张表同一时刻只有一行能进编辑态
        // （`editing_row_in`），两张表互不影响。
        let commit_mode = !self.wizard && is_commit_table(&key);
        let editing = self.editing_row_in(&key).is_some();
        let rows = self
            .tables
            .get(&key)
            .map(|state| {
                state
                    .rows
                    .iter()
                    .map(|row| {
                        // 设置模式下 MCP 是列表：一行一台服务器，字段在浮窗里改
                        // （`render_mcp_dialog`）。卡片式放不下十来条字段，两台
                        // 服务器就把页面顶出屏幕。
                        if commit_mode {
                            return mcp_list_row(&key, row, editing, cx).into_any_element();
                        }
                        let mut card = div().flex().flex_col().gap_1().p_2();
                        for column in table.columns {
                            let control = match column.kind {
                                FieldKind::Bool => switch_cell(
                                    Switch::new(format!("table-{key}-{}-{}", row.id, column.key))
                                        .checked(*row.bools.get(column.key).unwrap_or(&false))
                                        .on_change({
                                            let table_key = key.clone();
                                            let column_key = column.key;
                                            let row_id = row.id;
                                            let entity = cx.entity();
                                            move |checked, _window, cx| {
                                                entity.update(cx, |view, cx| {
                                                    if let Some(table) =
                                                        view.tables.get_mut(&table_key)
                                                        && let Some(row) = table
                                                            .rows
                                                            .iter_mut()
                                                            .find(|row| row.id == row_id)
                                                    {
                                                        row.bools.insert(column_key, *checked);
                                                    }
                                                    cx.notify();
                                                });
                                            }
                                        }),
                                )
                                .into_any_element(),
                                FieldKind::Select(options) => {
                                    let current =
                                        row.selects.get(column.key).cloned().unwrap_or_default();
                                    let entity = cx.entity();
                                    let mut select = div().flex().flex_row().gap_1();
                                    for option in options {
                                        let marker = if current == *option { "●" } else { "○" };
                                        let table_key = key.clone();
                                        let column_key = column.key;
                                        let row_id = row.id;
                                        let value = option.to_string();
                                        let entity = entity.clone();
                                        select = select.child(
                                            Button::new(format!(
                                                "table-{key}-{}-{column_key}-{option}",
                                                row.id
                                            ))
                                            .label(format!("{marker} {option}"))
                                            .on_click(move |_, window, cx| {
                                                entity.update(cx, |view, cx| {
                                                    // 协议列切换联动 base_url（同编辑
                                                    // 弹框）：仍是旧协议包默认端点就换到
                                                    // 新协议默认，自定义端点不动。
                                                    let mut link = None;
                                                    if let Some(table) =
                                                        view.tables.get_mut(&table_key)
                                                        && let Some(row) = table
                                                            .rows
                                                            .iter_mut()
                                                            .find(|row| row.id == row_id)
                                                    {
                                                        if column_key == "protocol" {
                                                            let previous = row
                                                                .selects
                                                                .insert(column_key, value.clone());
                                                            if previous.as_deref()
                                                                != Some(value.as_str())
                                                            {
                                                                link = Some((
                                                                    previous.unwrap_or_default(),
                                                                    value.clone(),
                                                                ));
                                                            }
                                                        } else {
                                                            row.selects
                                                                .insert(column_key, value.clone());
                                                        }
                                                    }
                                                    if let Some((previous, next)) = link {
                                                        view.sync_provider_endpoint(
                                                            row_id, &previous, &next, window, cx,
                                                        );
                                                    }
                                                    cx.notify();
                                                });
                                            }),
                                        );
                                    }
                                    select.into_any_element()
                                }
                                FieldKind::Lines => {
                                    let Some(textarea) = row.textareas.get(column.key) else {
                                        continue;
                                    };
                                    Textarea::new(textarea)
                                        .h(px(72.0))
                                        .aria_label(qcode_i18n::tr(column.label))
                                        .into_any_element()
                                }
                                _ => {
                                    let Some(input) = row.cells.get(column.key) else {
                                        continue;
                                    };
                                    Input::new(input)
                                        .aria_label(qcode_i18n::tr(column.label))
                                        .into_any_element()
                                }
                            };
                            card = card.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().child(qcode_i18n::tr(column.label)))
                                    .child(control),
                            );
                        }
                        if table.path == ["providers"]
                            && let Some(secret) = row.cells.get("__key")
                        {
                            let key_row_id = row.id;
                            card = card.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div().child(qcode_i18n::tr("gui.setup.provider_key_label")),
                                    )
                                    .child(
                                        Input::new(secret).aria_label(qcode_i18n::tr(
                                            "gui.setup.provider_key_aria",
                                        )),
                                    )
                                    .child(
                                        Button::new(format!("store-key-{key}-{key_row_id}"))
                                            .label(qcode_i18n::tr("gui.setup.store_key"))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.store_provider_key(key_row_id, window, cx);
                                            })),
                                    ),
                            );
                        }
                        let table_key = key.clone();
                        let row_id = row.id;
                        card.child(
                            Button::new(format!("remove-{key}-{row_id}"))
                                .label(qcode_i18n::tr("gui.setup.action.remove"))
                                .on_click(cx.listener(move |this, _, _window, cx| {
                                    this.remove_row(&table_key, row_id, cx);
                                })),
                        )
                        .into_any_element()
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let table_key = key.clone();
        // 「MCP 服务器」标题行：左边标题，右边是这一页的两个动作「＋ 添加」
        // 与「管理模板」（TEMPLATES.md §8 的对话框入口），`justify_between`
        // 把动作推到行尾；标题下面再用一条灰线把标题与服务器列表分开。
        //
        // 两个按钮原先都在表底、挤在说明文字下面，而每张服务器卡片有十来个
        // 字段、很长，「添加」被顶到页面最下方很难看见；模型页把「＋ 添加
        // 模型/供应商」放在列表上方，这里跟它对齐（「入口在列表上方」）。
        let mcp_table = table.path == ["mcp", "servers"];
        let manage_in_title = mcp_table && !self.wizard;
        let mut title_row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .gap_2()
            .child(div().child(qcode_i18n::tr(table.title)));
        if mcp_table {
            let add_key = key.clone();
            let mut actions = div().flex().flex_row().items_center().gap_2().child(
                Button::new(format!("add-{key}"))
                    .label(qcode_i18n::tr("gui.setup.table.add_row"))
                    .when(editing, |button| button.disabled(true))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let spec = forms::TABLES
                            .iter()
                            .find(|spec| spec.path.join(".") == add_key)
                            .expect("table spec");
                        this.add_row(spec, window, cx);
                    })),
            );
            if manage_in_title {
                actions = actions.child(
                    Button::new(format!("manage-template-{key}"))
                        .label(qcode_i18n::tr("gui.setup.manage_template"))
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            this.open_template_manager(qcode_kernel::template::Kind::Mcp, cx);
                        })),
                );
            }
            title_row = title_row.child(actions);
        }
        let mut table_view = div().flex().flex_col().gap_2().child(title_row);
        if mcp_table {
            table_view = table_view.child(div().h(px(1.0)).w_full().bg(cx.theme().border));
        }
        if mcp_table && commit_mode {
            // 表头与列表行同一套列宽（`MCP_NAME_WIDTH` / `flex_1` /
            // `MCP_ENABLED_WIDTH` / `MCP_ACTION_WIDTH`），底色沿用表格样式的
            // `table_head`：几台服务器并排时对得上号。
            table_view = table_view.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .px_2()
                    .py_1()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().table_head)
                    .text_color(cx.theme().table_head_foreground)
                    .text_size(crate::sp(crate::CAPTION_SIZE))
                    .child(
                        div()
                            .w(px(MCP_NAME_WIDTH))
                            .min_w_0()
                            .child(qcode_i18n::tr("gui.setup.spec.mcp.servers.col.name")),
                    )
                    .child(
                        div()
                            .w(px(MCP_TRANSPORT_WIDTH))
                            .child(qcode_i18n::tr("gui.setup.spec.mcp.servers.col.transport")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(qcode_i18n::tr("gui.setup.mcp.col_target")),
                    )
                    .child(
                        div()
                            .w(px(MCP_ENABLED_WIDTH))
                            .child(qcode_i18n::tr("gui.setup.spec.mcp.servers.col.enabled")),
                    )
                    .child(
                        div()
                            .w(px(MCP_ACTION_WIDTH))
                            .child(qcode_i18n::tr("gui.setup.table.actions")),
                    ),
            );
        }
        table_view = table_view.children(rows);
        if table.path == ["mcp", "servers"] {
            // 说明文字限制在表格宽度内并允许换行，避免单行长文本撑大设置框。
            table_view = table_view.child(
                div()
                    .w_full()
                    .text_size(crate::sp(crate::CAPTION_SIZE))
                    .text_color(cx.theme().muted_foreground)
                    .child(
                        "MCP env values are stored in config.toml. Prefer a minimal-scope token; Keychain-backed MCP secrets are not implemented yet.",
                    ),
            );
        }
        if table.path == ["providers"] {
            let mut presets = div().flex().flex_row().gap_1();
            for entry in qcode_kernel::config::catalog_entries() {
                let route = entry.route;
                presets = presets.child(
                    Button::new(format!("preset-{route}"))
                        .label(format!("Add {}", entry.display_name))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.add_provider_preset(route, window, cx);
                        })),
                );
            }
            table_view = table_view.child(presets);
        }
        if !mcp_table {
            // MCP 表的「＋ 添加」在标题行（见上），其余卡片表仍在表底放一个。
            table_view = table_view.child(
                Button::new(format!("add-{key}"))
                    .label(qcode_i18n::tr("gui.setup.add_custom_row"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let spec = forms::TABLES
                            .iter()
                            .find(|spec| spec.path.join(".") == table_key)
                            .expect("table spec");
                        this.add_row(spec, window, cx);
                    })),
            );
        }
        if !manage_in_title && (table.path == ["mcp", "servers"] || table.path == ["providers"]) {
            // TEMPLATES.md §8: settings mode manages templates through one
            // dialog — imported on top with delete buttons, the built-in ones
            // below. The wizard has no manager dialog, so it keeps the one-shot
            // import button for first-run users.
            let key_import = key.clone();
            let kind = if table.path == ["mcp", "servers"] {
                qcode_kernel::template::Kind::Mcp
            } else {
                qcode_kernel::template::Kind::Llm
            };
            if self.wizard {
                table_view = table_view.child(
                    Button::new(format!("import-{key_import}"))
                        .label(qcode_i18n::tr("gui.setup.import_template"))
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            #[cfg(not(target_os = "windows"))]
                            {
                                let message = match crate::platform::pick_file() {
                                    Ok(Some(path)) => {
                                        match qcode_kernel::template::import_template(
                                            &path,
                                            &this.data_dir,
                                        ) {
                                            Ok(template) => qcode_i18n::trp(
                                                "gui.setup.imported_template",
                                                &[template.kind.as_str(), template.id.as_str()],
                                            ),
                                            Err(error) => qcode_i18n::trp(
                                                "gui.setup.import_error",
                                                &[error.to_string().as_str()],
                                            ),
                                        }
                                    }
                                    Ok(None) => return,
                                    Err(error) => {
                                        qcode_i18n::trp("gui.setup.import_error", &[error.as_str()])
                                    }
                                };
                                this.saved_notice = Some(message);
                                cx.notify();
                            }
                            // Windows：GPUI 后台线程对话框，异步回传。
                            #[cfg(target_os = "windows")]
                            {
                                let _ = this;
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
                                        let message = match qcode_kernel::template::import_template(
                                            &path,
                                            &setup.data_dir,
                                        ) {
                                            Ok(template) => qcode_i18n::trp(
                                                "gui.setup.imported_template",
                                                &[template.kind.as_str(), template.id.as_str()],
                                            ),
                                            Err(error) => qcode_i18n::trp(
                                                "gui.setup.import_error",
                                                &[error.to_string().as_str()],
                                            ),
                                        };
                                        setup.saved_notice = Some(message);
                                        cx.notify();
                                    });
                                })
                                .detach();
                            }
                        })),
                );
            } else {
                table_view = table_view.child(
                    Button::new(format!("manage-template-{key_import}"))
                        .label(qcode_i18n::tr("gui.setup.manage_template"))
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            this.open_template_manager(kind, cx);
                        })),
                );
            }
        }
        table_view.into_any_element()
    }
}

/// 表格样式的一行所需的数据快照。输入控件是 `Entity` 句柄（`clone` 只加引用
/// 计数），选择值先拷出来——渲染时不必一路借着 `self.tables`。
struct GridRow {
    id: u64,
    cells: BTreeMap<&'static str, Entity<InputState>>,
    textareas: BTreeMap<&'static str, Entity<TextareaState>>,
    bools: BTreeMap<&'static str, bool>,
    selects: BTreeMap<&'static str, String>,
    /// 查看态 / 编辑态，以及查看态要显示的已提交值与行内错误。
    mode: RowMode,
    snapshot: Option<RowSnapshot>,
    error: Option<String>,
}

/// 表格样式里行尾按钮那一列占的宽度：查看态「编辑」+「移除」，编辑态
/// 「保存」+「取消」，比原来只有一个「移除」宽一倍。
const GRID_ACTION_WIDTH: f32 = 150.0;

/// MCP 列表的列宽：名称、传输、启用状态、动作（「命令 / 地址」那一列吃剩下的
/// `flex_1`）。表头（`render_table` 里那行灰底）与每一行（`mcp_list_row`）用
/// 同一套，否则两行对不齐。
const MCP_NAME_WIDTH: f32 = 180.0;
const MCP_TRANSPORT_WIDTH: f32 = 72.0;
const MCP_ENABLED_WIDTH: f32 = 64.0;
const MCP_ACTION_WIDTH: f32 = 160.0;

impl SetupView {
    /// 表格样式（`TableSpec::grid`）：表头是列名，一条记录一行，行尾动作按钮；
    /// 标题行右边的「添加」加一空白行（`add_row` 保证不叠出第二张空行）。
    ///
    /// 与卡片样式（`render_table` 的另一条路）的差别只在排布：卡片是「字段名
    /// 在上、控件在下」逐行堆叠，字段多（providers / mcp）时才好读；审批与计价
    /// 这两张表字段少又固定，表头一次说清，行与行之间可以横向对照。
    pub(crate) fn render_grid_table(
        &mut self,
        table: &'static TableSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = table.path.join(".");
        let commit_mode = !self.wizard && is_commit_table(&key);
        let editing = self.editing_row_in(&key).is_some();
        let muted = cx.theme().muted_foreground;

        // 表头吃掉主题的 table_head 底色（浅灰）与 table_head_foreground 字色：
        // 一行灰底标题就把「这是一张表」说清楚了，也和真表组件同一套配色。
        let mut header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(cx.theme().radius)
            .bg(cx.theme().table_head)
            .text_color(cx.theme().table_head_foreground);
        for column in table.columns {
            header = header.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(crate::sp(crate::CAPTION_SIZE))
                    .child(qcode_i18n::tr(column.label)),
            );
        }
        header = header.child(
            div()
                .w(px(GRID_ACTION_WIDTH))
                .child(qcode_i18n::tr("gui.setup.table.actions")),
        );

        let rows: Vec<GridRow> = self
            .tables
            .get(&key)
            .map(|state| {
                state
                    .rows
                    .iter()
                    .map(|row| GridRow {
                        id: row.id,
                        cells: row.cells.clone(),
                        textareas: row.textareas.clone(),
                        bools: row.bools.clone(),
                        selects: row.selects.clone(),
                        mode: row.mode,
                        snapshot: row.committed.clone(),
                        error: row.error.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let mut lines: Vec<AnyElement> = Vec::with_capacity(rows.len());
        for row in rows {
            // 行间一条 table_row_border 发丝线，横向对照时不容易串行。
            let mut line = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .border_b_1()
                .border_color(cx.theme().table_row_border);
            let viewing = commit_mode && row.mode == RowMode::View;
            for column in table.columns {
                let label = qcode_i18n::tr(column.label);
                let control: AnyElement = if viewing {
                    div()
                        .child(view_cell_text(&key, column, row.snapshot.as_ref()))
                        .into_any_element()
                } else if forms::is_model_picker_column(&key, column.key) {
                    let current = row.selects.get(column.key).cloned().unwrap_or_default();
                    self.model_picker_cell(&key, row.id, current, window, cx)
                } else {
                    match column.kind {
                        FieldKind::Bool => switch_cell(
                            Switch::new(format!("table-{key}-{}-{}", row.id, column.key))
                                .checked(*row.bools.get(column.key).unwrap_or(&false))
                                .on_change({
                                    let table_key = key.clone();
                                    let column_key = column.key;
                                    let row_id = row.id;
                                    let entity = cx.entity();
                                    move |checked, _window, cx| {
                                        entity.update(cx, |view, cx| {
                                            if let Some(table) = view.tables.get_mut(&table_key)
                                                && let Some(row) = table
                                                    .rows
                                                    .iter_mut()
                                                    .find(|row| row.id == row_id)
                                            {
                                                row.bools.insert(column_key, *checked);
                                            }
                                            cx.notify();
                                        });
                                    }
                                }),
                        )
                        .into_any_element(),
                        FieldKind::Select(options) => {
                            let current = row.selects.get(column.key).cloned().unwrap_or_default();
                            self.grid_select_cell(&key, row.id, column.key, options, current, cx)
                        }
                        FieldKind::Lines => match row.textareas.get(column.key) {
                            Some(textarea) => Textarea::new(textarea)
                                .h(px(64.0))
                                .aria_label(label)
                                .into_any_element(),
                            None => div().into_any_element(),
                        },
                        _ => match row.cells.get(column.key) {
                            Some(input) => Input::new(input).aria_label(label).into_any_element(),
                            None => div().into_any_element(),
                        },
                    }
                };
                line = line.child(div().flex_1().min_w_0().child(control));
            }
            line = line.child(div().w(px(GRID_ACTION_WIDTH)).child(if commit_mode {
                row_actions(&key, row.id, row.mode, row.error.as_deref(), editing, cx)
            } else {
                let table_key = key.clone();
                let row_id = row.id;
                Button::new(format!("remove-{key}-{row_id}"))
                    .label(qcode_i18n::tr("gui.setup.action.remove"))
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.remove_row(&table_key, row_id, cx);
                    }))
                    .into_any_element()
            }));
            lines.push(line.into_any_element());
        }

        let table_key = key.clone();
        // 标题行：左边表名，右边「＋ 添加」——与 MCP 页同一套排法（入口在列表
        // 上方）。放在表底时行一多按钮就被顶到屏幕外，和表本身分家。
        let title_row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .gap_2()
            .child(
                // 表名加粗；单位说明（「（美元 / 百万 token）」）跟在后面，用不加
                // 粗的小字，免得把一整句都顶成标题。
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(qcode_i18n::tr(table.title)),
                    )
                    .children(table.title_unit.map(|unit| {
                        div()
                            .text_size(crate::sp(crate::CAPTION_SIZE))
                            .text_color(muted)
                            .child(qcode_i18n::tr(unit))
                    })),
            )
            .child(
                Button::new(format!("add-{key}"))
                    .label(qcode_i18n::tr("gui.setup.table.add_row"))
                    .when(editing, |button| button.disabled(true))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let spec = forms::TABLES
                            .iter()
                            .find(|spec| spec.path.join(".") == table_key)
                            .expect("table spec");
                        this.add_row(spec, window, cx);
                    })),
            );
        let mut table_view = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(title_row)
            .child(header)
            .children(lines);
        if let Some(help) = table.help {
            table_view = table_view.child(
                div()
                    .w_full()
                    .text_size(crate::sp(crate::CAPTION_SIZE))
                    .text_color(muted)
                    .child(qcode_i18n::tr(help)),
            );
        }
        table_view.into_any_element()
    }

    /// 表格样式里的「选择一列」（`FieldKind::Select`）：下拉弹层，触发按钮显示
    /// 当前值。单元格太窄，摆不下一排 `● allow ○ ask ○ deny` 的按钮。
    fn grid_select_cell(
        &mut self,
        table_key: &str,
        row_id: u64,
        column_key: &'static str,
        options: &'static [&'static str],
        current: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entity = cx.entity();
        let table_key = table_key.to_string();
        Popover::new(format!("grid-select-{table_key}-{row_id}-{column_key}"))
            .anchor(Anchor::TopLeft)
            .appearance(true)
            .overlay_closable(true)
            .trigger(
                Button::new(format!(
                    "grid-select-trigger-{table_key}-{row_id}-{column_key}"
                ))
                .label(current.clone())
                .dropdown_caret(true),
            )
            .content(move |_state, _window, cx| {
                let mut list = div().flex().flex_col().gap_1();
                for option in options {
                    let marker = if current == *option { "●" } else { "○" };
                    let entity = entity.clone();
                    let table_key = table_key.clone();
                    let value = option.to_string();
                    let dismiss = cx.entity().downgrade();
                    list = list.child(
                        div()
                            .id(format!(
                                "grid-select-{table_key}-{row_id}-{column_key}-{option}"
                            ))
                            .h(px(26.0))
                            .px_2()
                            .flex()
                            .flex_row()
                            .items_center()
                            .cursor_pointer()
                            .rounded(cx.theme().radius)
                            .hover(|style| style.bg(cx.theme().muted))
                            .child(format!("{marker} {option}"))
                            .on_click(move |_, window, cx| {
                                entity.update(cx, |view, cx| {
                                    if let Some(table) = view.tables.get_mut(&table_key)
                                        && let Some(row) =
                                            table.rows.iter_mut().find(|row| row.id == row_id)
                                    {
                                        row.selects.insert(column_key, value.clone());
                                    }
                                    cx.notify();
                                });
                                if let Some(state) = dismiss.upgrade() {
                                    state.update(cx, |state, cx| state.dismiss(window, cx));
                                }
                            }),
                    );
                }
                list.into_any_element()
            })
            .into_any_element()
    }

    /// 计价表的模型单元格：搜索式的模型选择器，候选是**去重后的模型 id** 扁平
    /// 列表（`pricing_model_options`）——计价表的键就是 id 本身，与 provider
    /// 无关，所以这里没有 provider 分组。候选不过滤缺凭证的 provider：设置页
    /// 里正在配、还没填密钥的套餐也要能选到。选中值是 id 原样。
    fn model_picker_cell(
        &mut self,
        table_key: &str,
        row_id: u64,
        current: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.price_picker_search.is_none() {
            let search = input(
                window,
                cx,
                String::new(),
                &qcode_i18n::tr("ui.field.search_model"),
            );
            self._input_subscriptions.push(cx.subscribe(
                &search,
                |view, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        view.price_picker_query = input.read(cx).value().to_string();
                        cx.notify();
                    }
                },
            ));
            self.price_picker_search = Some(search);
        }
        let search = self.price_picker_search.clone().expect("created above");
        // 候选来自**当前草稿**（`self.config` 随保存刷新），只读配置不探测端点。
        // 计价表的键是模型 id，与 provider 无关：去重的扁平列表，没有分组。
        let models = crate::pricing_model_options(&self.config);
        let query = self.price_picker_query.trim().to_lowercase();
        // 宽度跟着最长的模型 id 走，而不是固定 280px：几个短 id 的列表铺满
        // 半屏只是留白。12px 字号下一个 ASCII 字符约 7px，再加上行内左右
        // padding（`px_2`，8+8）、文字与勾之间的 `gap_2`（8）和那个 xsmall 勾
        // 本身，余几像素；灌底的 id 仍以上限 280px 截住。
        let longest = models
            .iter()
            .map(|model| model.chars().count())
            .max()
            .unwrap_or(0);
        let width = (longest as f32 * 7.0 + 46.0).clamp(120.0, 280.0);
        let muted = cx.theme().muted_foreground;
        let label = if current.is_empty() {
            qcode_i18n::tr("gui.setup.pricing.model_placeholder").into_owned()
        } else {
            current.clone()
        };
        let entity = cx.entity();
        let table_key = table_key.to_string();
        let open_entity = entity.clone();
        let open_search = search.clone();
        Popover::new(format!("model-picker-{table_key}-{row_id}"))
            .anchor(Anchor::TopLeft)
            .appearance(true)
            .overlay_closable(true)
            .trigger(
                Button::new(format!("model-picker-trigger-{table_key}-{row_id}"))
                    .label(label)
                    .dropdown_caret(true),
            )
            .on_open_change(move |open, window, cx| {
                if *open {
                    open_search.update(cx, |state, cx| state.set_value("", window, cx));
                    open_entity.update(cx, |view, cx| {
                        view.price_picker_query.clear();
                        cx.notify();
                    });
                }
            })
            .content(move |_state, _window, cx| {
                let mut list = div()
                    .id(format!("model-picker-list-{table_key}-{row_id}"))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .w(px(width))
                    .max_h(px(260.0))
                    .overflow_y_scroll()
                    .child(Input::new(&search).aria_label(qcode_i18n::tr("ui.field.search_model")));
                let mut shown = 0usize;
                for model in &models {
                    if !query.is_empty() && !model.to_lowercase().contains(&query) {
                        continue;
                    }
                    shown += 1;
                    let entity = entity.clone();
                    let table_key = table_key.clone();
                    let value = model.clone();
                    let selected = *model == current;
                    let dismiss = cx.entity().downgrade();
                    list = list.child(
                        div()
                            .id(format!("model-picker-option-{table_key}-{row_id}-{value}"))
                            .h(px(26.0))
                            .px_2()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .rounded(cx.theme().radius)
                            .when(selected, |this| {
                                this.bg(cx.theme().tokens.accent)
                                    .text_color(cx.theme().accent_foreground)
                            })
                            .when(!selected, |this| {
                                this.hover(|style| style.bg(cx.theme().muted))
                            })
                            // 与 MCP 列表行同一号（`CODE_SIZE`，12px）、浅一档的
                            // 灰：这里是一串待选的 id，不该比正文更抢眼；选中那
                            // 行仍用 accent 上的前景色，保证在蓝底上读得清。
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(crate::sp(crate::CODE_SIZE))
                                    .text_color(if selected {
                                        cx.theme().accent_foreground
                                    } else {
                                        muted
                                    })
                                    .child(model.clone()),
                            )
                            .when(selected, |this| {
                                this.child(
                                    gpui_kit::component::Icon::new(
                                        gpui_kit::assets::IconName::Check,
                                    )
                                    .xsmall()
                                    .text_color(cx.theme().accent_foreground),
                                )
                            })
                            .on_click(move |_, window, cx| {
                                entity.update(cx, |view, cx| {
                                    if let Some(table) = view.tables.get_mut(&table_key)
                                        && let Some(row) =
                                            table.rows.iter_mut().find(|row| row.id == row_id)
                                    {
                                        row.selects.insert("model", value.clone());
                                    }
                                    cx.notify();
                                });
                                if let Some(state) = dismiss.upgrade() {
                                    state.update(cx, |state, cx| state.dismiss(window, cx));
                                }
                            }),
                    );
                }
                if shown == 0 {
                    list = list.child(
                        div()
                            .px_2()
                            .py_1()
                            .text_size(crate::sp(crate::CAPTION_SIZE))
                            .text_color(muted)
                            .child(qcode_i18n::tr(if models.is_empty() {
                                "gui.setup.pricing.no_models"
                            } else {
                                "gui.setup.pricing.no_match"
                            })),
                    );
                }
                list.into_any_element()
            })
            .into_any_element()
    }
}
impl SetupView {
    /// The Appearance page's `采样一次` button (ADR-0064).
    ///
    /// A sample runs the login shell, which takes up to `env_timeout_ms`;
    /// doing that on the UI thread would freeze the window, so it goes to a
    /// worker thread and the summary arrives through a channel. Nothing is
    /// persisted — this only tells the user what `run_shell` would see.
    pub(crate) fn probe_shell_environment(&mut self, cx: &mut Context<Self>) {
        if self.shell_probe_rx.is_some() {
            return;
        }
        let settings = self.config.shell.clone();
        if settings.env_sampling == qcode_tools::shell_env::EnvSampling::Off {
            self.shell_probe_note = Some(qcode_i18n::tr("gui.setup.shell_probe.off").to_string());
            cx.notify();
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let cache = qcode_tools::shell_env::ShellEnvCache::new(settings);
            let sample = cache.current();
            let report = cache.last_report().unwrap_or_default();
            let message = match sample {
                Some(sample) => qcode_i18n::trp(
                    "gui.setup.shell_probe.summary",
                    &[
                        sample.program().display().to_string(),
                        sample.len().to_string(),
                        report.duration_ms.to_string(),
                        if report.cached {
                            qcode_i18n::tr("gui.setup.shell_probe.cached").to_string()
                        } else {
                            String::new()
                        },
                    ],
                ),
                None => qcode_i18n::trp(
                    "gui.setup.shell_probe.failed",
                    &[report.error.unwrap_or_else(|| {
                        qcode_i18n::tr("gui.setup.shell_probe.unknown_cause").to_string()
                    })],
                ),
            };
            let _ = tx.send(message);
        });
        self.shell_probe_rx = Some(rx);
        self.shell_probe_note = Some(qcode_i18n::tr("gui.setup.shell_probe.running").to_string());
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                let done = this.update(cx, |view, cx| {
                    if view.closing {
                        view.shell_probe_rx = None;
                        return true;
                    }
                    match view
                        .shell_probe_rx
                        .as_ref()
                        .map(std::sync::mpsc::Receiver::try_recv)
                    {
                        Some(Ok(message)) => {
                            view.shell_probe_rx = None;
                            view.shell_probe_note = Some(message);
                            cx.notify();
                            true
                        }
                        Some(Err(std::sync::mpsc::TryRecvError::Empty)) => false,
                        _ => {
                            view.shell_probe_rx = None;
                            view.shell_probe_note = Some(
                                qcode_i18n::tr("gui.setup.shell_probe.interrupted").to_string(),
                            );
                            cx.notify();
                            true
                        }
                    }
                });
                if done.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
    }

    /// The button and its one-line result, shown under the `[shell]` fields.
    pub(crate) fn render_shell_environment_probe(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut row = div().flex().flex_row().items_center().gap_2().child(
            Button::new("shell-env-probe")
                .label(qcode_i18n::tr("gui.setup.shell_probe.action"))
                .on_click(cx.listener(|this, _, _window, cx| {
                    this.probe_shell_environment(cx);
                })),
        );
        if let Some(note) = &self.shell_probe_note {
            row = row.child(note.clone());
        }
        row.into_any_element()
    }

    /// MCP 服务器编辑浮窗（设置模式）：新增与编辑都走它。
    ///
    /// 行在编辑态时显示：字段是草稿，「保存」走 `commit_row`（加载路径校验 +
    /// 一次整份写盘），「取消」走 `cancel_row`（回滚；新加的行直接丢掉）。
    pub(crate) fn render_mcp_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.wizard {
            return div().into_any_element();
        }
        let Some(row_id) = self.editing_row_in("mcp.servers") else {
            return div().into_any_element();
        };
        let Some(table) = forms::TABLES
            .iter()
            .find(|table| table.path == ["mcp", "servers"])
        else {
            return div().into_any_element();
        };
        let Some(row) = self.row_at("mcp.servers", row_id) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let (popover, popover_fg, border_color, danger_color) = (
            theme.popover,
            theme.popover_foreground,
            theme.border,
            theme.danger,
        );
        let name = row
            .committed
            .as_ref()
            .and_then(|snapshot| snapshot.cells.get("name"))
            .map(|name| name.trim().to_string())
            .unwrap_or_default();
        let title = if name.is_empty() {
            qcode_i18n::tr("gui.setup.mcp.new_title").to_string()
        } else {
            qcode_i18n::trp("gui.setup.mcp.edit_title", &[name.as_str()]).to_string()
        };
        let http = row.selects.get("transport").map(String::as_str) == Some("http");
        let mut body = div().flex().flex_col().gap_3();
        for column in table.columns {
            // 只画当前传输用得上的那几格：`url`/令牌/请求头属于远程，`command`/
            // 参数/环境变量/授权属于本地（`forms::mcp_column_visible`）。
            if !forms::mcp_column_visible(column.key, http) {
                continue;
            }
            if let Some(field) = self.render_mcp_field(row, column, cx) {
                body = body.child(field);
            }
        }
        let mut footer = div().flex().flex_row().items_center().gap_2();
        if let Some(error) = &row.error {
            footer = footer.child(
                div()
                    .flex_1()
                    .text_size(crate::sp(crate::CAPTION_SIZE))
                    .text_color(danger_color)
                    .child(error.clone()),
            );
        } else {
            footer = footer.child(div().flex_grow(1.0));
        }
        let cancel_id = row_id;
        let save_id = row_id;
        footer = footer
            .child(
                Button::new("cancel-mcp-edit")
                    .label(qcode_i18n::tr("ui.action.cancel"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.cancel_row("mcp.servers", cancel_id, window, cx);
                    })),
            )
            .child(
                Button::new("save-mcp-edit")
                    .label(qcode_i18n::tr("ui.action.save"))
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        let _ = this.commit_row("mcp.servers", save_id, cx);
                    })),
            );

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            // 遮罩吃下 mouse-down，防点击穿透到背后页面；编辑类弹框不随遮罩
            // 点击关闭（会丢未保存的草稿），关闭走弹框里的「取消」/「保存」。
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _event, _window, _cx| {}))
            .child(
                div()
                    .w(px(520.0))
                    .max_h(relative(0.9))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(px(10.0))
                    .bg(popover)
                    .border_1()
                    .border_color(border_color)
                    .p_4()
                    .text_color(popover_fg)
                    .on_mouse_down(MouseButton::Left, cx.listener(|_, _event, _window, _cx| {}))
                    .child(div().child(title))
                    .child(
                        div()
                            .id("mcp-dialog-scroll")
                            .flex_1()
                            .min_h(px(0.0))
                            .flex()
                            .flex_col()
                            .gap_3()
                            .overflow_y_scroll()
                            .child(body),
                    )
                    .child(footer),
            )
            .into_any_element()
    }

    /// MCP 浮窗里的一列：标签在上、控件在下（与 Provider 弹框同一种排法）。
    fn render_mcp_field(
        &self,
        row: &RowState,
        column: &forms::ColumnSpec,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let key = "mcp.servers";
        let control = match column.kind {
            FieldKind::Bool => switch_cell(
                Switch::new(format!("table-{key}-{}-{}", row.id, column.key))
                    .checked(*row.bools.get(column.key).unwrap_or(&false))
                    .on_change({
                        let column_key = column.key;
                        let row_id = row.id;
                        let entity = cx.entity();
                        move |checked, _window, cx| {
                            entity.update(cx, |view, cx| {
                                if let Some(row) = view.row_at_mut("mcp.servers", row_id) {
                                    row.bools.insert(column_key, *checked);
                                }
                                cx.notify();
                            });
                        }
                    }),
            )
            .into_any_element(),
            FieldKind::Select(options) => {
                let current = row.selects.get(column.key).cloned().unwrap_or_default();
                let entity = cx.entity();
                let row_id = row.id;
                let mut select = div().flex().flex_row().gap_1();
                for option in options {
                    let marker = if current == *option { "●" } else { "○" };
                    // 传输选择走自己的处理：换传输要把另一组格子清掉。
                    let label = if column.key == "transport" {
                        qcode_i18n::tr(if *option == "http" {
                            "gui.setup.mcp.transport.http"
                        } else {
                            "gui.setup.mcp.transport.stdio"
                        })
                        .to_string()
                    } else {
                        (*option).to_string()
                    };
                    let column_key = column.key;
                    let value = option.to_string();
                    let entity = entity.clone();
                    select = select.child(
                        Button::new(format!("table-{key}-{}-{column_key}-{option}", row.id))
                            .label(format!("{marker} {label}"))
                            .on_click(move |_, window, cx| {
                                entity.update(cx, |view, cx| {
                                    if column_key == "transport" {
                                        view.set_mcp_transport(row_id, &value, window, cx);
                                    } else if let Some(row) = view.row_at_mut("mcp.servers", row_id)
                                    {
                                        row.selects.insert(column_key, value.clone());
                                        cx.notify();
                                    }
                                });
                            }),
                    );
                }
                select.into_any_element()
            }
            FieldKind::Lines => {
                let textarea = row.textareas.get(column.key)?;
                Textarea::new(textarea)
                    .h(px(72.0))
                    .aria_label(qcode_i18n::tr(column.label))
                    .into_any_element()
            }
            _ => {
                let input = row.cells.get(column.key)?;
                Input::new(input)
                    .aria_label(qcode_i18n::tr(column.label))
                    .into_any_element()
            }
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(crate::sp(crate::CAPTION_SIZE))
                        .child(qcode_i18n::tr(column.label)),
                )
                .child(control)
                .into_any_element(),
        )
    }
}

/// MCP 服务器列表的一行：名称 · 传输（command 或 url）· 启用状态 + 动作按钮。
///
/// 编辑态的行不在这里画控件——字段在浮窗里（`render_mcp_dialog`），列表这行
/// 只留一句灰字说它在编辑中。
fn mcp_list_row(
    table_key: &str,
    row: &RowState,
    busy: bool,
    cx: &mut Context<SetupView>,
) -> AnyElement {
    let (name, http, target, enabled) = mcp_list_values(row.committed.as_ref());
    let muted = cx.theme().muted_foreground;
    let mut line = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_3()
        .px_2()
        .py_1()
        // 列表行整体比页面正文小两号（`CODE_SIZE`，12px）：几台服务器并排时
        // 一行才是一行，而不是一条正文那么高。
        .text_size(crate::sp(crate::CODE_SIZE))
        .border_b_1()
        .border_color(cx.theme().table_row_border);
    line = line.child(
        div()
            .w(px(MCP_NAME_WIDTH))
            .min_w_0()
            .child(if name.is_empty() {
                div()
                    .text_color(muted)
                    .child(qcode_i18n::tr("gui.setup.mcp.untitled"))
                    .into_any_element()
            } else {
                div().child(name).into_any_element()
            }),
    );
    line = line.child(
        div()
            .w(px(MCP_TRANSPORT_WIDTH))
            .child(qcode_i18n::tr(if http {
                "gui.setup.mcp.transport.remote"
            } else {
                "gui.setup.mcp.transport.local"
            })),
    );
    line = line.child(div().flex_1().min_w_0().child(if target.is_empty() {
        div().text_color(muted).child("—").into_any_element()
    } else {
        div().child(target).into_any_element()
    }));
    line = line.child(
        div()
            .w(px(MCP_ENABLED_WIDTH))
            .text_size(crate::sp(crate::CAPTION_SIZE))
            .text_color(muted)
            .child(qcode_i18n::tr(if enabled {
                "gui.setup.mcp.enabled_on"
            } else {
                "gui.setup.mcp.enabled_off"
            })),
    );
    let actions = if row.mode == RowMode::Edit {
        div()
            .text_size(crate::sp(crate::CAPTION_SIZE))
            .text_color(muted)
            .child(qcode_i18n::tr("gui.setup.mcp.editing"))
            .into_any_element()
    } else {
        row_actions(table_key, row.id, row.mode, row.error.as_deref(), busy, cx)
    };
    line = line.child(div().w(px(MCP_ACTION_WIDTH)).child(actions));
    line.into_any_element()
}

/// 列表一行要显示的四样：名称、是否远程（传输那一格显示本地/远程）、
/// 命令或地址、是否启用。
///
/// 「命令 / 地址」那一格按所选传输读：远程读 `url`，本地读 `command`——两格
/// 都留着值时（比如切传输之前填过）显示当前生效的那一个。
pub(crate) fn mcp_list_values(snapshot: Option<&RowSnapshot>) -> (String, bool, String, bool) {
    let Some(snapshot) = snapshot else {
        return (String::new(), false, String::new(), true);
    };
    let name = snapshot
        .cells
        .get("name")
        .map(|value| value.trim().to_string())
        .unwrap_or_default();
    let http = snapshot.selects.get("transport").map(String::as_str) == Some("http");
    let column = if http { "url" } else { "command" };
    let target = snapshot
        .cells
        .get(column)
        .map(|value| value.trim().to_string())
        .unwrap_or_default();
    let enabled = snapshot.bools.get("enabled").copied().unwrap_or(true);
    (name, http, target, enabled)
}

/// 查看态里一个单元格显示什么。
///
/// 空值统一是 `—`（用户定的）；`Bool` 是/否，`Lines` 用「, 」连成一行，选择器
/// 显示当前选项，模型列显示模型 id。快照是 `None`（新加、从没提交过的行）时
/// 一律 `—`——它本来也还没进 config。
pub(crate) fn view_cell_text(
    table_key: &str,
    column: &forms::ColumnSpec,
    snapshot: Option<&RowSnapshot>,
) -> String {
    let dash = || "—".to_string();
    let Some(snapshot) = snapshot else {
        return dash();
    };
    if forms::is_model_picker_column(table_key, column.key) {
        return non_empty(snapshot.selects.get(column.key).map(String::as_str))
            .unwrap_or_else(dash);
    }
    match column.kind {
        FieldKind::Bool => {
            let on = snapshot.bools.get(column.key).copied().unwrap_or(false);
            qcode_i18n::tr(if on {
                "gui.setup.table.view.yes"
            } else {
                "gui.setup.table.view.no"
            })
            .to_string()
        }
        FieldKind::Select(_) => {
            non_empty(snapshot.selects.get(column.key).map(String::as_str)).unwrap_or_else(dash)
        }
        FieldKind::Lines => {
            join_lines(snapshot.textareas.get(column.key).map(String::as_str)).unwrap_or_else(dash)
        }
        _ => non_empty(snapshot.cells.get(column.key).map(String::as_str)).unwrap_or_else(dash),
    }
}

/// 空串 / 纯空格算「没有」：查看态显示 `—`。
fn non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// 多行单元格在查看态用「, 」连成一行（空行丢掉）。
pub(crate) fn join_lines(value: Option<&str>) -> Option<String> {
    let items: Vec<&str> = value
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    (!items.is_empty()).then(|| items.join(", "))
}

/// 一行的动作按钮：查看态「编辑」+「移除」，编辑态「保存」+「取消」，行内错误
/// 跟在按钮后面。
///
/// 同一张表里别的行开着编辑态时「编辑」置灰（`busy`）：点开第二行会把第一行
/// 的草稿晾在半空——既没保存也没取消。别的表在编辑不影响这张表。
fn row_actions(
    table_key: &str,
    row_id: u64,
    mode: RowMode,
    error: Option<&str>,
    busy: bool,
    cx: &mut Context<SetupView>,
) -> AnyElement {
    let key = table_key.to_string();
    let mut actions = div().flex().flex_row().items_center().gap_2();
    match mode {
        RowMode::View => {
            let edit_key = key.clone();
            actions = actions.child(
                Button::new(format!("edit-{table_key}-{row_id}"))
                    .label(qcode_i18n::tr("ui.action.edit"))
                    .when(busy, |button| button.disabled(true))
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.begin_edit_row(&edit_key, row_id, cx);
                    })),
            );
            let remove_key = key.clone();
            actions = actions.child(
                Button::new(format!("remove-{table_key}-{row_id}"))
                    .label(qcode_i18n::tr("gui.setup.action.remove"))
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.remove_row(&remove_key, row_id, cx);
                    })),
            );
        }
        RowMode::Edit => {
            let save_key = key.clone();
            actions = actions.child(
                Button::new(format!("commit-{table_key}-{row_id}"))
                    .label(qcode_i18n::tr("ui.action.save"))
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        let _ = this.commit_row(&save_key, row_id, cx);
                    })),
            );
            let cancel_key = key.clone();
            actions = actions.child(
                Button::new(format!("cancel-{table_key}-{row_id}"))
                    .label(qcode_i18n::tr("ui.action.cancel"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.cancel_row(&cancel_key, row_id, window, cx);
                    })),
            );
        }
    }
    if let Some(error) = error {
        actions = actions.child(
            div()
                .text_size(crate::sp(crate::CAPTION_SIZE))
                .text_color(cx.theme().danger)
                .child(error.to_string()),
        );
    }
    actions.into_any_element()
}
