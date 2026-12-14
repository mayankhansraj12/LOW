//! What goes together and where: the transcript's titled steps ([`steps`]), read-only
//! tool steps folded into one row ([`rows`], the older grouping), and which tool row waits
//! for approval (ui-spec.md, 5.20); which side panes a window of some width
//! docks (4.5); how many terminal cells fit the chat area (6.2).

use crate::agents::AgentTree;
use crate::format;
use crate::state::{Cell, CellKind};
use crate::tokens::Tokens;
use low_types::Pending;
use std::collections::VecDeque;
use std::ops::Range;

// ---------------------------------------------------------------------------------------
// Tool rows and groups (5.20)

/// The verbs of steps that only read, which fold into a group.
pub const READ_ONLY: [&str; 4] = ["read", "glob", "grep", "fetch"];

/// The verb and the argument of a tool row: the first word of the cell's title and the
/// rest (`read`, `tests/parser.rs:1-150`).
pub fn verb_and_argument(title: &str) -> (&str, &str) {
    let title = title.trim();
    match title.split_once(char::is_whitespace) {
        Some((verb, arg)) => (verb, arg.trim_start()),
        None => (title, ""),
    }
}

/// The state of a tool row: its glyph and what its details say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolState {
    /// The still spinner; the time so far.
    Running,
    /// `diamond_filled` in `warning`; "waiting for approval".
    Waiting,
    /// `check` in `success`.
    Done,
    /// `cross` in `error`; the details in `error`.
    Failed,
    /// `dash` in `text_muted`; "denied".
    Denied,
    /// `dash` in `text_muted`; "stopped".
    Stopped,
}

/// The state of a tool cell. A tool waits for approval when its cell is still streaming
/// and a pending approval names its call (a sub-agent's names the `task` call it runs
/// in), so two sub-agents that ask make two waiting rows and the others keep running. A
/// cell that knows no call (a hand-made one) waits when the first request is an approval.
pub fn tool_state(cell: &Cell, pending: &VecDeque<Pending>) -> ToolState {
    if cell.streaming {
        let waits = match cell.call.as_deref() {
            Some(call) => pending
                .iter()
                .any(|p| matches!(p, Pending::Approval(a) if a.call.id == call)),
            None => matches!(pending.front(), Some(Pending::Approval(_))),
        };
        return if waits {
            ToolState::Waiting
        } else {
            ToolState::Running
        };
    }
    match &cell.summary {
        Some(s) if s.ok => ToolState::Done,
        Some(s) => match s.detail.as_deref() {
            Some("denied") => ToolState::Denied,
            Some("interrupted") => ToolState::Stopped,
            _ => ToolState::Failed,
        },
        // It never finished: the turn was stopped before it ended.
        None => ToolState::Stopped,
    }
}

/// The verb of a sub-agent's row (`task Find the parser`).
pub const TASK: &str = "task";

/// A finished `task` row's report: its output after the steps, which an empty line sets
/// off, without the `sub-agent log: <path>` line that ends it. A row read back from the
/// session's log (resumed) holds the result alone, which is all report. `None` while
/// nothing follows the steps.
pub fn task_report(cell: &Cell) -> Option<&str> {
    let text = cell.text.as_str();
    let streamed = text.contains("\nsub-agent log: ") || text.starts_with("sub-agent log: ");
    let rest = match text.strip_prefix('\n') {
        // A sub-agent that took no step starts with the empty line.
        Some(rest) => rest,
        None if !streamed && !cell.streaming => text,
        None => text.split_once("\n\n")?.1,
    };
    without_log(rest)
}

/// A `task` result without the `sub-agent log: <path>` line that ends it, trimmed; `None`
/// when nothing else is left.
pub(crate) fn without_log(rest: &str) -> Option<&str> {
    let rest = match rest.rfind("\nsub-agent log: ") {
        Some(i) => &rest[..i],
        None if rest.starts_with("sub-agent log: ") => "",
        None => rest,
    };
    let rest = rest.trim_matches('\n');
    (!rest.is_empty()).then_some(rest)
}

/// The newest step of a running `task` row: the last line of its output before the report,
/// which is set off by an empty line (`grep parse src`). Lines that start with a space say
/// how a step failed.
pub fn task_step(cell: &Cell) -> Option<&str> {
    cell.text
        .split('\n')
        .take_while(|l| !l.trim().is_empty())
        .filter(|l| !l.starts_with(' '))
        .last()
}

/// The details of a tool row in a state: the time so far while it runs (`elapsed_secs`
/// since it started), the state's word, else what its summary says. A sub-agent's row says
/// its newest step while it runs, and its steps and tokens when done.
pub fn tool_details(cell: &Cell, state: ToolState, elapsed_secs: f64) -> String {
    let task = verb_and_argument(&cell.title).0 == TASK;
    match state {
        ToolState::Running if task => match task_step(cell) {
            Some(step) => format!("{step} · {}", format::elapsed(elapsed_secs)),
            None => format::elapsed(elapsed_secs),
        },
        ToolState::Done | ToolState::Failed if task => cell
            .summary
            .as_ref()
            .map(format::task_details)
            .unwrap_or_default(),
        ToolState::Running => format::elapsed(elapsed_secs),
        ToolState::Waiting => "waiting for approval".into(),
        ToolState::Denied => "denied".into(),
        ToolState::Stopped => "stopped".into(),
        ToolState::Done | ToolState::Failed => cell
            .summary
            .as_ref()
            .map(format::tool_details)
            .unwrap_or_default(),
    }
}

fn is_read_only(cell: &Cell) -> bool {
    cell.kind == CellKind::Tool && READ_ONLY.contains(&verb_and_argument(&cell.title).0)
}

/// A read-only step that finished well, so it folds.
fn folds(cell: &Cell) -> bool {
    is_read_only(cell) && !cell.streaming && cell.summary.as_ref().is_some_and(|s| s.ok)
}

/// Two or more read-only steps in a row, drawn as one "explored" row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolGroup {
    /// The steps' cells.
    pub cells: Range<usize>,
    /// Distinct paths read.
    pub files: usize,
    /// `glob` and `grep` steps.
    pub searches: usize,
    /// `fetch` steps.
    pub pages: usize,
    /// Tokens the finished steps added to the context.
    pub tokens: u64,
    /// The newest step still runs; it is the last of `cells`.
    pub running: bool,
}

impl ToolGroup {
    /// The verb of a group row.
    pub const VERB: &'static str = "explored";

    fn of(cells: &[Cell], range: Range<usize>, running: bool) -> ToolGroup {
        let done = range.start..range.end - usize::from(running);
        let mut paths: Vec<&str> = Vec::new();
        let (mut searches, mut pages, mut total) = (0, 0, 0u64);
        for cell in &cells[done] {
            let (verb, arg) = verb_and_argument(&cell.title);
            match verb {
                "read" => {
                    let path = strip_lines(arg);
                    if !paths.contains(&path) {
                        paths.push(path);
                    }
                }
                "glob" | "grep" => searches += 1,
                _ => pages += 1,
            }
            total += cell.summary.as_ref().map_or(0, |s| u64::from(s.tokens));
        }
        ToolGroup {
            cells: range,
            files: paths.len(),
            searches,
            pages,
            tokens: total,
            running,
        }
    }

    /// What was explored, zero counts left out: `4 files, 2 searches`. It is also the
    /// group row's accessible value.
    pub fn counts(&self) -> String {
        let kinds = [
            (self.files, "file", "files"),
            (self.searches, "search", "searches"),
            (self.pages, "page", "pages"),
        ];
        let parts: Vec<String> = kinds
            .iter()
            .filter(|(n, _, _)| *n > 0)
            .map(|(n, one, many)| format!("{n} {}", if *n == 1 { one } else { many }))
            .collect();
        parts.join(", ")
    }

    /// The row's argument: the counts, or while the newest step runs, its title.
    pub fn argument(&self, cells: &[Cell]) -> String {
        match self.running {
            true => cells[self.cells.end - 1].title.clone(),
            false => self.counts(),
        }
    }

