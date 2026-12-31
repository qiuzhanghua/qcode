use super::*;

use std::path::PathBuf;

/// Paths as the one-per-line cell text.
pub(crate) fn lines_from_paths(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

impl SetupView {
    pub(crate) fn seed_table(
        &mut self,
        table: &'static TableSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = table.path.join(".");
        let mut rows = Vec::new();
        match table.path {
            ["providers"] => {
                let providers = self.config.providers.clone();
                for (name, provider) in &providers {
                    rows.push(self.provider_row(name, provider, window, cx));
                }
            }
            ["pricing"] => {
                let pricing = self.config.pricing.clone();
                for (model, price) in &pricing {
                    rows.push(self.price_row(model, price, window, cx));
                }
            }
            ["approval", "rules"] => {
                let rules = self.config.approval.rules.clone();
                for rule in &rules {
                    rows.push(self.rule_row(rule, window, cx));
                }
            }
            ["mcp", "servers"] => {
                let servers = self.config.mcp.servers.clone();
                for server in &servers {
                    rows.push(self.mcp_row(server, window, cx));
                }
            }
            _ => {}
        }
        if let Some(state) = self.tables.get_mut(&key) {
            state.rows = rows;
        }
    }

    pub(crate) fn provider_row(
        &mut self,
        name: &str,
        provider: &ProviderConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> RowState {
        let mut row = self.row(
            "providers",
            [
                ("name", name.to_string()),
                // base_url 缺失（旧版自动保存把空值写盘、或用户没填）时，用
                // 套餐/内置目录的默认端点兜底，编辑页不至于显示空地址。
                (
                    "base_url",
                    provider
                        .base_url
                        .clone()
                        .or_else(|| {
                            qcode_kernel::config::package_entry(name)
                                .map(|(_, pkg)| pkg.base_url.to_string())
                        })
                        .or_else(|| {
                            qcode_kernel::config::catalog_entry(name)
                                .map(|entry| entry.base_url.to_string())
                        })
                        .unwrap_or_default(),
                ),
                (
                    "api_key_env",
                    provider
                        .api_key_env
                        .clone()
                        .or_else(|| {
                            qcode_kernel::config::package_entry(name)
                                .map(|(_, pkg)| pkg.api_key_env.to_string())
                        })
                        .or_else(|| {
                            qcode_kernel::config::catalog_entry(name)
                                .map(|entry| entry.api_key_env.to_string())
                        })
                        .unwrap_or_default(),
                ),
                (
                    "api_key_command",
                    provider
                        .api_key_command
                        .as_ref()
                        .map(|argv| argv.join("\n"))
                        .unwrap_or_default(),
                ),
                (
                    "default_model",
                    provider.default_model.clone().unwrap_or_default(),
                ),
                (
                    "extra_body",
                    provider
                        .extra_body
                        .iter()
                        .map(|(key, value)| {
                            format!(
                                "{key} = {}",
                                serde_json::to_string(value).unwrap_or_default()
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                ("__key", String::new()),
            ],
            [
                ("stream_usage", provider.stream_usage),
                // Absent means "whatever the catalog says"; show that answer so
                // the switch reflects what the engine will actually do.
                (
                    "images",
                    provider
                        .images
                        .or_else(|| config::catalog_entry(name).map(|entry| entry.images))
                        .unwrap_or(false),
                ),
            ],
            // 协议默认值按 provider 区分：config 显式覆盖 > 目录内置协议 >
            // OpenAI 兼容兜底。这样展开配置时协议列总有选中项，而不是空。
            [(
                "protocol",
                provider
                    .protocol
                    .map(|protocol| protocol.as_str().to_string())
                    .or_else(|| {
                        config::catalog_entry(name).map(|entry| entry.protocol.as_str().to_string())
                    })
                    .unwrap_or_else(|| config::Protocol::OpenAi.as_str().to_string()),
            )],
            window,
            cx,
        );
        row.cells
            .insert("__key", secret_input(window, cx, "API key (Keychain)"));
        row.models = provider
            .models
            .iter()
            .map(|model| self.model_row(window, cx, Some(model)))
            .collect();
        row
    }

    pub(crate) fn price_row(
        &mut self,
        model: &str,
        price: &qcode_core::cost::Pricing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> RowState {
        // 模型列走选择器（`forms::is_model_picker_column`），值存在行的
        // `selects` 里：价格表的 key 就是 provider 里的模型 id，手填必然写出
        // 一行匹配不上的价格。
        self.row(
            "pricing",
            [
                ("input_usd_per_mtok", price.input_usd_per_mtok.to_string()),
                ("output_usd_per_mtok", price.output_usd_per_mtok.to_string()),
                (
                    "cache_read_usd_per_mtok",
                    price.cache_read_usd_per_mtok.to_string(),
                ),
                (
                    "cache_write_usd_per_mtok",
                    price.cache_write_usd_per_mtok.to_string(),
                ),
            ],
            [],
            [("model", model.to_string())],
            window,
            cx,
        )
    }

    pub(crate) fn rule_row(
        &mut self,
        rule: &Rule,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> RowState {
        self.row(
            "approval.rules",
            [
                ("id", rule.id.clone()),
                ("tool", rule.tool.clone().unwrap_or_default()),
                (
                    "command_prefix",
                    rule.command_prefix.clone().unwrap_or_default(),
                ),
                ("path_glob", rule.path_glob.clone().unwrap_or_default()),
            ],
            [],
            [
                ("action", action_name(&rule.action).to_string()),
                (
                    "scope",
                    rule.scope.map(scope_name).unwrap_or("session").to_string(),
                ),
            ],
            window,
            cx,
        )
    }

    pub(crate) fn mcp_row(
        &mut self,
        server: &qcode_mcp::McpServerConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> RowState {
        let env = server
            .env
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join("\n");
        let headers = server
            .headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}"))
            .collect::<Vec<_>>()
            .join("\n");
        self.row(
            "mcp.servers",
            [
                ("name", server.name.clone()),
                // `command` 与 `url` 各占一格：远程服务器要填地址，逼用户往
                // 「命令」里填 URL 谁也猜不到。传输方式由 `transport` 那列显式选。
                ("command", server.command.clone().unwrap_or_default()),
                ("url", server.url.clone().unwrap_or_default()),
                ("args", server.args.join("\n")),
                ("env", env),
                (
                    "bearer_token_env_var",
                    server.bearer_token_env_var.clone().unwrap_or_default(),
                ),
                ("headers", headers),
                ("timeout_secs", server.timeout_secs.to_string()),
                // The grant set (ADR-0066 §1), seeded so the settings screen
                // shows what will actually be given to the server rather than
                // an empty box next to a non-empty config.
                ("read_paths", lines_from_paths(&server.read_paths)),
                ("writable_paths", lines_from_paths(&server.writable_paths)),
                (
                    "credentials",
                    server
                        .credentials
                        .iter()
                        .map(|preset| preset.label())
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
            ],
            [("enabled", server.enabled)],
            [
                (
                    "transport",
                    // 配置里没有显式的传输字段：有 `url` 就是远程（ADR-0067 §1）。
                    if server.url.is_some() {
                        "http".to_string()
                    } else {
                        "stdio".to_string()
                    },
                ),
                (
                    "sandbox",
                    // `inherit` is the absence of an override, not a third mode.
                    server
                        .sandbox
                        .map(|mode| mode.label().to_string())
                        .unwrap_or_else(|| "inherit".to_string()),
                ),
                (
                    "skills",
                    match server.skills {
                        None => "inherit".to_string(),
                        Some(true) => "on".to_string(),
                        Some(false) => "off".to_string(),
                    },
                ),
            ],
            window,
            cx,
        )
    }

    /// 表里的一行（按 id）。找不到就是行已被删掉。
    pub(crate) fn row_at(&self, table_key: &str, row_id: u64) -> Option<&RowState> {
        self.tables
            .get(table_key)?
            .rows
            .iter()
            .find(|row| row.id == row_id)
    }

    pub(crate) fn row_at_mut(&mut self, table_key: &str, row_id: u64) -> Option<&mut RowState> {
        self.tables
            .get_mut(table_key)?
            .rows
            .iter_mut()
            .find(|row| row.id == row_id)
    }

    /// 这张表里正在编辑的那一行（同一张表同一时刻最多一行）。「编辑」/「添加」
    /// 按钮靠它置灰：点开第二行会把第一行的草稿晾在半空，没有保存也没有取消。
    ///
    /// **按表算，不是全局**：审批表和计价表互不影响，各自可以同时有一行在编辑。
    pub(crate) fn editing_row_in(&self, table_key: &str) -> Option<u64> {
        self.tables
            .get(table_key)?
            .rows
            .iter()
            .find(|row| row.mode == RowMode::Edit)
            .map(|row| row.id)
    }

    /// 换一个 MCP 服务器的传输方式（stdio / http）。
    ///
    /// 除了记下选择，还要把**另一组**的格子清空：远程不需要 command/args/env/
    /// 授权，本地不需要 url/令牌/请求头。不写进配置的忽略掉也行，但换回来时旧
    /// 值会重新冒出来，列表那行也会跟着显示错（它按 transport 读 command 或 url）。
    pub(crate) fn set_mcp_transport(
        &mut self,
        row_id: u64,
        transport: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let http = transport == "http";
        let Some(row) = self.row_at_mut("mcp.servers", row_id) else {
            return;
        };
        row.selects.insert("transport", transport.to_string());
        for (key, input) in &row.cells {
            if !forms::mcp_column_visible(key, http) {
                input.update(cx, |state, cx| state.set_value("", window, cx));
            }
        }
        for (key, input) in &row.textareas {
            if !forms::mcp_column_visible(key, http) {
                input.update(cx, |state, cx| state.set_value("", window, cx));
            }
        }
        if http {
            // `sandbox` 是 stdio 才有的选择：回到默认的 inherit，而不是留一个接口上
            // 看不见的 confine。
            row.selects.insert("sandbox", "inherit".to_string());
        }
        cx.notify();
    }

    /// 进编辑态。同一张表里别的行还在编辑态时不动（按钮已置灰，这里兜底）。
    pub(crate) fn begin_edit_row(&mut self, table_key: &str, row_id: u64, cx: &mut Context<Self>) {
        if self.editing_row_in(table_key).is_some() {
            return;
        }
        if let Some(row) = self.row_at_mut(table_key, row_id) {
            row.mode = RowMode::Edit;
            row.error = None;
            cx.notify();
        }
    }

    pub(crate) fn row<const N: usize, const B: usize, const S: usize>(
        &mut self,
        table_key: &str,
        cells: [(&'static str, String); N],
        bools: [(&'static str, bool); B],
        selects: [(&'static str, String); S],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> RowState {
        self.next_row_id += 1;
        let id = self.next_row_id;
        // Lines columns (newline-joined lists) need multi-line editors; a
        // single-line Input would strip the newlines and glue the items.
        let mut cell_map = BTreeMap::new();
        let mut textarea_map = BTreeMap::new();
        // 种出来的行是「已提交」的：查看态显示它，取消回到它。
        let mut snapshot = RowSnapshot::default();
        for (key, value) in cells {
            if is_lines_cell(key) {
                snapshot.textareas.insert(key, value.clone());
                textarea_map.insert(key, textarea(window, cx, value, key));
            } else {
                snapshot.cells.insert(key, value.clone());
                // 数字列（`Float` / `Integer`）用只收数字的输入框：计价表那四列
                // 费率从前能敲进字母，要等点「保存」才被 `parse_f64` 打回。
                let cell = match cell_kind(table_key, key) {
                    Some(FieldKind::Float) => number_input(window, cx, value, key, true),
                    Some(FieldKind::Integer) => number_input(window, cx, value, key, false),
                    _ => input(window, cx, value, key),
                };
                cell_map.insert(key, cell);
            }
        }
        let bools: BTreeMap<&'static str, bool> = bools.into_iter().collect();
        let selects: BTreeMap<&'static str, String> = selects.into_iter().collect();
        snapshot.bools = bools.clone();
        snapshot.selects = selects.clone();
        let row = RowState {
            id,
            cells: cell_map,
            textareas: textarea_map,
            bools,
            selects,
            models: Vec::new(),
            mode: RowMode::View,
            committed: Some(snapshot),
            error: None,
        };
        // 三张提交式的表（MCP / 审批 / 计价）在设置模式下不订阅输入变化：
        // 写盘只发生在点「保存」时。Provider 行仍走自动保存那条（弹框里由
        // `editing_provider` 挡着）。
        if !self.wizard && !is_commit_table(table_key) {
            subscribe_cell_inputs(&mut self._input_subscriptions, &row, cx);
        }
        row
    }

    /// One model row of a provider's catalog, seeded from `model` when the
    /// route already carries one (U2). Capacity fields are plain text; the
    /// adapter-side K/M spelling is not mirrored here.
    pub(crate) fn model_row(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        model: Option<&qcode_kernel::config::ModelEntry>,
    ) -> ModelRowState {
        self.next_row_id += 1;
        let id = self.next_row_id;
        let (id_value, name_value, context_value, max_value) = match model {
            Some(model) => (
                model.id.clone(),
                model.name.clone().unwrap_or_default(),
                model
                    .context_window
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
                model.max_tokens.map(|v| v.to_string()).unwrap_or_default(),
            ),
            None => (String::new(), String::new(), String::new(), String::new()),
        };
        let model_id = input(window, cx, id_value, &qcode_i18n::tr("ui.field.model_id"));
        let name = input(
            window,
            cx,
            name_value,
            &qcode_i18n::tr("ui.field.display_name"),
        );
        let context_window = input(
            window,
            cx,
            context_value,
            &qcode_i18n::tr("ui.field.context_window"),
        );
        let max_tokens = input(
            window,
            cx,
            max_value,
            &qcode_i18n::tr("ui.field.max_tokens"),
        );
        // 模型行输入**不**自动保存：编辑中不写盘（避免把半截 id 写进
        // config），只在用户点「保存」时由调用方显式 flush（见
        // `render_add_model_dialog` 的保存按钮、编辑对话框的「保存」）。
        ModelRowState {
            id,
            model_id,
            name,
            context_window,
            max_tokens,
        }
    }

    pub(crate) fn add_provider_preset(
        &mut self,
        route: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Catalog and package tables are the fact sources for preset values:
        // route, endpoint, key env and default model all come from the entry,
        // so new catalog/package routes get a button and a pre-filled row
        // automatically. The package table is tried second because it carries
        // the same preset fields as a catalog row.
        let Some((route_id, base_url, api_key_env, default_model, protocol, models)) =
            qcode_kernel::config::catalog_entry(route)
                .map(|entry| {
                    (
                        entry.route.to_string(),
                        entry.base_url.to_string(),
                        entry.api_key_env.to_string(),
                        entry.default_model.map(str::to_string),
                        entry.protocol.as_str().to_string(),
                        entry
                            .models
                            .iter()
                            .map(|id| (*id).to_string())
                            .collect::<Vec<String>>(),
                    )
                })
                .or_else(|| {
                    qcode_kernel::config::package_entry(route).map(|(_, pkg)| {
                        (
                            pkg.route.to_string(),
                            pkg.base_url.to_string(),
                            pkg.api_key_env.to_string(),
                            pkg.default_model.map(str::to_string),
                            pkg.protocol.as_str().to_string(),
                            pkg.models
                                .iter()
                                .map(|id| (*id).to_string())
                                .collect::<Vec<String>>(),
                        )
                    })
                })
                .or_else(|| {
                    // 导入模板的 provider（TEMPLATES.md §7）不在 catalog/套餐表里：
                    // 预设从内存 config 里的 profile 来，否则选择框点了它之后编辑
                    // 框会因找不到表格行而空白（catalog/套餐分支都拿不到时原本直接
                    // `return false`，行建不出来）。
                    self.config.providers.get(route).map(|profile| {
                        (
                            route.to_string(),
                            profile.base_url.clone().unwrap_or_default(),
                            profile.api_key_env.clone().unwrap_or_default(),
                            profile.default_model.clone(),
                            profile
                                .protocol
                                .unwrap_or(qcode_kernel::config::Protocol::OpenAi)
                                .as_str()
                                .to_string(),
                            profile
                                .models
                                .iter()
                                .map(|m| m.id.clone())
                                .collect::<Vec<String>>(),
                        )
                    })
                })
        else {
            return false;
        };
        let row = self.row(
            "providers",
            [
                ("name", route_id.to_string()),
                ("base_url", base_url.to_string()),
                ("api_key_env", api_key_env.to_string()),
                ("api_key_command", String::new()),
                ("default_model", default_model.unwrap_or_default()),
                ("extra_body", String::new()),
                ("__key", String::new()),
            ],
            [
                ("stream_usage", true),
                // 这一列必须一起给：行里没有它时，旧的保存路径会读成 `false`，
                // 把 catalog 说「支持图片」的路由（deepseek）冻成
                // `images = false`。见 `images_from_row`。
                (
                    "images",
                    qcode_kernel::config::catalog_entry(&route_id)
                        .is_some_and(|entry| entry.images),
                ),
            ],
            [("protocol", protocol.as_str().to_string())],
            window,
            cx,
        );
        let mut row = row;
        row.cells
            .insert("__key", secret_input(window, cx, "API key (Keychain)"));
        // The preset inherits the static model list; the first edit
        // materializes the route's own override (U2). Package rows ship no
        // static models (they are probe-filled), matching the catalog rows
        // added 2026-11-19.
        row.models = models
            .iter()
            .map(|id| {
                let entry = qcode_kernel::config::ModelEntry {
                    id: (*id).to_string(),
                    ..Default::default()
                };
                self.model_row(window, cx, Some(&entry))
            })
            .collect();
        // 重新添加一个「配置节已删、密钥还在钥匙串」的 provider（删行不删
        // 凭据）：预设只写 api_key_env 会把存着的密钥孤儿化——provider 出现
        // 了但用不了。凭据库里有该路由的密钥时，把读取命令恢复进本行，
        // 保存后 `api_key_command` 继续走钥匙串。返回是否恢复，让调用方
        // （picker）在打开编辑框后提示用户。
        let restored = if let Some(argv) = keychain_exists(&route_id) {
            if let Some(command) = row.textareas.get_mut("api_key_command") {
                command.update(cx, |input, cx| {
                    input.set_value(argv.join("\n"), window, cx);
                    cx.notify();
                });
            }
            true
        } else {
            false
        };
        if let Some(state) = self.tables.get_mut("providers") {
            state.rows.push(row);
        }
        // 预设行只进表格（供编辑框使用），**不写盘**：选中一个 provider 不应
        // 立刻把它写进 config、刷到列表里。落盘由编辑框的「保存」按钮触发
        // （`flush_auto_save(Tables)`），或由编辑任何单元格的防抖自动保存。
        // 取消选择时行仍留在表格里（未写入、卡片列表按 `self.config` 过滤
        // 不会显示它），再次选择会接着编辑同一行。
        cx.notify();
        restored
    }

    /// Probe one route's endpoint for its model list (`GET {base}/models`).
    /// reqwest needs a tokio reactor, which GPUI's
    /// executor is not, so the probe runs on its own current-thread runtime on
    /// a worker thread and reports back through a channel drained by a
    /// foreground poll loop. Results are candidate metadata only — nothing is
    /// persisted until the user adopts them from the picker (U3).
    pub(crate) fn probe_models(&mut self, route: &str, cx: &mut Context<Self>) {
        let Some((name, base_url, api_key_env)) = self
            .tables
            .get("providers")
            .and_then(|table| {
                table
                    .rows
                    .iter()
                    .find(|row| cell(row, "name", cx).trim() == route)
            })
            .map(|row| {
                (
                    cell(row, "name", cx).trim().to_string(),
                    cell(row, "base_url", cx).trim().to_string(),
                    cell(row, "api_key_env", cx).trim().to_string(),
                )
            })
        else {
            self.probe_result =
                Some(qcode_i18n::tr("gui.setup.probe.add_provider_first").to_string());
            cx.notify();
            return;
        };
        // 太极内网的模型发现是自定义两步流程（与其它 Provider 的
        // `GET {base}/models` 完全不同）：先用登录用户名到密钥服务换 plugin
        // key，再用该 key 带 `X-App-ID` 请求模型列表。用户名来自登录成功后
        // 写入的 `tj_auth.json`。
        if qcode_kernel::providers::tj::is_tj_route(&name) {
            let username = qcode_providers::TjTokenStore::new(self.tj_store_path())
                .load()
                .ok()
                .and_then(|tokens| tokens.username())
                .unwrap_or_default();
            if username.is_empty() {
                self.probe_result = Some(qcode_i18n::tr("provider.tj.not_signed_in").to_string());
                cx.notify();
                return;
            }
            let worker = move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                match runtime {
                    Ok(runtime) => {
                        runtime.block_on(qcode_providers::tj::discover_tj_models(&username))
                    }
                    Err(error) => Err(format!("cannot start probe runtime: {error}")),
                }
            };
            self.start_probe_with(ProbeSurface::Provider(name), worker, cx);
            return;
        }
        if base_url.is_empty() {
            self.probe_result = Some(qcode_i18n::tr("gui.setup.probe.base_required").to_string());
            cx.notify();
            return;
        }
        // 可配置 OAuth2 统一认证的模型发现：把 access token 放 header
        // （`GET {base}/models` + Bearer）——与太极（用户名换 plugin key 再带
        // X-App-ID 拉列表）不同，直接复用通用探测。未登录时提示先登录。
        if qcode_kernel::providers::oauth2::is_oauth2_route(&name) {
            let token = qcode_providers::TjTokenStore::new(self.oauth2_store_path())
                .load()
                .ok()
                .filter(|tokens| !tokens.access_token.is_empty())
                .map(|tokens| tokens.access_token);
            let Some(token) = token else {
                self.probe_result =
                    Some(qcode_i18n::tr("provider.oauth2.not_signed_in").to_string());
                cx.notify();
                return;
            };
            let headers = self
                .config
                .providers
                .get(&name)
                .map(|existing| existing.headers.clone())
                .unwrap_or_default();
            self.start_probe(
                ProbeSurface::Provider(name),
                base_url,
                Some(token),
                headers,
                cx,
            );
            return;
        }
        let api_key = if api_key_env.is_empty() {
            None
        } else {
            std::env::var(&api_key_env)
                .ok()
                .filter(|key| !key.is_empty())
        };
        // 钥匙串兜底：env 没有时执行该 route 的 `api_key_command`（存入钥匙串
        // 的读取命令）。读取失败（钥匙串在等密码输入、用户取消了授权等）时
        // **不带空密钥继续探测**——网关只会回 401，看不出真因；直接提示读取
        // 失败，让用户先去把密码输完再点。
        let api_key = match api_key {
            Some(key) => Some(key),
            None => match self
                .config
                .providers
                .get(&name)
                .and_then(|profile| profile.api_key_command.as_deref())
            {
                Some(argv) => match qcode_kernel::config::key_from_command(&name, argv) {
                    Ok(key) => Some(key),
                    Err(error) => {
                        self.probe_result = Some(qcode_i18n::trp(
                            "gui.setup.probe.key_error",
                            &[&error.to_string()],
                        ));
                        cx.notify();
                        return;
                    }
                },
                None => None,
            },
        };
        // The form has no headers column yet; reuse the config's for this route
        // so a gateway that needs them can still be probed.
        let headers = self
            .config
            .providers
            .get(&name)
            .map(|existing| existing.headers.clone())
            .unwrap_or_default();
        self.start_probe(ProbeSurface::Provider(name), base_url, api_key, headers, cx);
    }

    /// Probe the custom declaration card's drafts (`GET {base}/models`): the
    /// endpoint and key env the card currently holds. Nothing is persisted;
    /// adoption into the card's `custom_models` happens through the picker, and
    /// the create writes the profile.
    pub(crate) fn probe_custom_models(&mut self, cx: &mut Context<Self>) {
        let base_url = self
            .custom_base_url
            .as_ref()
            .map(|input| input.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let key_env = self
            .custom_key_env
            .as_ref()
            .map(|input| input.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let api_key = if key_env.is_empty() {
            None
        } else {
            std::env::var(&key_env).ok().filter(|key| !key.is_empty())
        };
        // A declared route has no config row yet, so no headers exist to reuse;
        // a gateway that needs extra headers must create the profile first.
        self.start_probe(
            ProbeSurface::Custom,
            base_url,
            api_key,
            std::collections::BTreeMap::new(),
            cx,
        );
    }

    /// Probe one OpenAI-compatible route for its model list (`GET {base}/models`).
    /// The tj route does not come here: its model list is a custom two-step
    /// flow (see [`SetupView::probe_models`]).
    fn start_probe(
        &mut self,
        surface: ProbeSurface,
        base_url: String,
        api_key: Option<String>,
        headers: std::collections::BTreeMap<String, String>,
        cx: &mut Context<Self>,
    ) {
        if base_url.is_empty() {
            self.probe_result = Some(qcode_i18n::tr("gui.setup.probe.base_required").to_string());
            cx.notify();
            return;
        }
        let worker = move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            match runtime {
                Ok(runtime) => {
                    runtime.block_on(qcode_providers::discovery::discover_model_candidates(
                        &base_url,
                        api_key.as_deref(),
                        &headers,
                    ))
                }
                Err(error) => Err(format!("cannot start probe runtime: {error}")),
            }
        };
        self.start_probe_with(surface, worker, cx);
    }

    /// Shared probe machinery: spawn `worker` on a background thread, drain the
    /// result channel in a foreground poll loop, and open the candidate picker
    /// on success. `surface` decides where results are adopted and what still
    /// counts as the probe's home: when the surface closes or switches, the
    /// loop discards the result instead of reopening a stale picker.
    ///
    /// The generic discovery and the tj-specific one both route through here —
    /// they differ only in what `worker` does.
    fn start_probe_with(
        &mut self,
        surface: ProbeSurface,
        worker: impl FnOnce() -> Result<Vec<qcode_providers::discovery::ModelCandidate>, String>
        + Send
        + 'static,
        cx: &mut Context<Self>,
    ) {
        // A probe is already in flight. The only way one sticks is the worker
        // thread ending without a message (teardown races); a dead channel then
        // means the state was never cleared, so recover instead of letting the
        // button silently do nothing forever.
        if let Some(rx) = &self.probe_rx {
            if matches!(
                rx.try_recv(),
                Err(std::sync::mpsc::TryRecvError::Disconnected)
            ) {
                self.probe_rx = None;
                self.probe_result = None;
                self.probe_target = None;
            } else {
                self.probe_result = Some(qcode_i18n::tr("gui.setup.probe.running").to_string());
                cx.notify();
                return;
            }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(worker());
        });
        self.probe_rx = Some(rx);
        self.probe_result = Some(qcode_i18n::tr("gui.setup.probe.running").to_string());
        self.probe_candidates = None;
        self.probe_target = Some(surface.clone());
        cx.notify();
        self.drain_probe(surface, cx);
    }

    /// The foreground poll loop for an in-flight probe: every 100 ms it tries
    /// the result channel, opens the candidate picker on success or writes the
    /// error into `probe_result`, and stops once the surface closes/switches
    /// or the window is torn down.
    fn drain_probe(&self, surface: ProbeSurface, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                let done = this.update(cx, |view, cx| {
                    if view.closing {
                        // The window is being torn down: stop polling instead
                        // of touching the removed window.
                        view.probe_rx = None;
                        view.probe_target = None;
                        return true;
                    }
                    // 承载探测的表面已关闭或切换（编辑框关闭、切到别的
                    // provider、自定义卡片关闭）：丢弃探测结果，不再写入
                    // probe_result / 打开候选对话框。
                    if view.probe_target.as_ref() != Some(&surface) {
                        view.probe_rx = None;
                        view.probe_result = None;
                        view.probe_candidates = None;
                        view.probe_target = None;
                        return true;
                    }
                    let received = view.probe_rx.as_ref().map(|rx| rx.try_recv());
                    match received {
                        Some(Ok(Ok(candidates))) if candidates.is_empty() => {
                            view.probe_rx = None;
                            view.probe_result =
                                Some(qcode_i18n::tr("gui.setup.probe.no_models").to_string());
                            cx.notify();
                            true
                        }
                        Some(Ok(Ok(candidates))) => {
                            view.probe_rx = None;
                            view.probe_result = None;
                            view.open_probe_picker(&surface, &candidates, cx);
                            cx.notify();
                            true
                        }
                        Some(Ok(Err(error))) => {
                            view.probe_rx = None;
                            view.probe_result =
                                Some(qcode_i18n::trp("gui.setup.probe.failed", &[&error]));
                            cx.notify();
                            true
                        }
                        Some(Err(std::sync::mpsc::TryRecvError::Empty)) => false,
                        Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                            view.probe_rx = None;
                            view.probe_result =
                                Some(qcode_i18n::tr("gui.setup.probe.interrupted").to_string());
                            cx.notify();
                            true
                        }
                        None => true,
                    }
                });
                match done {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(_) => break,
                }
            }
        })
        .detach();
    }

    /// Open the candidate picker: nothing is picked by default — the user ticks
    /// the models to add. Adopting a selection never silently rewrites a
    /// capacity the user corrected.
    fn open_probe_picker(
        &mut self,
        _surface: &ProbeSurface,
        candidates: &[qcode_providers::discovery::ModelCandidate],
        _cx: &mut Context<Self>,
    ) {
        self.probe_candidates = Some(candidates.to_vec());
        // 默认全不选：探测出的模型由用户勾选，不把整份列表静默写进模型行。
        // 「全选」按钮仍可用（`select_all`）。
        self.probe_picked = std::collections::HashSet::new();
        self.probe_query = String::new();
    }

    /// Adopt the picked probe candidates into the probe surface's model list
    /// (the editing provider's row, or the custom declaration card's drafts),
    /// then close the picker.
    pub(crate) fn adopt_probe_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(surface) = self.probe_target.clone() else {
            return;
        };
        let candidates = self.probe_candidates.clone().unwrap_or_default();
        let pending = self.probe_picked.iter().cloned().collect::<Vec<_>>();
        self.probe_candidates = None;
        self.probe_picked.clear();
        self.probe_query.clear();
        self.probe_search = None;
        self.probe_target = None;
        let existing = match &surface {
            ProbeSurface::Provider(route) => self
                .tables
                .get("providers")
                .and_then(|table| {
                    table
                        .rows
                        .iter()
                        .find(|row| cell(row, "name", cx).trim() == route)
                })
                .map(|row| {
                    row.models
                        .iter()
                        .map(|model| model.model_id.read(cx).value().to_string())
                        .collect::<HashSet<_>>()
                })
                .unwrap_or_default(),
            ProbeSurface::Custom => self
                .custom_models
                .iter()
                .map(|model| model.model_id.read(cx).value().to_string())
                .collect(),
        };
        // Build the new rows before mutating the table: `model_row_from_candidate`
        // needs `&mut self`, which cannot coexist with a table borrow.
        let added = pending
            .iter()
            .filter(|id| !existing.contains(*id))
            .map(|id| self.model_row_from_candidate(window, cx, &candidates, id))
            .collect::<Vec<_>>();
        match surface {
            ProbeSurface::Provider(route) => {
                // 目标套餐行仍存在（探测期间未因套餐切换被移除）才把模型加进
                // 去并切回该套餐；行已不存在时保持当前编辑对象，避免把
                // `editing_provider` 指向一个不存在的行，编辑页渲染为空导致
                // 看起来像「添加所选后编辑页被关闭」。
                let target_exists = self
                    .tables
                    .get("providers")
                    .map(|table| {
                        table
                            .rows
                            .iter()
                            .any(|row| cell(row, "name", cx).trim() == route)
                    })
                    .unwrap_or(false);
                if target_exists {
                    if let Some(table) = self.tables.get_mut("providers")
                        && let Some(row) = table.rows.iter_mut().find(|row| {
                            row.cells
                                .get("name")
                                .map(|input| input.read(cx).value().trim() == route)
                                .unwrap_or(false)
                        })
                    {
                        row.models.extend(added);
                    }
                    // 模型只进行 state，写盘由编辑页「保存」按钮触发（点击保存才保存）。
                    // 探测/添加所选绑定的是发起探测那一刻的套餐行；把当前编辑对象
                    // 切回该套餐，picker 关闭后用户停在它上面直接看到带回的模型，
                    // 而不是落到另一个套餐的空模型列表上。
                    if self.adding_model_provider.is_some() {
                        self.adding_model_provider = Some(route.clone());
                    } else {
                        self.editing_provider = Some(route.clone());
                        self.snapshot_provider_row(&route, cx);
                    }
                } else {
                    tracing::debug!(route, "adopt_probe_picked: target package row gone");
                }
            }
            ProbeSurface::Custom => {
                // 自定义卡片只在「创建」时落盘，这里只改草稿。
                self.custom_models.extend(added);
            }
        }
        cx.notify();
    }

    /// Build one model draft row from a picked candidate, keeping the metadata
    /// the listing carried (name, context window, output ceiling).
    ///
    /// `pick` 是勾选时展示并记录的值（厂商显示名 name，缺省用 id）；写入
    /// config 的模型 id 就是它——厂商接受显示名作为模型引用。
    fn model_row_from_candidate(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        candidates: &[qcode_providers::discovery::ModelCandidate],
        pick: &str,
    ) -> ModelRowState {
        let candidate = candidates
            .iter()
            .find(|candidate| candidate.name.as_deref() == Some(pick) || candidate.id == pick);
        let model = qcode_kernel::config::ModelEntry {
            id: pick.to_string(),
            name: candidate.and_then(|candidate| candidate.name.clone()),
            context_window: candidate.and_then(|candidate| candidate.context_window),
            max_tokens: candidate.and_then(|candidate| candidate.max_tokens),
        };
        self.model_row(window, cx, Some(&model))
    }

    /// Append one blank model row to a provider row's catalog. Only mutates
    /// the in-memory table row; persisting is deferred to the caller's save
    /// (「保存」按钮), so model edits never write half-typed values.
    pub(crate) fn add_model(&mut self, row_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        // 已有未填 id 的空行时不再追加：连点「添加模型」不会堆出一串空行。
        // 编辑弹框与「为某 Provider 添加模型」弹框共用这条路径。
        let has_blank = self
            .tables
            .get("providers")
            .and_then(|table| table.rows.iter().find(|row| row.id == row_id))
            .is_some_and(|row| {
                row.models
                    .iter()
                    .any(|model| model.model_id.read(cx).value().trim().is_empty())
            });
        if has_blank {
            return;
        }
        let model = self.model_row(window, cx, None);
        let Some(table) = self.tables.get_mut("providers") else {
            return;
        };
        let Some(row) = table.rows.iter_mut().find(|row| row.id == row_id) else {
            return;
        };
        row.models.push(model);
        cx.notify();
    }

    /// Remove one model row of a provider row's catalog.
    pub(crate) fn remove_model(&mut self, row_id: u64, model_id: u64, cx: &mut Context<Self>) {
        let Some(table) = self.tables.get_mut("providers") else {
            return;
        };
        let Some(row) = table.rows.iter_mut().find(|row| row.id == row_id) else {
            return;
        };
        row.models.retain(|model| model.id != model_id);
        cx.notify();
    }

    /// Drop a provider row's model override and return to the adapter's
    /// built-in catalog.
    pub(crate) fn reset_models(&mut self, row_id: u64, cx: &mut Context<Self>) {
        let Some(table) = self.tables.get_mut("providers") else {
            return;
        };
        let Some(row) = table.rows.iter_mut().find(|row| row.id == row_id) else {
            return;
        };
        row.models.clear();
        cx.notify();
    }

    /// Remove one provider route's row (delete confirmation already passed).
    pub(crate) fn remove_provider_route(&mut self, route: &str, cx: &mut Context<Self>) {
        let Some(table) = self.tables.get_mut("providers") else {
            return;
        };
        table.rows.retain(|row| {
            row.cells
                .get("name")
                .map(|input| input.read(cx).value().trim() != route)
                .unwrap_or(true)
        });
        // 删除的正是默认 provider：立即清空内存里的 `[default-model]` 与遗留
        // `default_provider`。写盘时 `settle_default_provider` 也会清一遍
        // （异步），这里先清是为了删除后设置页的默认标记立刻消失，而不是等
        // 写盘回调。
        if self.config.default_model.provider.as_deref() == Some(route) {
            self.config.default_model.provider = None;
            self.config.default_model.model = None;
        }
        if self.config.default_provider.as_deref() == Some(route) {
            self.config.default_provider = None;
        }
        // 太极内网：删除 provider 一并清掉登录 token（`tj_auth.json`）。凭证
        // 状态读的是 token 文件、不看 config，不删的话设置页/选择页的绿点会
        // 一直亮着——「删了等于没删」。
        if qcode_kernel::providers::tj::is_tj_route(route) {
            self.remove_tj_token_store();
        }
        // 可配置 OAuth2 统一认证：同样删除 `oauth2_auth.json`（凭证状态读它）。
        if qcode_kernel::providers::oauth2::is_oauth2_route(route) {
            self.remove_oauth2_token_store();
        }
        self.editing_provider = None;
        self.delete_target = None;
        self.auto_save(cx, AutoSaveKind::Tables, false);
        cx.notify();
    }

    /// 可配置 OAuth2 统一认证删除 provider 时的 token 清理：删掉
    /// `oauth2_auth.json`（设置页登录写的 config 同目录那份 + 绿点/运行时读的
    /// 默认路径那份，二者一致时去重）。失败不阻塞删除——token 文件本来就可能
    /// 不存在（从未登录）。
    fn remove_oauth2_token_store(&self) {
        let mut paths = vec![
            self.oauth2_store_path(),
            qcode_kernel::provider_registry::default_oauth2_store(),
        ];
        paths.sort();
        paths.dedup();
        for path in paths {
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => tracing::warn!(
                    error = %error,
                    path = %path.display(),
                    "cannot remove the oauth2 token store",
                ),
            }
        }
    }

    /// 太极内网删除 provider 时的 token 清理：删掉 `tj_auth.json`（设置页登录
    /// 写的 config 同目录那份 + 绿点/运行时读的默认路径那份，二者一致时去重）。
    /// 失败不阻塞删除——token 文件本来就可能不存在（从未登录）。
    fn remove_tj_token_store(&self) {
        let mut paths = vec![
            self.tj_store_path(),
            qcode_kernel::provider_registry::default_tj_store(),
        ];
        paths.sort();
        paths.dedup();
        for path in paths {
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => tracing::warn!(
                    error = %error,
                    path = %path.display(),
                    "cannot remove the taiji token store",
                ),
            }
        }
    }

    pub(crate) fn add_row(
        &mut self,
        table: &'static TableSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = table.path.join(".");
        // 同一张表同一时刻只有一行在编辑态：已经有一行开着时，「添加」不该再
        // 开一行（按钮已置灰，这里兜底）。别的表在编辑不影响这张表。
        if self.editing_row_in(&key).is_some() {
            return;
        }
        let Some(state) = self.tables.get_mut(&key) else {
            return;
        };
        // 最后一行还什么都没填时不再叠一行，否则连点「添加」会堆出一串空行。
        // 四张表都这样：MCP 页虽然还是卡片样式（`grid: false`），「添加」也是
        // 同一个按钮、同一个坑。
        if state
            .rows
            .last()
            .is_some_and(|row| row_is_blank(table, row, cx))
        {
            return;
        }
        self.next_row_id += 1;
        let mut cell_map = BTreeMap::new();
        let mut textarea_map = BTreeMap::new();
        for column in table
            .columns
            .iter()
            .filter(|column| !matches!(column.kind, FieldKind::Bool | FieldKind::Select(_)))
            .filter(|column| !forms::is_model_picker_column(&key, column.key))
        {
            if is_lines_cell(column.key) {
                textarea_map.insert(
                    column.key,
                    textarea(window, cx, String::new(), &qcode_i18n::tr(column.label)),
                );
            } else {
                let placeholder = qcode_i18n::tr(column.label);
                cell_map.insert(
                    column.key,
                    match column.kind {
                        FieldKind::Float => {
                            number_input(window, cx, String::new(), &placeholder, true)
                        }
                        FieldKind::Integer => {
                            number_input(window, cx, String::new(), &placeholder, false)
                        }
                        _ => input(window, cx, String::new(), &placeholder),
                    },
                );
            }
        }
        let row = RowState {
            id: self.next_row_id,
            cells: cell_map,
            textareas: textarea_map,
            bools: table
                .columns
                .iter()
                .filter_map(|column| match column.kind {
                    FieldKind::Bool => Some((column.key, true)),
                    _ => None,
                })
                .collect(),
            selects: table
                .columns
                .iter()
                .filter_map(|column| match column.kind {
                    FieldKind::Select(options) => {
                        Some((column.key, options.first().unwrap_or(&"").to_string()))
                    }
                    _ => None,
                })
                .collect(),
            models: Vec::new(),
            // 新行直接进编辑态（它的按钮就是「保存」/「取消」）；向导模式
            // 没有这套状态，整页最后一起提交。
            mode: if self.wizard {
                RowMode::View
            } else {
                RowMode::Edit
            },
            // 从没提交过：查看态没有它，取消 = 丢掉这一行。
            committed: None,
            error: None,
        };
        let mut row = row;
        if table.path == ["providers"] {
            row.cells
                .insert("__key", input(window, cx, String::new(), "API key"));
        }
        // 计价表的模型列是选择器：初值空着，等用户从列表里选。
        if table.path == ["pricing"] {
            row.selects.insert("model", String::new());
        }
        // 审批规则的 ID 不给用户填：新行拿「现有数字 ID 的最大值 +1」（最小 1）。
        if table.path == ["approval", "rules"] {
            let id = next_rule_id(&state.rows, cx).to_string();
            row.cells.insert("id", input(window, cx, id, "ID"));
        }
        state.rows.push(row);
        if !self.wizard {
            // 提交式的表不订阅输入变化：写盘只在点「保存」时（`commit_row`）。
            if !is_commit_table(&key)
                && let Some(row) = self.tables.get(&key).and_then(|table| table.rows.last())
            {
                subscribe_cell_inputs(&mut self._input_subscriptions, row, cx);
            }
            if !is_commit_table(&key) {
                self.auto_save(cx, AutoSaveKind::Tables, false);
            }
        }
        cx.notify();
    }

    pub(crate) fn remove_row(&mut self, table_key: &str, row_id: u64, cx: &mut Context<Self>) {
        // 编辑态的行是草稿（没写过盘），丢掉它不用写；查看态的行已经在磁盘
        // 上，移除就得落盘。
        let committed = self
            .row_at(table_key, row_id)
            .is_some_and(|row| row.mode == RowMode::View);
        if let Some(table) = self.tables.get_mut(table_key) {
            table.rows.retain(|row| row.id != row_id);
        }
        if committed {
            self.auto_save(cx, AutoSaveKind::Tables, false);
        }
        cx.notify();
    }

    pub(crate) fn store_provider_key(
        &mut self,
        row_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(table) = self.tables.get_mut("providers") else {
            return;
        };
        let Some(row) = table.rows.iter_mut().find(|row| row.id == row_id) else {
            return;
        };
        let name = row
            .cells
            .get("name")
            .map(|input| input.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let key = row
            .cells
            .get("__key")
            .map(|input| input.read(cx).value().trim().to_string())
            .unwrap_or_default();
        // 空字符串（或纯空格）不存入凭据库：先 trim 再判断。错误显示在
        // 编辑对话框内一行小红字，不占设置页顶部的全局错误位。
        if name.is_empty() || key.is_empty() {
            self.provider_notice = None;
            self.provider_error = Some(qcode_i18n::tr("gui.setup.keychain.empty").to_string());
            cx.notify();
            return;
        }
        match keychain_store(&name, &key) {
            Ok(argv) => {
                // `api_key_command` is a multi-line cell (one argv per line);
                // writing through the textarea keeps the newlines intact.
                if let Some(command) = row.textareas.get("api_key_command") {
                    command.update(cx, |input, cx| {
                        input.set_value(argv.join("\n"), window, cx);
                        cx.notify();
                    });
                }
                if let Some(secret) = row.cells.get("__key") {
                    secret.update(cx, |input, cx| {
                        input.set_value("", window, cx);
                        cx.notify();
                    });
                }
                self.provider_error = None;
                self.error = None;
                // 精准写 `providers.<route>.api_key_command`，不走整表自动保存：
                // 存密钥时用户可能还没编辑模型，「提供方没有模型」的校验不该
                // 在这里误报。写盘后刷新内存 config，凭证状态随之更新。
                match qcode_kernel::config_edit::set_provider_key_command(&self.path, &name, &argv)
                {
                    Ok(()) => {
                        if let Ok(loaded) = qcode_kernel::config::load(&self.path) {
                            self.config = loaded;
                        }
                        self.provider_notice =
                            Some(qcode_i18n::trp("gui.setup.keychain.saved", &[&name]));
                    }
                    Err(error) => {
                        self.provider_notice = None;
                        self.provider_error = Some(qcode_i18n::trp(
                            "gui.setup.save_error.write_failed",
                            &["config.toml", error.to_string().as_str()],
                        ));
                    }
                }
            }
            Err(error) => {
                self.provider_notice = None;
                self.provider_error = Some(error);
            }
        }
        cx.notify();
    }

    /// 取消编辑：回到上一次提交的值；从没提交过的行（新加的）直接丢掉。
    pub(crate) fn cancel_row(
        &mut self,
        table_key: &str,
        row_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let committed = self
            .row_at(table_key, row_id)
            .map(|row| row.committed.clone());
        match committed {
            Some(Some(snapshot)) => {
                self.restore_row(table_key, row_id, &snapshot, window, cx);
                if let Some(row) = self.row_at_mut(table_key, row_id) {
                    row.mode = RowMode::View;
                    row.error = None;
                }
            }
            // 新加的行从没写进 config：取消就是把它删掉，不写盘。
            Some(None) => {
                if let Some(table) = self.tables.get_mut(table_key) {
                    table.rows.retain(|row| row.id != row_id);
                }
            }
            None => {}
        }
        cx.notify();
    }

    /// 写盘成功后：查看态行的「已提交」值就是刚写下去的内容（查看态显示它，
    /// 「取消」回到它）。
    pub(crate) fn refresh_row_snapshots(&mut self, cx: &Context<Self>) {
        let mut updated: Vec<(String, u64, RowSnapshot)> = Vec::new();
        for (key, table) in &self.tables {
            for row in &table.rows {
                if row.mode == RowMode::View {
                    updated.push((key.clone(), row.id, snapshot_of_row(row, cx)));
                }
            }
        }
        for (key, id, snapshot) in updated {
            if let Some(row) = self.row_at_mut(&key, id) {
                row.committed = Some(snapshot);
            }
        }
    }
}

/// 某一列在数据表里是什么类型。`row()` 只拿到 `(key, value)`，而「这格该不该
/// 只收数字」取决于列类型（`FieldKind::Float` / `Integer`），所以回表里查一次。
fn cell_kind(table_key: &str, column_key: &str) -> Option<FieldKind> {
    forms::TABLES
        .iter()
        .find(|table| table.path.join(".") == table_key)?
        .columns
        .iter()
        .find(|column| column.key == column_key)
        .map(|column| column.kind)
}

/// 三张「点保存才落盘」的表：MCP 服务器、审批规则、计价。其余（providers）
/// 走自动保存 / 弹框自己的保存按钮。
pub(crate) fn is_commit_table(table_key: &str) -> bool {
    matches!(table_key, "mcp.servers" | "approval.rules" | "pricing")
}

/// 一行此刻的值，存成快照（查看态显示它、「取消」回到它）。
pub(crate) fn snapshot_of_row(row: &RowState, cx: &Context<SetupView>) -> RowSnapshot {
    RowSnapshot {
        cells: row
            .cells
            .iter()
            .map(|(key, input)| (*key, input.read(cx).value().to_string()))
            .collect(),
        textareas: row
            .textareas
            .iter()
            .map(|(key, input)| (*key, input.read(cx).value().to_string()))
            .collect(),
        bools: row.bools.clone(),
        selects: row.selects.clone(),
        models: row
            .models
            .iter()
            .map(|model| ModelSnapshot {
                id: model.model_id.read(cx).value().to_string(),
                name: model.name.read(cx).value().to_string(),
                context_window: model.context_window.read(cx).value().to_string(),
                max_tokens: model.max_tokens.read(cx).value().to_string(),
            })
            .collect(),
    }
}

impl SetupView {
    /// 把快照写回控件（「取消」）。模型行要先重新造出来（`model_row` 要
    /// `&mut self`），所以这是个方法而不是自由函数。
    pub(crate) fn restore_row(
        &mut self,
        table_key: &str,
        row_id: u64,
        snapshot: &RowSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let models = snapshot
            .models
            .iter()
            .map(|model| {
                let entry = config::ModelEntry {
                    id: model.id.clone(),
                    name: (!model.name.is_empty()).then(|| model.name.clone()),
                    context_window: model.context_window.parse().ok(),
                    max_tokens: model.max_tokens.parse().ok(),
                };
                self.model_row(window, cx, Some(&entry))
            })
            .collect::<Vec<_>>();
        let Some(row) = self.row_at_mut(table_key, row_id) else {
            return;
        };
        for (key, input) in &row.cells {
            if let Some(value) = snapshot.cells.get(key) {
                input.update(cx, |state, cx| state.set_value(value.clone(), window, cx));
            }
        }
        for (key, input) in &row.textareas {
            if let Some(value) = snapshot.textareas.get(key) {
                input.update(cx, |state, cx| state.set_value(value.clone(), window, cx));
            }
        }
        row.bools = snapshot.bools.clone();
        row.selects = snapshot.selects.clone();
        row.models = models;
    }
}

/// Subscribe one row's editable cells so typing in a table (settings mode)
/// triggers a debounced whole-table auto save. The `__key` cell is the
/// Keychain-only secret input: its edits must not touch config.toml.
///
/// Provider 编辑弹框是「点击保存才保存」：编辑对话框打开（`editing_provider`
/// 有值）时输入不自动保存，写盘由对话框「保存」按钮统一触发。
fn subscribe_cell_inputs(
    subscriptions: &mut Vec<gpui_kit::Subscription>,
    row: &RowState,
    cx: &mut Context<SetupView>,
) {
    for (column_key, input) in &row.cells {
        if *column_key == "__key" {
            continue;
        }
        subscriptions.push(cx.subscribe(input, |view, _input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && view.editing_provider.is_none() {
                view.auto_save(cx, AutoSaveKind::Tables, true);
            }
        }));
    }
    for textarea in row.textareas.values() {
        subscriptions.push(
            cx.subscribe(textarea, |view, _input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) && view.editing_provider.is_none() {
                    view.auto_save(cx, AutoSaveKind::Tables, true);
                }
            }),
        );
    }
}

/// 一个单元格当前的值：选择器（`selects`）优先，其次文本 / 多行输入。
fn cell_value(row: &RowState, key: &'static str, cx: &Context<SetupView>) -> String {
    row.selects
        .get(key)
        .cloned()
        .unwrap_or_else(|| cell(row, key, cx))
}

/// 这一行还没有任何用户填过的东西：表格的「添加」不该在它下面再叠一行。
/// `Bool` 与 `Select` 列总有默认值（`true` / 第一项），不能当作「这行填了东西」
/// 的证据。
///
/// 只看用户**能打字**的列（`cells` / `textareas` / 选择器）：MCP 新行各列初值
/// 都是空串（`add_row` 不给默认值），所以刚点出来的行是空行，再点「添加」不会
/// 多出第二张。
fn row_is_blank(table: &TableSpec, row: &RowState, cx: &Context<SetupView>) -> bool {
    table.columns.iter().all(|column| {
        matches!(column.kind, FieldKind::Bool | FieldKind::Select(_))
            || cell_value(row, column.key, cx).trim().is_empty()
    })
}

/// 新审批规则的 ID：现有数字 ID 的最大值 +1（最小 1）。手写过的非数字 ID
/// （`no-force-push` 这类）原样保留——它们出现在裁决理由与会话日志里。
fn next_rule_id(rows: &[RowState], cx: &Context<SetupView>) -> u64 {
    rows.iter()
        .filter_map(|row| row.cells.get("id"))
        .filter_map(|input| input.read(cx).value().trim().parse::<u64>().ok())
        .max()
        .unwrap_or(0)
        .saturating_add(1)
        .max(1)
}
