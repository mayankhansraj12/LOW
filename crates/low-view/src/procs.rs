//! A session's background commands (`bash` with `background`, plan-windows-shell 2.3): the
//! words every interface draws from [`low_types::ProcessNode`]. The "Background commands"
//! section at the top of the Agents tab ([`rows`], [`section_title`]; owner decision 8), a
//! command's row ([`words`]) and its detail ([`detail`], [`actions`]), the status line's
//! count ([`status_words`]), the `bash` row's tag and its card's line ([`tag`],
//! [`card_words`]), and the close dialog's sentence ([`close_words`]).
//!
//! `tests/fixtures/ui/agents.json`'s `processes` is the contract with the Mac's port
//! (`ProcessWords.swift`).
//!
//! A quiet process sends no event, so nothing here asks for a frame. Its time moves only
//! while the Agents view shows it: [`next_tick_ms`] says when its clock next turns, at most
//! once a second, and only while one runs.

use crate::agents::{Glyph, Open, RowKind, TreeRow};
use crate::state::{AppState, Cell, CellKind};
use crate::{format, group, words};
use low_types::{ProcessNode, ProcessState, ProcessStop};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// The section's row key.
pub const SECTION_KEY: &str = "procs";

/// What the bash row of a call the user moved to the background says: "background · b2"
/// (`Op::BackgroundCall`). Not in `words.rs` yet.
pub const PROC_MOVED: &str = "background · {id}";

/// What the result of a call the user moved to the background starts with (the engine's
/// "[moved to the background as b2 by the user]").
const MOVED_MARK: &str = "[moved to the background as ";

/// The row key of the command `id`: `proc/b1`.
pub fn key(id: &str) -> String {
    format!("proc/{id}")
}

/// The command a row key names: `proc/b1` is `b1`.
pub fn id_of(key: &str) -> Option<&str> {
    key.strip_prefix("proc/")
}

/// `n` with a template of `{n}`.
fn n_of(template: &str, n: impl ToString) -> String {
    words::fill(template, &[("n", &n.to_string())])
}

/// A command's glyph: running `ring_dot`, exited 0 `check`, failed `cross`, stopped
/// `dash`.
pub fn glyph(node: &ProcessNode) -> Glyph {
    match node.state {
        ProcessState::Running => Glyph::Running,
        ProcessState::Exited => Glyph::Done,
        ProcessState::Failed => Glyph::Failed,
        ProcessState::Stopped => Glyph::Stopped,
    }
}

/// How long it ran at `now_ms`: to its end, or to now while it runs.
pub fn ran_ms(node: &ProcessNode, now_ms: u64) -> u64 {
    let end = match node.ended_ms {
        Some(e) if !node.running() => e,
        _ => now_ms,
    };
    end.saturating_sub(node.started_ms)
}

/// "42 lines", "1 line", "1,204 lines".
pub fn lines(n: u64) -> String {
    match n {
        1 => words::LINES_ONE.to_string(),
        n => n_of(words::LINES_N, format::count(n)),
    }
}

/// Its state in a row: "running · 3:12 · 42 lines", "exited 0 · 1:12", "exit code 1 ·
/// 0:07", "stopped", "stopped when the session closed".
pub fn state_words(node: &ProcessNode, now_ms: u64) -> String {
    let time = format::elapsed(ran_ms(node, now_ms) as f64 / 1000.0);
    match node.state {
        ProcessState::Running => words::fill(
            words::PROC_RUNNING,
            &[("time", &time), ("lines", &lines(node.lines))],
        ),
        ProcessState::Exited => words::fill(words::PROC_EXITED, &[("time", &time)]),
        ProcessState::Failed => match node.exit {
            Some(code) => words::fill(
                words::PROC_FAILED,
                &[("code", &code.to_string()), ("time", &time)],
            ),
            // Ended by a signal: no code to give.
            None => format!("{} · {time}", crate::agents::head(words::AGENT_FAILED)),
        },
        ProcessState::Stopped => match node.why {
            Some(ProcessStop::Closed) => words::PROC_STOPPED_CLOSED.to_string(),
            _ => words::PROC_STOPPED.to_string(),
        },
    }
}