    /// The row's details: the steps' tokens and, for a local model whose reading speed is
    /// known, the time they take to read (`6.3K tok · 51 s to read`); while the newest step
    /// runs, its number (`step 3`).
    pub fn details(&self, read_tps: Option<f32>) -> String {
        if self.running {
            return format!("step {}", self.cells.len());
        }
        if self.tokens == 0 {
            return String::new();
        }
        let mut s = format!("{} tok", format::tokens(self.tokens));
        if let Some(tps) = read_tps.filter(|t| *t > 0.0) {
            s += &format!(
                " · {} to read",
                format::estimate(self.tokens as f64 / f64::from(tps))
            );
        }
        s
    }
}

/// `src/lib.rs:1-150` -> `src/lib.rs`.
fn strip_lines(arg: &str) -> &str {
    match arg.rsplit_once(':') {
        Some((path, lines))
            if !lines.is_empty() && lines.chars().all(|c| c.is_ascii_digit() || c == '-') =>
        {
            path
        }
        _ => arg,
    }
}

/// One row of the transcript: a cell, or a group of read-only steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Cell(usize),
    Group(ToolGroup),
}

/// The transcript's rows with read-only steps folded (Settings › Tool steps › Grouped).
/// A run of two or more tool cells in a row whose verbs are all `read`, `glob`, `grep` or
/// `fetch`, each finished without error, is one group; so is such a run whose newest step
/// still runs. A step that fails, is denied or waits for approval is not folded: it ends
/// the group and gets its own row.
pub fn rows(cells: &[Cell], pending: &VecDeque<Pending>) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut i = 0;
    while i < cells.len() {
        let mut end = i;
        while end < cells.len() && folds(&cells[end]) {
            end += 1;
        }
        let running = end > i
            && end < cells.len()
            && is_read_only(&cells[end])
            && tool_state(&cells[end], pending) == ToolState::Running;
        let end = end + usize::from(running);
        if end - i >= 2 {
            rows.push(Row::Group(ToolGroup::of(cells, i..end, running)));
            i = end;
        } else {
            rows.push(Row::Cell(i));
            i += 1;
        }
    }
    rows
}

// ---------------------------------------------------------------------------------------
// Steps (5.20; plan-frontier 3.2)

/// What a step's title comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Narration {
    /// A progress note (a [`CellKind::Note`] cell): the step's line shows its first
    /// sentence and the note is not drawn again; opened, the step shows the whole note
    /// above its trace when it says more than the title.
    Note(usize),
    /// Assistant text written before the calls of the same answer: it stays prose, drawn
    /// as its own row ([`StepRow::Cell`]) just before the step. The step is titled from
    /// its calls ([`calls_title`]), so it does not say the prose's first sentence again.
    Text(usize),
}

impl Narration {
    /// The narrating cell.
    pub fn cell(self) -> usize {
        match self {
            Narration::Note(i) | Narration::Text(i) => i,
        }
    }
}

/// How a step's node and line look (5.20, the trace rail).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepState {
    /// Being worked on: the node filled in `accent`, the step open on its last
    /// `limits.trace_live_rows` trace rows, the meta "live".
    Live,
    /// Live, and one of its calls waits for approval (the card is the loud thing).
    Waiting,
    /// Finished: a ring, one line, folded.
    Done,
    /// Finished, and its last call failed: a cross in `error_quiet`. It folds like a
    /// finished step; the failure rule opens the call itself when the user must act.
    Failed,
}

impl StepState {
    pub fn is_live(self) -> bool {
        matches!(self, StepState::Live | StepState::Waiting)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            StepState::Live => "live",
            StepState::Waiting => "waiting",
            StepState::Done => "done",
            StepState::Failed => "failed",
        }
    }
}

/// A titled step: a narration and the tool calls up to the next narration, with the
/// reasoning among them. Every tool call belongs to a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub narration: Option<Narration>,
    /// The trace, in order: tool cells and reasoning cells (never the narration).
    pub cells: Vec<usize>,
    /// The line's title: the narration's first sentence ([`step_title`]), else made from
    /// the calls ([`calls_title`]), a sub-agent's its description; at most
    /// `limits.step_title_chars` characters.
    pub title: String,
    /// The tool calls among `cells` ("3 actions").
    pub actions: usize,
    /// What its finished calls and its reasoning took, in milliseconds.
    pub elapsed_ms: u64,
    pub state: StepState,
    /// A sub-agent step: one `task` call, or a batch of them.
    pub task: bool,
    /// The sub-agents of a step made of adjacent `task` calls ("3 sub-agents"); 0 when it
    /// is not a sub-agent step.
    pub agents: usize,
    /// A finished sub-agent step's meta, made from its nodes ("12 steps · 48K tok · 0:32",
    /// "1 done · 1 failed · 1 stopped · 1:12"): [`Step::meta`] says it once the step ended.
    /// `None` for any other step.
    pub agents_meta: Option<String>,
}

impl Step {
    /// The line's meta as it is spoken: "waiting" while one of its calls waits for the
    /// user (no plan count: the card is the loud thing), "live" while it runs (the
    /// terminal's "live · 2 of 5" with `todo` from [`todo_chip`]; the apps pass `None`, the
    /// plan shelf says where the plan is), else "3 actions · 0:08"; "1 action"; the time
    /// left out under a second. The apps draw nothing for a waiting step.
    pub fn meta(&self, todo: Option<(usize, usize)>) -> String {
        match self.state {
            StepState::Waiting => return "waiting".into(),
            StepState::Live => {
                return match todo {
                    Some((n, of)) => format!("live · {n} of {of}"),
                    None => "live".into(),
                };
            }
            StepState::Done | StepState::Failed => {}
        }
        if let Some(m) = &self.agents_meta {
            return m.clone();
        }
        let mut s = match self.actions {
            1 => "1 action".to_string(),
            n => format!("{n} actions"),
        };
        if self.elapsed_ms >= 1000 {
            s += &format!(" · {}", format::elapsed(self.elapsed_ms as f64 / 1000.0));
        }
        s
    }

    /// The trace rows a live step shows: its last `limits.trace_live_rows`.
    pub fn live_rows(&self) -> &[usize] {
        let n = Tokens::get().limits.trace_live_rows;
        &self.cells[self.cells.len().saturating_sub(n)..]
    }
}

/// One row of the transcript in the Steps view: a cell drawn as itself (the user's
/// message, prose, a notice, a report, a divider, reasoning outside any step), or a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepRow {
    Cell(usize),
    Step(Step),
}

/// The chip of the live step while a to-do is in progress: its place and the count
/// (`(2, 5)`, "2 of 5"), which opens the Plan tab.
pub fn todo_chip(todos: &[low_types::Todo]) -> Option<(usize, usize)> {
    let at = todos
        .iter()
        .position(|t| t.status == low_types::TodoStatus::InProgress)?;
    Some((at + 1, todos.len()))
}

/// A narration's first sentence as a step's title: its first line up to the first `.`,
/// `!` or `?` followed by a space or the end, without backticks and `**`, a closing `.`
/// or `:` dropped, then cut to `limits.step_title_chars` ([`cut_title`]).
pub fn step_title(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or("").trim();
    let line = line.replace("**", "").replace('`', "");
    let mut end = line.len();
    let mut chars = line.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if matches!(c, '.' | '!' | '?') && chars.peek().is_none_or(|(_, n)| n.is_whitespace()) {
            end = i + c.len_utf8();
            break;
        }
    }
    let sentence = line[..end].trim_end();
    let sentence = sentence
        .strip_suffix('.')
        .or_else(|| sentence.strip_suffix(':'))
        .unwrap_or(sentence);
    cut_title(sentence.trim_end())
}

