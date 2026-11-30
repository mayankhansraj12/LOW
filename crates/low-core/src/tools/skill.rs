//! `skill` and `recall`: read-only tools that bring back text the session already has a
//! name for. `skill` returns a skill's instructions as a tool result, so loading one only
//! appends; `recall` returns a message or a tool result by its handle (`#6.3`), which the
//! engine reads from the transcript ([`crate::refs::recall`]).

use super::{Profile, Tool, ToolCx, ToolError, ToolOutput, parse_input};
use crate::skills::Skill;
use async_trait::async_trait;
use low_types::{ToolKind, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};

/// The `skill` tool over the session's skills (sorted by name, as the index lists them).
pub struct SkillTool {
    skills: Vec<Skill>,
}

impl SkillTool {
    pub fn new(skills: Vec<Skill>) -> Self {
        Self { skills }
    }
}

#[derive(Deserialize)]
struct SkillInput {
    name: String,
}

#[async_trait]
impl Tool for SkillTool {
    fn name(&self) -> &'static str {
        "skill"
    }
    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }
    fn spec(&self, profile: Profile) -> ToolSpec {
        let description = match profile {
            Profile::Lean => "Load a skill's instructions by its name from the Skills list.",
            Profile::Full => {
                "Load the instructions of a skill named in the Skills list of the system prompt. \
                 Load one before starting a task it matches, then follow it."
            }
        };
        ToolSpec {
            name: "skill".into(),
            description: description.into(),
            input_schema: json!({
                "type": "object",
                "properties": {"name": {"type": "string", "description": "The skill's name"}},
                "required": ["name"]
            }),
        }
    }
    fn title(&self, input: &Value) -> String {
        format!("skill {}", super::str_field(input, "name"))
    }
    async fn run(&self, input: Value, _cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        let SkillInput { name } = parse_input(&input, r#"{"name": "release-notes"}"#)?;
        let Some(skill) = self.skills.iter().find(|s| s.info.name == name) else {
            let names: Vec<&str> = self.skills.iter().map(|s| s.info.name.as_str()).collect();
            return Err(ToolError::Invalid(format!(
                "no skill is named `{name}`; the skills are: {}",
                names.join(", ")
            )));
        };
        let body = crate::skills::body(skill)
            .map_err(|e| ToolError::Failed(format!("cannot read the skill `{name}`: {e}")))?;
        let text = format!(
            "{body}\n\n(The skill `{name}` is in {}; its other files are there.)",
            skill.info.path.display()
        );
        let lines = body.lines().count();
        Ok(ToolOutput::ok(text).with_detail(format!("{lines} lines")))
    }
}

/// `recall`: the engine answers it from the transcript; this is its description.
pub struct Recall;

#[async_trait]
impl Tool for Recall {
    fn name(&self) -> &'static str {
        "recall"
    }
    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }
    fn spec(&self, profile: Profile) -> ToolSpec {
        let description = match profile {
            Profile::Lean => {
                "Read an earlier message, tool result or attached file again by its handle (#6, \
                 #6.3, #6.f1, a page as #6.f1:p3)."
            }
            Profile::Full => {
                "Read an earlier message or tool result again by its handle: `#6` is turn 6 (the \
                 user's message and the answer), `#6.3` the result of its third tool call, and \
                 `lines` picks lines of that result's full output. `#6.f1` is the first file \
                 attached to turn 6: its text, or the image itself; `#6.f1:p3-5` reads pages 3 \
                 to 5 of a PDF (slides of a deck, sheets of a workbook) and `lines` lines of its \
                 text. Use it instead of running a tool again, also after the conversation was \
                 compacted, when attached files are no longer sent."
            }
        };
        ToolSpec {
            name: "recall".into(),
            description: description.into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "ref": {"type": "string", "description": "A handle, like #6, #6.3, #6.f1 or #6.f1:p3-5"},
                    "lines": {"type": "string", "description": "Lines of the full output or of a file's text, like 120-140"}
                },
                "required": ["ref"]
            }),
        }
    }
    fn title(&self, input: &Value) -> String {
        let lines = super::str_field(input, "lines");
        let r = super::str_field(input, "ref");
        if lines.is_empty() {
            format!("recall {r}")
        } else {
            format!("recall {r}:{lines}")
        }
    }
    async fn run(&self, _input: Value, _cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        Err(ToolError::Failed("recall is handled by the engine".into()))
    }
}

