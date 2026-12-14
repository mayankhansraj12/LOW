//! The background commands on the Agents screen (plan-windows-shell 2.3): the section's
//! rows, a command's details and keys, and its output as a page over the screen. The rows
//! and words are `low_view::procs`' (the apps draw the same); this file lays them out in the
//! terminal.
//!
//! On a command's row `s` stops it, `o` shows its output, `c` shows its call in the chat,
//! `y` copies the command and `l` its log's path; `s` on the section stops them all when two
//! or more run. The output is read from the command's log when the page opens, and again
//! only when the command's counters changed: a quiet command draws nothing.

use crate::agents::{cut, glyph, lower_first, plain, short_path, sp, spread};
use crate::style::Palette;
use crossterm::event::{KeyCode, KeyEvent};
use low_types::ProcessNode;
use low_view::agents::TreeRow;
use low_view::procs::{self as view, ProcAction, ProcDetail};
use low_view::{AppState, words};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use unicode_width::UnicodeWidthStr;

/// What the last line says after `y`. Not in `words.rs` yet.
pub const COPIED_COMMAND: &str = "Copied the command.";
/// The detail's heading over the whole command. Not in `words.rs` yet.
pub const COMMAND: &str = "Command";
/// The output page of a command that printed nothing (yet). Not in `words.rs` yet.
pub const NO_OUTPUT: &str = "No output yet.";
/// The output page when its log could not be read. Not in `words.rs` yet.
pub const OUTPUT_UNREADABLE: &str = "Could not read the output: {reason}";

/// A command row's words: what goes after its title (the command under a label), and the
/// numbers at the right, never cut ("running · 3:12 · 42 lines · b1").
pub fn row_parts(row: &TreeRow, state: &AppState) -> (String, String) {
    let node = row.proc.as_deref().and_then(|id| state.process(id));
    let middle = node
        .and_then(|n| n.label.as_deref())
        .filter(|l| !l.trim().is_empty())
        .and_then(|_| node.map(|n| one_line(&n.command)))
        .unwrap_or_default();
    let right = match row.meta.is_empty() {
        true => row.doing.clone(),
        false => format!("{} · {}", row.doing, row.meta),
    };
    (middle, right)
}

fn one_line(command: &str) -> String {
    let command = command.trim();
    match command.split_once('\n') {
        Some((first, _)) => format!("{} …", first.trim_end()),
        None => command.to_string(),
    }
}

/// The section's summary when the session has no sub-agent: "1 background command
/// running", or nothing.
pub fn summary(state: &AppState) -> String {
    view::status_words(state.running_processes()).unwrap_or_default()
}

