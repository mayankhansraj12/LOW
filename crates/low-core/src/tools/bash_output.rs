//! `bash_output`: read what a background command printed since the last read, and whether
//! it still runs (plan-windows-shell 2.3). Not offered yet: lane B2 fills it and lane FLIP
//! puts it in the registry with the new `bash` text.

use super::{Profile, Tool, ToolCx, ToolError, ToolOutput, parse_input};
use async_trait::async_trait;
use low_types::{ToolKind, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};

pub struct BashOutput;

#[derive(Deserialize)]
struct BashOutputIn {
    id: String,
}

#[async_trait]
impl Tool for BashOutput {
    fn name(&self) -> &'static str {
        "bash_output"
    }
    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }
    fn spec(&self, profile: Profile) -> ToolSpec {
        let description = match profile {
            Profile::Lean => "Read a background command's new output and whether it still runs.",
            Profile::Full => {
                "Read what a background command printed since the last read, and whether it still runs. With wait_ms it waits for the command to end, or for a new line that matches `until`, whichever comes first."
            }
        };
        ToolSpec {
            name: "bash_output".into(),
            description: description.into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "id": {"type": "string", "description": "The id bash gave (b1)"},
                    "wait_ms": {"type": "integer", "description": "Wait up to this long (default 0, at most 600000)"},
                    "until": {"type": "string", "description": "A regular expression: stop waiting when a new line matches"}
                },
                "required": ["id"]
            }),
        }
    }
    async fn run(&self, input: Value, cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        let a: BashOutputIn = parse_input(&input, r#"{"id": "b1"}"#)?;
        let Some(procs) = &cx.procs else {
            return Err(ToolError::Invalid(
                "background commands cannot be read here".into(),
            ));
        };
        match procs.node(&a.id) {
            Some(_) => Err(ToolError::Failed(
                "reading background commands is not available yet".into(),
            )),
            None => Err(ToolError::Invalid(format!(
                "there is no background command {}",
                a.id
            ))),
        }
    }
}
