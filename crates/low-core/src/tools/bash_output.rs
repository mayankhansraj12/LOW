//! `bash_output`: read what a background command printed since the last read, and whether
//! it still runs (plan-windows-shell 2.3). Lane FLIP puts it in the registry with the new
//! `bash` text; it works now for whoever builds it.

use super::{Profile, Tool, ToolCx, ToolError, ToolOutput, parse_input};
use crate::procs::ReadError;
use async_trait::async_trait;
use low_types::{ToolKind, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

/// The longest a call may wait.
const MAX_WAIT_MS: u64 = 600_000;

pub struct BashOutput;

#[derive(Deserialize)]
struct BashOutputIn {
    id: String,
    #[serde(default)]
    wait_ms: Option<u64>,
    #[serde(default)]
    until: Option<String>,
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
        let until = match a.until.as_deref().filter(|u| !u.is_empty()) {
            Some(u) => Some(regex::Regex::new(u).map_err(|e| {
                ToolError::Invalid(format!("until is not a regular expression: {e}"))
            })?),
            None => None,
        };
        let wait = Duration::from_millis(a.wait_ms.unwrap_or(0).min(MAX_WAIT_MS));
        let id = a.id.trim();
        match procs.read(id, wait, until.as_ref(), &cx.cancel).await {
            Ok(read) => Ok(ToolOutput::ok(read.render()).with_detail(read.detail())),
            Err(ReadError::Cancelled) => Err(ToolError::Cancelled),
            Err(ReadError::Unknown(id)) => Err(ToolError::Invalid(format!(
                "there is no background command {id}"
            ))),
        }
    }
}