/// At most `limits.step_title_chars` characters: a longer title is cut at the last space
/// in its second half, or else at the limit, and ends in `…`.
pub fn cut_title(s: &str) -> String {
    let max = Tokens::get().limits.step_title_chars.max(2);
    if s.chars().count() <= max {
        return s.to_string();
    }
    let head: String = s.chars().take(max - 1).collect();
    let head = match head.rfind(char::is_whitespace) {
        Some(i) if head[..i].chars().count() > max / 2 => &head[..i],
        _ => head.as_str(),
    };
    format!("{}…", head.trim_end_matches([',', ';', ':', ' ']))
}

/// A step's title from its calls, in the order each kind was first done: what was
/// explored ("Explored 2 files, 1 search", as a group row counts), searched on the web
/// ("Searched the web", "Searched the web 3 times"), edited ("Edited
/// src/lexer.rs", "Edited 3 files"), run ("Ran cargo test", a command's label when it is
/// the only one, "Ran 3 commands") and used ("Updated the plan", "Asked a question", "Used
/// mcp__docs__search", "Used 2 tools"), joined by commas, then cut to
/// `limits.step_title_chars`.
pub fn calls_title(cells: &[Cell], calls: &[usize]) -> String {
    #[derive(PartialEq)]
    enum Part {
        Explored,
        Searched,
        Edited,
        Ran,
        Used,
    }
    let mut order: Vec<Part> = Vec::new();
    let mut explored = ToolGroup {
        cells: 0..0,
        files: 0,
        searches: 0,
        pages: 0,
        tokens: 0,
        running: false,
    };
    let mut paths: Vec<&str> = Vec::new();
    let (mut edited, mut ran, mut used): (Vec<&str>, Vec<&Cell>, Vec<&str>) =
        (Vec::new(), Vec::new(), Vec::new());
    let mut searched = 0usize;
    for &i in calls {
        let c = &cells[i];
        let (verb, arg) = verb_and_argument(&c.title);
        let part = match verb {
            "read" => {
                let path = strip_lines(arg);
                if !paths.contains(&path) {
                    paths.push(path);
                }
                Part::Explored
            }
            "glob" | "grep" => {
                explored.searches += 1;
                Part::Explored
            }
            "fetch" => {
                explored.pages += 1;
                Part::Explored
            }
            crate::search::VERB => {
                searched += 1;
                Part::Searched
            }
            "edit" | "write" => {
                if !edited.contains(&arg) {
                    edited.push(arg);
                }
                Part::Edited
            }
            "bash" => {
                ran.push(c);
                Part::Ran
            }
            v => {
                let v = match v {
                    "todo" => "the plan",
                    "ask" => "a question",
                    v => v,
                };
                if !used.contains(&v) {
                    used.push(v);
                }
                Part::Used
            }
        };
        if !order.contains(&part) {
            order.push(part);
        }
    }
    explored.files = paths.len();
    let words: Vec<String> = order
        .iter()
        .map(|part| match part {
            Part::Explored => format!("Explored {}", explored.counts()),
            Part::Searched => match searched {
                1 => crate::search::SEARCHED.to_string(),
                n => format!("{} {n} times", crate::search::SEARCHED),
            },
            Part::Edited => match edited.as_slice() {
                [one] => format!("Edited {one}"),
                many => format!("Edited {} files", many.len()),
            },
            Part::Ran => match ran.as_slice() {
                [one] => match one.label.as_deref().map(str::trim) {
                    Some(label) if !label.is_empty() => label.to_string(),
                    _ => format!("Ran {}", verb_and_argument(&one.title).1),
                },
                many => format!("Ran {} commands", many.len()),
            },
            Part::Used => match used.as_slice() {
                ["the plan"] => "Updated the plan".into(),
                ["a question"] => "Asked a question".into(),
                [one] => format!("Used {one}"),
                many => format!("Used {} tools", many.len()),
            },
        })
        .collect();
    let mut title = String::new();
    for (n, w) in words.iter().enumerate() {
        if n > 0 {
            title += ", ";
            let mut cs = w.chars();
            if let Some(first) = cs.next() {
                title.extend(first.to_lowercase());
                title += cs.as_str();
            }
        } else {
            title += w;
        }
    }
    cut_title(&title)
}

/// Assistant text narrates when a tool call follows it in the same answer: the next cell
/// that is not reasoning is a tool cell.
fn narrates(cells: &[Cell], i: usize) -> bool {
    cells[i + 1..]
        .iter()
        .find(|c| c.kind != CellKind::Thinking)
        .is_some_and(|c| c.kind == CellKind::Tool)
}

/// Reasoning belongs to the step of the calls after it in the same answer: the next cell
/// that is not reasoning is a tool cell, or there is none yet (it streams).
fn reasons_for_calls(cells: &[Cell], i: usize) -> bool {
    cells[i + 1..]
        .iter()
        .find(|c| c.kind != CellKind::Thinking)
        .is_none_or(|c| c.kind == CellKind::Tool)
}

/// A step being gathered.
struct Gathering {
    narration: Option<Narration>,
    cells: Vec<usize>,
    task: bool,
}

/// The transcript as steps (Settings › Tool steps › Steps, the default; ui-spec.md 5.20).
///
/// - A progress note starts a step it titles. Assistant text followed by a tool call in
///   the same answer stays prose and starts a step titled from its calls; other assistant
///   text (the answer) is prose and ends the step before it.
/// - A note that got no call is a row of its own (a note line, never "0 actions"), with
///   the reasoning it gathered, in cell order; while the session is `busy` the last one
///   is still a live step, since its calls may be on their way.
/// - Tool calls join the open step, or start one titled from the calls. A `task` call is
///   a step of its own, a sub-agent's, titled "Sub-agent · " and its description; `task`
///   calls next to each other are one step, a batch ("3 sub-agents"). A finished one says
///   its sub-agents' steps, tokens and time from their nodes in `agents` (or its summary,
///   from before sub-agents had nodes).
/// - Reasoning followed by calls (or by nothing yet: it streams) joins the open step;
///   reasoning before a narration joins the step that the narration starts; reasoning
///   before the answer, or anything else, is a row of its own.
/// - The user's message, a notice, a report and a divider end the open step and are rows
///   of their own. A step narrated by text that got no call is dropped (its prose stays).
/// - The last step is live while the session is `busy`, and any step is while one of its
///   cells streams; waiting while a pending approval names one of its calls. A finished
///   step whose last call failed is failed; a sub-agent step is when one of them failed.
///
/// Computed once per change of cells (cache it by `AppState::generation`).
pub fn steps(
    cells: &[Cell],
    agents: &AgentTree,
    pending: &VecDeque<Pending>,
    busy: bool,
) -> Vec<StepRow> {
    let mut rows: Vec<StepRow> = Vec::new();
    let mut open: Option<Gathering> = None;
    // Reasoning not yet in a step.
    let mut loose: Vec<usize> = Vec::new();
    let close = |open: &mut Option<Gathering>, rows: &mut Vec<StepRow>, end: bool| {
        let Some(g) = open.take() else { return };
        let called = g.cells.iter().any(|&i| cells[i].kind == CellKind::Tool);
        if let Some(Narration::Note(n)) = g.narration
            && !called
            && !(end && busy)
        {
            let mut alone = g.cells;
            alone.push(n);
            alone.sort_unstable();
            rows.extend(alone.into_iter().map(StepRow::Cell));
        } else if let Some(step) = finish(cells, g, agents, pending) {
            rows.push(StepRow::Step(step));
        }
    };
    let flush = |loose: &mut Vec<usize>, rows: &mut Vec<StepRow>| {
        rows.extend(loose.drain(..).map(StepRow::Cell));
    };
    for (i, c) in cells.iter().enumerate() {
        match c.kind {
            CellKind::Note => {
                close(&mut open, &mut rows, false);
                open = Some(Gathering {
                    narration: Some(Narration::Note(i)),
                    cells: std::mem::take(&mut loose),
                    task: false,
                });
            }
            CellKind::Assistant if narrates(cells, i) => {
                close(&mut open, &mut rows, false);
                rows.push(StepRow::Cell(i));
                open = Some(Gathering {
                    narration: Some(Narration::Text(i)),
                    cells: std::mem::take(&mut loose),
                    task: false,
                });
            }
            CellKind::Thinking => match open.as_mut() {
                Some(g) if !g.task && reasons_for_calls(cells, i) => g.cells.push(i),
                _ => loose.push(i),
            },
            CellKind::Tool if is_task(c) => {
                // The calls of a batch are next to each other.
                match open.as_mut() {
                    Some(g) if g.task && i > 0 && g.cells.last() == Some(&(i - 1)) => {
                        g.cells.push(i)
                    }
                    _ => {
                        close(&mut open, &mut rows, false);
                        let mut trace = std::mem::take(&mut loose);
                        trace.push(i);
                        open = Some(Gathering {
                            narration: None,
                            cells: trace,
                            task: true,
                        });
                    }
                }
            }
            CellKind::Tool => match open.as_mut() {
                Some(g) if !g.task => g.cells.push(i),
                _ => {
                    close(&mut open, &mut rows, false);
                    let mut trace = std::mem::take(&mut loose);
                    trace.push(i);
                    open = Some(Gathering {
                        narration: None,
                        cells: trace,
                        task: false,
                    });
                }
            },
            CellKind::User
            | CellKind::Assistant
            | CellKind::Notice(_)
            | CellKind::Report
            | CellKind::Divider => {
                close(&mut open, &mut rows, false);
                flush(&mut loose, &mut rows);
                rows.push(StepRow::Cell(i));
            }
        }
    }
    close(&mut open, &mut rows, true);
    flush(&mut loose, &mut rows);
    if busy
        && let Some(StepRow::Step(step)) = rows.last_mut()
        && step.state != StepState::Waiting
    {
        step.state = StepState::Live;
    }
    rows
}

