//! `ask` and `exit_plan`: tools the engine handles itself (they need the user).

use super::{Profile, Tool, ToolCx, ToolError, ToolOutput, str_field};
use async_trait::async_trait;
use low_types::{ToolKind, ToolSpec};
use serde_json::{Value, json};

pub struct Ask;
pub struct ExitPlan;

#[async_trait]
impl Tool for Ask {
    fn name(&self) -> &'static str {
        "ask"
    }
    fn kind(&self) -> ToolKind {
        ToolKind::Meta
    }
    fn spec(&self, profile: Profile) -> ToolSpec {
        let description = match profile {
            Profile::Lean => {
                "Ask the user a question when you cannot continue without their decision."
            }
            Profile::Full => {
                "Ask the user a question and wait for the answer. Use only when a decision is genuinely \
                 theirs; offer short `options` when the choices are known."
            }
        };
        ToolSpec {
            name: "ask".into(),
            description: description.into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "question": {"type": "string"},
                    "options": {"type": "array", "items": {"type": "string"}}
                },
                "required": ["question"]
            }),
        }
    }
    fn title(&self, input: &Value) -> String {
        let q: String = str_field(input, "question").chars().take(60).collect();
        format!("ask {q}")
    }
    async fn run(&self, _input: Value, _cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        Err(ToolError::Failed("ask is handled by the engine".into()))
    }
}

#[async_trait]
impl Tool for ExitPlan {
    fn name(&self) -> &'static str {
        "exit_plan"
    }
    fn kind(&self) -> ToolKind {
        ToolKind::Meta
    }
    fn spec(&self, profile: Profile) -> ToolSpec {
        let description = match profile {
            Profile::Lean => {
                "In plan mode: present your finished plan to the user for approval before making changes."
            }
            Profile::Full => {
                "Only in plan mode: present the plan you would carry out. The user approves it (switching \
                 to an editing mode) or asks you to keep planning."
            }
        };
        ToolSpec {
            name: "exit_plan".into(),
            description: description.into(),
            input_schema: json!({
                "type": "object",
                "properties": {"plan": {"type": "string", "description": "The plan, in Markdown"}},
                "required": ["plan"]
            }),
        }
    }
    fn title(&self, _input: &Value) -> String {
        "exit_plan".into()
    }
    async fn run(&self, _input: Value, _cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        Err(ToolError::Failed(
            "exit_plan is handled by the engine".into(),
        ))
    }
}
