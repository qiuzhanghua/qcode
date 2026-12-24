//! Routing engine events to the view they belong to (ADR-0058 §3, §5).
//!
//! `poll` is a drain over one channel that now carries *every* session's
//! events, each wrapped in a [`SessionEvent`] with its [`SessionTarget`]. This
//! module is the pure half of that drain: given a view and an event, apply it
//! and report what the window still has to do (repaint, refresh the task list,
//! say a turn failed). Everything here works on a [`TaskUi`] (a session with no
//! view at all goes to [`crate::dormant`] instead), never on `Shell`, because
//! the visible view and a parked view must be able to receive the same event
//! with different consequences for the window.

use super::*;
use crate::dormant::Applied;

/// Apply one event to a view. Returns what the window still has to do.
///
/// The `resetting` gate is per view: while a view waits for its own
/// `SessionChanged` it drops everything else, so the tail of the session it is
/// leaving cannot be painted into the one it is entering.
pub(crate) fn apply_to_ui(
    ui: &mut TaskUi,
    event: UiEvent,
    conversation_message_limit: u32,
) -> Applied {
    let mut applied = Applied::default();
    if ui.resetting && !matches!(&event, UiEvent::SessionChanged { .. }) {
        return applied;
    }
    if ui.resetting {
        ui.resetting = false;
    }
    match event {
        UiEvent::Event(event) => {
            // Highest log sequence this view has been shown. A parked view
            // older than its log must be replayed, not restored.
            ui.seen_seq = ui.seen_seq.max(event.seq);
            let turn_started = matches!(event.kind, EventKind::TurnStarted(_));
            let turn_ended = matches!(event.kind, EventKind::TurnEnded(_));
            let turns_before = ui.app.turns.len();
            // 排队追加的问题被拆成独立 turn 时不会有 TurnStarted 事件，但
            // turn 数会增加；TurnEnded 属于整个 run，先把此刻仍开着的
            // turn 记下来，结束时（含拆出的 B）一起折叠执行过程。
            let open_before: Vec<usize> = ui
                .app
                .turns
                .iter()
                .enumerate()
                .filter(|(_, turn)| turn.running())
                .map(|(index, _)| index)
                .collect();
            ui.app.apply(&event);
            // TurnStarted 清序号：防残留号被后续回合复用（没有提前预告，
            // 序号只来自撞上限暂停的重新打号）。三张超限卡（成本 / 轮数墙 /
            // 长对话）一起清，新回合的事件按新状态重新打号。
            if turn_started {
                ui.arbiter.clear(crate::arbiter::AlertSlot::RoundHint);
                ui.arbiter.clear(crate::arbiter::AlertSlot::TurnLimit);
                ui.arbiter.clear(crate::arbiter::AlertSlot::ConversationLimit);
                // 预算预告属于发出它的那一轮：新一轮开始清掉旧号。
                ui.arbiter.clear(crate::arbiter::AlertSlot::BudgetHint);
            }
            // 成本跨过 75% 预算：引擎写 `budget_hint` 事件，给预算卡打号。
            if matches!(event.kind, EventKind::BudgetHint(_)) {
                ui.arbiter.stamp(crate::arbiter::AlertSlot::BudgetHint);
            }
            // The engine injected a steered message: its Inbox item is gone, so
            // drop the pending row now instead of waiting for the runtime's
            // 250ms snapshot tick.
            if let EventKind::UserMessage(message) = &event.kind
                && let Some(id) = &message.queued_id
            {
                ui.steering.retain(|item| &item.id != id);
            }
            // 引擎写进日志、且引擎无法自行处理的错误（输出截断、无进展……）
            // 显示在输入框上方的提示框里，保留完整信息。
            if let EventKind::Error(error) = &event.kind {
                ui.set_error_banner(format!("{}: {}", error.kind, error.message));
            }
            if turn_started || ui.app.turns.len() > turns_before {
                let index = ui.app.turns.len().checked_sub(1);
                ui.selected_turn = index;
                // 执行过程默认折叠（dsh 式：运行中也只显示一行摘要），用户
                // 点标题行才展开细节；清掉上一个 turn 残留的展开状态。
                if matches!(ui.expanded_process, Some(ProcessKey::Reasoning(_))) {
                    ui.expanded_process = None;
                }
                // 新消息插队（steer）拆出新 turn 时（没有 TurnStarted，只有
                // turn 数增加），此前仍在跑的旧轮已被标记为 superseded 并封口：
                // 立刻清掉它的展开态，旧轮当帧即按「已接收用户新消息」宏观折叠。
                // 只处理本次被插队的旧轮，避免误折叠用户手动展开的更早轮次。
                if !turn_started {
                    for index in &open_before {
                        if ui.app.turns.get(*index).is_some_and(|turn| turn.superseded) {
                            ui.process_open_turns.remove(index);
                        }
                    }
                }
                applied.repaint = true;
            }
            applied.changed = true;
            if turn_ended {
                // 结束后自动折叠本 run 里所有 turn 的执行过程（含排队追加
                // 拆出的），标题行仍可点开；手动展开过的旧 turn 不在这份
                // 清单里，保持原状。
                for index in open_before {
                    ui.process_open_turns.remove(&index);
                }
                // 正常收尾清号，防旧号被复用；撞上限暂停 / 长对话超限则重新
                // 打号——超限卡在暂停时仍显示（数值由各卡自己的 value 合成）。
                // 三张超限卡分开打号、互不干扰（会话标题自动生成设计同款拆分）：
                // - RoundHint = 成本已达上限（max_cost_usd 暂停，配 继续/收尾）
                // - TurnLimit = 单条消息轮数墙（回合内跑超 max_turns 暂停）
                // - ConversationLimit = 长对话提醒（累计用户消息 ≥ max_turns）
                // 预算预告同样在回合结束清号：撞满值暂停时预算卡退场，由超限卡
                // 与对话流暂停框接管。
                ui.arbiter.clear(crate::arbiter::AlertSlot::RoundHint);
                ui.arbiter.clear(crate::arbiter::AlertSlot::TurnLimit);
                ui.arbiter.clear(crate::arbiter::AlertSlot::ConversationLimit);
                ui.arbiter.clear(crate::arbiter::AlertSlot::BudgetHint);
                let EventKind::TurnEnded(ended) = &event.kind else {
                    unreachable!("turn_ended implies TurnEnded")
                };
                let pause_limit = ended.pause.as_ref().map(|pause| pause.limit);
                // 自动化回合（定时任务投递）不弹长对话卡：无人值守、用户没法
                // 点按钮（设计 §5）。轮数墙与成本暂停由引擎侧处理：scheduled
                // 回合引擎根本不会因 max_turns 暂停，成本仍是兜底。
                if matches!(
                    pause_limit,
                    Some(qcode_core::event::PauseLimit::Turns(_))
                ) {
                    ui.arbiter.stamp(crate::arbiter::AlertSlot::TurnLimit);
                } else if matches!(
                    pause_limit,
                    Some(qcode_core::event::PauseLimit::Usd(_))
                ) {
                    ui.arbiter.stamp(crate::arbiter::AlertSlot::RoundHint);
                }
                // 长对话卡（卡片 B）：累计用户消息条数 ≥ 配置的
                // `[agent] max_messages`（「执行者与上下文」设置页）。
                let over_round_threshold =
                    ui.app.turns.len() as u32 > conversation_message_limit;
                if over_round_threshold {
                    ui.arbiter.stamp(crate::arbiter::AlertSlot::ConversationLimit);
                }
                applied.turn_ended = true;
                applied.repaint = true;
            }
        }
        // A child agent's events only append nested transcript rows: they must
        // not move the parent status machine, and `seen_seq` is the parent's
        // replay watermark — a child's sequence number would corrupt it.
        // (This arm was folded into the one above until ADR-0087, so a
        // sub-agent's tool calls landed in the parent turn as if the parent had
        // made them.)
        UiEvent::Child(event) => {
            ui.app.apply_child(&event);
            applied.changed = true;
            applied.repaint = true;
        }
        UiEvent::Delta(delta) => {
            ui.app.apply_delta(&delta);
            applied.changed = true;
        }
        UiEvent::Approval(view) => {
            ui.arbiter.stamp_approval(&view.call_id);
            ui.approvals.push(view);
            applied.repaint = true;
        }
        UiEvent::ApprovalClosed { call_id } => {
            ui.approvals.closed(&call_id);
            ui.arbiter.remove_approval(&call_id);
            if ui.restoring.as_deref() == Some(call_id.as_str()) {
                ui.restoring = None;
                ui.arbiter.clear(crate::arbiter::AlertSlot::Restoring);
                applied.changed = true;
            }
            applied.repaint = true;
        }
        UiEvent::Question(view) => {
            ui.arbiter.stamp_question(&view.call_id);
            ui.questions.push(view);
            // One panel at a time: open it now if nothing is on screen.
            if ui.question.is_none()
                && let Some(view) = ui.questions.current().cloned()
            {
                ui.question = Some(QuestionPanel::new(view));
            }
            applied.repaint = true;
        }
        UiEvent::QuestionClosed { call_id } => {
            ui.questions.closed(&call_id);
            ui.arbiter.remove_question(&call_id);
            // The panel on screen belongs to this call: dismiss it.
            if ui
                .question
                .as_ref()
                .is_some_and(|panel| panel.view.call_id == call_id)
            {
                ui.question = None;
                ui.question_input = None;
                ui.question_ticker = false;
            }
            applied.repaint = true;
        }
        UiEvent::SessionChanged { id } => {
            ui.empty_draft = false;
            applied.session_changed = Some(id);
            applied.repaint = true;
        }
        UiEvent::TurnFailed { message } => {
            ui.empty_draft = false;
            ui.restoring = None;
            ui.arbiter.clear(crate::arbiter::AlertSlot::Restoring);
            // 引擎没发 TurnEnded 就退出了：收口当前 turn，否则卡片会一直
            // 显示 running、耗时不停增长。同时折叠执行过程——正常收尾走上面
            // `turn_ended` 分支折叠，这里引擎不发 TurnEnded，手动清掉运行中
            // turn 的展开态，避免失败后过程区仍摊开着。
            for (index, turn) in ui.app.turns.iter().enumerate() {
                if turn.running() {
                    ui.process_open_turns.remove(&index);
                }
            }
            ui.app.abort_turn(qcode_core::event::TurnStatus::Failed);
            ui.app.status.last = None;
            ui.approvals = ApprovalQueue::default();
            // 整队替换了审批队列，镜像清空仲裁器里的审批序号，防残留旧头项。
            ui.arbiter.clear_approvals();
            // 这条事件的含义是「这个 turn 不会再有下文了」，所以它也**结算**
            // 「有 turn 在跑」。正常情况下 `TurnFinished` 紧随其后、本来也会清掉
            // 标记，但创建任务失败的两条路径只发这一条；只靠 `TurnFinished` 的话，
            // 那里标记会一直为真——任务看着在跑、目录改动永远排在 `pending_roots`
            // 里等一个不会来的 turn。
            ui.turn_in_flight = false;
            // 完整报错放在输入框上方的提示框里（状态栏那条由调用者补）。
            ui.set_error_banner(message.clone());
            applied.turn_failed = Some(message);
            applied.changed = true;
            applied.repaint = true;
        }
        // 只说话、不动 turn 状态：命令被拒、选项没生效。turn 可能还在跑，
        // 结算 `turn_in_flight` 会把一个活着的 turn 显示成空闲。
        UiEvent::Notice { message } => {
            ui.set_error_banner(message);
            applied.repaint = true;
        }
        UiEvent::TurnFinished { .. } => {
            ui.turn_in_flight = false;
            ui.restoring = None;
            ui.arbiter.clear(crate::arbiter::AlertSlot::Restoring);
            applied.changed = true;
            applied.repaint = true;
        }
        UiEvent::QueueChanged { items } => {
            ui.queue = items;
            applied.changed = true;
        }
        UiEvent::SteeringChanged { items } => {
            ui.steering = items;
            applied.changed = true;
        }
        // 定时任务事件是 host 级的，不进会话视图。
        UiEvent::ScheduleChanged
        | UiEvent::ScheduleCreated { .. }
        | UiEvent::ScheduleNotice { .. }
        | UiEvent::ScheduleRunNowRejected { .. }
        // 会话标题变化由 `Shell::poll` 直接刷新任务列表，不进会话视图。
        | UiEvent::TasksChanged
        // 标题实时预览同样由 `Shell::poll` 处理（叠加进任务列表标题）。
        | UiEvent::TitlePreview { .. } => {}
    }
    applied
}
