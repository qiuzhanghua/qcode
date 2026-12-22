//! 九类提醒卡片的显示仲裁器（一次只显示一张、其余按到达顺序排队）。
//!
//! 保留各卡片现有数据结构（`ApprovalQueue`/`QuestionQueue`/`error_banner`/
//! `command_output`/`restoring`）不动，这里只负责给每张"变为待
//! 显示"的卡分配一个单调递增的到达序号；渲染时显示序号最小的那张，关闭后
//! 自然露出下一张。队列型槽（approval/question）按项镜像分配序号，保证同一
//! 类型多个在队时前端序号随队列前端走，不破坏跨类型到达顺序。

use std::collections::VecDeque;

/// 九类 composer 卡片的槽位。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AlertSlot {
    Approval,
    Question,
    Error,
    BudgetHint,
    /// 成本已达上限卡（`max_cost_usd` 暂停）：新建任务 / 忽略。
    RoundHint,
    /// 单条消息轮数墙卡（回合内跑超 `max_turns` 暂停）：暂停会话 / 忽略。
    TurnLimit,
    /// 长对话超限卡（累计用户消息 ≥ `max_turns`，纯提醒）：新建会话 / 忽略。
    ConversationLimit,
    CommandOutput,
    Restoring,
}

/// 九类卡片共用的显示仲裁器。
#[derive(Debug, Default)]
pub struct AlertArbiter {
    /// 单调递增的到达序号，保证「先到先显示」。
    next: u64,
    /// 镜像 `ui.approvals`：每个在队审批的 (call_id, 序号)。
    approval: VecDeque<(String, u64)>,
    /// 镜像 `ui.questions`：每个在队提问的 (call_id, 序号)。
    question: VecDeque<(String, u64)>,
    error: Option<u64>,
    budget_hint: Option<u64>,
    round_hint: Option<u64>,
    turn_limit: Option<u64>,
    conversation_limit: Option<u64>,
    command_output: Option<u64>,
    restoring: Option<u64>,
}

impl AlertArbiter {
    fn stamp_seq(&mut self) -> u64 {
        let seq = self.next;
        self.next += 1;
        seq
    }

    /// 给单值槽打号。已打号则原样返回（Some→Some 替换语义，不重新排队）；
    /// 未打号才分配新序号。
    pub fn stamp(&mut self, slot: AlertSlot) -> u64 {
        match slot {
            AlertSlot::Error => {
                if let Some(seq) = self.error {
                    return seq;
                }
                let seq = self.stamp_seq();
                self.error = Some(seq);
                seq
            }
            AlertSlot::BudgetHint => {
                if let Some(seq) = self.budget_hint {
                    return seq;
                }
                let seq = self.stamp_seq();
                self.budget_hint = Some(seq);
                seq
            }
            AlertSlot::RoundHint => {
                if let Some(seq) = self.round_hint {
                    return seq;
                }
                let seq = self.stamp_seq();
                self.round_hint = Some(seq);
                seq
            }
            AlertSlot::TurnLimit => {
                if let Some(seq) = self.turn_limit {
                    return seq;
                }
                let seq = self.stamp_seq();
                self.turn_limit = Some(seq);
                seq
            }
            AlertSlot::ConversationLimit => {
                if let Some(seq) = self.conversation_limit {
                    return seq;
                }
                let seq = self.stamp_seq();
                self.conversation_limit = Some(seq);
                seq
            }
            AlertSlot::CommandOutput => {
                if let Some(seq) = self.command_output {
                    return seq;
                }
                let seq = self.stamp_seq();
                self.command_output = Some(seq);
                seq
            }
            AlertSlot::Restoring => {
                if let Some(seq) = self.restoring {
                    return seq;
                }
                let seq = self.stamp_seq();
                self.restoring = Some(seq);
                seq
            }
            AlertSlot::Approval | AlertSlot::Question => {
                // 内部不变量，出现即 bug，读者是开发者（同 `state.rs` 的
                // `invalid transition`）：这类诊断保持英文，由门禁 2 强制。
                panic!("queued slots must use stamp_approval / stamp_question")
            }
        }
    }

    /// 清除单值槽的序号。
    pub fn clear(&mut self, slot: AlertSlot) {
        match slot {
            AlertSlot::Error => self.error = None,
            AlertSlot::BudgetHint => self.budget_hint = None,
            AlertSlot::RoundHint => self.round_hint = None,
            AlertSlot::TurnLimit => self.turn_limit = None,
            AlertSlot::ConversationLimit => self.conversation_limit = None,
            AlertSlot::CommandOutput => self.command_output = None,
            AlertSlot::Restoring => self.restoring = None,
            AlertSlot::Approval | AlertSlot::Question => {
                // 同上：内部不变量，英文由门禁 2 强制。
                panic!("queued slots must use clear_approvals / clear_questions")
            }
        }
    }