/// What a command's row says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcWords {
    pub glyph: Glyph,
    /// Its label, or the command when it has none.
    pub title: String,
    /// The command under its label; `None` when the title is the command.
    pub command: Option<String>,
    /// [`state_words`].
    pub state: String,
    /// The accessible name: the title.
    pub name: String,
    /// As spoken: the state with commas, "running, 3:12, 42 lines".
    pub value: String,
}

/// A command's first line, for a row: a script of many lines shows its first and "…".
fn one_line(command: &str) -> String {
    let command = command.trim();
    match command.split_once('\n') {
        Some((first, _)) => format!("{} …", first.trim_end()),
        None => command.to_string(),
    }
}

/// A command's words at `now_ms` (Unix ms).
pub fn words(node: &ProcessNode, now_ms: u64) -> ProcWords {
    let label = node
        .label
        .as_deref()
        .map(str::trim)
        .filter(|l| !l.is_empty());
    let (title, command) = match label {
        Some(l) => (l.to_string(), Some(one_line(&node.command))),
        None => (one_line(&node.command), None),
    };
    let state = state_words(node, now_ms);
    ProcWords {
        glyph: glyph(node),
        name: title.clone(),
        title,
        command,
        value: state.replace(" · ", ", "),
        state,
    }
}

/// How many still run.
pub fn running(processes: &[ProcessNode]) -> usize {
    processes.iter().filter(|p| p.running()).count()
}

/// The section's title: "Background commands · 2 running", or "Background commands" when
/// none runs.
pub fn section_title(processes: &[ProcessNode]) -> String {
    match running(processes) {
        0 => words::BG_SECTION.to_string(),
        n => n_of(words::BG_SECTION_RUNNING, n),
    }
}

/// The section's rows at `now_ms`: its title row (open unless the user closed it), then a
/// row for each command in the order they started. None when the session has had none.
/// `agents_below`: the sub-agents' turns follow it, so its elbow is not the last.
pub fn rows(
    processes: &[ProcessNode],
    open: &Open,
    agents_below: bool,
    now_ms: u64,
) -> Vec<TreeRow> {
    if processes.is_empty() {
        return Vec::new();
    }
    let is_open = open.is_open(SECTION_KEY, true);
    let mut out = vec![TreeRow {
        key: SECTION_KEY.to_string(),
        kind: RowKind::Section,
        depth: 0,
        glyph: None,
        title: section_title(processes),
        doing: String::new(),
        meta: String::new(),
        open: Some(is_open),
        last: !agents_below,
        rails: Vec::new(),
        call: None,
        step: None,
        name: words::BG_SECTION.to_string(),
        proc: None,
    }];
    if !is_open {
        return out;
    }
    for (i, p) in processes.iter().enumerate() {
        let w = words(p, now_ms);
        out.push(TreeRow {
            key: key(&p.id),
            kind: RowKind::Process,
            depth: 1,
            glyph: Some(w.glyph),
            title: w.title,
            doing: w.state,
            meta: p.id.clone(),
            open: None,
            last: i + 1 == processes.len(),
            rails: Vec::new(),
            call: None,
            step: None,
            name: w.name,
            proc: Some(p.id.clone()),
        });
    }
    out
}

/// The status line's words while some run: "1 background command running"; `None` when
/// none does.
pub fn status_words(running: usize) -> Option<String> {
    match running {
        0 => None,
        1 => Some(words::BG_RUNNING_ONE.to_string()),
        n => Some(n_of(words::BG_RUNNING_MANY, n)),
    }
}

/// What closing the session (or quitting) asks while some run: "This session has 2
/// background commands running. Closing it stops them." Its buttons are
/// [`words::CLOSE_AND_STOP`] and [`words::CANCEL`]. `None`: close without asking.
pub fn close_words(running: usize) -> Option<String> {
    match running {
        0 => None,
        1 => Some(words::CLOSE_WITH_BG_ONE.to_string()),
        n => Some(n_of(words::CLOSE_WITH_BG_MANY, n)),
    }
}

/// The notice once they were stopped: "Stopped 2 background commands."
pub fn stopped_words(n: usize) -> Option<String> {
    match n {
        0 => None,
        1 => Some(words::STOPPED_BG_ONE.to_string()),
        n => Some(n_of(words::STOPPED_BG_MANY, n)),
    }
}

