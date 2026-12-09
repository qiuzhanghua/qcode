//! `create_goal` / `goal_update`: declare and steer a session long-running goal.
//!
//! The tools themselves only validate arguments and return confirmation text.
//! The durable state lives in the `tool_call` events and is replayed by
//! `qcode_core::goal::projection`, exactly like `todo_write`.

use async_trait::async_trait;
use qcode_core::goal::{DEFAULT_MAX_GOAL_ROUNDS, apply_update, create_from_arguments_with};
use qcode_core::provider::ToolSpec;
use qcode_core::tool::{ApprovalClass, Tool, ToolContext, ToolError, ToolOutput};
use serde_json::{Value, json};

/// Names the sub-agent registry must drop (same rationale as `schedule` /
/// `ask_user`: a sub-agent should not declare a session-level goal).
pub const GOAL_TOOL_NAMES: [&str; 2] = ["create_goal", "goal_update"];

/// `create_goal(objective, max_goal_rounds?)`.
pub struct CreateGoalTool {
    /// `[goal] max_goal_rounds`: what a goal gets when the model omits the
    /// parameter. Held on the tool rather than read per call because the tool
    /// is built once, when the registry is assembled from the config.
    default_max_goal_rounds: u32,
}

impl CreateGoalTool {
    pub fn new(default_max_goal_rounds: u32) -> Self {
        Self {
            default_max_goal_rounds,
        }
    }
}

impl Default for CreateGoalTool {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_GOAL_ROUNDS)
    }
}

#[async_trait]
impl Tool for CreateGoalTool {
    fn name(&self) -> &str {
        "create_goal"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.name().to_string(),
            description: concat!(
                "Declare a long-running goal for this session. The session will keep working ",
                "across automatic continuation rounds until the goal is complete, blocked, or ",
                "the round limit is reached. Use it when the request is a long-running objective; ",
                "not for single-turn work. Track progress and finish with `goal_update`."
            )
            .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "objective": {
                        "type": "string",
                        "description": "The immutable completion objective."
                    },
                    "max_goal_rounds": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "Optional limit on automatic continuation rounds (default 8)."
                    }
                },
                "required": ["objective"],
                "additionalProperties": false
            }),
        }
    }

    fn approval(&self, _ctx: &ToolContext, _args: &Value) -> ApprovalClass {
        // Session memory only: no file, process or network side effects.
        ApprovalClass::Read
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        let goal = create_from_arguments_with(&args, self.default_max_goal_rounds)
            .map_err(ToolError::Invalid)?;
        Ok(ToolOutput::ok(format!(
            "goal recorded: {} (max {} rounds)",
            goal.objective, goal.max_goal_rounds
        )))
    }
}

/// `goal_update(action, objective?, max_goal_rounds?, ...)`.
pub struct GoalUpdateTool;

#[async_trait]
impl Tool for GoalUpdateTool {
    fn name(&self) -> &str {
        "goal_update"
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.name().to_string(),
            description: concat!(
                "Update the current goal. `action` is one of: edit (change objective or ",
                "max_goal_rounds; raising the limit lets a blocked goal continue), pause, ",
                "resume, complete, blocked. Call complete when the objective is achieved, ",
                "blocked when you are stuck and need a human."
            )
            .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["edit", "pause", "resume", "complete", "blocked"]
                    },
                    "objective": {
                        "type": "string",
                        "description": "New objective (edit only)."
                    },
                    "max_goal_rounds": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "New round limit (edit only)."
                    }
                },
                "required": ["action"],
                "additionalProperties": false
            }),
        }
    }

    fn approval(&self, _ctx: &ToolContext, _args: &Value) -> ApprovalClass {
        // Session memory only: no file, process or network side effects.
        ApprovalClass::Read
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> Result<ToolOutput, ToolError> {
        // Validate against the argument schema (the projection applies the
        // same parse later; an early error keeps the log free of bad edits).
        let objective = args.get("objective").and_then(Value::as_str);
        let rounds = args.get("max_goal_rounds").and_then(Value::as_u64);
        let action = args
            .get("action")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::Invalid("goal_update requires `action`".to_string()))?;
        let mut dummy = create_from_arguments_with(&json!({"objective": "placeholder"}), 1)
            .map_err(ToolError::Invalid)?;
        match action {
            "edit" => {
                let mut edited = json!({"action": "edit"});
                if let Some(o) = objective {
                    edited["objective"] = json!(o);
                }
                if let Some(n) = rounds {
                    edited["max_goal_rounds"] = json!(n);
                }
                apply_update(&mut dummy, &edited).map_err(ToolError::Invalid)?;
            }
            other => {
                apply_update(&mut dummy, &json!({"action": other})).map_err(ToolError::Invalid)?;
            }
        }
        Ok(ToolOutput::ok(format!("goal updated: {action}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_name_the_tools() {
        assert_eq!(CreateGoalTool::default().name(), "create_goal");
        assert_eq!(GoalUpdateTool.name(), "goal_update");
        assert_eq!(
            CreateGoalTool::default().spec().parameters["properties"]["objective"]["type"],
            "string"
        );
        assert_eq!(
            GoalUpdateTool.spec().parameters["properties"]["action"]["enum"][0],
            "edit"
        );
    }

    #[tokio::test]
    async fn create_validates_and_confirms() {
        let output = CreateGoalTool::default()
            .execute(&dummy_context(), json!({"objective": "ship it"}))
            .await
            .expect("ok");
        assert!(output.output.contains("goal recorded: ship it"));
    }

    /// `[goal] max_goal_rounds` is a default only. The model's own
    /// `max_goal_rounds` still wins, because the tool contract promises it can
    /// raise the limit to keep a blocked goal going.
    #[tokio::test]
    async fn configured_round_default_applies_only_when_the_model_omits_it() {
        let tool = CreateGoalTool::new(3);
        let output = tool
            .execute(&dummy_context(), json!({"objective": "ship it"}))
            .await
            .expect("ok");
        assert!(output.output.contains("max 3 rounds"), "{}", output.output);

        let raised = tool
            .execute(
                &dummy_context(),
                json!({"objective": "ship it", "max_goal_rounds": 12}),
            )
            .await
            .expect("ok");
        assert!(raised.output.contains("max 12 rounds"), "{}", raised.output);
    }

    #[tokio::test]
    async fn create_rejects_empty_objective() {
        let result = CreateGoalTool::default()
            .execute(&dummy_context(), json!({"objective": ""}))
            .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn update_rejects_unknown_action() {
        let result = GoalUpdateTool
            .execute(&dummy_context(), json!({"action": "nope"}))
            .await;
        assert!(result.is_err());
    }

    fn dummy_context() -> ToolContext {
        ToolContext::for_roots(vec![])
    }
}
