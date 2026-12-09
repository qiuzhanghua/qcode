//! Session long-running goal (`create_goal` / `goal_update`).
//!
//! A goal is session state, not files: the only copy outside memory is the
//! `tool_call` pair in the event log. [`projection`] replays those events,
//! which is what keeps the goal alive across resume, replay and compaction.
//! The engine additionally renders the goal into the system prompt rather
//! than relying on the model to scroll back.

use serde::{Deserialize, Serialize};

use crate::event::{Event, EventKind};

/// Upper bound on one objective's text, in characters. Keeps the prompt
/// section small.
pub const MAX_OBJECTIVE_CHARS: usize = 400;

/// `[goal] max_goal_rounds` default: how many automatic continuation rounds a
/// fresh goal may spend before it stops and asks the human.
pub const DEFAULT_MAX_GOAL_ROUNDS: u32 = 8;

/// The goal's lifecycle phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalPhase {
    Active,
    Paused,
    Blocked,
    Complete,
}

impl GoalPhase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Blocked => "blocked",
            Self::Complete => "complete",
        }
    }
}

/// The current goal projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Goal {
    pub objective: String,
    pub phase: GoalPhase,
    /// How many automatic continuation rounds this goal may spend.
    pub max_goal_rounds: u32,
    /// Highest admitted continuation round so far.
    pub rounds_started: u32,
}

/// A goal continuation round marker carried by an injected `UserMessage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalRound {
    pub round: u32,
}

/// Parse the `create_goal` arguments (`{"objective", "max_goal_rounds"?}`).
pub fn create_from_arguments(args: &serde_json::Value) -> Result<Goal, String> {
    create_from_arguments_with(args, DEFAULT_MAX_GOAL_ROUNDS)
}

/// [`create_from_arguments`] with `[goal] max_goal_rounds` as the value used
/// when the model omits the parameter.
///
/// The model's explicit value always wins: the configured number is a
/// *default*, not a ceiling, because the tool contract lets the model raise
/// the limit to keep a blocked goal going. The key exists so a user can make
/// the unscaled default cheaper without having to tell the model to.
pub fn create_from_arguments_with(
    args: &serde_json::Value,
    default_max_goal_rounds: u32,
) -> Result<Goal, String> {
    let objective = args
        .get("objective")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "create_goal requires a string `objective`".to_string())?
        .trim();
    if objective.is_empty() {
        return Err("create_goal `objective` is empty".to_string());
    }
    if objective.chars().count() > MAX_OBJECTIVE_CHARS {
        return Err(format!(
            "create_goal `objective` is longer than {MAX_OBJECTIVE_CHARS} characters"
        ));
    }
    let max_goal_rounds = match args.get("max_goal_rounds") {
        None | Some(serde_json::Value::Null) => default_max_goal_rounds.max(1),
        Some(value) => {
            let raw = value.as_u64().ok_or_else(|| {
                "create_goal `max_goal_rounds` must be a positive integer".to_string()
            })?;
            if raw == 0 {
                return Err("create_goal `max_goal_rounds` must be at least 1".to_string());
            }
            raw.min(u32::MAX as u64) as u32
        }
    };
    Ok(Goal {
        objective: objective.to_string(),
        phase: GoalPhase::Active,
        max_goal_rounds,
        rounds_started: 0,
    })
}

/// Apply one `goal_update` arguments to the current projection.
///
/// `action` ∈ `edit | pause | resume | complete | blocked`. `edit` updates
/// `objective` / `max_goal_rounds` when present. Raising the limit is what
/// lets a blocked goal start again; the phase stays as-is here, and the
/// continuation decision re-reads it.
pub fn apply_update(goal: &mut Goal, args: &serde_json::Value) -> Result<(), String> {
    let action = args
        .get("action")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "goal_update requires an `action` string".to_string())?;
    match action {
        "edit" => {
            if let Some(objective) = args.get("objective").and_then(serde_json::Value::as_str) {
                let objective = objective.trim();
                if objective.is_empty() {
                    return Err("goal_update edit `objective` is empty".to_string());
                }
                if objective.chars().count() > MAX_OBJECTIVE_CHARS {
                    return Err(format!(
                        "goal_update edit `objective` is longer than {MAX_OBJECTIVE_CHARS} characters"
                    ));
                }
                goal.objective = objective.to_string();
            }
            if let Some(rounds) = args
                .get("max_goal_rounds")
                .and_then(serde_json::Value::as_u64)
            {
                if rounds == 0 {
                    return Err("goal_update edit `max_goal_rounds` must be at least 1".to_string());
                }
                goal.max_goal_rounds = rounds.min(u32::MAX as u64) as u32;
            }
            Ok(())
        }
        "pause" => {
            goal.phase = GoalPhase::Paused;
            Ok(())
        }
        "resume" => {
            goal.phase = GoalPhase::Active;
            Ok(())
        }
        "complete" => {
            goal.phase = GoalPhase::Complete;
            Ok(())
        }
        "blocked" => {
            goal.phase = GoalPhase::Blocked;
            Ok(())
        }
        other => Err(format!(
            "goal_update has unknown action `{other}`; use edit, pause, resume, complete or blocked"
        )),
    }
}