/// A `task` call: a sub-agent's.
fn is_task(cell: &Cell) -> bool {
    cell.kind == CellKind::Tool && verb_and_argument(&cell.title).0 == TASK
}

/// A gathered step with its title, counts and state; `None` for text that got no call.
fn finish(
    cells: &[Cell],
    g: Gathering,
    agents: &AgentTree,
    pending: &VecDeque<Pending>,
) -> Option<Step> {
    let calls: Vec<usize> = g
        .cells
        .iter()
        .copied()
        .filter(|&i| cells[i].kind == CellKind::Tool)
        .collect();
    if calls.is_empty() && matches!(g.narration, Some(Narration::Text(_)) | None) {
        return None;
    }
    let title = match g.narration {
        Some(Narration::Note(n)) => step_title(&cells[n].text),
        Some(Narration::Text(_)) => calls_title(cells, &calls),
        None if g.task => match calls.as_slice() {
            [one] => {
                let arg = verb_and_argument(&cells[*one].title).1;
                let task = match arg {
                    "" => node_of(&cells[*one], agents).map_or("", |n| n.title.as_str()),
                    arg => arg,
                };
                match task.trim() {
                    "" => "Sub-agent".to_string(),
                    task => cut_title(&crate::words::fill(
                        crate::words::SUB_AGENT_TITLE,
                        &[("task", task)],
                    )),
                }
            }
            many => crate::agents::sub_agents(many.len() as u32),
        },
        None => calls_title(cells, &calls),
    };
    let took = |i: usize| {
        let c = &cells[i];
        match c.kind {
            CellKind::Tool => c.summary.as_ref().map_or(0, |s| s.elapsed_ms),
            _ => c.elapsed_ms.unwrap_or(0),
        }
    };
    // A batch's sub-agents run side by side: it took as long as the longest.
    let elapsed_ms = match g.task {
        true => {
            let thought: u64 = g
                .cells
                .iter()
                .filter(|&&i| cells[i].kind != CellKind::Tool)
                .map(|&i| took(i))
                .sum();
            thought + calls.iter().map(|&i| took(i)).max().unwrap_or(0)
        }
        false => g.cells.iter().map(|&i| took(i)).sum(),
    };
    let states: Vec<ToolState> = calls
        .iter()
        .map(|&i| tool_state(&cells[i], pending))
        .collect();
    let streaming = g
        .narration
        .map(Narration::cell)
        .into_iter()
        .chain(g.cells.iter().copied())
        .any(|i| cells[i].streaming);
    let ends: Vec<Ended> = match g.task {
        true => calls
            .iter()
            .zip(&states)
            .map(|(&i, &st)| Ended::of(node_of(&cells[i], agents), st))
            .collect(),
        false => Vec::new(),
    };
    let failed = match g.task {
        true => ends.contains(&Ended::Failed),
        false => states.last() == Some(&ToolState::Failed),
    };
    let state = if states.contains(&ToolState::Waiting) {
        StepState::Waiting
    } else if streaming {
        StepState::Live
    } else if failed {
        StepState::Failed
    } else {
        StepState::Done
    };
    let agents_meta = (g.task && !state.is_live()).then(|| task_meta(cells, &calls, agents, &ends));
    Some(Step {
        narration: g.narration,
        cells: g.cells,
        title,
        actions: calls.len(),
        elapsed_ms,
        state,
        task: g.task,
        agents: if g.task { calls.len() } else { 0 },
        agents_meta,
    })
}

/// The node of a `task` cell's sub-agent, when the engine told of one.
fn node_of<'t>(cell: &Cell, agents: &'t AgentTree) -> Option<&'t low_types::AgentNode> {
    agents.get(cell.call.as_deref()?).map(|e| &e.node)
}

/// How a sub-agent of a finished step ended: by its node, else by its call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ended {
    Done,
    Failed,
    Stopped,
}

impl Ended {
    fn of(node: Option<&low_types::AgentNode>, state: ToolState) -> Ended {
        use low_types::AgentStatus as S;
        match node.map(|n| n.status) {
            Some(S::Done) => Ended::Done,
            Some(S::Failed) => Ended::Failed,
            Some(S::Stopped | S::Queued | S::Running | S::Waiting) => Ended::Stopped,
            None => match state {
                ToolState::Done => Ended::Done,
                ToolState::Failed => Ended::Failed,
                _ => Ended::Stopped,
            },
        }
    }
}

/// A finished sub-agent step's meta (the plan for parallel sub-agents, 4.4): one
/// sub-agent's steps, tokens and time ("12 steps · 48K tok · 0:32"), "failed · 0:48",
/// "stopped · step limit of 25 · 1:12"; a batch's together, with its own wall time ("36
/// steps · 142K tok · 1:12"), or its kinds of end when not all were done ("1 done · 1
/// failed · 1 stopped · 1:12"). A call with no node says what its summary says.
fn task_meta(cells: &[Cell], calls: &[usize], agents: &AgentTree, ends: &[Ended]) -> String {
    use crate::agents as a;
    let nodes: Vec<Option<&low_types::AgentNode>> =
        calls.iter().map(|&i| node_of(&cells[i], agents)).collect();
    let all_nodes: Option<Vec<&low_types::AgentNode>> = nodes.iter().copied().collect();
    let wall = all_nodes
        .as_ref()
        .and_then(|ns| a::wall_ms(ns.iter().copied(), 0))
        .unwrap_or_else(|| {
            calls
                .iter()
                .filter_map(|&i| cells[i].summary.as_ref().map(|s| s.elapsed_ms))
                .max()
                .unwrap_or(0)
        });
    let with_time = |head: String| match wall {
        0..1000 => head,
        ms => match head.is_empty() {
            true => format::elapsed(ms as f64 / 1000.0),
            false => format!("{head} · {}", format::elapsed(ms as f64 / 1000.0)),
        },
    };
    if let ([node], [end]) = (nodes.as_slice(), ends) {
        let head = match (node, end) {
            (Some(n), Ended::Done) => a::steps_tok(n.steps, n.tokens_in),
            (Some(_), Ended::Failed) => a::head(crate::words::AGENT_FAILED).to_string(),
            (Some(n), Ended::Stopped) => a::node_words(n, n.ended_ms.unwrap_or(0)).doing,
            (None, _) => cells[calls[0]]
                .summary
                .as_ref()
                .and_then(|s| s.detail.clone())
                .unwrap_or_default(),
        };
        return with_time(head);
    }
    let count = |e: Ended| ends.iter().filter(|x| **x == e).count();
    let (done, failed, stopped) = (
        count(Ended::Done),
        count(Ended::Failed),
        count(Ended::Stopped),
    );
    let head = match &all_nodes {
        Some(ns) if done == ends.len() => a::steps_tok(
            ns.iter().map(|n| n.steps).sum(),
            ns.iter().map(|n| n.tokens_in).sum(),
        ),
        _ => {
            // "{a} done · {b} failed · {c} stopped", the parts with none left out.
            let parts: Vec<String> = crate::words::AGENTS_DONE_MIX
                .split(" · ")
                .zip([("a", done), ("b", failed), ("c", stopped)])
                .filter(|(_, (_, n))| *n > 0)
                .map(|(t, (name, n))| crate::words::fill(t, &[(name, &n.to_string())]))
                .collect();
            parts.join(" · ")
        }
    };
    with_time(head)
}