    /// 给审批打号（镜像 `ApprovalQueue::push`，按 call_id 去重）。
    pub fn stamp_approval(&mut self, call_id: &str) {
        if !self.approval.iter().any(|(known, _)| known == call_id) {
            let seq = self.stamp_seq();
            self.approval.push_back((call_id.to_string(), seq));
        }
    }

    /// 给提问打号（镜像 `QuestionQueue::push`，按 call_id 去重）。
    pub fn stamp_question(&mut self, call_id: &str) {
        if !self.question.iter().any(|(known, _)| known == call_id) {
            let seq = self.stamp_seq();
            self.question.push_back((call_id.to_string(), seq));
        }
    }

    /// 弹出队首审批的序号（镜像 `ApprovalQueue::take_current`）。
    pub fn pop_approval(&mut self) {
        self.approval.pop_front();
    }

    /// 弹出队首提问的序号（镜像 `QuestionQueue::take_current`）。
    pub fn pop_question(&mut self) {
        self.question.pop_front();
    }

    /// 按 call_id 移除审批序号（镜像 `ApprovalQueue::closed`）。
    pub fn remove_approval(&mut self, call_id: &str) {
        self.approval.retain(|(known, _)| known != call_id);
    }

    /// 按 call_id 移除提问序号（镜像 `QuestionQueue::closed`）。
    pub fn remove_question(&mut self, call_id: &str) {
        self.question.retain(|(known, _)| known != call_id);
    }

    /// 整队清空审批序号（镜像 `ApprovalQueue::default()` 替换）。
    pub fn clear_approvals(&mut self) {
        self.approval.clear();
    }

    /// 整队清空提问序号（镜像 `QuestionQueue::default()` 替换）。
    pub fn clear_questions(&mut self) {
        self.question.clear();
    }

    /// 当前应显示哪张卡：已打号且 `present` 中序号最小者。
    ///
    /// `present` 与 `AlertSlot` 的声明顺序一一对应，是各卡片「当前确实有内容」
    /// 的外部判定（如 `ui.approvals.is_empty()`、`round_hint_visible()`）。
    /// 未打号或 `present[i] == false` 的槽不参与。
    pub fn front(&self, present: [bool; 9]) -> Option<AlertSlot> {
        let mut best: Option<(AlertSlot, u64)> = None;
        let mut consider = |slot: AlertSlot, present: bool, seq: Option<u64>| {
            if !present || seq.is_none() {
                return;
            }
            if let Some((_, best_seq)) = best
                && best_seq < seq.unwrap()
            {
                return;
            }
            best = Some((slot, seq.unwrap()));
        };
        consider(
            AlertSlot::Approval,
            present[slot_index(AlertSlot::Approval)],
            self.approval.front().map(|(_, seq)| *seq),
        );
        consider(
            AlertSlot::Question,
            present[slot_index(AlertSlot::Question)],
            self.question.front().map(|(_, seq)| *seq),
        );
        consider(
            AlertSlot::Error,
            present[slot_index(AlertSlot::Error)],
            self.error,
        );
        consider(
            AlertSlot::BudgetHint,
            present[slot_index(AlertSlot::BudgetHint)],
            self.budget_hint,
        );
        consider(
            AlertSlot::RoundHint,
            present[slot_index(AlertSlot::RoundHint)],
            self.round_hint,
        );
        consider(
            AlertSlot::TurnLimit,
            present[slot_index(AlertSlot::TurnLimit)],
            self.turn_limit,
        );
        consider(
            AlertSlot::ConversationLimit,
            present[slot_index(AlertSlot::ConversationLimit)],
            self.conversation_limit,
        );
        consider(
            AlertSlot::CommandOutput,
            present[slot_index(AlertSlot::CommandOutput)],
            self.command_output,
        );
        consider(
            AlertSlot::Restoring,
            present[slot_index(AlertSlot::Restoring)],
            self.restoring,
        );
        best.map(|(slot, _)| slot)
    }

    /// 仲裁器是否完全没有待显示的号。
    pub fn is_empty(&self) -> bool {
        self.approval.is_empty()
            && self.question.is_empty()
            && self.error.is_none()
            && self.budget_hint.is_none()
            && self.round_hint.is_none()
            && self.turn_limit.is_none()
            && self.conversation_limit.is_none()
            && self.command_output.is_none()
            && self.restoring.is_none()
    }
}

fn slot_index(slot: AlertSlot) -> usize {
    match slot {
        AlertSlot::Approval => 0,
        AlertSlot::Question => 1,
        AlertSlot::Error => 2,
        AlertSlot::BudgetHint => 3,
        AlertSlot::RoundHint => 4,
        AlertSlot::TurnLimit => 5,
        AlertSlot::ConversationLimit => 6,
        AlertSlot::CommandOutput => 7,
        AlertSlot::Restoring => 8,
    }
}
