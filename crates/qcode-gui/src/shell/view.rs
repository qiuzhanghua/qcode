use super::*;

impl Shell {
    /// The virtual-list row that renders `block`, if any. Loose notices are
    /// their own row; a turn's input, process and answer blocks all render
    /// inside that turn's single variable-height row.
    pub(crate) fn block_unit_index(&self, block: usize) -> Option<usize> {
        self.ui.units.iter().position(|unit| match unit {
            DisplayUnit::Loose(b) => *b == block,
            DisplayUnit::Turn(t) => {
                let turn = &self.ui.app.turns[*t];
                turn.input_block == Some(block)
                    || turn.answer_blocks.contains(&block)
                    || turn.process.contains(&block)
            }
            DisplayUnit::Pending { .. } => false,
        })
    }

    /// Resolve a process row back to the block it renders, so its enclosing
    /// turn row can be remeasured when the accordion changes its height.
    pub(crate) fn process_block(&self, key: &ProcessKey) -> Option<usize> {
        match key {
            ProcessKey::Reasoning(block) => Some(*block),
            ProcessKey::Tool(call_id) => self.block_of_call(call_id),
        }
    }

    /// Resolve a tool call back to the block that carries it, if any.
    pub(crate) fn block_of_call(&self, call_id: &str) -> Option<usize> {
        self.ui.app.blocks.iter().position(
            |block| matches!(block, Block::Tool(tool) if tool.call_id.as_str() == call_id),
        )
    }

    /// Remeasure the row containing `block`, keeping the current scroll offset
    /// anchored to the top of the viewport rather than snapping to the top of
    /// the (potentially very tall) enclosing turn row.
    pub(crate) fn remeasure_block(&mut self, block: usize, cx: &mut Context<Self>) {
        if let Some(unit) = self.block_unit_index(block) {
            // 先脱离尾部跟随再重测：跟随状态下重测会把上方内容顶出视口
            //（见 anchor_scroll_off_tail）。
            self.anchor_scroll_off_tail(cx);
            self.ui.scroller.update(cx, |state, cx| {
                state.remeasure_items(unit..unit + 1, cx);
            });
        }
    }

    /// Apply an accordion change: remeasure both the previously expanded row
    /// and the newly expanded row so their height differences don't move the
    /// scroll anchor.
    pub(crate) fn set_expanded_process(
        &mut self,
        next: Option<ProcessKey>,
        cx: &mut Context<Self>,
    ) {
        let old = if self.ui.collapse_to_list {
            None
        } else {
            self.ui.expanded_process.clone()
        };
        let mut blocks = Vec::new();
        if old != next {
            if let Some(key) = &old
                && let Some(block) = self.process_block(key)
            {
                blocks.push(block);
            }
            if let Some(key) = &next
                && let Some(block) = self.process_block(key)
            {
                blocks.push(block);
            }
        }
        self.ui.expanded_process = next;
        self.ui.collapse_to_list = false;
        blocks.sort_unstable();
        blocks.dedup();
        for block in blocks {
            self.remeasure_block(block, cx);
        }
    }