// ---------------------------------------------------------------------------------------
// Panes (4.5)

/// The classes of window width of 4.5, by the width of the window's content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidthClass {
    /// From `layout.breakpoint_wide`: sidebar and inspector may both be docked.
    Wide,
    /// From `layout.breakpoint_narrow`: one side pane at a time.
    Medium,
    /// Below it: in egui a side pane opens as a drawer over the chat area.
    Narrow,
    /// Below `layout.breakpoint_compact` (egui): labels give way to icons as well.
    Compact,
}

impl WidthClass {
    pub fn of(width: f32) -> WidthClass {
        let l = &Tokens::get().layout;
        if width >= l.breakpoint_wide {
            Self::Wide
        } else if width >= l.breakpoint_narrow {
            Self::Medium
        } else if width >= l.breakpoint_compact {
            Self::Narrow
        } else {
            Self::Compact
        }
    }

    /// Opening a side pane closes the other.
    pub fn one_pane_at_a_time(self) -> bool {
        self != Self::Wide
    }
}

/// Which app draws the window: the macOS app keeps its panes docked in narrow windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toolkit {
    Egui,
    SwiftUi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Sidebar,
    Inspector,
}

/// How a side pane is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneShown {
    Closed,
    Docked,
    /// Over the chat area, above `scrim`, as wide as [`drawer_width`].
    Drawer,
}

/// How both side panes are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panes {
    pub sidebar: PaneShown,
    pub inspector: PaneShown,
}

/// How the side panes the user has open are shown at a width (4.5). Wide windows dock
/// both. Narrower ones show one: the inspector gives way to the sidebar, and returns when
/// the window is wide again because it is still open. Below `breakpoint_narrow` the egui
/// app shows that one as a drawer; the macOS app keeps it docked.
pub fn panes(width: f32, toolkit: Toolkit, sidebar_open: bool, inspector_open: bool) -> Panes {
    let class = WidthClass::of(width);
    let shown = match (class, toolkit) {
        (WidthClass::Wide | WidthClass::Medium, _) | (_, Toolkit::SwiftUi) => PaneShown::Docked,
        _ => PaneShown::Drawer,
    };
    let inspector_fits = class == WidthClass::Wide || !sidebar_open;
    Panes {
        sidebar: if sidebar_open {
            shown
        } else {
            PaneShown::Closed
        },
        inspector: if inspector_open && inspector_fits {
            shown
        } else {
            PaneShown::Closed
        },
    }
}

/// The width of a pane shown as a drawer: its default width, less when the window would
/// keep under `layout.drawer_margin` of the chat area.
pub fn drawer_width(pane: Pane, window_width: f32) -> f32 {
    let l = &Tokens::get().layout;
    let default = match pane {
        Pane::Sidebar => l.sidebar_default,
        Pane::Inspector => l.inspector_default,
    };
    default.min(window_width - l.drawer_margin).max(0.0)
}

// ---------------------------------------------------------------------------------------
// The terminal grid (6.2)

/// The smallest grid the terminal view draws, in columns and rows.
pub const TERM_MIN: (u16, u16) = (20, 5);

