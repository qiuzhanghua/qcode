use qcode_gui::arbiter::{AlertArbiter, AlertSlot};

fn all_present() -> [bool; 9] {
    [true; 9]
}

/// 跨类型：最早到达者在前。
#[test]
fn front_picks_the_earliest_arrival_across_types() {
    let mut arbiter = AlertArbiter::default();
    arbiter.stamp_question("q1");
    arbiter.stamp(AlertSlot::Error);
    arbiter.stamp_approval("a1");
    assert_eq!(arbiter.front(all_present()), Some(AlertSlot::Question));
}

/// 单值槽：stamp 幂等（替换语义不重新排队）。
#[test]
fn stamp_is_idempotent_for_single_value_slots() {
    let mut arbiter = AlertArbiter::default();
    arbiter.stamp(AlertSlot::Error);
    arbiter.stamp(AlertSlot::Error);
    arbiter.stamp(AlertSlot::Restoring);
    assert_eq!(arbiter.front(all_present()), Some(AlertSlot::Error));
}

/// 审批队列镜像按项保持顺序：答完第一个，第二个（序号早已分配）成为前端。
#[test]
fn approval_queue_mirror_keeps_per_item_order() {
    let mut arbiter = AlertArbiter::default();
    arbiter.stamp_approval("a");
    arbiter.stamp_approval("b");
    arbiter.stamp_approval("c");
    assert_eq!(arbiter.front(all_present()), Some(AlertSlot::Approval));
    arbiter.pop_approval();
    assert_eq!(arbiter.front(all_present()), Some(AlertSlot::Approval));
    arbiter.pop_approval();
    assert_eq!(arbiter.front(all_present()), Some(AlertSlot::Approval));
    arbiter.pop_approval();
    assert!(arbiter.is_empty());
}

/// remove 镜像 closed：跳过中间的审批不破坏队首。
#[test]
fn remove_approval_mirrors_closed() {
    let mut arbiter = AlertArbiter::default();
    arbiter.stamp_approval("a");
    arbiter.stamp_approval("b");
    arbiter.remove_approval("a");
    assert_eq!(arbiter.front(all_present()), Some(AlertSlot::Approval));
    // 前端仍是 approval（b 在队），只是序号换了 b 的。
    arbiter.pop_approval();
    assert!(arbiter.is_empty());
}

/// clear 后重新打号拿到新的（更大的）序号。
#[test]
fn clear_then_restamp_gets_a_fresh_sequence() {
    let mut arbiter = AlertArbiter::default();
    arbiter.stamp(AlertSlot::Error);
    arbiter.clear(AlertSlot::Error);
    arbiter.stamp(AlertSlot::Error);
    arbiter.stamp(AlertSlot::RoundHint);
    // Error 是新打号，比后到的 RoundHint 老。
    assert_eq!(arbiter.front(all_present()), Some(AlertSlot::Error));
}

/// 整队清空让仲裁器回到空。
#[test]
fn clear_approvals_and_questions_empty_the_arbiter() {
    let mut arbiter = AlertArbiter::default();
    arbiter.stamp_approval("a");
    arbiter.stamp_question("q");
    arbiter.clear_approvals();
    arbiter.clear_questions();
    assert!(arbiter.is_empty());
}

/// 有 present 但无号的槽不显示（未打号 = 不该出现）。
#[test]
fn a_present_but_unstamped_slot_is_not_front() {
    let mut arbiter = AlertArbiter::default();
    arbiter.stamp(AlertSlot::Error);
    let present = all_present();
    assert_eq!(arbiter.front(present), Some(AlertSlot::Error));
    arbiter.clear(AlertSlot::Error);
    assert!(arbiter.front(present).is_none());
}

/// present 门控：槽有号但外部说它没内容时不参与。
#[test]
fn a_stamped_but_not_present_slot_is_skipped() {
    let mut arbiter = AlertArbiter::default();
    arbiter.stamp(AlertSlot::Error);
    let mut present = all_present();
    present[2] = false; // Error
    assert!(arbiter.front(present).is_none());
}