/// Rebuild the current goal from the event log.
///
/// Only a successful `create_goal` / `goal_update` counts; a denied or failed
/// call leaves the previous state untouched. `rounds_started` is derived from
/// the highest `goal_round` continuation marker, not from the goal itself.
pub fn projection(events: &[Event]) -> Option<Goal> {
    let mut pending: Vec<(String, serde_json::Value)> = Vec::new();
    let mut goal: Option<Goal> = None;

    for event in events {
        match &event.kind {
            EventKind::ToolCall(call)
                if call.name == "create_goal" || call.name == "goal_update" =>
            {
                pending.push((call.call_id.clone(), call.arguments.clone()));
            }
            EventKind::ToolResult(result) if result.status == crate::event::ToolStatus::Ok => {
                let Some(index) = pending
                    .iter()
                    .position(|(call_id, _)| *call_id == result.call_id)
                else {
                    continue;
                };
                let (_, arguments) = pending.remove(index);
                match arguments.get("action").and_then(serde_json::Value::as_str) {
                    // create_goal
                    None if goal.is_none() => {
                        if let Ok(created) = create_from_arguments(&arguments) {
                            goal = Some(created);
                        }
                    }
                    // goal_update
                    Some(_) => {
                        // A rejected update leaves the previous goal in place;
                        // the tool layer already reported the reason to the
                        // model, so there is nothing to do here but keep it.
                        if let Some(current) = goal.as_mut() {
                            let _ = apply_update(current, &arguments);
                        }
                    }
                    // create_goal when one already exists: ignore, keep current
                    None => {}
                }
            }
            _ => {}
        }
    }

    goal.map(|mut g| {
        g.rounds_started = rounds_started(events);
        g
    })
}

