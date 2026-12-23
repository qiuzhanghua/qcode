use crate::*;

#[derive(Debug, Clone)]
pub struct App {
    pub blocks: Vec<Block>,
    /// Turn view over `blocks`; block indices are stable for the session.
    pub turns: Vec<Turn>,
    /// The open turn, if any.
    pub current_turn: Option<usize>,
    /// Timestamp of the most recent applied event. A replayed log can end right
    /// after `turn_started` (the process died mid-turn); sealing that turn at
    /// this timestamp keeps it from rendering as forever running.
    pub last_ts: Option<OffsetDateTime>,
    /// Blocks that are not part of a turn (pre-session notices, skill dumps).
    pub loose_blocks: Vec<usize>,
    /// Live reasoning for the open turn, replaced by the authoritative message.
    pub reasoning_streaming: String,
    /// The engine is retrying a failed provider call; `None` when no retry is
    /// in flight. Drives the transcript's retry row (live only, never replayed).
    pub retry: Option<RetryInfo>,
    /// Block holding the live reasoning row so it keeps its place in the
    /// chronological process order (reasoning before the next tool call).
    pub streaming_reasoning_block: Option<usize>,
    /// Text streamed for the message currently being generated. Cleared when
    /// the authoritative `assistant_message` event arrives.
    pub streaming: String,
    /// The turn whose `streaming` / `reasoning_streaming` text is live. With
    /// steering, several turns can be open at once (A and the steered B); each
    /// turn renders only the streaming that belongs to it, so B's answer does
    /// not duplicate into A's card.
    pub streaming_turn: Option<usize>,
    /// Multi-line composer. Editing is toolkit-neutral; the renderer draws it.
    /// cursor movement; the app only decides when Enter submits (Ctrl-N and
    /// Shift/Alt+Enter insert a newline).
    pub composer: Composer,
    /// Rows scrolled up from the bottom of the transcript (0 = follow tail).
    pub scroll: usize,
    /// 翻历史游标：prompt_history()[cursor - 1] 是当前回显的条目；
    /// == 0 表示空输入框（未翻阅）。TUI 用；GUI 用
    /// TaskUi::prompt_history_cursor（随任务 park/install 交换）。
    pub history_cursor: usize,
    pub status: Status,
    /// Active sandbox backend (`none`, `sandbox-exec`, `bwrap`, `landlock`).
    /// Kept as a string so the TUI does not depend on `qcode-tools`.
    pub sandbox: String,
    /// Estimated prompt tokens reported by the engine before the last call.
    pub context_tokens: u64,
    /// Context window from `[context] window_tokens`; `None` until configured
    /// or reported by the engine.
    pub context_window: Option<u64>,
    /// Status-bar format for context usage (Ctrl-T cycles Auto/Percent/Tokens).
    pub context_display: ContextDisplay,
    /// Child groups in order, one per `subagent` call (child session ids).
    pub child_groups: Vec<String>,
    /// Child groups whose nested blocks are shown. Groups default to **folded**;
    /// a group lands here only after the user (or `/subagents`) explicitly
    /// expands it.
    pub expanded_children: HashSet<String>,
    pub approval: Option<ApprovalPrompt>,
    pub question: Option<QuestionPrompt>,
    /// Ctrl-C has been pressed once; the next one quits.
    pub quit_armed: bool,
    /// Skills available to this session, for the `/skills` debug commands.
    pub skills: Vec<SkillView>,
    /// An approval/probe answer was submitted and the engine has not confirmed
    /// it yet; the composer stays locked until `approval_decided` arrives.
    pub restoring: bool,
    /// `[ui] busy_delivery = "steer"`: sending while a turn runs steers the
    /// draft into it instead of queueing a follow-up.
    pub steer_on_send: bool,
    /// Latest `budget_hint` of the session, for the budget-warning card
    /// (ADR-0060 §2.3).
    pub budget_hint: Option<BudgetHint>,
    /// 自动审批放行计数：LLM 预审直接放行的 Ask 操作次数，状态栏展示。
    /// 由 `approval_auto_allowed` 事件累加，回放时同样累加（可恢复）。
    pub ai_allowed: u32,
    /// 完全访问放行计数：任务处于完全访问时静默放行的 Ask 操作次数。
    /// 由 `access_preset_allowed` 事件累加，回放时同样累加（可恢复）。
    pub preset_allowed: u32,
    /// The step number of the event being applied; process blocks are grouped
    /// under it into `Turn::steps`. Zero for turn/session-level events.
    pub current_step: u32,
    /// Current goal projection, rebuilt from `create_goal` / `goal_update`
    /// calls and `goal_round` continuation messages as they apply.
    pub goal: Option<qcode_core::goal::Goal>,
    /// A `create_goal` / `goal_update` call awaiting its successful result;
    /// the arguments apply to `goal` only once the call actually ran.
    pub pending_goal: Option<(String, serde_json::Value)>,
}

impl App {
    /// The turn that paused on a budget, if the newest finished turn is one.
    /// Replay reports it too; the frontend decides whether it may act on it.
    pub fn paused_turn(&self) -> Option<&Turn> {
        self.turns
            .iter()
            .rev()
            .find(|turn| turn.pause.is_some() && turn.ended_at.is_some())
    }