/// The detail of a command as lines `width` wide: beside the tree or as a page (`compact`
/// false), or in the rows under it (`compact`).
pub fn detail_lines(
    d: &ProcDetail,
    width: usize,
    compact: bool,
    pal: &Palette,
    ascii: bool,
) -> Vec<Line<'static>> {
    let mut out: Vec<Line<'static>> = Vec::new();
    let head_style = pal.strong().add_modifier(Modifier::BOLD);
    let (g, gs) = glyph(d.glyph, ascii, pal);
    let status = d
        .facts
        .iter()
        .find(|(l, _)| l == words::FACT_STATUS)
        .map(|(_, v)| v.clone());
    let facts: Vec<&(String, String)> = d
        .facts
        .iter()
        .filter(|(l, _)| l != words::FACT_STATUS)
        .collect();
    let first = vec![
        Span::raw(" "),
        Span::styled(format!("{g} "), gs),
        sp(d.title.clone(), head_style, ascii),
    ];
    let para = |out: &mut Vec<Line<'static>>, lead: &str, body: &str, st, max: usize| {
        let pad = " ".repeat(lead.width());
        let mut lines = crate::render::wrap(
            vec![sp(body.trim().to_string(), st, ascii)],
            width,
            vec![sp(lead.to_string(), pal.muted(), ascii)],
            vec![Span::raw(pad)],
        );
        if max > 0 && lines.len() > max {
            lines.truncate(max);
            if let Some(last) = lines.last_mut() {
                last.spans.push(sp(" …", pal.muted(), ascii));
            }
        }
        out.extend(lines);
    };
    // The command on its lines, each cut at the width.
    let command = |out: &mut Vec<Line<'static>>, max: usize| {
        let lines: Vec<&str> = d.command.lines().collect();
        for (i, l) in lines.iter().enumerate().take(max) {
            let mut text = cut(&plain(l, ascii), width.saturating_sub(4), ascii);
            if i + 1 == max && lines.len() > max {
                text += &plain(" …", ascii);
            }
            out.push(Line::from(vec![
                Span::raw("   "),
                Span::styled(text, pal.code()),
            ]));
        }
    };
    if compact {
        out.push(spread(
            first,
            status.map(|s| sp(s, pal.muted(), ascii)),
            width,
            2,
            ascii,
        ));
        command(&mut out, 2);
        if !facts.is_empty() {
            let joined: Vec<String> = facts
                .iter()
                .enumerate()
                .map(|(i, (l, v))| match i {
                    0 => format!("{l} {v}"),
                    _ => format!("{} {v}", lower_first(l)),
                })
                .collect();
            para(&mut out, "   ", &joined.join(" · "), pal.muted(), 0);
        }
        if let Some(log) = &d.log {
            para(&mut out, "   Log ", &short_path(log), pal.muted(), 0);
        }
        return out;
    }
    out.push(Line::from(first));
    if let Some(s) = status {
        para(&mut out, "   ", &s, pal.muted(), 0);
    }
    let bold = pal.text().add_modifier(Modifier::BOLD);
    let heading = |out: &mut Vec<Line<'static>>, h: &str| {
        out.push(Line::from(""));
        out.push(Line::from(vec![
            Span::raw(" "),
            sp(h.to_string(), bold, ascii),
        ]));
    };
    heading(&mut out, COMMAND);
    command(&mut out, 8);
    if !facts.is_empty() {
        out.push(Line::from(""));
        for (label, value) in facts {
            let lead = format!("   {label}");
            out.push(spread(
                vec![sp(lead, pal.muted(), ascii)],
                Some(sp(value.clone(), pal.text(), ascii)),
                width,
                1,
                ascii,
            ));
        }
    }
    if let Some(log) = &d.log {
        heading(&mut out, "Log");
        for l in crate::agents::path_lines(&short_path(log), width.saturating_sub(3).max(8)) {
            out.push(Line::from(vec![
                Span::raw("   "),
                sp(l, pal.muted(), ascii),
            ]));
        }
    }
    out
}

/// The keys of a command's row (`d`), or of the section (`d` is `None`, `stop_all` when two
/// or more run): (long, short) forms.
pub fn hints(
    d: Option<&ProcDetail>,
    stop_all: bool,
    alone: bool,
) -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    let Some(d) = d else {
        if stop_all {
            out.push(("s stop all", "s stop all"));
        }
        return out;
    };
    for a in &d.actions {
        match a {
            ProcAction::Stop => out.push(("s stop", "s stop")),
            ProcAction::ShowOutput => out.push(("o show output", "o output")),
            ProcAction::ShowInChat => out.push(("c show in chat", "c chat")),
            ProcAction::CopyCommand => out.push(("y copy the command", "y command")),
            ProcAction::OpenLog if !alone => out.push(("l copy the log's path", "l log path")),
            ProcAction::OpenLog | ProcAction::StopAll => {}
        }
    }
    out
}

