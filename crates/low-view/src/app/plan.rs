//! The Plan tab (plan-frontier 5.2, ui-spec.md 6.1.5): the to-do list with each item's
//! time and action count, and the user's edits, which go to the engine whole as
//! `Op::EditTodos`.
//!
//! A row's time and action count come from the transcript: each `todo` call's output marks
//! the item it put in progress (`[~] text`), and the tool calls and reasoning after it, up
//! to the next `todo` call, are that item's. The Mac app ports this file.

use crate::format;
use crate::group::{calls_title, verb_and_argument};
use crate::state::{Cell, CellKind};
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
    /// Its tool calls, as transcript cells, in order: what a click on the row lists.
    pub calls: Vec<usize>,
}

/// One line of what a step did, under its row in the Plan tab ("edit  tests/parser.rs"):
/// a click scrolls the transcript there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityRow {
    /// The tool's verb in `code_small` ("edit", "read", "bash").
    pub verb: String,
    /// What it acted on ("tests/parser.rs").
    pub argument: String,
    /// The transcript cell.
    pub cell: usize,
}

/// The live step shows its last this many trace rows (D2, the Plan wireframe).
pub const LIVE_ROWS: usize = 3;

/// A step's activity as rows: each of its tool calls, in order. A done step lists them
/// all when opened; the live one its last [`LIVE_ROWS`] ([`live_rows`]).
pub fn activity(row: &PlanRow, cells: &[Cell]) -> Vec<ActivityRow> {
    row.calls
        .iter()
        .filter_map(|&i| {
            let c = cells.get(i)?;
            let (verb, argument) = verb_and_argument(&c.title);
            Some(ActivityRow {
                verb: verb.to_string(),
                argument: argument.to_string(),
                cell: i,
            })
        })
        .collect()
}

/// The live step's last [`LIVE_ROWS`] rows.
pub fn live_rows(row: &PlanRow, cells: &[Cell]) -> Vec<ActivityRow> {
    let all = activity(row, cells);
    let skip = all.len().saturating_sub(LIVE_ROWS);
    all.into_iter().skip(skip).collect()
}

/// A step's one-line summary under its title ("Explored 2 files, 1 search"), from its
/// calls as a step's title is (`group::calls_title`); `None` before it has any.
pub fn activity_summary(row: &PlanRow, cells: &[Cell]) -> Option<String> {
    let calls: Vec<usize> = row
        .calls
        .iter()
        .copied()
        .filter(|&i| i < cells.len())
        .collect();
    (!calls.is_empty()).then(|| calls_title(cells, &calls))
}

/// The rows of `todos`, with what the transcript's `cells` say about each: the tool calls
/// and reasoning that ran while it was in progress, their time, and the first of them.
pub fn rows(todos: &[Todo], cells: &[Cell]) -> Vec<PlanRow> {
    let mut rows: Vec<PlanRow> = todos
        .iter()
        .map(|t| PlanRow {
            id: t.id,
            text: t.text.clone(),
            status: t.status,
            elapsed_ms: None,
            actions: 0,
            cell: None,
            calls: Vec::new(),
        })
        .collect();
    let mut current: Option<usize> = None;
    for (i, c) in cells.iter().enumerate() {
        let ms = match c.kind {
            CellKind::Tool if is_todo_call(c) => {
                current =
                    in_progress(&c.text).and_then(|text| todos.iter().position(|t| t.text == text));
                continue;
            }
            CellKind::Tool => c.summary.as_ref().map_or(0, |s| s.elapsed_ms),
            CellKind::Thinking => c.elapsed_ms.unwrap_or(0),
            _ => continue,
        };
        let Some(row) = current.and_then(|k| rows.get_mut(k)) else {
            continue;
        };
        if c.kind == CellKind::Tool {
            row.actions += 1;
            row.calls.push(i);
        }
        *row.elapsed_ms.get_or_insert(0) += ms;
        row.cell.get_or_insert(i);
    }
    rows
}

/// A `todo` tool call.
fn is_todo_call(c: &Cell) -> bool {
    verb_and_argument(&c.title).0 == "todo"
}

/// The item a `todo` call's output puts in progress: its `[~] text` line.
fn in_progress(output: &str) -> Option<&str> {
    output
        .lines()
        .find_map(|l| l.trim_start().strip_prefix("[~] "))
        .map(str::trim)
}

/// A row's meta at its right: "live · 2" while in progress, "0:41 · 6" for one that ran,
/// "6" under a second; `None` for one that has not run.
pub fn meta(row: &PlanRow) -> Option<String> {
    if row.status == TodoStatus::InProgress {
        return Some(match row.actions {
            0 => "live".to_string(),
            n => format!("live · {n}"),
        });
    }
    let ms = row.elapsed_ms?;
    Some(if ms >= 1000 {
        format!("{} · {}", format::elapsed(ms as f64 / 1000.0), row.actions)
    } else {
        row.actions.to_string()
    })
}

