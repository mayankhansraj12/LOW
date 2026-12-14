//! `bash_kill`: stop a background command and everything it started (plan-windows-shell
//! 2.3). Lane FLIP puts it in the registry with the new `bash` text; it works now for
//! whoever builds it.

use super::{Profile, Tool, ToolCx, ToolError, ToolOutput, parse_input};
use async_trait::async_trait;
use low_types::{ProcessState, ProcessStop, ToolKind, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};

pub struct BashKill;

#[derive(Deserialize)]
struct BashKillIn {
    id: String,
}

#[async_trait]
impl Tool for BashKill {
    fn name(&self) -> &'static str {
        "bash_kill"
    }
    fn kind(&self) -> ToolKind {
        ToolKind::Meta
    }
    fn spec(&self, profile: Profile) -> ToolSpec {
        let description = match profile {
            Profile::Lean => "Stop a background command.",
            Profile::Full => "Stop a background command and everything it started.",
        };
        ToolSpec {
            name: "bash_kill".into(),
            description: description.into(),
            input_schema: json!({
                "type": "object",
                "properties": {"id": {"type": "string"}},
                "required": ["id"]
            }),
        }
    }
    async fn run(&self, input: Value, cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        let a: BashKillIn = parse_input(&input, r#"{"id": "b1"}"#)?;
        let Some(procs) = &cx.procs else {
            return Err(ToolError::Invalid(
                "background commands cannot be stopped here".into(),
            ));
        };
        let id = a.id.trim();
        if let Some(node) = procs.stop(id, ProcessStop::Model) {
            return Ok(
                ToolOutput::ok(format!("Stopped {} and everything it started.", node.id))
                    .with_detail("stopped"),
            );
        }
        Err(ToolError::Invalid(match procs.node(id) {
            None => format!("there is no background command {id}"),
            Some(n) => format!(
                "{id} is not running ({})",
                match (n.state, n.exit) {
                    (ProcessState::Exited, _) => "it exited with code 0".to_string(),
                    (ProcessState::Failed, Some(c)) => format!("it ended with exit code {c}"),
                    (ProcessState::Failed, None) => "a signal ended it".to_string(),
                    _ => "it was stopped".to_string(),
                }
            ),
        }))
    }
}