/// A key on a command's row or on the section: what it does, if it is one of theirs.
pub enum Key {
    /// Stop these (`Op::StopProcess` each), and say this.
    Stop(Vec<String>, String),
    /// Open the output page of this command.
    Output(String),
    /// Copy this, and say that.
    Copy(String, &'static str),
    /// Show this call in the chat.
    Chat(String),
}

/// What `key` does on the row `row`; `None` when it is not a command's key there.
pub fn key(key: &KeyEvent, row: &TreeRow, state: &AppState) -> Option<Key> {
    let KeyCode::Char(c) = key.code else {
        return None;
    };
    if row.kind == low_view::agents::RowKind::Section {
        let running: Vec<String> = state
            .processes
            .iter()
            .filter(|p| p.running())
            .map(|p| p.id.clone())
            .collect();
        return match c {
            's' if running.len() >= 2 => {
                let said = view::stopped_words(running.len()).unwrap_or_default();
                Some(Key::Stop(running, said))
            }
            _ => None,
        };
    }
    let node = state.process(row.proc.as_deref()?)?;
    match c {
        's' if node.running() => {
            let said = words::fill(words::AGENT_STOPPED_SAID, &[("task", &row.title)]);
            Some(Key::Stop(vec![node.id.clone()], said))
        }
        'o' => Some(Key::Output(node.id.clone())),
        'y' => Some(Key::Copy(node.command.trim().to_string(), COPIED_COMMAND)),
        'l' => node
            .log
            .clone()
            .map(|log| Key::Copy(log, crate::agents::COPIED_LOG)),
        'c' => view::cell_of(state, node).map(|_| Key::Chat(node.call.clone())),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------
// The output page

/// A command's output as a page over the Agents screen (`o` on its row): its last lines,
/// read from its log, following the end unless scrolled.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Output {
    /// The command (`b1`).
    pub id: String,
    /// What was read, cleaned.
    text: String,
    /// Why it could not be read.
    error: Option<String>,
    /// The command's counters when it was read: read again once they change.
    read: Option<(u64, u64)>,
    /// Lines up from the end (0: following the end).
    back: usize,
    /// The window's rows and the text's lines, as last drawn.
    rows: usize,
    lines: usize,
}

impl Output {
    pub fn new(id: String) -> Self {
        Self {
            id,
            ..Default::default()
        }
    }

    /// Read the log again when the command printed since (or on the first draw).
    fn sync(&mut self, node: Option<&ProcessNode>) {
        let Some(n) = node else { return };
        let counters = (n.lines, n.bytes);
        if self.read == Some(counters) {
            return;
        }
        self.read = Some(counters);
        let read = match &n.log {
            None => Ok(String::new()),
            Some(log) => view::read_tail(std::path::Path::new(log), view::OUTPUT_MAX),
        };
        (self.text, self.error) = match read {
            Ok(t) => (t, None),
            Err(e) => (String::new(), Some(e.to_string())),
        };
    }

    /// Move the window by `by` lines (negative: toward older lines).
    pub fn scroll(&mut self, by: isize) {
        let end = self.lines.saturating_sub(self.rows);
        self.back = self.back.saturating_add_signed(-by).min(end);
    }

    /// A key on the page; `false`: it goes back to the tree.
    pub fn key(&mut self, key: &KeyEvent) -> bool {
        let page = self.rows.max(2) as isize - 1;
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Left => return false,
            KeyCode::Up | KeyCode::Char('k') => self.scroll(-1),
            KeyCode::Down | KeyCode::Char('j') => self.scroll(1),
            KeyCode::PageUp => self.scroll(-page),
            KeyCode::PageDown => self.scroll(page),
            KeyCode::Home => self.back = self.lines.saturating_sub(self.rows),
            KeyCode::End => self.back = 0,
            _ => {}
        }
        true
    }
}

/// The output page in `area`: "Agents › {title}" and its state at the right, the output's
/// last lines, and the last line (what a key just did, else the keys).
#[allow(clippy::too_many_arguments)]
pub fn draw_output(
    f: &mut Frame,
    area: Rect,
    page: &mut Output,
    state: &AppState,
    said: Option<&str>,
    pal: &Palette,
    ascii: bool,
    now_ms: u64,
) {
    f.render_widget(Block::new().style(pal.base()), area);
    let (w, h) = (area.width as usize, area.height);
    let node = state.process(&page.id);
    page.sync(node);
    let line_at = |f: &mut Frame, y: u16, line: Line<'static>| {
        f.render_widget(
            Paragraph::new(line),
            Rect::new(area.x, area.y + y, area.width, 1),
        );
    };
    // The head.
    let (title, right) = match node {
        Some(n) => {
            let pw = view::words(n, now_ms);
            let (g, gs) = glyph(pw.glyph, ascii, pal);
            let right = vec![
                Span::styled(g, gs),
                Span::raw(" "),
                sp(format!("{} · {}", pw.state, n.id), pal.muted(), ascii),
            ];
            (pw.title, right)
        }
        None => (page.id.clone(), Vec::new()),
    };
    let prefix = vec![
        Span::raw(" "),
        Span::styled(words::AGENTS, pal.accent().add_modifier(Modifier::BOLD)),
        sp(" › ", pal.muted(), ascii),
    ];
    let width_of = |s: &[Span]| s.iter().map(|s| s.content.width()).sum::<usize>();
    let right = if width_of(&prefix) + width_of(&right) + 2 + 8 <= w {
        right
    } else {
        Vec::new()
    };
    let room = w.saturating_sub(width_of(&prefix) + width_of(&right) + 2);
    let mut head = prefix;
    head.push(Span::styled(
        cut(&plain(&title, ascii), room, ascii),
        pal.strong().add_modifier(Modifier::BOLD),
    ));
    if !right.is_empty() {
        let used = width_of(&head);
        head.push(Span::raw(
            " ".repeat(w.saturating_sub(used + width_of(&right)).max(2)),
        ));
        head.extend(right);
    }
    line_at(f, 0, Line::from(head));
    line_at(f, 1, Line::from(sp("─".repeat(w), pal.border(), ascii)));
    line_at(
        f,
        h.saturating_sub(2),
        Line::from(sp("─".repeat(w), pal.border(), ascii)),
    );
    // The output.
    let rows = h.saturating_sub(4) as usize;
    let quiet = page.error.is_some() || page.text.trim().is_empty();
    let body: Vec<String> = match &page.error {
        Some(e) => vec![words::fill(OUTPUT_UNREADABLE, &[("reason", e)])],
        None if quiet => vec![NO_OUTPUT.to_string()],
        None => page
            .text
            .trim_end_matches('\n')
            .split('\n')
            .map(|l| l.replace('\t', "    "))
            .collect(),
    };
    page.rows = rows;
    page.lines = body.len();
    page.back = page.back.min(body.len().saturating_sub(rows));
    let end = body.len() - page.back;
    let start = end.saturating_sub(rows);
    let st = if quiet { pal.muted() } else { pal.text() };
    let shown: Vec<Line<'static>> = body[start..end]
        .iter()
        .map(|l| {
            Line::from(vec![
                Span::raw(" "),
                Span::styled(cut(&plain(l, ascii), w.saturating_sub(2), ascii), st),
            ])
        })
        .collect();
    f.render_widget(
        Paragraph::new(shown),
        Rect::new(area.x, area.y + 2, area.width, rows as u16),
    );
    // The last line.
    let last = match said {
        Some(s) => Line::from(Span::styled(
            cut(&plain(&format!(" {s}"), ascii), w, ascii),
            pal.text(),
        )),
        None => {
            let mut keys = vec![("↑↓ PgUp PgDn scroll", "↑↓ scroll")];
            if page.back > 0 {
                keys.push(("End latest", "End latest"));
            }
            if node.is_some_and(|n| n.log.is_some()) {
                keys.push(("l copy the log's path", "l log path"));
            }
            keys.push(("Esc back", "Esc back"));
            crate::agents::hints_line(&keys, w, false, pal, ascii)
        }
    };
    line_at(f, h - 1, last);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{Act, Agents};
    use crossterm::event::KeyModifiers;
    use low_types::{Op, ProcessState};
    use ratatui::{Terminal, backend::TestBackend};