/// The terminal view's grid for an area of the chat area and a cell's size: the columns
/// and rows that fit 8 in from each side (`space.sp8`), or `None` when fewer than
/// [`TERM_MIN`] fit and the view asks for a larger window.
pub fn term_grid(width: f32, height: f32, cell_width: f32, cell_height: f32) -> Option<(u16, u16)> {
    if cell_width <= 0.0 || cell_height <= 0.0 {
        return None;
    }
    let pad = 2.0 * Tokens::get().space.sp8;
    let fit =
        |len: f32, cell: f32| ((len - pad) / cell).floor().clamp(0.0, f32::from(u16::MAX)) as u16;
    let (cols, rows) = (fit(width, cell_width), fit(height, cell_height));
    (cols >= TERM_MIN.0 && rows >= TERM_MIN.1).then_some((cols, rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::AppState;
    use low_types::{
        ApprovalRequest, AskRequest, ContextMeter, Event, Level, ModelRef, PermissionMode,
        PreviewKind, RequestId, SessionId, SessionInfo, SessionStats, Snapshot, ToolCall, ToolKind,
        ToolSummary,
    };

    fn state() -> AppState {
        let snap = Snapshot {
            processes: Vec::new(),
            agents_off: None,
            agents: Vec::new(),
            inputs: None,
            profile: None,
            vision: None,
            session: SessionInfo {
                id: SessionId("s".into()),
                cwd: "/p".into(),
                title: None,
                created: "now".into(),
            },
            items: Vec::new(),
            live: None,
            pending: Vec::new(),
            meter: ContextMeter::default(),
            todos: Vec::new(),
            changes: Vec::new(),
            pins: Vec::new(),
            queued: Vec::new(),
            reasoning_control: None,
            mode: PermissionMode::Ask,
            model: ModelRef::new("local", "m"),
            reasoning: None,
            stats: SessionStats::default(),
            server: None,
            busy: true,
            problem: None,
            place: None,
            auto_allowed: None,
            modes: Vec::new(),
            billing: None,
            price: None,
        };
        AppState::new(&snap, false)
    }

    /// Outcome outcomes: still running, finished well, failed, denied.
    #[derive(Clone, Copy)]
    enum Outcome {
        Runs,
        Ok(u32),
        Fails,
        Denied,
    }

    /// Cells as the session state builds them from events.
    fn cells(steps: &[(&str, Outcome)]) -> Vec<Cell> {
        let mut s = state();
        for (i, (title, step)) in steps.iter().enumerate() {
            if *title == "note" {
                s.note(Level::Info, "a note");
                continue;
            }
            let call = format!("c{i}");
            s.apply(&Event::ToolStarted {
                call: call.clone(),
                name: verb_and_argument(title).0.into(),
                title: title.to_string(),
                label: None,
            });
            let (ok, tokens, detail) = match step {
                Outcome::Runs => continue,
                Outcome::Ok(t) => (true, *t, None),
                Outcome::Fails => (false, 0, Some("exit 2")),
                Outcome::Denied => (false, 0, Some("denied")),
            };
            s.apply(&Event::ToolFinished {
                call,
                summary: ToolSummary {
                    ok,
                    title: title.to_string(),
                    detail: detail.map(String::from),
                    tokens,
                    ..Default::default()
                },
            });
        }
        s.cells
    }

    #[test]
    fn a_task_rows_report_streamed_or_read_back() {
        let mut c = cells(&[("task Find the parser", Outcome::Ok(10))]).remove(0);
        // Streamed live: the steps, the report after an empty line, the log's line.
        c.text =
            "grep parse src\nread src/parse.rs\n\nIt is in src/parse.rs:12.\n\nsub-agent log: \
                  ~/a.jsonl\n"
                .into();
        assert_eq!(task_report(&c), Some("It is in src/parse.rs:12."));
        // No step: the empty line first.
        c.text = "\nIt is in src/parse.rs:12.\n\nsub-agent log: ~/a.jsonl\n".into();
        assert_eq!(task_report(&c), Some("It is in src/parse.rs:12."));
        // Read back from the session's log: the result alone, every paragraph of it.
        c.text = "It is in src/parse.rs:12.\n\nIts test is flaky.".into();
        assert_eq!(
            task_report(&c),
            Some("It is in src/parse.rs:12.\n\nIts test is flaky.")
        );
        // Still running: its steps are not a report.
        c.text = "grep parse src".into();
        c.streaming = true;
        assert_eq!(task_report(&c), None);
    }

    fn approval() -> Pending {
        Pending::Approval(ApprovalRequest {
            id: RequestId(1),
            call: ToolCall {
                id: "c9".into(),
                name: "fetch".into(),
                input: serde_json::json!({}),
            },
            kind: ToolKind::Network,
            title: "fetch example.com".into(),
            label: None,
            preview: None,
            preview_kind: PreviewKind::Text,
            risk: Vec::new(),
            suggested_rule: None,
            scopes: Vec::new(),
            rules: Vec::new(),
            why: None,
            agent: None,
        })
    }

    /// A row as letters: `c` a cell of its own, `g3` a group of three, `r` running.
    fn shape(rows: &[Row]) -> String {
        rows.iter()
            .map(|r| match r {
                Row::Cell(_) => "c".to_string(),
                Row::Group(g) if g.running => format!("g{}r", g.cells.len()),
                Row::Group(g) => format!("g{}", g.cells.len()),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn read_only_steps_fold_as_section_5_20_says() {
        use Outcome::*;
        let cases: &[(&[(&str, Outcome)], &str)] = &[
            // Two or more finished read-only steps fold.
            (&[("read a.rs", Ok(10)), ("grep foo", Ok(5))], "g2"),
            (&[("read a.rs", Ok(10))], "c"),
            // A failed one ends the group and has its own row.
            (
                &[
                    ("read a.rs", Ok(1)),
                    ("glob *.rs", Ok(1)),
                    ("read b.rs", Fails),
                ],
                "g2 c",
            ),
            (
                &[
                    ("read a.rs", Ok(1)),
                    ("read b.rs", Fails),
                    ("read c.rs", Ok(1)),
                ],
                "c c c",
            ),
            // Other verbs and other cells break the run.
            (
                &[
                    ("read a.rs", Ok(1)),
                    ("edit a.rs", Ok(1)),
                    ("read a.rs", Ok(1)),
                ],
                "c c c",
            ),
            (
                &[("read a.rs", Ok(1)), ("note", Ok(0)), ("read b.rs", Ok(1))],
                "c c c",
            ),
            (&[("bash ls", Ok(1)), ("bash ls", Ok(1))], "c c"),
            // A running last step joins the group; alone it is a row.
            (
                &[("read a.rs", Ok(1)), ("grep x", Ok(1)), ("read c.rs", Runs)],
                "g3r",
            ),
            (&[("read a.rs", Ok(1)), ("fetch x.org", Runs)], "g2r"),
            (&[("read a.rs", Runs)], "c"),
            (&[("fetch x.org", Denied), ("read a.rs", Ok(1))], "c c"),
        ];
        for (steps, want) in cases {
            let cells = cells(steps);
            assert_eq!(
                shape(&rows(&cells, &VecDeque::new())),
                *want,
                "{:?}",
                titles(steps)
            );
        }
    }

    fn titles<'a>(steps: &[(&'a str, Outcome)]) -> Vec<&'a str> {
        steps.iter().map(|s| s.0).collect()
    }

    #[test]
    fn a_step_that_waits_for_approval_is_not_folded() {
        let cells = cells(&[
            ("read a.rs", Outcome::Ok(1)),
            ("fetch x.org", Outcome::Runs),
        ]);
        // A request waits on the call it names: another call's leaves this one running.
        assert_eq!(
            tool_state(&cells[1], &VecDeque::from([approval()])),
            ToolState::Running
        );
        let pending = match approval() {
            Pending::Approval(mut a) => {
                a.call.id = "c1".into();
                Pending::Approval(a)
            }
            Pending::Ask(_) => unreachable!(),
        };
        assert_eq!(
            shape(&rows(&cells, &VecDeque::from([pending.clone()]))),
            "c c"
        );
        assert_eq!(
            tool_state(&cells[1], &VecDeque::from([pending.clone()])),
            ToolState::Waiting
        );
        assert_eq!(
            tool_details(&cells[1], ToolState::Waiting, 0.0),
            "waiting for approval"
        );
        let ask = Pending::Ask(AskRequest {
            id: RequestId(2),
            question: "?".into(),
            options: Vec::new(),
        });
        assert_eq!(
            tool_state(&cells[1], &VecDeque::from([ask.clone()])),
            ToolState::Running
        );
    }

    #[test]
    fn groups_count_files_searches_and_pages() {
        use Outcome::*;
        let steps = cells(&[
            ("read src/lib.rs:1-150", Ok(1400)),
            ("read src/lib.rs:150-212", Ok(600)),
            ("read tests/parser.rs", Ok(2000)),
            ("grep peek", Ok(300)),
            ("glob src/**/*.rs", Ok(200)),
            ("read src/lexer.rs", Ok(1800)),
            ("read Cargo.toml", Ok(0)),
        ]);
        let Row::Group(g) = &rows(&steps, &VecDeque::new())[0] else {
            panic!("a group")
        };
        assert_eq!((g.files, g.searches, g.pages, g.tokens), (4, 2, 0, 6300));
        assert_eq!(g.argument(&steps), "4 files, 2 searches");
        assert_eq!(g.details(Some(123.5)), "6.3K tok · 51 s to read");
        assert_eq!(g.details(None), "6.3K tok");
        let one = cells_group(&[("fetch a.org", Ok(5)), ("grep x", Ok(5))]);
        assert_eq!(one.counts(), "1 search, 1 page");

        let running = cells(&[("read a.rs", Ok(5)), ("grep x", Ok(5)), ("read b.rs", Runs)]);
        let Row::Group(g) = &rows(&running, &VecDeque::new())[0] else {
            panic!("a group")
        };
        assert_eq!(g.argument(&running), "read b.rs");
        assert_eq!(g.details(Some(100.0)), "step 3");
        assert_eq!(g.counts(), "1 file, 1 search");
    }

    fn cells_group(steps: &[(&str, Outcome)]) -> ToolGroup {
        match rows(&cells(steps), &VecDeque::new()).remove(0) {
            Row::Group(g) => g,
            Row::Cell(_) => panic!("not a group"),
        }
    }

    #[test]
    fn tool_rows_state_their_outcome() {
        use Outcome::*;
        let cells = cells(&[
            ("read a.rs", Ok(1432)),
            ("bash cargo test", Fails),
            ("fetch x.org", Denied),
            ("bash sleep 9", Runs),
        ]);
        let states: Vec<ToolState> = cells
            .iter()
            .map(|c| tool_state(c, &VecDeque::new()))
            .collect();
        type S = ToolState;
        assert_eq!(states, [S::Done, S::Failed, S::Denied, S::Running]);
        assert_eq!(tool_details(&cells[0], S::Done, 0.0), "1.4K tok");
        assert_eq!(tool_details(&cells[1], S::Failed, 0.0), "exit 2");
        assert_eq!(tool_details(&cells[2], S::Denied, 0.0), "denied");
        assert_eq!(tool_details(&cells[3], S::Running, 3.4), "0:03");
        let mut stopped = cells[3].clone();
        stopped.streaming = false;
        assert_eq!(tool_state(&stopped, &VecDeque::new()), S::Stopped);
        assert_eq!(tool_details(&stopped, S::Stopped, 0.0), "stopped");
        assert_eq!(
            verb_and_argument("read  tests/parser.rs:1-150"),
            ("read", "tests/parser.rs:1-150")
        );
        assert_eq!(verb_and_argument("todo"), ("todo", ""));
    }

    #[test]
    fn a_sub_agents_row_shows_its_newest_step_waits_for_its_approvals_and_never_folds() {
        let mut s = state();
        let start = |s: &mut AppState, call: &str, title: &str| {
            s.apply(&Event::ToolStarted {
                call: call.into(),
                name: verb_and_argument(title).0.into(),
                title: title.into(),
                label: None,
            })
        };
        let out = |s: &mut AppState, chunk: &str| {
            s.apply(&Event::ToolOutput {
                call: "t1".into(),
                chunk: chunk.into(),
            })
        };
        start(&mut s, "r0", "read a.rs");
        s.apply(&Event::ToolFinished {
            call: "r0".into(),
            summary: ToolSummary {
                ok: true,
                title: "read a.rs".into(),
                ..Default::default()
            },
        });
        start(&mut s, "t1", "task Find the parser");
        let task = s.cells.len() - 1;
        assert_eq!(
            tool_details(&s.cells[task], ToolState::Running, 3.0),
            "0:03"
        );
        out(&mut s, "grep parse src\n");
        out(&mut s, "bash cargo test\n  failed: exit 101\n");
        assert_eq!(task_step(&s.cells[task]), Some("bash cargo test"));
        assert_eq!(
            tool_details(&s.cells[task], ToolState::Running, 12.0),
            "bash cargo test · 0:12"
        );
        // Its sub-agent asks: the row waits, on the call it runs in.
        let mut ask = match approval() {
            Pending::Approval(r) => r,
            Pending::Ask(_) => unreachable!(),
        };
        ask.call.id = "t1".into();
        ask.agent = Some("Find the parser".into());
        s.apply(&Event::ApprovalRequested(ask.clone()));
        assert_eq!(tool_state(&s.cells[task], &s.pending), ToolState::Waiting);
        s.apply(&Event::ApprovalDecided {
            request: ask.id,
            call: "t1".into(),
            allowed: true,
        });
        assert!(s.pending.is_empty());
        assert_eq!(
            tool_state(&s.cells[task], &VecDeque::new()),
            ToolState::Running
        );
        out(&mut s, "read src/parse.rs\n");
        out(
            &mut s,
            "\nIt is in src/parse.rs:12.\n\nsub-agent log: ~/x/agents/a.jsonl\n",
        );
        assert_eq!(task_step(&s.cells[task]), Some("read src/parse.rs"));
        s.apply(&Event::ToolFinished {
            call: "t1".into(),
            summary: ToolSummary {
                ok: true,
                title: "task Find the parser".into(),
                detail: Some("12 steps · 48K tokens".into()),
                tokens: 900,
                elapsed_ms: 32_000,
                spilled: None,
                ..Default::default()
            },
        });
        assert_eq!(
            tool_details(&s.cells[task], ToolState::Done, 0.0),
            "12 steps · 48K tokens · 32.0 s"
        );
        assert!(s.cells[task].text.starts_with("grep parse src\n"));
        assert!(s.cells[task].text.ends_with("a.jsonl\n"));
        // Between read-only steps, neither a task nor an MCP tool's row folds.
        start(&mut s, "m1", "mcp github:search_issues");
        s.apply(&Event::ToolFinished {
            call: "m1".into(),
            summary: ToolSummary {
                ok: true,
                title: "mcp github:search_issues".into(),
                ..Default::default()
            },
        });
        start(&mut s, "r1", "read b.rs");
        s.apply(&Event::ToolFinished {
            call: "r1".into(),
            summary: ToolSummary {
                ok: true,
                title: "read b.rs".into(),
                ..Default::default()
            },
        });
        assert_eq!(shape(&rows(&s.cells, &VecDeque::new())), "c c c c");
        assert_eq!(
            verb_and_argument(&s.cells[task + 1].title),
            ("mcp", "github:search_issues")
        );
    }

    /// 4.5 at the widths of the E2 and M2 checks: 1280, 1000, 700 and 600.
    #[test]
    fn panes_follow_section_4_5() {
        use PaneShown::*;
        use Toolkit::*;
        assert_eq!(WidthClass::of(1280.0), WidthClass::Wide);
        assert_eq!(WidthClass::of(1180.0), WidthClass::Wide);
        assert_eq!(WidthClass::of(1000.0), WidthClass::Medium);
        assert_eq!(WidthClass::of(760.0), WidthClass::Medium);
        assert_eq!(WidthClass::of(700.0), WidthClass::Narrow);
        assert_eq!(WidthClass::of(600.0), WidthClass::Compact);
        assert!(!WidthClass::Wide.one_pane_at_a_time() && WidthClass::Medium.one_pane_at_a_time());
        let p = |sidebar, inspector| Panes { sidebar, inspector };
        for (width, toolkit, open, want) in [
            (1280.0, Egui, (true, true), p(Docked, Docked)),
            (1280.0, SwiftUi, (true, true), p(Docked, Docked)),
            (1000.0, Egui, (true, true), p(Docked, Closed)),
            (1000.0, Egui, (false, true), p(Closed, Docked)),
            (1000.0, SwiftUi, (true, true), p(Docked, Closed)),
            (700.0, Egui, (true, true), p(Drawer, Closed)),
            (700.0, Egui, (false, true), p(Closed, Drawer)),
            (700.0, SwiftUi, (false, true), p(Closed, Docked)),
            (600.0, Egui, (true, false), p(Drawer, Closed)),
            (600.0, Egui, (false, false), p(Closed, Closed)),
        ] {
            assert_eq!(
                panes(width, toolkit, open.0, open.1),
                want,
                "{width} {toolkit:?} {open:?}"
            );
        }
        assert_eq!(drawer_width(Pane::Sidebar, 700.0), 264.0);
        assert_eq!(drawer_width(Pane::Inspector, 400.0), 344.0);
        assert_eq!(drawer_width(Pane::Sidebar, 300.0), 244.0);
    }

    /// 6.2: `floor((width - 16) / cell width)` by `floor((height - 16) / cell height)`,
    /// nothing below 20 x 5.
    #[test]
    fn the_terminal_grid_follows_section_6_2() {
        for (area, cell, want) in [
            ((816.0, 1096.0), (8.0, 20.0), Some((100, 54))),
            ((816.5, 1095.9), (8.0, 20.0), Some((100, 53))),
            ((176.0, 116.0), (8.0, 20.0), Some((20, 5))),
            ((175.9, 116.0), (8.0, 20.0), None),
            ((800.0, 115.0), (8.0, 20.0), None),
            ((800.0, 600.0), (0.0, 20.0), None),
        ] {
            assert_eq!(
                term_grid(area.0, area.1, cell.0, cell.1),
                want,
                "{area:?} {cell:?}"
            );
        }
    }

    // -- Steps ----------------------------------------------------------------------

    fn steps_fixture_path() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ui/steps.json")
    }

    /// A cell from a case of `steps.json`.
    fn case_cell(v: &serde_json::Value) -> Cell {
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let kind = match v["kind"].as_str().unwrap() {
            "user" => CellKind::User,
            "assistant" => CellKind::Assistant,
            "thinking" => CellKind::Thinking,
            "note" => CellKind::Note,
            "tool" => CellKind::Tool,
            "notice" => CellKind::Notice(Level::Info),
            "report" => CellKind::Report,
            "divider" => CellKind::Divider,
            k => panic!("kind {k}"),
        };
        let mut c = Cell::new(kind, text("text"));
        c.title = text("title");
        c.label = v["label"].as_str().map(String::from);
        c.call = v["call"].as_str().map(String::from);
        c.streaming = v["streaming"].as_bool().unwrap_or(false);
        c.elapsed_ms = v["elapsed_ms"].as_u64();
        c.summary = v.get("summary").map(|s| ToolSummary {
            ok: s["ok"].as_bool().unwrap(),
            title: c.title.clone(),
            detail: s["detail"].as_str().map(String::from),
            elapsed_ms: s["elapsed_ms"].as_u64().unwrap_or(0),
            ..Default::default()
        });
        c
    }

    fn row_json(r: &StepRow) -> serde_json::Value {
        use serde_json::json;
        match r {
            StepRow::Cell(i) => json!({ "cell": i }),
            StepRow::Step(s) => {
                let mut v = json!({
                    "cells": s.cells,
                    "title": s.title,
                    "actions": s.actions,
                    "elapsed_ms": s.elapsed_ms,
                    "state": s.state.as_str(),
                    "meta": s.meta(None),
                });
                match s.narration {
                    Some(Narration::Note(i)) => v["narration"] = json!({ "note": i }),
                    Some(Narration::Text(i)) => v["narration"] = json!({ "text": i }),
                    None => {}
                }
                if s.task {
                    v["task"] = json!(true);
                }
                if s.agents > 0 {
                    v["agents"] = json!(s.agents);
                }
                json!({ "step": v })
            }
        }
    }

    /// A case's input: its cells, its sub-agents' nodes, its pending requests (`approval`:
    /// the first is an approval; `pending`: approvals from these `task` calls), whether the
    /// turn runs.
    fn case_input(case: &serde_json::Value) -> (Vec<Cell>, AgentTree, VecDeque<Pending>, bool) {
        let cells: Vec<Cell> = case["cells"]
            .as_array()
            .unwrap()
            .iter()
            .map(case_cell)
            .collect();
        let mut tree = AgentTree::default();
        for n in case["agents"].as_array().into_iter().flatten() {
            tree.put(serde_json::from_value(n.clone()).unwrap());
        }
        let mut pending: VecDeque<Pending> = VecDeque::new();
        if case["approval"].as_bool().unwrap_or(false) {
            pending.push_back(approval());
        }
        for (i, p) in case["pending"].as_array().into_iter().flatten().enumerate() {
            let Pending::Approval(mut a) = approval() else {
                unreachable!()
            };
            a.id = RequestId(10 + i as u64);
            a.call.id = p["call"].as_str().unwrap().into();
            a.agent = p["agent"].as_str().map(String::from);
            pending.push_back(Pending::Approval(a));
        }
        let busy = case["busy"].as_bool().unwrap_or(false);
        (cells, tree, pending, busy)
    }

    /// Checks the cases of `steps.json` that `pick` picks, skipping those a lane has yet to
    /// implement (`lane` names it); `LOW_BLESS=1` writes their rows when `bless`. How many
    /// it checked.
    fn check_steps_json(pick: fn(&serde_json::Value) -> bool, bless: bool) -> usize {
        let path = steps_fixture_path();
        let mut doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let bless = bless && std::env::var_os("LOW_BLESS").is_some();
        let mut wrong = Vec::new();
        let mut checked = 0;
        for case in doc["cases"].as_array_mut().unwrap() {
            if case.get("lane").is_some() || !pick(case) {
                continue;
            }
            checked += 1;
            let (cells, tree, pending, busy) = case_input(case);
            let rows: Vec<serde_json::Value> = steps(&cells, &tree, &pending, busy)
                .iter()
                .map(row_json)
                .collect();
            let rows = serde_json::Value::Array(rows);
            if bless {
                case["rows"] = rows;
            } else if case["rows"] != rows {
                wrong.push(format!(
                    "{}: want {}\n got {}",
                    case["name"], case["rows"], rows
                ));
            }
        }
        if bless {
            let text = serde_json::to_string_pretty(&doc).unwrap() + "\n";
            std::fs::write(&path, text).unwrap();
        }
        assert!(
            wrong.is_empty(),
            "steps.json differs (LOW_BLESS=1 cargo test -p low-view steps_json):\n{}",
            wrong.join("\n")
        );
        checked
    }

    /// `tests/fixtures/ui/steps.json`: every case's rows are what `steps` gives for its
    /// cells. `LOW_BLESS=1` writes them.
    #[test]
    fn steps_json() {
        check_steps_json(|_| true, true);
    }

    /// The sub-agent cases of `steps.json` (the plan for parallel sub-agents, 6.3): one
    /// sub-agent, one from before nodes, batches live, ended and around a command.
    #[test]
    fn steps_json_sub_agents() {
        let task = |case: &serde_json::Value| {
            case["cells"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["title"].as_str().is_some_and(|t| t.starts_with("task ")))
        };
        assert!(check_steps_json(task, false) >= 6);
    }

    /// Design pass, 2.3: a step after the prose that narrates it does not repeat the
    /// prose's first sentence.
    #[test]
    fn text_narrated_steps_are_titled_by_their_calls() {
        use serde_json::json;
        let cells: Vec<Cell> = [
            json!({"kind": "assistant", "text": "The fix works: the newline now comes first."}),
            json!({"kind": "tool", "title": "edit tests/parser.rs",
                   "summary": {"ok": true, "detail": "1 line", "elapsed_ms": 40}}),
            json!({"kind": "tool", "title": "bash cargo test", "label": "Ran the parser tests",
                   "summary": {"ok": true, "detail": "exit 0", "elapsed_ms": 900}}),
        ]
        .iter()
        .map(case_cell)
        .collect();
        let rows = steps(&cells, &AgentTree::default(), &VecDeque::new(), false);
        let StepRow::Step(step) = &rows[1] else {
            panic!("{rows:?}")
        };
        assert_eq!(step.narration, Some(Narration::Text(0)));
        assert_eq!(step.title, "Edited tests/parser.rs, ran the parser tests");
    }

    /// Design pass, bug 4: "Reading how the buffer is filled · 0 actions".
    #[test]
    fn a_note_without_calls_is_a_note_row() {
        use serde_json::json;
        let cells: Vec<Cell> = [
            json!({"kind": "note", "text": "Reading how the buffer is filled."}),
            json!({"kind": "assistant", "text": "It calls next()."}),
        ]
        .iter()
        .map(case_cell)
        .collect();
        assert!(matches!(
            steps(&cells, &AgentTree::default(), &VecDeque::new(), false).as_slice(),
            [StepRow::Cell(0), StepRow::Cell(1)]
        ));
        let live = steps(&cells[..1], &AgentTree::default(), &VecDeque::new(), true);
        assert!(
            matches!(live.as_slice(), [StepRow::Step(s)] if s.state == StepState::Live),
            "{live:?}"
        );
        assert!(matches!(
            steps(&cells[..1], &AgentTree::default(), &VecDeque::new(), false).as_slice(),
            [StepRow::Cell(0)]
        ));
    }

    #[test]
    fn titles_are_first_sentences_cut_at_a_word() {
        assert_eq!(
            step_title("Checking the lexer. Then tests."),
            "Checking the lexer"
        );
        assert_eq!(step_title("Is it `peek()`? Maybe."), "Is it peek()?");
        assert_eq!(
            step_title("Reading src/lib.rs now"),
            "Reading src/lib.rs now"
        );
        assert_eq!(step_title("Plan:\nfirst this"), "Plan");
        assert_eq!(step_title("e.g. this"), "e.g");
        let long = "word ".repeat(30);
        let t = step_title(&long);
        assert!(t.ends_with('…') && t.chars().count() <= 80, "{t}");
        assert!(!t.contains("word…") || t.ends_with("word…"));
    }

    #[test]
    fn the_chip_counts_the_to_do_in_progress() {
        let todo = |s| low_types::Todo::new("x", s);
        use low_types::TodoStatus::*;
        assert_eq!(
            todo_chip(&[todo(Done), todo(InProgress), todo(Pending)]),
            Some((2, 3))
        );
        assert_eq!(todo_chip(&[todo(Done)]), None);
    }

    /// One convention in both apps: a waiting step is spoken as waiting, with no plan
    /// count; the plan's place is the composer shelf's.
    #[test]
    fn a_waiting_step_is_spoken_as_waiting() {
        let step = |state| Step {
            narration: None,
            cells: vec![1, 2],
            title: "Edited tests/parser.rs".into(),
            actions: 2,
            elapsed_ms: 8000,
            state,
            task: false,
            agents: 0,
            agents_meta: None,
        };
        assert_eq!(step(StepState::Waiting).meta(Some((2, 5))), "waiting");
        assert_eq!(step(StepState::Live).meta(None), "live");
        assert_eq!(step(StepState::Done).meta(None), "2 actions · 0:08");
    }
}