/// The `bash` call's result says the user moved it to the background.
pub fn moved(cell: &Cell) -> bool {
    cell.text.contains(MOVED_MARK)
}

/// The `bash` row's details once it started a background command: "started · b1", or
/// "background · b2" for a call the user moved there.
pub fn tag(id: &str, moved: bool) -> String {
    let template = if moved {
        PROC_MOVED
    } else {
        words::PROC_STARTED
    };
    words::fill(template, &[("id", id)])
}

/// The tag of a tool cell: `None` unless it started a background command.
pub fn cell_tag(cell: &Cell) -> Option<String> {
    let id = cell.process.as_deref()?;
    Some(tag(id, moved(cell)))
}

/// The start card's line: "Started in the background · b1" (with **Show output**).
pub fn card_words(id: &str) -> String {
    words::fill(words::STARTED_IN_BACKGROUND, &[("id", id)])
}

/// The cell is a `bash` call that runs in the foreground now: its card offers **Keep
/// running in the background** (`Op::BackgroundCall`).
pub fn can_background(cell: &Cell) -> bool {
    cell.kind == CellKind::Tool
        && cell.streaming
        && cell.call.is_some()
        && cell.process.is_none()
        && group::verb_and_argument(&cell.title).0 == "bash"
}

/// What the user can do with a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProcAction {
    /// `Op::StopProcess`, without asking (as "Stop this sub-agent").
    Stop,
    /// Its last lines (`session.process_output`, or its log read in process), with **Open
    /// log**.
    ShowOutput,
    /// The transcript at the `bash` call that started it.
    ShowInChat,
    CopyCommand,
    OpenLog,
    /// Every running one: offered on the section when two or more run.
    StopAll,
}

impl ProcAction {
    /// Its button's words.
    pub fn label(self) -> &'static str {
        match self {
            ProcAction::Stop => words::STOP,
            ProcAction::ShowOutput => words::SHOW_OUTPUT,
            ProcAction::ShowInChat => words::SHOW_IN_CHAT,
            ProcAction::CopyCommand => words::COPY_COMMAND,
            ProcAction::OpenLog => words::OPEN_LOG,
            ProcAction::StopAll => words::STOP_ALL,
        }
    }
}

/// The transcript cell of the `bash` call that started `node`, where it still is.
pub fn cell_of(state: &AppState, node: &ProcessNode) -> Option<usize> {
    state
        .cells
        .iter()
        .rposition(|c| c.kind == CellKind::Tool && c.call.as_deref() == Some(node.call.as_str()))
}

/// The detail of the selected command (the Agents tab's lower half, the terminal's
/// details).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcDetail {
    pub id: String,
    pub glyph: Glyph,
    /// Its label, or its command's first line.
    pub title: String,
    /// The whole command, as the model wrote it.
    pub command: String,
    /// (label, value): "Status", "running · 3:12 · 42 lines".
    pub facts: Vec<(String, String)>,
    /// Its log, for **Open log**.
    pub log: Option<String>,
    /// The `bash` cell that started it, for **Show in chat**.
    pub cell: Option<usize>,
    /// Its buttons in order (the first is the strong one).
    pub actions: Vec<ProcAction>,
}

/// The actions on `node`: **Stop** while it runs, **Show output**, **Show in chat** when its
/// call is in the transcript, **Copy command**, **Open log** when it has one.
pub fn actions(node: &ProcessNode, in_chat: bool) -> Vec<ProcAction> {
    let mut out = Vec::new();
    if node.running() {
        out.push(ProcAction::Stop);
    }
    out.push(ProcAction::ShowOutput);
    if in_chat {
        out.push(ProcAction::ShowInChat);
    }
    out.push(ProcAction::CopyCommand);
    if node.log.is_some() {
        out.push(ProcAction::OpenLog);
    }
    out
}

/// The section's own actions: **Stop all** when two or more run.
pub fn section_actions(processes: &[ProcessNode]) -> Vec<ProcAction> {
    if running(processes) >= 2 {
        vec![ProcAction::StopAll]
    } else {
        Vec::new()
    }
}

