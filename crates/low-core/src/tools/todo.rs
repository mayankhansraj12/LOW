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

/// Give the items of a new list their ids (`Todo::id`): an item with an id keeps it; one
/// without takes the id of an item of the `last` list with the same text that no other
/// item has taken, else the next number after every id in either list. Ids start at 1.
pub fn number(todos: &mut [Todo], last: &[Todo]) {
    let mut taken: Vec<u32> = todos.iter().map(|t| t.id).filter(|&id| id != 0).collect();
    let mut next = last
        .iter()
        .chain(todos.iter())
        .map(|t| t.id)
        .max()
        .unwrap_or(0)
        + 1;
    for t in todos.iter_mut().filter(|t| t.id == 0) {
        let same = last
            .iter()
            .find(|l| l.id != 0 && l.text == t.text && !taken.contains(&l.id));
        t.id = match same {
            Some(l) => l.id,
            None => {
                next += 1;
                next - 1
            }
        };
        taken.push(t.id);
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
    async fn run(&self, input: Value, cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        let a: TodoIn = parse_input(
            &input,
            r#"{"todos": [{"text": "Reproduce the bug", "status": "in_progress"}]}"#,
        )?;
        let mut todos: Vec<Todo> = a
            .todos
            .into_iter()
            .map(|i| Todo::new(i.text, status(i.status.as_deref())))
            .collect();
        {
            let mut state = cx.state.lock().unwrap();
            number(&mut todos, &state.todos);
            state.todos = todos.clone();
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(todos: &[Todo]) -> Vec<u32> {
        todos.iter().map(|t| t.id).collect()
    }

    #[test]
    fn items_keep_their_ids_by_text_and_new_ones_count_on() {
        let mut first = vec![
            Todo::new("Read the lexer", TodoStatus::InProgress),
            Todo::new("Fix peek", TodoStatus::Pending),
        ];
        number(&mut first, &[]);
        assert_eq!(ids(&first), [1, 2]);

        let mut second = vec![
            Todo::new("Read the lexer", TodoStatus::Done),
            Todo::new("Write a test", TodoStatus::Pending),
            Todo::new("Fix peek", TodoStatus::InProgress),
        ];
        number(&mut second, &first);
        assert_eq!(ids(&second), [1, 3, 2]);

        // An edit by the user keeps the ids it sends and numbers what it adds.
        let mut edited = vec![
            second[2].clone(),
            Todo::new("Fix peek", TodoStatus::Pending),
        ];
        edited[0].text = "Fix peek() first".into();
        number(&mut edited, &second);
        assert_eq!(ids(&edited), [2, 4]);
    }
}