    /// Refresh the running row's elapsed seconds once per second while a turn
    /// runs. The loop stops by itself once the turn ends, so no timer stays
    /// alive in idle state; the QC mark spins on its own GPUI animation.
    pub(crate) fn tick_waiting(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(1000))
                    .await;
                let alive = this.update(cx, |shell, cx| {
                    if !shell.ui.app.status.running {
                        shell.ui.waiting_ticker = false;
                        return None;
                    }
                    // 流式思考的滚动摘要在每次流式事件到达时重算（段落写完即
                    // 换行），这里只负责每秒刷新运行时长等时钟型状态。
                    cx.notify();
                    Some(())
                });
                match alive {
                    Ok(Some(())) => {}
                    _ => break,
                }
            }
        })
        .detach();
    }

    /// Jump the transcript scroller to its very bottom (the composer). The
    /// function is named `jump_to_bottom` here but kept simple — it never
    /// pins `selected_turn`, so the rail's highlight stays on whichever turn
    /// the user was looking at.
    pub(crate) fn jump_to_bottom(&mut self, cx: &mut Context<Self>) {
        self.ui
            .scroller
            .update(cx, |state, cx| state.scroll_to_end(cx));
        cx.notify();
    }

    pub(crate) fn reasoning_expanded(&self, block: usize) -> bool {
        if self.ui.collapse_all || self.ui.collapse_to_list {
            return false;
        }
        // 思考行始终默认折叠：展开 step 只露出它的标题行，正文要单独点开。
        self.ui.expanded_process == Some(ProcessKey::Reasoning(block))
    }

    pub(crate) fn toggle_reasoning(&mut self, block: usize, cx: &mut Context<Self>) {
        let next = if self.reasoning_expanded(block) {
            None
        } else {
            Some(ProcessKey::Reasoning(block))
        };
        self.set_expanded_process(next, cx);
        cx.notify();
    }

    /// 展开/折叠执行过程（thinking / tool / 外层折叠）会改变 turn 行的高度，
    /// 需要重测该行。重测前先脱离「跟随尾部」：跟随状态（钉在底部）下，布局
    /// 的 follow 分支会把 `remeasure_items` 设好的 pending 锚点覆盖并钉回
    /// 底部，新增内容会把上方状态行/折叠条顶出视口。先把锚点固定到当前
    /// 视口行（像素位置不变）再重测，内容才向下展开、按钮保持原位。
    pub(crate) fn anchor_scroll_off_tail(&self, cx: &mut Context<Self>) {
        self.ui.scroller.update(cx, |state, cx| {
            if state.is_following_tail() {
                let top = state.logical_scroll_top();
                let _ = state.scroll_to_offset(top, cx);
            }
        });
    }

    /// Fold / unfold one turn's execution-process container, tracked per-turn
    /// in `process_open_turns`. Step-mode rendering keeps the process visible
    /// while the turn runs, so this toggle only matters after it ends.
    pub(crate) fn toggle_process(&mut self, index: usize, cx: &mut Context<Self>) {
        if !self.ui.process_open_turns.insert(index) {
            self.ui.process_open_turns.remove(&index);
        }
        // 折叠/展开改变整个 turn 行的高度：先脱离尾部跟随、重测该行，保持
        // 当前滚动锚点（见 anchor_scroll_off_tail）。
        self.anchor_scroll_off_tail(cx);
        if let Some(unit) = self.turn_unit_index(index) {
            self.ui.scroller.update(cx, |state, cx| {
                state.remeasure_items(unit..unit + 1, cx);
            });
        }
        cx.notify();
    }

    /// 折叠 / 展开目标状态卡（点标题行切换）。目标卡挂在最新一轮 turn 行
    /// 内部，展开/收起改变那一行的高度，与 `toggle_process` 一样先脱离尾部
    /// 跟随再重测。
    pub(crate) fn toggle_goal(&mut self, cx: &mut Context<Self>) {
        self.goal_open = !self.goal_open;
        let index = self.ui.app.turns.len().checked_sub(1);
        self.anchor_scroll_off_tail(cx);
        if let Some(index) = index
            && let Some(unit) = self.turn_unit_index(index)
        {
            self.ui.scroller.update(cx, |state, cx| {
                state.remeasure_items(unit..unit + 1, cx);
            });
        }
        cx.notify();
    }

    /// Whether one process segment (the thinking/tool rows between two content
    /// results) is expanded. Every segment defaults to folded; it is identified
    /// by its first block index so a group spanning several steps stays one
    /// fold point.
    pub(crate) fn segment_expanded(&self, turn: usize, first_block: usize) -> bool {
        if self.ui.collapse_all || self.ui.collapse_to_list {
            return false;
        }
        self.ui.segment_open.contains(&(turn, first_block))
    }

    /// Fold / unfold one process segment.
    pub(crate) fn toggle_segment(
        &mut self,
        turn: usize,
        first_block: usize,
        cx: &mut Context<Self>,
    ) {
        if !self.ui.segment_open.insert((turn, first_block)) {
            self.ui.segment_open.remove(&(turn, first_block));
        }
        // 段内内容展开/收起同样改变 turn 行高度：先脱离尾部跟随，避免
        // 钉底状态把展开内容上方的折叠条顶出视口。
        self.anchor_scroll_off_tail(cx);
        cx.notify();
    }

    /// 对话流里的定时任务卡片：默认折叠（只有 title 框），点 title 框
    /// 展开正文，再点一次收缩。
    pub(crate) fn toggle_scheduled_card(&mut self, index: usize, cx: &mut Context<Self>) {
        if !self.ui.scheduled_open.insert(index) {
            self.ui.scheduled_open.remove(&index);
        }
        cx.notify();
    }

    /// The pause card's "继续": same task, fresh budget window. The window is
    /// the engine's to number, so the UI never claims one from its own count
    /// (ADR-0060 §2.11).
    pub(crate) fn continue_paused_turn(&mut self, cx: &mut Context<Self>) {
        if self.ui.turn_in_flight {
            return;
        }
        self.dismiss_pause();
        self.backend.continue_turn(None);
        self.ui.clear_error_banner();
        self.ui.turn_in_flight = true;
        cx.notify();
    }

    /// The pause card's "收尾": ask the model to stop where it is and write the
    /// wrap-up, using one more window. Cheaper and more predictable than
    /// silently raising the limit and letting it run on.
    pub(crate) fn wrap_up_paused_turn(&mut self, cx: &mut Context<Self>) {
        if self.ui.turn_in_flight {
            return;
        }
        self.dismiss_pause();
        self.backend.prompt(
            self.active.as_deref(),
            qcode_core::engine::WRAP_UP_PROMPT.to_string(),
            Vec::new(),
        );
        self.ui.clear_error_banner();
        self.ui.turn_in_flight = true;
        cx.notify();
    }

    /// Hide the pause card without acting on it (the user typed a new
    /// instruction instead). The turn stays paused in the log.
    pub(crate) fn dismiss_pause(&mut self) {
        if let Some(turn) = self.ui.app.paused_turn() {
            self.ui.dismissed_pause = Some(turn.id);
        }
    }

    /// Whether this turn's pause card should render: a paused, ended turn the
    /// user has not dismissed. Only cost-budget pauses show it — the round
    /// limit stays a popup alert card, and the cost one pairs the popup with
    /// this transcript box (usage reminder + action buttons).
    pub(crate) fn pause_card_visible(&self, index: usize) -> bool {
        let turn = &self.ui.app.turns[index];
        turn.pause
            .as_ref()
            .is_some_and(|pause| matches!(pause.reason, qcode_core::event::PauseReason::MaxCost))
            && turn.ended_at.is_some()
            && !turn.running()
            && self.ui.dismissed_pause != Some(turn.id)
    }

    pub(crate) fn tool_expanded(&self, call_id: &str) -> bool {
        if self.ui.collapse_all || self.ui.collapse_to_list {
            return false;
        }
        // 工具行始终默认折叠：展开 step 只露出摘要行，命令/输出要单独点开。
        self.ui.expanded_process == Some(ProcessKey::Tool(call_id.to_string()))
    }

    /// The parsed diff for a call, if it changed any text we could show.
    pub(crate) fn inline_diff(&self, call_id: &str) -> Option<Entity<DiffState>> {
        self.ui.inline_diffs.get(call_id).cloned()
    }

    /// A patch we tried to parse and could not: the row keeps its counts but
    /// must not offer a viewer that would open nothing.
    pub(crate) fn diff_broken(&self, call_id: &str) -> bool {
        self.ui.broken_diffs.contains(call_id)
    }

    /// Parses a call's patch the first time something asks to see it, so a
    /// long session pays for the diffs it actually opens. Covers replayed
    /// sessions too: their events never pass through the live hook.
    fn ensure_inline_diff(&mut self, call_id: &str, cx: &mut Context<Self>) {
        if self.ui.inline_diffs.contains_key(call_id) {
            return;
        }
        let Some(diff) = self.ui.app.tool(call_id).and_then(|tool| tool.diff.clone()) else {
            return;
        };
        if diff.patch.is_empty() {
            return;
        }
        let Ok(files) = DiffFile::parse(&diff.patch) else {
            // Remember the failure so the row stops offering to open it.
            self.ui.broken_diffs.insert(call_id.to_string());
            return;
        };
        let state = cx.new(|cx| DiffState::new(files, cx));
        self.ui.inline_diffs.insert(call_id.to_string(), state);
    }

    /// Parses every diff in a freshly loaded session. Replay never runs the
    /// live path, and skipping a patch that will not parse keeps the row from
    /// offering a "查看" button with nothing behind it.
    pub(crate) fn rebuild_inline_diffs(&mut self, cx: &mut Context<Self>) {
        self.ui.inline_diffs.clear();
        self.ui.broken_diffs.clear();
        let patches: Vec<(String, String)> = self
            .ui
            .app
            .blocks
            .iter()
            .filter_map(|block| match block {
                Block::Tool(tool) => tool
                    .diff
                    .as_ref()
                    .filter(|diff| !diff.patch.is_empty())
                    .map(|diff| (tool.call_id.clone(), diff.patch.clone())),
                _ => None,
            })
            .collect();
        for (call_id, patch) in patches {
            match DiffFile::parse(&patch) {
                Ok(files) => {
                    let state = cx.new(|cx| DiffState::new(files, cx));
                    self.ui.inline_diffs.insert(call_id, state);
                }
                Err(_) => {
                    self.ui.broken_diffs.insert(call_id);
                }
            }
        }
    }

    /// Opens the call's diff in the full-height panel.
    pub(crate) fn open_diff_view(&mut self, call_id: &str, cx: &mut Context<Self>) {
        self.ensure_inline_diff(call_id, cx);
        let Some(state) = self.ui.inline_diffs.get(call_id).cloned() else {
            return;
        };
        self.ui.diff_view = Some(state);
        self.ui.diff_view_call = Some(call_id.to_string());
        cx.notify();
    }

    pub(crate) fn close_diff_view(&mut self, cx: &mut Context<Self>) {
        self.ui.diff_view = None;
        self.ui.diff_view_call = None;
        cx.notify();
    }

    pub(crate) fn toggle_tool(&mut self, call_id: &str, cx: &mut Context<Self>) {
        let next = if self.tool_expanded(call_id) {
            None
        } else {
            self.ensure_inline_diff(call_id, cx);
            Some(ProcessKey::Tool(call_id.to_string()))
        };
        self.set_expanded_process(next, cx);
        cx.notify();
    }

    /// 展开 / 折叠一个子代理会话组：父 `subagent` 工具行持有它，内部块只在
    /// 展开后渲染。
    pub(crate) fn toggle_child_group(&mut self, group: &str, cx: &mut Context<Self>) {
        self.ui.app.toggle_child_group(group);
        cx.notify();
    }

    pub(crate) fn toggle_code(&mut self, key: String, cx: &mut Context<Self>) {
        let block = key
            .split(':')
            .next()
            .and_then(|index| index.parse::<usize>().ok());
        if !self.ui.expanded_code.remove(&key) {
            self.ui.expanded_code.insert(key);
        }
        if let Some(block) = block {
            self.remeasure_block(block, cx);
        }
        cx.notify();
    }

    pub(crate) fn turn_unit_index(&self, turn_index: usize) -> Option<usize> {
        self.ui
            .units
            .iter()
            .position(|unit| matches!(unit, DisplayUnit::Turn(index) if *index == turn_index))
    }

    pub(crate) fn jump_to_turn(&mut self, turn_index: usize, cx: &mut Context<Self>) {
        if turn_index >= self.ui.app.turns.len() {
            return;
        }
        self.ui.selected_turn = Some(turn_index);
        // 最后一轮：直接钉到对话尾部（最新内容在底部）。把这一轮的顶部钉到
        // 视口顶会从尾部跳开——列表正跟随尾部时，视口已经在这轮内部，
        // 点击「最底下」的刻度反而上滚一段，看起来像「跳一下」。
        if turn_index + 1 == self.ui.app.turns.len() {
            self.ui
                .scroller
                .update(cx, |state, cx| state.scroll_to_end(cx));
        } else if let Some(unit) = self.turn_unit_index(turn_index) {
            self.ui
                .scroller
                .update(cx, |state, cx| state.scroll_to_item(unit, cx));
        }
        cx.notify();
    }

    pub(crate) fn step_turn(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.ui.app.turns.is_empty() {
            return;
        }
        let current = self
            .ui
            .selected_turn
            .unwrap_or_else(|| self.ui.app.turns.len().saturating_sub(1));
        let next = if delta < 0 {
            current.saturating_sub(1)
        } else {
            (current + 1).min(self.ui.app.turns.len() - 1)
        };
        self.jump_to_turn(next, cx);
    }

    pub(crate) fn active_turn_index(&self) -> Option<usize> {
        self.ui
            .selected_turn
            .filter(|index| *index < self.ui.app.turns.len())
            .or_else(|| self.ui.app.turns.len().checked_sub(1))
    }

    /// Follow the transcript scroll: when the user scrolls so a different
    /// turn reaches the viewport, that turn's rail dot becomes active.
    ///
    /// Called from the render path as well as the scroller observer: the view
    /// redraws on every scroll (MessageScroller's ScrollBounce notifies the
    /// current view per frame), so the highlight follows the scroll
    /// continuously instead of only when the scrolled-state flips.
    pub(crate) fn sync_active_turn_from_scroll(&mut self, cx: &mut Context<Self>) {
        let state = self.ui.scroller.read(cx);
        let target = if state.is_following_tail() {
            // Pinned to the bottom: the latest turn is active.
            self.ui.app.turns.len().checked_sub(1)
        } else {
            let top = state.logical_scroll_top().item_ix;
            self.ui
                .units
                .iter()
                .skip(top)
                .find_map(|unit| match unit {
                    DisplayUnit::Turn(index) => Some(*index),
                    DisplayUnit::Loose(_) => None,
                    DisplayUnit::Pending { .. } => None,
                })
                // 视口已经滚过最后一轮（落在尾部打字行/空白行）：高亮最后一轮。
                .or_else(|| self.ui.app.turns.len().checked_sub(1))
        };
        if let Some(target) = target
            && target < self.ui.app.turns.len()
            && self.ui.selected_turn != Some(target)
        {
            self.ui.selected_turn = Some(target);
            cx.notify();
        }
    }

    pub(crate) fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.prefs.theme = if self.prefs.theme == "dark" {
            "light".to_string()
        } else {
            "dark".to_string()
        };
        // 只写主题：整份覆盖会把 `last_session`/窗口几何冲回旧值。
        let theme = self.prefs.theme.clone();
        if let Err(error) = GuiPreferences::update(&self.data_dir, |prefs| prefs.theme = theme) {
            self.ui.app.push_notice(qcode_i18n::trp(
                "gui.notice.cannot_save_gui_json",
                &[error.to_string().as_str()],
            ));
        }
        self.prefs.apply(cx);
        cx.notify();
    }

    /// Cmd+= / Cmd+- on macOS, Ctrl+= / Ctrl+- elsewhere, zoom the whole UI's
    /// text: shift the base font size by one pixel within the
    /// FONT_SIZE_MIN..=FONT_SIZE_MAX bounds. Persisted like the settings form's
    /// Font size field, then re-applied to the theme (default text) and to
    /// every `sp`-scaled typography token.
    pub(crate) fn zoom_font(&mut self, delta: i32, cx: &mut Context<Self>) {
        // `FONT_SIZE_PX` is the single source of truth; the global fallback
        // listener may already have applied the step (making this a no-op).
        let current = FONT_SIZE_PX.load(std::sync::atomic::Ordering::Relaxed) as i32;
        let next = (current + delta).clamp(
            crate::gui_prefs::FONT_SIZE_MIN as i32,
            crate::gui_prefs::FONT_SIZE_MAX as i32,
        ) as u32;
        if next == current as u32 {
            return;
        }
        self.prefs.font_size = next;
        FONT_SIZE_PX.store(next, std::sync::atomic::Ordering::Relaxed);
        if let Err(error) = GuiPreferences::update(&self.data_dir, |prefs| prefs.font_size = next) {
            self.ui.app.push_notice(qcode_i18n::trp(
                "gui.notice.cannot_save_gui_json",
                &[error.to_string().as_str()],
            ));
        }
        self.prefs.apply(cx);
        cx.notify();
    }

    /// 重置缩放：把字体轴恢复到默认字号（等价按 Ctrl/Cmd+0）。
    pub(crate) fn reset_zoom(&mut self, cx: &mut Context<Self>) {
        let next = crate::gui_prefs::DEFAULT_FONT_SIZE;
        let current = FONT_SIZE_PX.load(std::sync::atomic::Ordering::Relaxed);
        if next == current {
            return;
        }
        self.prefs.font_size = next;
        FONT_SIZE_PX.store(next, std::sync::atomic::Ordering::Relaxed);
        if let Err(error) = GuiPreferences::update(&self.data_dir, |prefs| prefs.font_size = next) {
            self.ui.app.push_notice(qcode_i18n::trp(
                "gui.notice.cannot_save_gui_json",
                &[error.to_string().as_str()],
            ));
        }
        self.prefs.apply(cx);
        cx.notify();
    }

    /// 记下刚被点中的复制按钮，让它短暂显示「已复制」。过期由
    /// `copied_recently` 按时间判断，不需要额外的定时器。
    pub(crate) fn mark_copied(&mut self, flash: String, cx: &mut Context<Self>) {
        self.copied_flash = Some((flash, std::time::Instant::now()));
        cx.notify();
    }

    /// 这个复制按钮刚被点过吗（1.5 秒内）。
    pub(crate) fn copied_recently(&self, flash: &str) -> bool {
        self.copied_flash.as_ref().is_some_and(|(id, at)| {
            id == flash && at.elapsed() < std::time::Duration::from_millis(1500)
        })
    }

    pub(crate) fn open_settings(&mut self, cx: &mut Context<Self>) {
        // 已有设置窗口且仍存活：不新开窗口，直接调到最上层。
        if let Some(handle) = self.settings_window
            && cx.windows().contains(&handle)
        {
            // Windows：用原生 HWND 置顶，完全不经过 GPUI 窗口 update。但
            // `SetForegroundWindow`/`ShowWindow` 仍会同步给设置窗口送出
            // WM_ACTIVATE 等消息，GPUI 的 WndProc 会把它们派发成输入事件，
            // 在本次点击派发（App 已被可变借用）内再次借用 App →
            // RefCell already borrowed。因此同样推迟到本次派发结束后执行，
            // 与下方跨窗口 update 的异步化同理。
            #[cfg(target_os = "windows")]
            {
                if let Some(hwnd) = self.settings_hwnd {
                    cx.spawn(async move |_this, _cx| {
                        crate::tray::show_settings_hwnd(hwnd);
                    })
                    .detach();
                }
                return;
            }
            // 其它平台：异步跨窗口激活。
            #[cfg(not(target_os = "windows"))]
            {
                cx.spawn(async move |_this, cx| {
                    let _ = handle.update(cx, |_view, window, _cx| {
                        crate::tray::show_settings_window(window);
                    });
                })
                .detach();
                return;
            }
        }
        let config_path = self.config_path.clone();
        let data_dir = self.data_dir.clone();
        // ADR-0110 §2: hand over the running session's skill index (and the
        // workspace the engine resolved project roots against), so the 技能
        // page lists what the model actually has — served skills included.
        // Read before the closure below moves `self` into the window callback.
        let skills = self
            .backend
            .skill_index()
            .map(|index| (index, self.backend.cwd().to_path_buf()));
        // 设置窗口跟随主窗口的尺寸：宽高都是主窗口的 3/4，相对主窗口横竖
        // 居中。主窗口几何由 render 每帧写入 `prefs.window_geometry`（全局
        // 坐标），多显示器下也正落在主窗口中央。取不到时退回固定尺寸。
        let (size, origin) = match self.prefs.window_geometry.as_ref() {
            Some(geometry) => {
                let width = geometry.width * 3.0 / 4.0;
                let height = geometry.height * 3.0 / 4.0;
                let x = geometry.x + (geometry.width - width) / 2.0;
                let y = geometry.y + (geometry.height - height) / 2.0;
                (size(px(width), px(height)), point(px(x), px(y)))
            }
            None => (size(px(968.0), px(524.0)), point(px(280.0), px(120.0))),
        };
        let mut options = window_icon::attach(WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(origin, size))),
            titlebar: Some(TitlebarOptions {
                title: Some(qcode_i18n::tr("gui.setup.window_title").into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(9.0), px(9.0))),
            }),
            ..Default::default()
        });
        // 自绘标题栏：与主窗口一致（`run::run`）。Windows/macOS 由
        // `appears_transparent` 隐藏系统标题栏，Linux 显式请求客户端装饰；
        // 关闭按钮与拖拽区由设置页头部自绘。
        options.app_owns_titlebar_drag = true;
        #[cfg(target_os = "linux")]
        {
            options.window_decorations = Some(gpui_kit::WindowDecorations::Client);
        }
        // 记录原生 HWND，供下次点「设置」时原生置顶。
        #[cfg(target_os = "windows")]
        let settings_hwnd: std::rc::Rc<std::cell::Cell<Option<isize>>> =
            std::rc::Rc::new(std::cell::Cell::new(None));
        #[cfg(target_os = "windows")]
        let settings_hwnd_in_open = settings_hwnd.clone();
        let result = gpui_kit::open_window(options, cx, move |window, cx| {
            window_icon::identify(window);
            window.activate_window();
            #[cfg(target_os = "windows")]
            if let Ok(handle) =
                <gpui_kit::Window as raw_window_handle::HasWindowHandle>::window_handle(window)
                && let raw_window_handle::RawWindowHandle::Win32(win32) = handle.as_raw()
            {
                settings_hwnd_in_open.set(Some(win32.hwnd.get()));
            }
            // ADR-0110 §2: the skills list reads the running session's index.
            let view = cx.new(|cx| {
                crate::setup::SetupView::new(config_path, data_dir, false, skills, window, cx)
            });
            // One close path for all three settings windows: flush the pending
            // auto save, stop background tasks, then hide-then-remove so the
            // platform's deactivation callback never targets a removed window
            // ("window not found"). See `setup::wire_close_handler`.
            crate::setup::wire_close_handler(window, &view, cx);
            view
        });
        // gpui-kit 0.13: open_window 异步化，结果通过 await 拿回；窗口句柄在
        // spawn 内写回 `self.settings_window`（原同步 match 不再成立）。
        #[cfg(target_os = "windows")]
        let hwnd = settings_hwnd;
        cx.spawn(async move |shell, cx| match result.await {
            Ok((handle, view)) => {
                let _ = shell.update(cx, |shell, cx| {
                    shell.settings_window = Some(handle);
                    // 退出前要它刷掉还没落盘的输入（见 `Shell::quit_now`）。
                    shell.settings_view = Some(view.downgrade());
                    #[cfg(target_os = "windows")]
                    {
                        shell.settings_hwnd = hwnd.get();
                    }
                    cx.notify();
                });
            }
            Err(error) => tracing::warn!(%error, "cannot open settings"),
        })
        .detach();
    }

    /// Expand ↔ icon rail (ADR-0063 §1). The one writer for `sidebar_expanded`,
    /// shared by `Cmd+B` and the rail's expand button so the two can never drift.
    pub(crate) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_expanded = !self.sidebar_expanded;
        self.persist_sidebar(cx);
        cx.notify();
    }

    /// 打开全局搜索弹窗：刷新缓存保证结果最新、清空上次的查询词、聚焦输入框。
    pub(crate) fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 会话标题 / 定时任务列表是缓存的，打开时刷新一次保证结果最新。
        self.refresh_tasks();
        // 与模型搜索一致：重新打开时清空查询词与输入框内容。
        self.search_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
        });
        self.search_query = String::new();
        self.search_open = true;
        let focus = self.search_input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// 打开「关于 QCode」弹窗：读一次 config 缓存展示数据（不再在渲染里做
    /// 文件系统调用），内容对齐设置页 About（版本 / 说明 / 路径 / 默认模型 / 计数）。
    pub(crate) fn open_about(&mut self, cx: &mut Context<Self>) {
        self.apps_menu_open = false;
        let version = env!("CARGO_PKG_VERSION").to_string();
        let config_path = self.config_path.display().to_string();
        let data_dir = self.data_dir.display().to_string();
        let summary = match qcode_kernel::config::load(&self.config_path) {
            Ok(config) => AboutSummary {
                default_model: format!(
                    "{} · {}",
                    config
                        .default_model
                        .provider
                        .unwrap_or_else(|| "(none)".into()),
                    config
                        .default_model
                        .model
                        .unwrap_or_else(|| "(provider default)".into()),
                ),
                counts: format!(
                    "{} · {} · {} · {}",
                    config.providers.len(),
                    config.pricing.len(),
                    config.approval.rules.len(),
                    config.mcp.servers.len(),
                ),
                version,
                config_path,
                data_dir,
            },
            Err(error) => AboutSummary {
                default_model: format!("cannot read config: {error}"),
                counts: String::new(),
                version,
                config_path,
                data_dir,
            },
        };
        self.about_summary = Some(summary);
        self.about_open = true;
        cx.notify();
    }

    /// 点击「检查更新」：先跑 `qc update --check` 查本地与远程版本，结果经
    /// mpsc 通道由 `poll` 回收后弹「检查更新」框——一致只显示版本号；不一致
    /// 展示两版本号，等用户点「进行更新」才真正安装。
    pub(crate) fn run_update_check(&mut self, cx: &mut Context<Self>) {
        if self.update_pending {
            return;
        }
        self.apps_menu_open = false;
        self.update_check = None;
        self.update_pending = true;
        self.ui
            .app
            .push_notice(qcode_i18n::tr("gui.apps.update.checking").into_owned());
        self.spawn_updater(UpdateJob::Check, cx);
    }

    /// 点「检查更新」弹框里的「进行更新」：真正执行安装。
    pub(crate) fn start_update_install(&mut self, cx: &mut Context<Self>) {
        self.update_check = None;
        self.update_pending = true;
        self.ui
            .app
            .push_notice(qcode_i18n::tr("gui.apps.update.installing").into_owned());
        self.spawn_updater(UpdateJob::Install, cx);
    }

    /// spawn 一个 `qc update` 子进程（`Check` → `--check`，`Install` → `--yes`）。
    fn spawn_updater(&mut self, job: UpdateJob, cx: &mut Context<Self>) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.update_rx = Some(rx);
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(|dir| dir.to_path_buf()));
        std::thread::spawn(move || {
            let result = run_updater(&exe_dir, job);
            let _ = tx.send(result.map(|stdout| (job, stdout)));
        });
        cx.notify();
    }

    /// `poll`（每 ~1s 的 ticker）里回收更新子进程结果。
    pub(crate) fn reap_update_result(&mut self, cx: &mut Context<Self>) {
        let Some(rx) = self.update_rx.take() else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok((job, stdout))) => {
                self.update_pending = false;
                match job {
                    UpdateJob::Check => self.finish_update_check(&stdout, cx),
                    UpdateJob::Install => self.finish_update_install(&stdout, cx),
                }
            }
            Ok(Err(error)) => {
                self.update_pending = false;
                self.ui.app.push_notice(error);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                // 还没结束：rx 放回去，下个 tick 再收。
                self.update_rx = Some(rx);
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.update_pending = false;
            }
        }
        cx.notify();
    }

    /// 检查阶段的结果：一致 → `UpToDate` 弹框；有新版 → `Available` 弹框。
    fn finish_update_check(&mut self, stdout: &str, cx: &mut Context<Self>) {
        let tokens = version_tokens(stdout);
        match (tokens.first().cloned(), tokens.get(1).cloned()) {
            (Some(current), Some(latest)) if version_newer(&latest, &current) => {
                self.update_check = Some(UpdateCheckState::Available { latest, current });
            }
            (Some(current), _) => {
                self.update_check = Some(UpdateCheckState::UpToDate { current });
            }
            _ => {
                let snippet = stdout.chars().take(200).collect::<String>();
                self.ui
                    .app
                    .push_notice(qcode_i18n::trp("gui.apps.update.unparsable", &[snippet]));
            }
        }
        cx.notify();
    }

    /// 安装阶段的结果：成功 → notice「已更新到…」。
    fn finish_update_install(&mut self, stdout: &str, cx: &mut Context<Self>) {
        let tokens = version_tokens(stdout);
        match (tokens.first(), tokens.get(1)) {
            (Some(current), Some(latest)) if version_newer(latest, current) => {
                self.ui
                    .app
                    .push_notice(qcode_i18n::trp("gui.apps.update.updated", &[latest]));
            }
            _ => {
                let snippet = stdout.chars().take(200).collect::<String>();
                self.ui
                    .app
                    .push_notice(qcode_i18n::trp("gui.apps.update.unparsable", &[snippet]));
            }
        }
        cx.notify();
    }

    /// Open one sidebar section: make sure it is expanded (a collapsed section
    /// gets expanded, an open one stays open). The other section keeps its own
    /// state — the two fold independently. Used by places that need a section
    /// visible (新建任务、打开会话), not by the header's click.
    pub(crate) fn open_sidebar_section(
        &mut self,
        section: crate::shell::SidebarSection,
        cx: &mut Context<Self>,
    ) {
        match section {
            crate::shell::SidebarSection::Tasks => self.tasks_section_open = true,
            crate::shell::SidebarSection::Schedule => self.schedule_section_open = true,
        }
        self.persist_sidebar(cx);
        cx.notify();
    }

    /// Toggle one sidebar section: expanded → collapsed, collapsed → expanded.
    /// The header's click. The other section keeps its own state.
    pub(crate) fn toggle_sidebar_section(
        &mut self,
        section: crate::shell::SidebarSection,
        cx: &mut Context<Self>,
    ) {
        match section {
            crate::shell::SidebarSection::Tasks => {
                self.tasks_section_open = !self.tasks_section_open;
            }
            crate::shell::SidebarSection::Schedule => {
                self.schedule_section_open = !self.schedule_section_open;
            }
        }
        self.persist_sidebar(cx);
        cx.notify();
    }

    /// What the rail's 任务 / 定时任务 icons do: switch the main view, and make
    /// sure the corresponding sidebar section is expanded (a collapsed section
    /// comes back) — without touching the sidebar's width. The other section
    /// keeps its own state. Icon semantics stay uniform (ADR-0063 §4, choice A2).
    pub(crate) fn show_main_view(
        &mut self,
        view: crate::shell::MainView,
        section: Option<crate::shell::SidebarSection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match view {
            crate::shell::MainView::Task => {
                if let Some(section) = section {
                    // 展开对应段（另一段保持自己的状态）。
                    match section {
                        crate::shell::SidebarSection::Tasks => self.tasks_section_open = true,
                        crate::shell::SidebarSection::Schedule => {
                            self.schedule_section_open = true;
                        }
                    }
                }
                self.enter_task_view(cx);
            }
            crate::shell::MainView::Schedule => {
                if let Some(section) = section {
                    match section {
                        crate::shell::SidebarSection::Tasks => self.tasks_section_open = true,
                        crate::shell::SidebarSection::Schedule => {
                            self.schedule_section_open = true;
                        }
                    }
                }
                self.view = crate::shell::MainView::Schedule;
            }
            crate::shell::MainView::Terminal => self.open_terminal_view(window, cx),
        }
        self.persist_sidebar(cx);
        cx.notify();
    }

    /// Write the two sidebar states to `gui.json`. Collapsing is a mouse-reachable
    /// act now, so starting expanded every launch would read as broken (§7).
    fn persist_sidebar(&self, cx: &mut Context<Self>) {
        let expanded = self.sidebar_expanded;
        let tasks_open = self.tasks_section_open;
        let schedule_open = self.schedule_section_open;
        if let Err(error) = crate::GuiPreferences::update(&self.data_dir, |prefs| {
            prefs.sidebar_expanded = expanded;
            prefs.tasks_section_open = tasks_open;
            prefs.schedule_section_open = schedule_open;
        }) {
            // A failed write is not worth a dialog: the window still works, and
            // the next successful write catches up.
            tracing::warn!(%error, "cannot save sidebar state");
        }
        let _ = cx;
    }
}

