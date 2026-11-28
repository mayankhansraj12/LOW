//! [`McpTool`]: one MCP server's tool, as the engine runs it.

use super::config::Def;
use super::era::CallError;
use super::headers::{self, ParamHeader};
use super::manager::Instance;
use crate::tools::{Profile, Tool, ToolCx, ToolError, ToolOutput};
use async_trait::async_trait;
use low_types::{PreviewKind, ToolKind, ToolSpec};
use serde_json::Value;
use std::sync::Arc;

/// Most bytes of the arguments an approval card shows.
const PREVIEW_MAX: usize = 4096;

pub struct McpTool {
    pub(crate) server: String,
    /// The server's own name for it.
    pub(crate) tool: String,
    pub(crate) spec: ToolSpec,
    /// Its `x-mcp-header` annotations (HTTP).
    pub(crate) params: Vec<ParamHeader>,
    pub(crate) def: Def,
    pub(crate) inst: Arc<Instance>,
}

impl McpTool {
    /// The server's name and the tool's own name.
    pub fn original(&self) -> (&str, &str) {
        (&self.server, &self.tool)
    }
}

#[async_trait]
impl Tool for McpTool {
    fn name(&self) -> &str {
        &self.spec.name
    }

    fn kind(&self) -> ToolKind {
        ToolKind::Mcp
    }

    fn server(&self) -> Option<&str> {
        Some(&self.server)
    }

    fn spec(&self, _profile: Profile) -> ToolSpec {
        self.spec.clone()
    }

    fn title(&self, _input: &Value) -> String {
        format!("mcp {}:{}", self.server, self.tool)
    }

    fn preview(&self, input: &Value, _cx: &ToolCx) -> Option<(PreviewKind, String)> {
        let mut text = serde_json::to_string_pretty(input).unwrap_or_default();
        if text.len() > PREVIEW_MAX {
            let mut end = PREVIEW_MAX;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            text.push_str("\n…");
        }
        Some((PreviewKind::Text, text))
    }

    fn rule_subject(&self, _input: &Value) -> Option<(&'static str, String)> {
        Some(("mcp", format!("{}:{}", self.server, self.tool)))
    }

    async fn run(&self, input: Value, cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        let extra = headers::param_values(&self.params, &input);
        match self
            .inst
            .call(&self.def, &self.tool, input, extra, &cx.cancel)
            .await
        {
            Ok(result) => Ok(super::result::output(&result, &cx.spill_dir, &cx.call_id)),
            Err(CallError::Timeout) => Ok(ToolOutput {
                text: format!(
                    "The MCP tool did not answer within {} s and was cancelled.",
                    self.def.server.timeout_secs
                ),
                is_error: true,
                detail: Some("error".into()),
                ..Default::default()
            }),
            Err(CallError::Cancelled) => Err(ToolError::Cancelled),
            Err(CallError::Rpc(e)) => Err(ToolError::Failed(e.to_string())),
            Err(e) => Err(ToolError::Failed(format!(
                "MCP server `{}`: {e}",
                self.server
            ))),
        }
    }
}