/// The detail of the command `id` at `now_ms`; `None` when the session has no such one.
pub fn detail(state: &AppState, id: &str, now_ms: u64) -> Option<ProcDetail> {
    let node = state.process(id)?;
    let w = words(node, now_ms);
    let cell = cell_of(state, node);
    let mut facts = vec![(words::FACT_STATUS.to_string(), w.state)];
    if node.running() || node.lines > 0 {
        facts.push((FACT_OUTPUT.to_string(), output_fact(node)));
    }
    Some(ProcDetail {
        id: node.id.clone(),
        glyph: w.glyph,
        title: w.title,
        command: node.command.trim().to_string(),
        facts,
        log: node.log.clone(),
        cell,
        actions: actions(node, cell.is_some()),
    })
}

/// The detail's "Output" fact. Not in `words.rs` yet.
pub const FACT_OUTPUT: &str = "Output";

/// "42 lines · 3.1 KB".
fn output_fact(node: &ProcessNode) -> String {
    format!("{} · {}", lines(node.lines), small_bytes(node.bytes))
}

/// A log's size: "812 B", "3.1 KB", "4.2 MB" (units of 1,000).
pub fn small_bytes(n: u64) -> String {
    match n {
        0..1_000 => format!("{n} B"),
        1_000..1_000_000 => format!("{:.1} KB", n as f64 / 1e3),
        _ => format!("{:.1} MB", n as f64 / 1e6),
    }
}

/// Some run: the Agents view's times move, and when the earliest clock next turns, in ms
/// from `now_ms` (at most 1000). `None`: nothing moves, so nothing is scheduled.
pub fn next_tick_ms(processes: &[ProcessNode], now_ms: u64) -> Option<u64> {
    processes
        .iter()
        .filter(|p| p.running())
        .map(|p| 1000 - now_ms.saturating_sub(p.started_ms) % 1000)
        .min()
}

/// The last `max` lines of `text`, and how many lines came before them.
pub fn tail(text: &str, max: usize) -> (String, usize) {
    let text = text.trim_end_matches('\n');
    if text.is_empty() {
        return (String::new(), 0);
    }
    let all: Vec<&str> = text.split('\n').collect();
    let cut = all.len().saturating_sub(max);
    (all[cut..].join("\n"), cut)
}

/// The most the views read of a log at once (as `session.process_output`).
pub const OUTPUT_MAX: u64 = 64 * 1024;