/// 定位同目录的 `qc` 并执行 `qc update`（`Check` → `--check` 只查版本；
/// `Install` → `--yes` 免确认安装），返回 stdout 或错误串。`qc` 与 GUI 同目录
/// （更新目标是 qc/qcd，不覆盖 GUI 自身）。
fn run_updater(exe_dir: &Option<std::path::PathBuf>, job: UpdateJob) -> Result<String, String> {
    let dir = exe_dir
        .as_ref()
        .ok_or_else(|| qcode_i18n::tr("gui.apps.update.cannot_locate_exe").into_owned())?;
    let qc = dir.join(if cfg!(target_os = "windows") {
        "qc.exe"
    } else {
        "qc"
    });
    if !qc.is_file() {
        return Err(qcode_i18n::trp(
            "gui.apps.update.no_updater",
            &[qc.display().to_string()],
        ));
    }
    let args: &[&str] = match job {
        UpdateJob::Check => &["update", "--check"],
        UpdateJob::Install => &["update", "--yes"],
    };
    let output = std::process::Command::new(&qc)
        .args(args)
        .output()
        .map_err(|error| qcode_i18n::trp("gui.apps.update.cannot_run", &[error.to_string()]))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    if output.status.success() {
        Ok(stdout)
    } else {
        Err(format!("{stdout} {stderr}").trim().to_string())
    }
}

/// 从输出里按序抽取版本号 token（`v0.22.1` / `0.22.1`）：`qc update` 先打印
/// 「当前版本」再打印「最新版本」，所以前两个 token 即两者。版本号是语言无关的，
/// 解析它比解析翻译后的文案可靠。
fn version_tokens(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'v' && bytes.get(i + 1).is_some_and(|byte| byte.is_ascii_digit()) {
            let mut j = i + 1;
            while j < bytes.len() && (bytes[j].is_ascii_digit() || bytes[j] == b'.') {
                j += 1;
            }
            let token = &text[i..j];
            if token[1..].contains('.') {
                out.push(token.to_string());
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// `latest` 是否比 `current` 新（按数字分量逐段比较，`v` 前缀忽略）。
fn version_newer(latest: &str, current: &str) -> bool {
    let parts = |version: &str| -> Vec<u64> {
        version
            .trim_start_matches('v')
            .split('.')
            .filter_map(|part| part.parse::<u64>().ok())
            .collect()
    };
    parts(latest) > parts(current)
}