    const NOW: u64 = 1_795_000_000_000;

    fn state(procs: Vec<ProcessNode>) -> AppState {
        let snap = low_types::Snapshot {
            processes: procs,
            agents_off: None,
            agents: Vec::new(),
            inputs: None,
            profile: None,
            vision: None,
            session: low_types::SessionInfo {
                id: low_types::SessionId("s".into()),
                cwd: "/work".into(),
                title: None,
                created: "now".into(),
            },
            items: Vec::new(),
            live: None,
            pending: Vec::new(),
            meter: Default::default(),
            todos: Vec::new(),
            changes: Vec::new(),
            pins: Vec::new(),
            queued: Vec::new(),
            mode: low_types::PermissionMode::Ask,
            model: low_types::ModelRef::new("anthropic", "claude-opus-5-5"),
            reasoning: None,
            reasoning_control: None,
            stats: Default::default(),
            server: None,
            busy: false,
            problem: None,
            place: None,
            auto_allowed: None,
            modes: Vec::new(),
            billing: None,
            price: None,
        };
        AppState::new(&snap, false)
    }

    fn node(id: &str, state: ProcessState) -> ProcessNode {
        ProcessNode {
            id: id.into(),
            call: format!("toolu_{id}"),
            command: "npm run dev".into(),
            state,
            started_ms: NOW - 2_300,
            ..Default::default()
        }
    }

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    fn draw(screen: &mut Agents, st: &AppState, now: u64) {
        let pal = Palette::new(low_view::theme::low_dark());
        let mut term = Terminal::new(TestBackend::new(100, 24)).unwrap();
        term.draw(|f| crate::agents::draw(f, f.area(), screen, st, &pal, false, now))
            .unwrap();
    }

