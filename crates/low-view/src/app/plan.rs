//! The Plan tab (plan-frontier 5.2, ui-spec.md 6.1.5): the to-do list with each item's
//! time and action count, and the user's edits, which go to the engine whole as
//! `Op::EditTodos`.
//!
//! Seam S3: a stub. The types and [`apply`] are final; [`rows`] gives no times or counts
//! yet (the EGUI-I lane fills them from the steps of `group::steps` that ran while each
//! item was in progress) and owns this file from now on. The Mac app ports it.

use crate::state::Cell;
use low_types::{Todo, TodoStatus};

/// One row of the Plan tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanRow {
    /// [`Todo::id`]; 0 for an item the engine has not numbered.
    pub id: u32,
    pub text: String,
    pub status: TodoStatus,
    /// The time its steps took ("0:41"); `None` before it started, or not known.
    pub elapsed_ms: Option<u64>,
    /// The tool calls of its steps ("6").
    pub actions: usize,
    /// The transcript cell a click scrolls to: its first step's.
    pub cell: Option<usize>,
}

/// The rows of `todos`, with what the transcript's `cells` say about each.
///
/// Stub: every row has no time, no actions and no cell.
pub fn rows(todos: &[Todo], _cells: &[Cell]) -> Vec<PlanRow> {
    todos
        .iter()
        .map(|t| PlanRow {
            id: t.id,
            text: t.text.clone(),
            status: t.status,
            elapsed_ms: None,
            actions: 0,
            cell: None,
        })
        .collect()
}

/// "3 of 5": the items done, and all of them.
pub fn progress(todos: &[Todo]) -> (usize, usize) {
    let done = todos
        .iter()
        .filter(|t| t.status == TodoStatus::Done)
        .count();
    (done, todos.len())
}

/// What the user did to the plan: the hover menu's Edit, Skip, Move up, Move down and
/// Remove, and "+ Add a step…". Items are named by their position in the list shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanEdit {
    /// New words for an item; blank words leave it as it was.
    Edit {
        at: usize,
        text: String,
    },
    /// Mark it done without doing it.
    Skip {
        at: usize,
    },
    MoveUp {
        at: usize,
    },
    MoveDown {
        at: usize,
    },
    Remove {
        at: usize,
    },
    /// A new pending item at the end (id 0: the engine numbers it).
    Add {
        text: String,
    },
}

/// The list `edit` makes of `todos`, to send as `Op::EditTodos`; `None` when it changes
/// nothing (a position out of range, an item already first or last, blank words).
pub fn apply(todos: &[Todo], edit: &PlanEdit) -> Option<Vec<Todo>> {
    let mut out = todos.to_vec();
    let n = out.len();
    match edit {
        PlanEdit::Edit { at, text } => {
            let text = text.trim();
            let item = out.get_mut(*at)?;
            if text.is_empty() || item.text == text {
                return None;
            }
            item.text = text.to_string();
        }
        PlanEdit::Skip { at } => {
            let item = out.get_mut(*at)?;
            if item.status == TodoStatus::Done {
                return None;
            }
            item.status = TodoStatus::Done;
        }
        PlanEdit::MoveUp { at } if *at > 0 && *at < n => out.swap(*at - 1, *at),
        PlanEdit::MoveDown { at } if *at + 1 < n => out.swap(*at, *at + 1),
        PlanEdit::MoveUp { .. } | PlanEdit::MoveDown { .. } => return None,
        PlanEdit::Remove { at } if *at < n => {
            out.remove(*at);
        }
        PlanEdit::Remove { .. } => return None,
        PlanEdit::Add { text } => {
            let text = text.trim();
            if text.is_empty() {
                return None;
            }
            out.push(Todo::new(text, TodoStatus::Pending));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> Vec<Todo> {
        let t = |id, text: &str, status| Todo {
            id,
            text: text.into(),
            status,
        };
        vec![
            t(1, "Read the lexer", TodoStatus::Done),
            t(2, "Fix peek", TodoStatus::InProgress),
            t(3, "Run the tests", TodoStatus::Pending),
        ]
    }

    fn texts(todos: &[Todo]) -> Vec<&str> {
        todos.iter().map(|t| t.text.as_str()).collect()
    }

    #[test]
    fn edits_make_the_list_to_send() {
        let p = plan();
        assert_eq!(progress(&p), (1, 3));
        let up = apply(&p, &PlanEdit::MoveUp { at: 2 }).unwrap();
        assert_eq!(texts(&up), ["Read the lexer", "Run the tests", "Fix peek"]);
        assert_eq!(up[1].id, 3, "an item keeps its id when it moves");
        let added = apply(
            &p,
            &PlanEdit::Add {
                text: " Update the changelog ".into(),
            },
        )
        .unwrap();
        assert_eq!(added[3].id, 0);
        assert_eq!(added[3].text, "Update the changelog");
        assert_eq!(
            apply(&p, &PlanEdit::Skip { at: 2 }).unwrap()[2].status,
            TodoStatus::Done
        );
        assert_eq!(apply(&p, &PlanEdit::Remove { at: 0 }).unwrap().len(), 2);
        for nothing in [
            PlanEdit::MoveUp { at: 0 },
            PlanEdit::MoveDown { at: 2 },
            PlanEdit::Remove { at: 3 },
            PlanEdit::Skip { at: 0 },
            PlanEdit::Edit {
                at: 1,
                text: "  ".into(),
            },
            PlanEdit::Add { text: "".into() },
        ] {
            assert_eq!(apply(&p, &nothing), None, "{nothing:?}");
        }
    }

    #[test]
    fn rows_follow_the_list() {
        let r = rows(&plan(), &[]);
        assert_eq!(r.len(), 3);
        assert_eq!((r[1].id, r[1].status), (2, TodoStatus::InProgress));
    }
}