/// Highest admitted goal continuation round in the log, or 0.
pub fn rounds_started(events: &[Event]) -> u32 {
    events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::UserMessage(message) => message.goal_round.as_ref().map(|round| round.round),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

/// Whether the running turn should automatically continue toward the goal.
///
/// Returns the next round number when the goal is still active and under its
/// round limit; `None` when there is no goal, it is paused/blocked/complete,
/// or the limit has been reached (the UI then says "round limit reached").
pub fn should_continue(events: &[Event]) -> Option<u32> {
    let goal = projection(events)?;
    if goal.phase != GoalPhase::Active {
        return None;
    }
    if goal.rounds_started >= goal.max_goal_rounds {
        return None;
    }
    Some(goal.rounds_started + 1)
}

/// The message injected before one continuation round. The wording tells the
/// model this is an automatic continuation, not a new user prompt.
pub const CONTINUE_PROMPT: &str = concat!(
    "[goal] Continue the goal above. Do not redo finished work; keep working ",
    "toward the objective. If achieved, call goal_update(complete); if stuck, ",
    "call goal_update(blocked, ...) and explain what blocks you."
);

/// Mark a `UserMessage` as the engine's goal continuation rather than
/// something the user typed.
pub fn continuation_message(round: u32) -> crate::event::UserMessage {
    crate::event::UserMessage {
        text: CONTINUE_PROMPT.to_string(),
        attachments: Vec::new(),
        queued_id: None,
        starts_segment: false,
        continuation: None,
        question_reply: None,
        scheduled: None,
        goal_round: Some(GoalRound { round }),
    }
}

/// Section of the system prompt describing the current goal. Empty when no
/// goal exists, so a goal-free session stays byte-identical.
pub fn prompt_section(goal: Option<&Goal>) -> String {
    let Some(goal) = goal else {
        return String::new();
    };
    format!(
        "# Goal\n\nCurrent goal (rounds {}/{}):\n{}\n\nKeep working toward it with `create_goal` / `goal_update`. \
         When finished call `goal_update(complete)`; when blocked call `goal_update(blocked, ...)`.\n",
        goal.rounds_started, goal.max_goal_rounds, goal.objective
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{ToolCall, ToolResult, ToolStatus, UserMessage};
    use serde_json::json;

    fn call(seq: u64, name: &str, arguments: serde_json::Value) -> Event {
        Event::new(
            seq,
            "s",
            1,
            EventKind::ToolCall(ToolCall {
                call_id: format!("c{seq}"),
                name: name.to_string(),
                arguments,
            }),
        )
    }

    fn ok_result(seq: u64) -> Event {
        Event::new(
            seq,
            "s",
            1,
            EventKind::ToolResult(ToolResult {
                call_id: format!("c{seq}"),
                status: ToolStatus::Ok,
                output: "done".to_string(),
                metadata: Default::default(),
                diff: None,
                images: Vec::new(),
            }),
        )
    }

    fn user(seq: u64, round: Option<u32>) -> Event {
        Event::new(
            seq,
            "s",
            1,
            EventKind::UserMessage(UserMessage {
                text: String::new(),
                attachments: Vec::new(),
                queued_id: None,
                starts_segment: false,
                continuation: None,
                question_reply: None,
                scheduled: None,
                goal_round: round.map(|r| GoalRound { round: r }),
            }),
        )
    }

    #[test]
    fn no_goal_when_never_created() {
        assert_eq!(projection(&[user(1, None)]), None);
        assert_eq!(should_continue(&[]), None);
    }

    #[test]
    fn create_then_rounds() {
        let events = vec![
            call(
                1,
                "create_goal",
                json!({"objective": "ship it", "max_goal_rounds": 3}),
            ),
            ok_result(1),
            user(2, Some(1)),
            user(3, Some(2)),
        ];
        let goal = projection(&events).expect("goal");
        assert_eq!(goal.objective, "ship it");
        assert_eq!(goal.phase, GoalPhase::Active);
        assert_eq!(goal.max_goal_rounds, 3);
        assert_eq!(goal.rounds_started, 2);
        assert_eq!(should_continue(&events), Some(3));
    }

    #[test]
    fn round_limit_stops() {
        let events = vec![
            call(
                1,
                "create_goal",
                json!({"objective": "x", "max_goal_rounds": 2}),
            ),
            ok_result(1),
            user(2, Some(1)),
            user(3, Some(2)),
        ];
        assert_eq!(should_continue(&events), None);
    }

    #[test]
    fn default_limit_when_omitted() {
        let events = vec![
            call(1, "create_goal", json!({"objective": "x"})),
            ok_result(1),
        ];
        let goal = projection(&events).expect("goal");
        assert_eq!(goal.max_goal_rounds, DEFAULT_MAX_GOAL_ROUNDS);
    }

    #[test]
    fn phases_stop_continuation() {
        for (action, phase) in [
            ("pause", GoalPhase::Paused),
            ("complete", GoalPhase::Complete),
            ("blocked", GoalPhase::Blocked),
        ] {
            let events = vec![
                call(
                    1,
                    "create_goal",
                    json!({"objective": "x", "max_goal_rounds": 5}),
                ),
                ok_result(1),
                call(2, "goal_update", json!({"action": action})),
                ok_result(2),
            ];
            let goal = projection(&events).expect("goal");
            assert_eq!(goal.phase, phase);
            assert_eq!(should_continue(&events), None, "{action} must stop");
        }
    }

    #[test]
    fn edit_raises_limit_and_unblocks() {
        let events = vec![
            call(
                1,
                "create_goal",
                json!({"objective": "x", "max_goal_rounds": 1}),
            ),
            ok_result(1),
            user(2, Some(1)),
            call(
                3,
                "goal_update",
                json!({"action": "edit", "max_goal_rounds": 3}),
            ),
            ok_result(3),
        ];
        let goal = projection(&events).expect("goal");
        assert_eq!(goal.max_goal_rounds, 3);
        assert_eq!(should_continue(&events), Some(2));
    }

    #[test]
    fn denied_update_keeps_state() {
        // A failed `goal_update` must not move the goal.
        let events = vec![
            call(
                1,
                "create_goal",
                json!({"objective": "x", "max_goal_rounds": 3}),
            ),
            ok_result(1),
            Event::new(
                2,
                "s",
                1,
                EventKind::ToolResult(ToolResult {
                    call_id: "c3".to_string(),
                    status: ToolStatus::Error,
                    output: "no".to_string(),
                    metadata: Default::default(),
                    diff: None,
                    images: Vec::new(),
                }),
            ),
        ];
        let goal = projection(&events).expect("goal");
        assert_eq!(goal.phase, GoalPhase::Active);
    }

    #[test]
    fn goal_round_serde_defaults_absent() {
        let json = r#"{"text":"hi"}"#;
        let message: UserMessage = serde_json::from_str(json).unwrap();
        assert_eq!(message.goal_round, None);
    }
}
