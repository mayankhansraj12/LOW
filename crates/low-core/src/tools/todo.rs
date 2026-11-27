//! `todo`: the model's task list (shown in both UIs, survives compaction).

use super::{Profile, Tool, ToolCx, ToolError, ToolOutput, parse_input};
use async_trait::async_trait;
use low_types::{Todo, TodoStatus, ToolKind, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};

pub struct TodoTool;

#[derive(Deserialize)]
struct TodoIn {
    todos: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(alias = "content", alias = "task", alias = "title")]
    text: String,
    #[serde(default)]
    status: Option<String>,
}

fn status(s: Option<&str>) -> TodoStatus {
    match s
        .unwrap_or("pending")
        .to_ascii_lowercase()
        .replace([' ', '-'], "_")
        .as_str()
    {
        "in_progress" | "doing" | "active" | "started" => TodoStatus::InProgress,
        "done" | "completed" | "complete" | "finished" => TodoStatus::Done,
        _ => TodoStatus::Pending,
    }
}

pub fn render(todos: &[Todo]) -> String {
    todos
        .iter()
        .map(|t| {
            let mark = match t.status {
                TodoStatus::Done => "[x]",
                TodoStatus::InProgress => "[~]",
                TodoStatus::Pending => "[ ]",
            };
            format!("{mark} {}", t.text)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[async_trait]
impl Tool for TodoTool {
    fn name(&self) -> &'static str {
        "todo"
    }
    fn kind(&self) -> ToolKind {
        ToolKind::Meta
    }
    fn spec(&self, profile: Profile) -> ToolSpec {
        let description = match profile {
            Profile::Lean => {
                "Set your task list for multi-step work (replaces the whole list). status: pending, in_progress or done."
            }
            Profile::Full => {
                "Plan and track multi-step work. Send the complete list each time (it replaces the previous \
                 one). Keep exactly one item `in_progress` while working and mark items `done` as you finish them."
            }
        };
        ToolSpec {
            name: "todo".into(),
            description: description.into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "todos": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "text": {"type": "string"},
                                "status": {"type": "string", "enum": ["pending", "in_progress", "done"]}
                            },
                            "required": ["text"]
                        }
                    }
                },
                "required": ["todos"]
            }),
        }
    }
    fn title(&self, input: &Value) -> String {
        let n = input
            .get("todos")
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0);
        format!("todo ({n} items)")
    }
    async fn run(&self, input: Value, cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        let a: TodoIn = parse_input(
            &input,
            r#"{"todos": [{"text": "Reproduce the bug", "status": "in_progress"}]}"#,
        )?;
        let todos: Vec<Todo> = a
            .todos
            .into_iter()
            .map(|i| Todo {
                text: i.text,
                status: status(i.status.as_deref()),
            })
            .collect();
        cx.state.lock().unwrap().todos = todos.clone();
        let done = todos
            .iter()
            .filter(|t| t.status == TodoStatus::Done)
            .count();
        let mut out = ToolOutput::ok(format!(
            "Task list updated ({done}/{} done):\n{}",
            todos.len(),
            render(&todos)
        ))
        .with_detail(format!("{done}/{} done", todos.len()));
        out.todos = Some(todos);
        Ok(out)
    }
}