    /// Index of [`Self::paused_turn`], for frontends that look turns up by
    /// position (the pause card needs the process rows).
    pub fn paused_turn_index(&self) -> Option<usize> {
        self.turns
            .iter()
            .rposition(|turn| turn.pause.is_some() && turn.ended_at.is_some())
    }

    pub fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            blocks: Vec::new(),
            turns: Vec::new(),
            current_turn: None,
            last_ts: None,
            loose_blocks: Vec::new(),
            reasoning_streaming: String::new(),
            retry: None,
            streaming_reasoning_block: None,
            streaming: String::new(),
            streaming_turn: None,
            composer: Composer::new(),
            scroll: 0,
            history_cursor: 0,
            status: Status {
                provider: provider.into(),
                model: model.into(),
                turn: 0,
                cost_usd: 0.0,
                running: false,
                last: None,
                queued: 0,
                steering: 0,
                window: 1,
            },
            sandbox: "none".to_string(),
            context_tokens: 0,
            context_window: None,
            context_display: ContextDisplay::default(),
            child_groups: Vec::new(),
            expanded_children: HashSet::new(),
            approval: None,
            question: None,
            quit_armed: false,
            skills: Vec::new(),
            restoring: false,
            steer_on_send: false,
            budget_hint: None,
            current_step: 0,
            goal: None,
            pending_goal: None,
            ai_allowed: 0,
            preset_allowed: 0,
        }
    }

    /// Say something in the transcript that is not part of a turn.
    ///
    /// ADR-0103: the TUI cannot re-assemble its kernel mid-session, so when the
    /// config file changes under it the only honest thing to do is say so. This
    /// is deliberately a transcript row rather than a status-bar flash: the
    /// warning has to still be readable when the user looks back and wonders why
    /// a tightened `[sandbox]` had no effect.
    pub fn notice(&mut self, text: impl Into<String>) {
        let index = self.blocks.len();
        self.blocks.push(Block::Assistant(text.into()));
        self.loose_blocks.push(index);
        self.scroll = 0;
    }

    /// Clear the transcript before replaying a resumed session.
    ///
    /// Provider/model/sandbox/skills are configuration, not transcript state;
    /// the replayed `session_started` event refreshes the provider and model.
    pub fn reset_transcript(&mut self) {
        self.blocks.clear();
        self.turns.clear();
        self.current_turn = None;
        self.last_ts = None;
        self.loose_blocks.clear();
        self.reasoning_streaming.clear();
        self.streaming_reasoning_block = None;
        self.streaming.clear();
        self.streaming_turn = None;
        self.scroll = 0;
        self.status.turn = 0;
        self.status.cost_usd = 0.0;
        self.status.running = false;
        self.status.last = None;
        self.context_tokens = 0;
        self.child_groups.clear();
        self.expanded_children.clear();
        self.approval = None;
        self.restoring = false;
    }

    /// A non-text action from the frontend: submit, scroll, approve, quit…
    /// The composer state, for renderers and frontends (ADR-0042 §1).
    pub fn composer_state(&self) -> ComposerState {
        if self.approval.is_some() {
            ComposerState::Pending
        } else if self.restoring {
            ComposerState::Restoring
        } else if self.status.running {
            ComposerState::Running
        } else {
            ComposerState::Idle
        }
    }

    /// Turn a key press into an action. Unhandled keys return `None`.
    /// Apply one editing event. While an approval prompt is up, `y`/`a`/`n`
    /// answer it and everything else is swallowed.
    pub fn handle_input(&mut self, event: InputEvent) -> Option<UiAction> {
        self.quit_armed = false;
        if self.approval.is_some() {
            let InputEvent::Insert(ch) = event else {
                return None;
            };
            return match ch {
                'y' | 'Y' => self.answer(true, false),
                'a' | 'A' => self.answer(true, true),
                'n' | 'N' => self.answer(false, false),
                _ => None,
            };
        }
        // Typing while scrolled up returns to the live tail.
        self.scroll = 0;
        // 编辑（真正改动文本）清除历史标记：被编辑过的历史回显视为用户输入，
        // 上下键不再翻历史；仅移动光标不清标记，翻阅可继续（PROMPT-HISTORY）。
        if event.changes_text() {
            self.history_cursor = 0;
        }
        self.composer.apply(event);
        None
    }

    pub fn handle_action(&mut self, action: AppAction) -> Option<UiAction> {
        // Ctrl-C is special: the first press cancels a running turn, the second
        // quits, and any other key disarms it.
        if let AppAction::Interrupt = action {
            if self.quit_armed {
                return Some(UiAction::Quit);
            }
            self.quit_armed = true;
            return self.status.running.then_some(UiAction::Cancel);
        }
        self.quit_armed = false;

        if self.restoring && matches!(action, AppAction::Submit | AppAction::Steer) {
            // The decision is in flight: lock the interaction's submissions
            // until the engine confirms it (ADR-0042 §1, Restoring).
            return None;
        }

        // An approval prompt swallows everything except its own answers; the
        // event loop must not mutate the turn while a decision is pending.
        if self.approval.is_some() {
            return match action {
                AppAction::Approval(allow, session) => self.answer(allow, session),
                AppAction::Escape => self.answer(false, false),
                _ => None,
            };
        }

        match action {
            AppAction::Interrupt => None,
            AppAction::Approval(..) => None,
            AppAction::Newline => {
                self.composer.apply(InputEvent::Newline);
                None
            }
            AppAction::Submit => self.submit(),
            AppAction::Steer => self.steer(),
            AppAction::Escape => self.status.running.then_some(UiAction::Cancel),
            AppAction::PageUp => {
                self.scroll = self.scroll.saturating_add(SCROLL_STEP);
                None
            }
            AppAction::PageDown => {
                self.scroll = self.scroll.saturating_sub(SCROLL_STEP);
                None
            }
            // Up/Down：草稿为空或当前是未编辑的历史回显（游标>0）→ 翻历史（越界
            // clamp）；草稿是用户输入（新输入或编辑过的回显，游标==0）→ 只在输入框
            // 内移光标（多行跨行移动，单行 move_vertical 无效果）。
            AppAction::Up => {
                if self.composer.is_empty() || self.history_cursor > 0 {
                    self.history_step(-1);
                } else {
                    self.composer.apply(InputEvent::MoveUp);
                }
                None
            }
            AppAction::Down => {
                if self.composer.is_empty() || self.history_cursor > 0 {
                    self.history_step(1);
                } else {
                    self.composer.apply(InputEvent::MoveDown);
                }
                None
            }
            AppAction::ScrollToTail => {
                self.scroll = 0;
                None
            }
            AppAction::ExpandLastTool => {
                self.toggle_last_tool();
                None
            }
            AppAction::CycleContext => {
                self.context_display = self.context_display.next();
                None
            }
            AppAction::ToggleChildGroup => {
                if let Some(group) = self.child_groups.last().cloned() {
                    self.toggle_child_group(&group);
                }
                None
            }
            AppAction::PasteImage => Some(UiAction::PasteImage),
        }
    }

    /// 本会话已提交的问题，新→旧（TUI/GUI 翻历史用）。
    ///
    /// 从 locks 反推而非提交时记录：locks 是重放/回滚后唯一事实源，
    /// 回滚掉的 turn 自动从历史消失（spec PROMPT-HISTORY §数据层）。
    pub fn prompt_history(&self) -> Vec<&str> {
        self.blocks
            .iter()
            .rev()
            .filter_map(|block| match block {
                Block::User {
                    text,
                    scheduled: None,
                    question_reply: None,
                    ..
                } if !text.trim().is_empty() => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    /// 翻历史：dir 为 -1 回退（更旧）、+1 前进（更新）。草稿会被整段替换，
    /// 光标置于末尾；游标越界 clamp；cursor == len 时清空输入框。
    fn history_step(&mut self, dir: isize) {
        let len = self.prompt_history().len();
        if len == 0 {
            return; // 无历史，无操作。
        }
        let target = if dir < 0 {
            (self.history_cursor + 1).min(len)
        } else {
            self.history_cursor.saturating_sub(1)
        };
        self.history_cursor = target;
        if target == 0 {
            self.clear_composer();
        } else if let Some(text) = self.prompt_history().get(target - 1).map(|s| s.to_string()) {
            // 先克隆出拥有的 String，释放对 self.blocks 的借用，再改 composer。
            self.composer = Composer::new();
            self.composer.apply(InputEvent::InsertStr(text));
        }
        self.scroll = 0; // 回填草稿时回到 transcript 底部，避免视线错位。
    }

    pub fn push_notice(&mut self, text: impl Into<String>) {
        self.push_process(Block::Notice(text.into()));
    }

    /// Fold or unfold one sub-agent group. Groups default to folded, so the
    /// first call expands.
    pub fn toggle_child_group(&mut self, group: &str) {
        if !self.expanded_children.remove(group) {
            self.expanded_children.insert(group.to_string());
        }
    }

    pub fn child_group_folded(&self, group: &str) -> bool {
        !self.expanded_children.contains(group)
    }

    /// Number of nested blocks belonging to a group (parent row label).
    pub fn child_block_count(&self, group: &str) -> usize {
        self.blocks
            .iter()
            .filter(|block| match block {
                Block::Subagent { group: id, .. } => id == group,
                Block::Tool(tool) => tool.child && tool.group.as_deref() == Some(group),
                _ => false,
            })
            .count()
    }

    /// Toggle one tool card by call id (GUI click).
    pub fn toggle_tool(&mut self, call_id: &str) {
        if let Some(Block::Tool(tool)) = self
            .blocks
            .iter_mut()
            .find(|block| matches!(block, Block::Tool(tool) if tool.call_id == call_id))
        {
            tool.expanded = !tool.expanded;
        }
    }

    pub(crate) fn toggle_last_tool(&mut self) {
        if let Some(tool) = self.blocks.iter_mut().rev().find_map(|block| match block {
            Block::Tool(tool) => Some(tool),
            _ => None,
        }) {
            tool.expanded = !tool.expanded;
        }
    }
}