/// A row's value for assistive technology (ui-spec.md 8.3): "done, 0:41, 6 actions",
/// "pending".
pub fn spoken(row: &PlanRow) -> String {
    let status = match row.status {
        TodoStatus::Pending => "pending",
        TodoStatus::InProgress => "in progress",
        TodoStatus::Done => "done",
    };
    let mut s = status.to_string();
    if let Some(ms) = row.elapsed_ms {
        if ms >= 1000 {
            s.push_str(&format!(", {}", format::elapsed(ms as f64 / 1000.0)));
        }
        s.push_str(&match row.actions {
            1 => ", 1 action".to_string(),
            n => format!(", {n} actions"),
        });
    }
    s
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
    /// A pending row dragged to another place: it is taken out at `from` and put at `to`
    /// (a place in the list without it).
    Move {
        from: usize,
        to: usize,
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
        PlanEdit::Move { from, to } if *from < n && *to < n && from != to => {
            let item = out.remove(*from);
            out.insert(*to, item);
        }
        PlanEdit::Move { .. } => return None,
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
    fn a_drag_moves_a_row_to_its_new_place() {
        let todos = plan();
        let moved = apply(&todos, &PlanEdit::Move { from: 0, to: 2 }).unwrap();
        assert_eq!(texts(&moved)[2], todos[0].text);
        assert_eq!(moved.len(), todos.len());
        assert_eq!(apply(&todos, &PlanEdit::Move { from: 1, to: 1 }), None);
        assert_eq!(apply(&todos, &PlanEdit::Move { from: 0, to: 9 }), None);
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
        assert_eq!((r[0].elapsed_ms, r[0].actions, r[0].cell), (None, 0, None));
        assert_eq!(meta(&r[0]), None);
        assert_eq!(meta(&r[1]).as_deref(), Some("live"));
        assert_eq!(spoken(&r[2]), "pending");
    }

    fn tool(title: &str, text: &str, ms: u64) -> Cell {
        let mut c = Cell::new(CellKind::Tool, text);
        c.title = title.into();
        c.summary = Some(low_types::ToolSummary {
            ok: true,
            title: title.into(),
            elapsed_ms: ms,
            ..Default::default()
        });
        c
    }

    #[test]
    fn a_row_counts_what_ran_while_it_was_in_progress() {
        let todo = |on: &str| {
            let list = ["Read the lexer", "Fix peek", "Run the tests"]
                .map(|t| {
                    if t == on {
                        format!("[~] {t}")
                    } else {
                        format!("[ ] {t}")
                    }
                })
                .join("\n");
            tool(
                "todo (3 items)",
                &format!("Task list updated (0/3 done):\n{list}"),
                2,
            )
        };
        let mut think = Cell::new(CellKind::Thinking, "hmm");
        think.elapsed_ms = Some(3000);
        let cells = vec![
            Cell::new(CellKind::User, "fix it"),
            tool("read src/lexer.rs", "", 100),
            todo("Read the lexer"),
            tool("read src/lexer.rs", "", 20_000),
            think,
            tool("grep peek", "", 18_000),
            todo("Fix peek"),
            tool("edit src/lexer.rs", "", 400),
        ];
        let r = rows(&plan(), &cells);
        assert_eq!(
            (r[0].elapsed_ms, r[0].actions, r[0].cell),
            (Some(41_000), 2, Some(3))
        );
        assert_eq!(meta(&r[0]).as_deref(), Some("0:41 · 2"));
        assert_eq!(spoken(&r[0]), "done, 0:41, 2 actions");
        assert_eq!((r[1].actions, r[1].cell), (1, Some(7)));
        assert_eq!(meta(&r[1]).as_deref(), Some("live · 1"));
        assert_eq!(spoken(&r[1]), "in progress, 1 action");
        assert_eq!((r[2].elapsed_ms, r[2].cell), (None, None));
        // A done step lists its steps; the live one its last three.
        let done = activity(&r[0], &cells);
        assert_eq!(
            done.iter()
                .map(|a| (a.verb.as_str(), a.argument.as_str(), a.cell))
                .collect::<Vec<_>>(),
            [("read", "src/lexer.rs", 3), ("grep", "peek", 5)]
        );
        assert_eq!(
            activity_summary(&r[0], &cells).as_deref(),
            Some("Explored 1 file, 1 search")
        );
        assert_eq!(live_rows(&r[1], &cells).len(), 1);
        assert_eq!(activity_summary(&r[2], &cells), None);
    }
}