/// The handle a `recall` call names: its `ref`, with its `lines` when given.
pub fn recall_handle(input: &Value) -> Result<low_types::Handle, ToolError> {
    #[derive(Deserialize)]
    struct RecallInput {
        #[serde(rename = "ref")]
        reference: String,
        #[serde(default)]
        lines: Option<Value>,
    }
    let RecallInput { reference, lines } =
        parse_input(input, r##"{"ref": "#6.3", "lines": "120-140"}"##)?;
    let lines = match lines {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(other) => {
            return Err(ToolError::Invalid(format!(
                "`lines` is a range like \"120-140\", not {other}"
            )));
        }
    };
    let reference = reference.trim();
    if !lines.is_empty() && reference.contains(":p") {
        return Err(ToolError::Invalid(
            "give pages or lines of a file, not both".into(),
        ));
    }
    let text = if lines.is_empty() {
        reference.to_string()
    } else {
        format!("{reference}:{lines}")
    };
    let handle: low_types::Handle = text
        .parse()
        .map_err(|e| ToolError::Invalid(format!("{e}; a handle is like #6, #6.3 or #6.f1")))?;
    if handle.lines.is_some() && handle.call.is_none() && handle.file.is_none() {
        return Err(ToolError::Invalid(
            "lines are of a tool result or a file: name one, like #6.3 or #6.f1".into(),
        ));
    }
    Ok(handle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testutil;
    use low_types::{SkillInfo, SkillSource};

    #[tokio::test]
    async fn a_skill_is_loaded_by_name_without_its_front_matter() {
        let dir = testutil::tempdir("skill-tool");
        let folder = dir.join("notes");
        std::fs::create_dir_all(&folder).unwrap();
        let body = folder.join(crate::skills::FILE);
        std::fs::write(&body, "---\nname: release-notes\n---\nList the commits.\n").unwrap();
        let tool = SkillTool::new(vec![Skill {
            info: SkillInfo {
                name: "release-notes".into(),
                description: String::new(),
                source: SkillSource::User,
                path: folder.clone(),
            },
            body,
        }]);
        let cx = testutil::cx(&dir);
        let out = tool
            .run(json!({"name": "release-notes"}), &cx)
            .await
            .unwrap();
        assert!(
            out.text
                .starts_with("List the commits.\n\n(The skill `release-notes`")
        );
        let err = tool.run(json!({"name": "nope"}), &cx).await.unwrap_err();
        assert!(err.to_string().contains("the skills are: release-notes"));
        assert_eq!(tool.title(&json!({"name": "x"})), "skill x");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_recall_names_a_handle_and_its_lines() {
        let h = |v: Value| recall_handle(&v).map(|h| h.to_string());
        assert_eq!(h(json!({"ref": "#6.3"})).unwrap(), "#6.3");
        assert_eq!(h(json!({"ref": "6"})).unwrap(), "#6");
        assert_eq!(
            h(json!({"ref": "#6.3", "lines": "120-140"})).unwrap(),
            "#6.3:120-140"
        );
        assert_eq!(h(json!({"ref": "#6.3", "lines": 7})).unwrap(), "#6.3:7");
        assert!(h(json!({"ref": "#6", "lines": "1-2"})).is_err());
        assert!(h(json!({"ref": "six"})).is_err());
        assert_eq!(h(json!({"ref": "#6.f1"})).unwrap(), "#6.f1");
        assert_eq!(h(json!({"ref": "#6.f1:p3-5"})).unwrap(), "#6.f1:p3-5");
        assert_eq!(
            h(json!({"ref": "#6.f1", "lines": "10-20"})).unwrap(),
            "#6.f1:10-20"
        );
        assert!(h(json!({"ref": "#6.f1:p3", "lines": "1-2"})).is_err());
        assert_eq!(
            Recall.title(&json!({"ref": "#6.3", "lines": "1-9"})),
            "recall #6.3:1-9"
        );
    }
}
