//! `task`: run a read-only sub-agent on a self-contained job and get its report. The
//! engine handles it (`Engine::run_tasks`, adjacent calls of one answer at once), since
//! the sub-agent's approvals need the parent's user; [`Tool::run`] is never called. Offered
//! only when [`crate::subagent::offered`] says so, so it is not in [`super::registry`].

use super::{Profile, Tool, ToolCx, ToolError, ToolOutput};
use async_trait::async_trait;
use low_types::{ToolKind, ToolSpec};
use serde_json::{Value, json};

pub struct Task;

#[async_trait]
impl Tool for Task {
    fn name(&self) -> &'static str {
        "task"
    }
    fn kind(&self) -> ToolKind {
        ToolKind::Meta
    }
    fn spec(&self, profile: Profile) -> ToolSpec {
        let description = match profile {
            Profile::Lean => {
                "Give a self-contained research job to a sub-agent that can read and search but not \
                 edit; it answers with a report."
            }
            Profile::Full => {
                "Hand a self-contained job to a sub-agent with its own context and the same model. Good \
                 for: searching or reading several places at once, comparing options, and an independent \
                 review or check of a finished result. It can read, search, fetch and run commands, but \
                 not edit files or ask anyone anything, so brief it fully in `prompt`: the goal, what is \
                 already known, and what to return. It ends with a report naming files and lines. For \
                 jobs that do not depend on each other, call `task` several times in the same step: \
                 they run at the same time, and each returns its own report. Do small or dependent \
                 steps yourself."
            }
        };
        ToolSpec {
            name: "task".into(),
            description: description.into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "description": {"type": "string", "description": "What it does, in 3 to 6 words"},
                    "prompt": {"type": "string", "description": "The whole brief: the goal, what is already known, and what to return"}
                },
                "required": ["description", "prompt"]
            }),
        }
    }
    async fn run(&self, _input: Value, _cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        Err(ToolError::Failed("task is handled by the engine".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_full_description_says_what_sub_agents_are_for_and_how_to_brief_one() {
        let d = Task.spec(Profile::Full).description;
        for phrase in [
            "searching or reading several places at once",
            "comparing options",
            "an independent review or check of a finished result",
            "the goal, what is already known, and what to return",
            "not edit files or ask anyone anything",
            "call `task` several times in the same step",
        ] {
            assert!(d.contains(phrase), "{phrase}");
        }
    }
}