/// The end of a log as the views show it: at most `max` bytes, from a line's start unless
/// that would leave nothing, cleaned of escape sequences. For the in-process views (the
/// terminal and the egui app); the Mac asks `session.process_output`.
pub fn read_tail(path: &Path, max: u64) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let total = f.metadata()?.len();
    let start = total.saturating_sub(max);
    f.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::with_capacity((total - start) as usize);
    f.take(max).read_to_end(&mut buf)?;
    let mut text: &[u8] = &buf;
    if start > 0
        && let Some(nl) = text.iter().position(|&b| b == b'\n')
        && nl + 1 < text.len()
    {
        text = &text[nl + 1..];
    }
    let text = String::from_utf8_lossy(text);
    Ok(crate::state::clean(&text).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn glyph_name(g: Glyph) -> &'static str {
        match g {
            Glyph::Queued => "queued",
            Glyph::Running => "running",
            Glyph::Waiting => "waiting",
            Glyph::Done => "done",
            Glyph::Failed => "failed",
            Glyph::Stopped => "stopped",
            Glyph::Spinner => "spinner",
        }
    }

    fn action_name(a: ProcAction) -> &'static str {
        match a {
            ProcAction::Stop => "stop",
            ProcAction::ShowOutput => "show_output",
            ProcAction::ShowInChat => "show_in_chat",
            ProcAction::CopyCommand => "copy_command",
            ProcAction::OpenLog => "open_log",
            ProcAction::StopAll => "stop_all",
        }
    }

    fn kind_name(k: RowKind) -> &'static str {
        match k {
            RowKind::Section => "section",
            RowKind::Process => "process",
            RowKind::Turn => "turn",
            RowKind::Agent => "agent",
            RowKind::Step => "step",
            RowKind::Earlier => "earlier",
        }
    }

    fn nodes(v: &Value) -> Vec<ProcessNode> {
        serde_json::from_value(v.clone()).unwrap()
    }

    /// `processes`' outputs, from its inputs at `now`.
    fn outputs(p: &mut Value, now: u64) {
        for case in p["nodes"].as_array_mut().unwrap() {
            let n: ProcessNode = serde_json::from_value(case["node"].clone()).unwrap();
            let w = words(&n, now);
            case["words"] = json!({"glyph": glyph_name(w.glyph), "title": w.title,
                                   "command": w.command, "state": w.state, "name": w.name,
                                   "value": w.value});
        }
        for case in p["sections"].as_array_mut().unwrap() {
            let ps = nodes(&case["nodes"]);
            let mut open = Open::default();
            for (key, v) in case["open"].as_object().unwrap() {
                open.set(key.clone(), v.as_bool().unwrap());
            }
            let below = case["agents_below"].as_bool().unwrap();
            let rows: Vec<Value> = rows(&ps, &open, below, now)
                .into_iter()
                .map(|r| {
                    json!({"key": r.key, "kind": kind_name(r.kind), "depth": r.depth,
                           "glyph": r.glyph.map(glyph_name), "title": r.title, "doing": r.doing,
                           "meta": r.meta, "open": r.open, "last": r.last, "name": r.name,
                           "proc": r.proc})
                })
                .collect();
            case["rows"] = Value::Array(rows);
            case["actions"] = json!(
                section_actions(&ps)
                    .into_iter()
                    .map(action_name)
                    .collect::<Vec<_>>()
            );
        }
        for case in p["counts"].as_array_mut().unwrap() {
            let n = case["running"].as_u64().unwrap() as usize;
            case["status"] = json!(status_words(n));
            case["close"] = json!(close_words(n));
            case["stopped"] = json!(stopped_words(n));
        }
        for case in p["tags"].as_array_mut().unwrap() {
            let id = case["id"].as_str().unwrap().to_string();
            case["tag"] = json!(tag(&id, case["moved"].as_bool().unwrap()));
            case["card"] = json!(card_words(&id));
        }
    }

    fn fixture_path() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ui/agents.json")
    }

    /// `tests/fixtures/ui/agents.json`'s `processes`: the rows, the section, the counts and
    /// the tags. `LOW_BLESS=1` writes the outputs again (the inputs stay as written).
    #[test]
    fn processes_json() {
        let path = fixture_path();
        let text = std::fs::read_to_string(&path).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        let now = v["now_ms"].as_u64().unwrap();
        let want = v["processes"].clone();
        let mut got = want.clone();
        outputs(&mut got, now);
        if std::env::var_os("LOW_BLESS").is_some() {
            let mark = "\n \"processes\": ";
            let at = text.find(mark).expect("agents.json has processes") + mark.len();
            let mut out = Vec::new();
            let fmt = serde_json::ser::PrettyFormatter::with_indent(b" ");
            let mut ser = serde_json::Serializer::with_formatter(&mut out, fmt);
            serde::Serialize::serialize(&got, &mut ser).unwrap();
            let body = String::from_utf8(out).unwrap().replace('\n', "\n ");
            std::fs::write(&path, format!("{}{body}\n}}\n", &text[..at])).unwrap();
            return;
        }
        let mut wrong = Vec::new();
        for part in ["nodes", "sections", "counts", "tags"] {
            for (g, w) in got[part]
                .as_array()
                .unwrap()
                .iter()
                .zip(want[part].as_array().unwrap())
            {
                if g != w {
                    wrong.push(format!("{part} {}: got {g}", w["name"]));
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "agents.json's processes differ (LOW_BLESS=1 writes them):\n{}",
            wrong.join("\n")
        );
    }

    fn node(id: &str, state: ProcessState) -> ProcessNode {
        ProcessNode {
            id: id.into(),
            call: format!("toolu_{id}"),
            command: "npm run dev".into(),
            state,
            started_ms: 1_000_000,
            ..Default::default()
        }
    }

    #[test]
    fn the_states_say_the_plans_words() {
        let now = 1_000_000 + 192_000;
        let mut n = node("b1", ProcessState::Running);
        n.lines = 42;
        assert_eq!(state_words(&n, now), "running · 3:12 · 42 lines");
        n.lines = 1;
        assert_eq!(state_words(&n, now), "running · 3:12 · 1 line");
        let mut e = node("b1", ProcessState::Exited);
        e.exit = Some(0);
        e.ended_ms = Some(1_000_000 + 72_000);
        assert_eq!(state_words(&e, now), "exited 0 · 1:12");
        let mut f = node("b1", ProcessState::Failed);
        f.exit = Some(1);
        f.ended_ms = Some(1_000_000 + 7_400);
        assert_eq!(state_words(&f, now), "exit code 1 · 0:07");
        f.exit = None;
        assert_eq!(state_words(&f, now), "failed · 0:07");
        let mut s = node("b1", ProcessState::Stopped);
        assert_eq!(state_words(&s, now), "stopped");
        s.why = Some(ProcessStop::Closed);
        assert_eq!(state_words(&s, now), "stopped when the session closed");
    }

    #[test]
    fn a_label_puts_the_command_under_it() {
        let mut n = node("b1", ProcessState::Running);
        n.label = Some("Start the dev server".into());
        n.command = "cd web &&\nnpm run dev".into();
        let w = words(&n, 1_000_000);
        assert_eq!(w.title, "Start the dev server");
        assert_eq!(w.command.as_deref(), Some("cd web && …"));
        assert_eq!(w.value, "running, 0:00, 0 lines");
    }

    #[test]
    fn the_section_counts_what_runs_and_closes() {
        let ps = vec![
            node("b1", ProcessState::Running),
            node("b2", ProcessState::Exited),
            node("b3", ProcessState::Running),
        ];
        let mut open = Open::default();
        let r = rows(&ps, &open, false, 1_000_000);
        assert_eq!(r.len(), 4);
        assert_eq!(r[0].title, "Background commands · 2 running");
        assert!(r[0].last && r[3].last && !r[1].last);
        assert_eq!(r[2].key, "proc/b2");
        open.set(SECTION_KEY, false);
        assert_eq!(rows(&ps, &open, true, 1_000_000).len(), 1);
        assert!(rows(&[], &open, true, 0).is_empty());
        assert_eq!(section_actions(&ps), vec![ProcAction::StopAll]);
        assert!(section_actions(&ps[..2]).is_empty());
    }

    #[test]
    fn counts_and_dialogs() {
        assert_eq!(status_words(0), None);
        assert_eq!(status_words(1).unwrap(), "1 background command running");
        assert_eq!(status_words(3).unwrap(), "3 background commands running");
        assert_eq!(
            close_words(2).unwrap(),
            "This session has 2 background commands running. Closing it stops them."
        );
        assert_eq!(stopped_words(1).unwrap(), "Stopped 1 background command.");
        assert_eq!(tag("b1", false), "started · b1");
        assert_eq!(tag("b2", true), "background · b2");
        assert_eq!(card_words("b1"), "Started in the background · b1");
    }

    #[test]
    fn the_clock_turns_once_a_second_only_while_one_runs() {
        let ps = vec![node("b1", ProcessState::Exited)];
        assert_eq!(next_tick_ms(&ps, 1_000_500), None);
        let ps = vec![node("b1", ProcessState::Running)];
        assert_eq!(next_tick_ms(&ps, 1_000_300), Some(700));
        assert_eq!(next_tick_ms(&ps, 1_001_000), Some(1000));
    }

    #[test]
    fn tails_and_logs() {
        assert_eq!(tail("a\nb\nc\n", 2), ("b\nc".to_string(), 1));
        assert_eq!(tail("", 2), (String::new(), 0));
        let dir = std::env::temp_dir().join(format!("low-procs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("b1.txt");
        std::fs::write(&log, "first line\nsecond \u{1b}[32mgreen\u{1b}[0m\nthird\n").unwrap();
        assert_eq!(
            read_tail(&log, 1024).unwrap(),
            "first line\nsecond green\nthird\n"
        );
        // From a line's start when it reads only the end.
        assert_eq!(read_tail(&log, 10).unwrap(), "third\n");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_running_foreground_bash_call_can_move() {
        let mut c = crate::state::Cell::new(CellKind::Tool, "");
        c.title = "bash cargo build".into();
        c.call = Some("toolu_1".into());
        c.streaming = true;
        assert!(can_background(&c));
        c.process = Some("b1".into());
        assert!(!can_background(&c));
        assert_eq!(cell_tag(&c).unwrap(), "started · b1");
        c.text = "[moved to the background as b1 by the user]".into();
        assert_eq!(cell_tag(&c).unwrap(), "background · b1");
    }
}