    #[test]
    fn s_stops_a_command_and_on_the_section_all_of_them() {
        let st = state(vec![
            node("b1", ProcessState::Running),
            node("b2", ProcessState::Running),
            node("b3", ProcessState::Exited),
        ]);
        let mut a = Agents::default();
        // The first command is chosen when there is no sub-agent.
        assert_eq!(a.key(&key('s'), &st, NOW), Act::Stay);
        assert_eq!(a.take_ops(), vec![Op::StopProcess { id: "b1".into() }]);
        assert_eq!(a.said.as_deref(), Some("Stopped npm run dev."));
        assert!(a.take_ops().is_empty(), "taken once");
        // An ended one has nothing to stop.
        a.selected = Some("proc/b3".into());
        a.key(&key('s'), &st, NOW);
        assert!(a.take_ops().is_empty());
        // The section: all that run.
        a.selected = Some("procs".into());
        a.key(&key('s'), &st, NOW);
        assert_eq!(
            a.take_ops(),
            vec![
                Op::StopProcess { id: "b1".into() },
                Op::StopProcess { id: "b2".into() }
            ]
        );
        assert_eq!(a.said.as_deref(), Some("Stopped 2 background commands."));
        // `o` opens the output page; Esc closes it.
        a.selected = Some("proc/b3".into());
        a.key(&key('o'), &st, NOW);
        assert_eq!(a.output.as_ref().map(|o| o.id.as_str()), Some("b3"));
        a.key(&KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), &st, NOW);
        assert!(a.output.is_none());
    }

    #[test]
    fn the_clock_ticks_once_a_second_only_while_one_runs_on_the_screen() {
        let mut a = Agents::default();
        let quiet = state(vec![node("b1", ProcessState::Exited)]);
        draw(&mut a, &quiet, NOW);
        assert!(
            !a.ticking() && !a.due(NOW + 60_000),
            "nothing runs: no tick"
        );
        let busy = state(vec![node("b1", ProcessState::Running)]);
        draw(&mut a, &busy, NOW);
        // Started 2.3 s ago: its clock turns in 0.7 s.
        assert!(a.ticking());
        assert!(!a.due(NOW + 699));
        assert!(a.due(NOW + 700));
        // The section closed: its times are not on the screen.
        a.open.set(low_view::procs::SECTION_KEY, false);
        draw(&mut a, &busy, NOW);
        assert!(!a.ticking());
    }
}
