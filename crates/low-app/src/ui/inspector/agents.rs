//! The Agents tab (ui-spec.md 6.1.6; plan-parallel-agents 4.3, 4.9): who is doing what,
//! now and before, as a tree drawn like a diagram.
//!
//! ```text
//! | @ Fix flaky parser test          2 working · 1 waiting · 1 queued |  the head: the root
//! | v Turn 6                                                    0:42 |
//! | |-@ Find where tokens are made                             0:42 > |  trunk and elbows
//! | |   grep Token:: src · 18.2K tok                                  |
//! | |-<> Check the lexer tests                                 0:40 v |  selected: the rail
//! | |  |  v glob  tests/**/*.rs                          6 files     |  its steps on a rail
//! | '-o Summarise the open issues                                     |
//! |-----------------------------------------------------------------|
//! | <> Check the lexer tests                                          |  the detail
//! | [Needs approval · bash cargo test lexer        Review in chat]    |
//! | Task …  So far …                                                  |
//! |-----------------------------------------------------------------|
//! | [Stop this sub-agent]   Open transcript  Show in chat  Open log |  the foot
//! ```
//!
//! Rows and words are `low_view::agents::tree` and `detail`'s; this module draws them and
//! keeps what the user chose (the selection, what is open). The tree is one Tab stop: the
//! arrows move and open, Enter or Space opens and closes, and T, S, C and L open the
//! selected sub-agent's transcript in the sub-agent sheet (6.18), stop it, show it in the
//! chat and open its log; a double-click on its row opens its transcript too, as "Open
//! transcript" in the foot does. Nothing here asks for a frame: the
//! glyphs are still pictures and the times move when the status line's tick draws anyway
//! (4.11).
//!
//! A session's background commands come first, in the "Background commands" section
//! (plan-windows-shell 2.3, [`super::procs`]): S stops the selected one (all of them on
//! the section, when two or more run), O shows its output, C shows its call in the chat,
//! Y copies the command and L opens its log; a double-click on its row shows its output.
//! While one runs, its time moves once a second, and only while this tab is drawn.

use super::procs::{self as procs_ui, ProcsUi};
use super::{InspectorAction, InspectorInput, text};
use crate::ui::a11y::{self, names};
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::motion::{self, Motion};
use crate::ui::theme::{self, Fit, Look, Type, look};
use crate::ui::widgets::{
    Button, EmptyState, Menu, MenuEntry, MenuItem, Skeleton, focus_ring_inside, painter, scroll,
    tooltip, trailing,
};
use egui::os::OperatingSystem;
use egui::{
    Align, Color32, EventFilter, Id, Key, Layout, Modifiers, Rect, Role, Sense, Stroke, Ui,
    UiBuilder, WidgetInfo, pos2, vec2,
};
use low_types::Op;
use low_view::AppState;
use low_view::agents::{self as model, Detail, Open, RowKind, Trace, TreeRow};
use low_view::app::{InspectorTab as ModelTab, SettingsSection, UiAction};
use low_view::procs;
use low_view::tokens::Density;
use low_view::words;
use std::collections::{HashMap, HashSet};

/// Why a session is not offered sub-agents (4.9): its tab says so in place of the empty
/// state. The shell decides it from `[agents]` and the session's model.
pub use low_types::AgentsOff;

/// What the Agents tab keeps between frames for one session.
#[derive(Debug, Default)]
pub struct AgentsUi {
    /// The selected row's key (`agent/<call>`, `step/<call>/<id>`, `turn/6`).
    selected: Option<String>,
    /// What the user opened or closed.
    open: Open,
    /// The user asked for the tab in this session (the chord, the palette, `/agents`).
    asked: bool,
    /// The pass the window's tab was last followed in, and the tab it showed then.
    seen: Option<(u64, Option<ModelTab>)>,
    /// Texts shown whole after "Show all", by `task/<call>` or `report/<call>`.
    shown_all: HashSet<String>,
    /// When each finished sub-agent's log was asked for (egui seconds): its skeleton row
    /// shows from 150 ms after.
    reading: HashMap<String, f64>,
    /// The selection moved by a key: the tree scrolls to it.
    reveal: bool,
    /// Not offered, and why; `None`: offered, or not known.
    pub off: Option<AgentsOff>,
    /// The background commands' detail: the output shown.
    pub procs: ProcsUi,
}

impl AgentsUi {
    /// The session has the Agents tab: it has had a sub-agent or a background command, or
    /// the user asked for it.
    pub fn has_tab(&self, state: &AppState) -> bool {
        self.asked || model::has_rows(state)
    }

    /// Select the background command `id` and show its output (its start card's "Show
    /// output"; `procs_ui`'s asks).
    pub fn show_process(&mut self, id: &str) {
        self.asked = true;
        self.selected = Some(procs::key(id));
        self.open.set(procs::SECTION_KEY, true);
        self.procs.show_output(id);
        self.reveal = true;
    }

    /// The user asked for the tab (it stays for the session).
    pub fn ask(&mut self) {
        self.asked = true;
    }

    /// The window's tab for this session in pass `pass` (see
    /// [`super::InspectorUi::follow_tab`]): coming to Agents from another tab, or from a
    /// closed pane, while the session is on screen is the user asking for it. A session
    /// that comes on screen with Agents already showing is the window remembering it.
    pub fn follow_tab(&mut self, pass: u64, shown: Option<ModelTab>) {
        if let Some((at, before)) = self.seen
            && at + 1 >= pass
            && before != Some(ModelTab::Agents)
            && shown == Some(ModelTab::Agents)
        {
            self.asked = true;
        }
        self.seen = Some((pass, shown));
    }

    /// The selected row's key.
    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// Select a row and open what holds it: a sub-agent's turn, and the sub-agent itself
    /// (or a step's).
    pub fn select(&mut self, agents: &model::AgentTree, key: &str) {
        self.selected = Some(key.to_string());
        if let Some(e) = call_of(key).and_then(|c| agents.get(c)) {
            self.open.set(format!("turn/{}", e.node.turn), true);
            self.open.set(format!("agent/{}", e.node.call), true);
        }
        self.reveal = true;
    }

    /// Open or close a row.
    pub fn set_open(&mut self, key: &str, open: bool) {
        self.open.set(key, open);
    }
}

/// The sub-agent's call a row's key names, if any.
fn call_of(key: &str) -> Option<&str> {
    if let Some(c) = key.strip_prefix("agent/") {
        return Some(c);
    }
    if let Some(c) = key.strip_prefix("earlier/") {
        return Some(c);
    }
    key.strip_prefix("step/")
        .and_then(|rest| rest.split_once('/'))
        .map(|(c, _)| c)
}

/// The tree's own focus, its one Tab stop.
pub fn tree_id() -> Id {
    Id::unique("low-agents-tree")
}

// ---------------------------------------------------------------------------------------
// Geometry (4.3, 4.10)

/// The panel's head and foot (as the Plan tab's).
const HEAD_H: f32 = 40.0;
const FOOT_H: f32 = 44.0;
/// The tree's padding: 4 at the sides and above, 8 below.
const TREE_PAD: f32 = 4.0;
const TREE_PAD_BOTTOM: f32 = 8.0;
/// The trunk's distance from a row's left edge, and a sub-agent's elbow.
const TRUNK: f32 = 16.0;
const ELBOW: f32 = 8.0;
/// The glyph column.
const GLYPH_COL: f32 = 16.0;
/// A fact row.
const FACT_H: f32 = 22.0;

/// Where a level's glyph column starts: a sub-agent's at 28, a step's 20 further in.
fn glyph_x(depth: u8, indent: f32) -> f32 {
    TRUNK + 12.0 + indent * f32::from(depth.saturating_sub(1))
}

/// A step row's height: the transcript's trace row, 22 [20].
fn step_h(look: &Look) -> f32 {
    match look.density {
        Density::Comfortable => 22.0,
        Density::Compact => 20.0,
    }
}

/// One line of the tree: a row of `agents::tree`, or the skeleton of a sub-agent whose
/// steps are being read.
enum Line {
    Row(TreeRow),
    Reading { call: String, rails: Vec<bool> },
}

impl Line {
    fn height(&self, look: &Look) -> f32 {
        match self {
            Line::Row(r) => match r.kind {
                RowKind::Turn | RowKind::Section => look.size.row,
                RowKind::Agent | RowKind::Process => look.size.agent_row,
                RowKind::Step | RowKind::Earlier => step_h(look),
            },
            Line::Reading { .. } => step_h(look),
        }
    }
}

/// The tree's lines: its rows, and a skeleton under each open sub-agent whose log is being
/// read.
fn lines(state: &AppState, rows: Vec<TreeRow>) -> Vec<Line> {
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let reading = (r.kind == RowKind::Agent && r.open == Some(true))
            .then(|| r.call.as_deref().and_then(|c| state.agents.get(c)))
            .flatten()
            .filter(|e| e.steps.is_empty() && matches!(e.trace, Trace::Asked | Trace::NotAsked))
            .map(|e| (e.node.call.clone(), !r.last));
        out.push(Line::Row(r));
        if let Some((call, on)) = reading {
            out.push(Line::Reading {
                call,
                rails: vec![on],
            });
        }
    }
    out
}

// ---------------------------------------------------------------------------------------
// The tab

/// The Agents tab: the head, the tree and, while a row is selected, its detail and the
/// foot; the empty states when the session has no sub-agent.
pub(super) fn show(
    ui: &mut Ui,
    input: &InspectorInput<'_>,
    st: &mut AgentsUi,
    out: &mut Vec<InspectorAction>,
) {
    let state = input.state;
    let now = input.now_ms;
    // A start card's "Show output" for one of this session's commands.
    let mine = |call: &str| state.processes.iter().any(|p| p.call == call);
    let asked =
        crate::ui::session::tool::take_asks(ui.ctx(), crate::ui::session::tool::OUTPUT_ASKS, mine);
    for call in asked {
        if let Some(p) = state.processes.iter().rfind(|p| p.call == call) {
            st.show_process(&p.id);
        }
    }
    if !model::has_rows(state) {
        st.selected = None;
        empty(ui, st.off, out);
        return;
    }
    // A command that runs: its time moves once a second, while this tab is drawn only.
    if let Some(ms) = procs::next_tick_ms(&state.processes, now) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(ms));
    }
    let all = |open: &Open| model::all_rows(&state.processes, &state.agents, open, now);
    // The keys first: they move the selection and open rows before anything is drawn.
    let rows = all(&st.open);
    if keys(ui, state, st, &rows, out) {
        ui.ctx().request_repaint();
    }
    let rows = all(&st.open);
    // A finished sub-agent opened or selected: its steps come from its log.
    for r in &rows {
        let wanted = r.kind == RowKind::Agent
            && (r.open == Some(true) || st.selected.as_deref() == Some(r.key.as_str()));
        if wanted && let Some(call) = r.call.as_deref() {
            ask_steps(ui, state, st, call, out);
        }
    }
    let detail = st
        .selected
        .as_deref()
        .and_then(|k| model::detail(state, k, now));
    let proc_detail = st
        .selected
        .as_deref()
        .and_then(procs::id_of)
        .and_then(|id| procs::detail(state, id, now));
    // The section selected while two or more run: its foot with "Stop all".
    let section_foot = st.selected.as_deref() == Some(procs::SECTION_KEY)
        && !procs::section_actions(&state.processes).is_empty();
    let lower = detail.is_some() || proc_detail.is_some();
    let lines = lines(state, rows);
    let look = look(ui);
    let full = ui.available_rect_before_wrap();
    ui.allocate_rect(full, Sense::hover());
    let foot_h = if lower || section_foot { FOOT_H } else { 0.0 };
    let head_r = Rect::from_min_size(full.min, vec2(full.width(), HEAD_H));
    let body = Rect::from_min_max(
        pos2(full.left(), head_r.bottom()),
        pos2(full.right(), (full.bottom() - foot_h).max(head_r.bottom())),
    );
    let natural = TREE_PAD + lines.iter().map(|l| l.height(&look)).sum::<f32>() + TREE_PAD_BOTTOM;
    let tree_h = if lower {
        natural.min(body.height() / 2.0)
    } else {
        body.height()
    };
    let tree_r = Rect::from_min_size(body.min, vec2(body.width(), tree_h));
    let mut head_ui = ui.new_child(UiBuilder::new().max_rect(head_r).id_salt("agents-head"));
    head(&mut head_ui, state);
    let mut tree_ui = ui.new_child(UiBuilder::new().max_rect(tree_r).id_salt("agents-tree"));
    scroll::show(
        &mut tree_ui,
        scroll::vertical("inspector-agents-tree"),
        |ui| tree(ui, input, st, &lines, natural),
    );
    if let (Some(d), Some(key)) = (detail, st.selected.clone()) {
        let group_r = Rect::from_min_max(pos2(full.left(), tree_r.bottom()), full.max);
        let name = match key.strip_prefix("agent/") {
            Some(_) => names::fill(names::SUB_AGENT, &[("task", &d.title)]),
            None => d.title.clone(),
        };
        let mut g = ui.new_child(
            UiBuilder::new()
                .max_rect(group_r)
                .id_salt("agents-detail")
                .accessibility_role(Role::Group)
                .accessibility_label(name),
        );
        detail_part(&mut g, input, st, &key, &d, foot_h, out);
    }
    if let Some(d) = proc_detail {
        let group_r = Rect::from_min_max(pos2(full.left(), tree_r.bottom()), full.max);
        let mut g = ui.new_child(
            UiBuilder::new()
                .max_rect(group_r)
                .id_salt("procs-detail")
                .accessibility_role(Role::Group)
                .accessibility_label(d.title.clone()),
        );
        procs_ui::detail_part(&mut g, state, &mut st.procs, &d, foot_h, out);
    } else if section_foot {
        let foot_r = Rect::from_min_max(pos2(full.left(), full.bottom() - foot_h), full.max);
        let mut g = ui.new_child(
            UiBuilder::new()
                .max_rect(foot_r)
                .id_salt("procs-section")
                .accessibility_role(Role::Group)
                .accessibility_label(words::BG_SECTION),
        );
        procs_ui::section_foot(&mut g, state, out);
    }
}

/// Ask for a finished sub-agent's steps once: they are not in memory (it ran before this
/// window saw it, or in an earlier run).
fn ask_steps(
    ui: &Ui,
    state: &AppState,
    st: &mut AgentsUi,
    call: &str,
    out: &mut Vec<InspectorAction>,
) {
    let Some(e) = state.agents.get(call) else {
        return;
    };
    if e.trace != Trace::NotAsked || e.node.status.is_live() || st.reading.contains_key(call) {
        return;
    }
    st.reading.insert(call.to_string(), ui.input(|i| i.time));
    out.push(InspectorAction::ReadAgent {
        call: call.to_string(),
        log: e.node.log.clone(),
    });
}

/// The empty states (4.9): none yet, or not offered and why.
fn empty(ui: &mut Ui, off: Option<AgentsOff>, out: &mut Vec<InspectorAction>) {
    let (title, body) = low_view::agents::empty_words(off);
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width().min(360.0);
    let text_h = |s: &str, ty| look.layout(ui.ctx(), s, ty, c.text, Fit::Wrap(w)).size().y;
    let mut h = t.size.fixed.icon_lg + t.space.sp8 + text_h(title, Type::Subheading);
    h += t.space.sp4 + text_h(body, Type::Ui);
    if off.is_some() {
        h += t.space.sp12 + look.size.control;
    }
    ui.add_space(((ui.available_height() - h) / 2.0).max(t.space.sp16));
    let mut settings = false;
    let mut e = EmptyState::new(title).icon(Icon::Agents).text(body);
    if off.is_some() {
        e = e.secondary(words::AGENTS_OPEN_SETTINGS, &mut settings);
    }
    ui.add(e);
    if settings {
        out.push(InspectorAction::Ui(UiAction::OpenSettings(
            SettingsSection::Advanced,
        )));
    }
}

/// The head's summary: live "2 working · 1 waiting · 1 queued"; after, "5 sub-agents in
/// 2 turns".
pub fn summary(state: &AppState) -> String {
    // Background commands alone: how many run ("1 background command running").
    if state.agents.is_empty() {
        return procs::status_words(state.running_processes())
            .unwrap_or_else(|| procs::section_title(&state.processes));
    }
    let c = state.agents.counts(state.turn());
    if state.busy && c.live() > 0 {
        let fill = |t: &str, n: u32| words::fill(t, &[("n", &n.to_string())]);
        return [
            (words::AGENTS_WORKING_N, c.working + c.retrying),
            (words::AGENTS_CHIP_WAITING, c.waiting),
            (words::AGENTS_QUEUED, c.queued),
        ]
        .into_iter()
        .filter(|(_, n)| *n > 0)
        .map(|(t, n)| fill(t, n))
        .collect::<Vec<_>>()
        .join(" · ");
    }
    let n = state.agents.len();
    let mut turns: Vec<u32> = state.agents.iter().map(|e| e.node.turn).collect();
    turns.sort_unstable();
    turns.dedup();
    let (n_s, m_s) = (n.to_string(), turns.len().to_string());
    match (n, turns.len()) {
        (1, _) => words::AGENT_IN_ONE_TURN.to_string(),
        (_, 1) => words::fill(words::AGENTS_IN_ONE_TURN, &[("n", &n_s)]),
        _ => words::fill(words::AGENTS_IN_TURNS, &[("n", &n_s), ("m", &m_s)]),
    }
}

/// The head (40 high): the root's glyph, the session's title, and the summary at the right.
fn head(ui: &mut Ui, state: &AppState) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let r = ui.max_rect();
    let p = painter(ui);
    p.hline(
        r.x_range(),
        r.bottom() - t.stroke.hairline / 2.0,
        Stroke::new(t.stroke.hairline, c.border_subtle),
    );
    let size = t.size.fixed.status_glyph;
    let gx = r.left() + t.space.sp12 + size / 2.0;
    let cy = r.center().y;
    if state.busy {
        icons::paint(&p, Glyph::RingDot, pos2(gx, cy), size, c.accent);
    } else {
        p.circle_stroke(pos2(gx, cy), 4.25, Stroke::new(1.5, c.text_muted));
    }
    let said = summary(state);
    let s = look.layout(ui.ctx(), &said, Type::Small, c.text_muted, Fit::Extend);
    let sx = r.right() - t.space.sp12 - s.size().x;
    p.galley(pos2(sx, cy - s.size().y / 2.0), s, c.text_muted);
    let title = state.session.title.clone().unwrap_or_else(|| {
        // A session not titled yet: its folder's name, as the sidebar says it.
        std::path::Path::new(&state.session.cwd)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    let tx = gx + size / 2.0 + t.space.sp8;
    let room = (sx - t.space.sp8 - tx).max(20.0);
    let g = look.layout(
        ui.ctx(),
        &title,
        Type::UiStrong,
        c.text_strong,
        Fit::Truncate(room),
    );
    let cut = g.elided;
    let rect = Rect::from_min_size(pos2(tx, cy - g.size().y / 2.0), g.size());
    p.galley(rect.min, g, c.text_strong);
    let resp = ui.interact(rect, ui.scope_id().with("agents-title"), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &title));
    ui.ctx()
        .accesskit_node_builder(resp.id, |n| n.set_value(said.clone()));
    if cut {
        tooltip::show(&resp, &title, None);
    }
}

// ---------------------------------------------------------------------------------------
// The tree

/// The keys of the focused tree: ↑ ↓ move, → opens or goes to the first child, ← closes or
/// goes to the parent, Home and End, Enter or Space opens and closes; S, C and L act on the
/// selected sub-agent. `true` when something changed.
fn keys(
    ui: &mut Ui,
    state: &AppState,
    st: &mut AgentsUi,
    rows: &[TreeRow],
    out: &mut Vec<InspectorAction>,
) -> bool {
    let id = tree_id();
    if !ui.memory(|m| m.has_focus(id)) || rows.is_empty() {
        return false;
    }
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        )
    });
    let none = Modifiers::NONE;
    let (up, down, left, right, home, end, enter, space, s, c, l) = ui.input_mut(|i| {
        (
            i.consume_key(none, Key::ArrowUp),
            i.consume_key(none, Key::ArrowDown),
            i.consume_key(none, Key::ArrowLeft),
            i.consume_key(none, Key::ArrowRight),
            i.consume_key(none, Key::Home),
            i.consume_key(none, Key::End),
            i.consume_key(none, Key::Enter),
            i.consume_key(none, Key::Space),
            i.consume_key(none, Key::S),
            i.consume_key(none, Key::C),
            i.consume_key(none, Key::L),
        )
    });
    // A background command's own letters: O its output, Y its command.
    let (o, y) = ui.input_mut(|i| (i.consume_key(none, Key::O), i.consume_key(none, Key::Y)));
    // T opens the selected sub-agent's transcript (keymap::local, 6.18).
    let t = crate::ui::session::agent_sheet::take_local(
        ui.ctx(),
        low_view::keymap::local::AGENT_TRANSCRIPT,
    );
    let at = st
        .selected
        .as_deref()
        .and_then(|k| rows.iter().position(|r| r.key == k));
    let last = rows.len() - 1;
    let mut to = None;
    let mut changed = false;
    if up {
        to = Some(at.map_or(last, |i| i.saturating_sub(1)));
    }
    if down {
        to = Some(at.map_or(0, |i| (i + 1).min(last)));
    }
    if home {
        to = Some(0);
    }
    if end {
        to = Some(last);
    }
    if let Some(i) = at {
        let r = &rows[i];
        if right {
            match r.open {
                Some(false) => {
                    st.open.set(r.key.clone(), true);
                    changed = true;
                }
                Some(true) => to = Some((i + 1).min(last)),
                None => {}
            }
        }
        if left {
            if r.open == Some(true) {
                st.open.set(r.key.clone(), false);
                changed = true;
            } else if let Some(p) = rows[..i].iter().rposition(|p| p.depth < r.depth) {
                to = Some(p);
            }
        }
        if enter || space {
            match (r.kind, r.open) {
                (_, Some(o)) => {
                    st.open.set(r.key.clone(), !o);
                    changed = true;
                }
                (RowKind::Earlier, None) => {
                    st.open.set(r.key.clone(), true);
                    changed = true;
                }
                _ => {}
            }
        }
    }
    if let Some(i) = to
        && Some(i) != at
    {
        st.selected = Some(rows[i].key.clone());
        st.reveal = true;
        changed = true;
    }
    // The letters act on the selected sub-agent (Review's letters act only in Review).
    let selected = st.selected.clone();
    if let Some(key) = selected.as_deref()
        && let Some(e) = call_of(key).and_then(|call| state.agents.get(call))
    {
        if s && e.node.status.is_live() {
            stop(ui, &e.node.call, out);
        }
        if c && let Some(cell) = cell_of(state, &e.node.call) {
            out.push(InspectorAction::ShowInChat(cell));
        }
        if l && let Some(log) = e.node.log.clone().filter(|_| e.trace != Trace::Missing) {
            out.push(InspectorAction::OpenLog(log));
        }
        if t && key.starts_with("agent/") {
            open_transcript(ui, state, &e.node.call);
        }
        changed |= s || c || l || t;
    }
    // The letters on a background command, and S on the section.
    if selected.as_deref() == Some(procs::SECTION_KEY) && s {
        procs_ui::stop_all(ui, state, out);
        changed = true;
    }
    if let Some(d) = selected
        .as_deref()
        .and_then(procs::id_of)
        .and_then(|id| procs::detail(state, id, 0))
    {
        use procs::ProcAction as A;
        for (pressed, a) in [
            (s, A::Stop),
            (o, A::ShowOutput),
            (c, A::ShowInChat),
            (y, A::CopyCommand),
            (l, A::OpenLog),
        ] {
            if pressed && d.actions.contains(&a) {
                procs_ui::act(ui, &mut st.procs, &d, a, state, out);
                changed = true;
            }
        }
    }
    changed
}

/// "Open transcript" (its button, `T`, a double-click on its row): the sub-agent sheet on
/// it (6.18), which the session's view draws.
fn open_transcript(ui: &Ui, state: &AppState, call: &str) {
    crate::ui::session::agent_sheet::ask_open(ui.ctx(), &state.session.id, call);
}

/// "Stop this sub-agent": the op, and "Stopped" said (4.12). No confirmation: the turn
/// goes on.
fn stop(ui: &Ui, call: &str, out: &mut Vec<InspectorAction>) {
    out.push(InspectorAction::Op(Op::StopAgent {
        call: call.to_string(),
    }));
    a11y::announce(ui.ctx(), "Stopped", a11y::Urgency::AtOnce);
}

/// The transcript cell of a sub-agent's `task` call.
fn cell_of(state: &AppState, call: &str) -> Option<usize> {
    state.agents.get(call).and_then(|e| e.cell).or_else(|| {
        state
            .cells
            .iter()
            .rposition(|c| c.call.as_deref() == Some(call))
    })
}

/// A glyph of the tree as a mark and its ink (4.3).
pub(super) fn mark(g: model::Glyph, c: &theme::Colors32) -> (Glyph, Color32) {
    match g {
        model::Glyph::Queued => (Glyph::Clock, c.text_muted),
        model::Glyph::Running => (Glyph::RingDot, c.accent),
        model::Glyph::Waiting => (Glyph::DiamondFilled, c.warning),
        model::Glyph::Done => (Glyph::Check, c.success_quiet),
        model::Glyph::Failed => (Glyph::Cross, c.error_quiet),
        model::Glyph::Stopped => (Glyph::Dash, c.text_muted),
        model::Glyph::Spinner => (Glyph::Spinner, c.accent),
    }
}

/// The rows, one under the other, inside the tree's one focusable element (the list
/// "Sub-agents"): a step's row is a child of its sub-agent's row for assistive technology.
fn tree(ui: &mut Ui, input: &InspectorInput<'_>, st: &mut AgentsUi, lines: &[Line], natural: f32) {
    let state = input.state;
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let h = natural.max(ui.available_height());
    let (area, list) = {
        let (_, r) = ui.allocate_space(vec2(w, h));
        let r = Rect::from_min_size(r.min, vec2(w, h));
        (
            r,
            ui.interact(r, tree_id(), Sense::focusable_noninteractive()),
        )
    };
    list.widget_info(|| WidgetInfo::labeled(Role::Tree, true, names::SUB_AGENTS));
    let focused = list.has_focus();
    let ring = focused && theme::focus_visible(ui.ctx());
    let mut rows_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(area)
            .id_salt("agents-rows")
            .accessibility_parent(list.id),
    );
    let indent = t.layout.agents_indent;
    let line_stroke = Stroke::new(t.stroke.hairline, c.border_subtle);
    let mut y = area.top() + TREE_PAD;
    let x0 = area.left() + TREE_PAD;
    let rw = (w - 2.0 * TREE_PAD).max(40.0);
    // The row each step's row hangs under, for assistive technology.
    let mut parent: Option<Id> = None;
    for line in lines {
        let lh = line.height(&look);
        let rect = Rect::from_min_size(pos2(x0, y), vec2(rw, lh));
        y += lh;
        let row = match line {
            Line::Reading { call, rails } => {
                reading_row(&mut rows_ui, st, call, rails, rect, indent, line_stroke);
                continue;
            }
            Line::Row(r) => r,
        };
        let mut child;
        let host: &mut Ui = match (row.kind, parent) {
            (RowKind::Step | RowKind::Earlier, Some(p)) => {
                child = rows_ui.new_child(
                    UiBuilder::new()
                        .max_rect(rect)
                        .id_salt(("agents-step", row.key.as_str()))
                        .accessibility_parent(p),
                );
                &mut child
            }
            _ => &mut rows_ui,
        };
        let resp = host.interact(rect, list.id.with(("row", row.key.as_str())), Sense::CLICK);
        if row.kind == RowKind::Agent {
            parent = Some(resp.id);
        } else if matches!(
            row.kind,
            RowKind::Turn | RowKind::Section | RowKind::Process
        ) {
            parent = None;
        }
        let selected = st.selected.as_deref() == Some(row.key.as_str());
        if selected && st.reveal {
            ui.scroll_to_rect(rect, None);
            st.reveal = false;
        }
        paint_row(
            host,
            (row, row.proc.as_deref().and_then(|id| state.process(id))),
            rect,
            &resp,
            (selected, selected && ring),
            indent,
            line_stroke,
        );
        // What it is, for assistive technology: a row of the tree, opened or closed.
        let (name, value) = (row.name.clone(), spoken(state, row, input.now_ms));
        resp.widget_info(|| WidgetInfo {
            label: Some(name.clone()),
            current_text_value: Some(value.clone()).filter(|v| !v.is_empty()),
            ..WidgetInfo::new(Role::TreeItem)
        });
        let open = row.open;
        host.ctx().accesskit_node_builder(resp.id, |n| {
            n.set_selected(selected);
            if let Some(o) = open {
                n.set_expanded(o);
            }
        });
        if resp.clicked() {
            ui.memory_mut(|m| m.request_focus(tree_id()));
            st.selected = Some(row.key.clone());
            // A turn, "Show earlier steps", and the chevron open and close.
            let on_chevron = resp
                .interact_pointer_pos()
                .is_some_and(|p| p.x > rect.right() - t.space.sp8 - 2.0 * t.size.fixed.icon_sm);
            match (row.kind, row.open) {
                (RowKind::Earlier, _) => st.open.set(row.key.clone(), true),
                (RowKind::Turn | RowKind::Section, Some(o)) => st.open.set(row.key.clone(), !o),
                // A double-click on a background command shows its output.
                (RowKind::Process, _) if resp.double_clicked() => {
                    if let Some(id) = row.proc.as_deref() {
                        st.procs.show_output(id);
                    }
                }
                (_, Some(o)) if on_chevron => st.open.set(row.key.clone(), !o),
                // A double-click on a sub-agent opens its transcript (6.1.6, 6.18).
                (RowKind::Agent, _) if resp.double_clicked() => {
                    if let Some(call) = row.call.as_deref() {
                        open_transcript(ui, state, call);
                    }
                }
                (_, Some(o)) if resp.double_clicked() => st.open.set(row.key.clone(), !o),
                _ => {}
            }
            ui.ctx().request_repaint();
        }
        if matches!(row.kind, RowKind::Agent | RowKind::Process)
            && look.density == Density::Compact
            && resp.hovered()
            && !row.doing.is_empty()
        {
            tooltip::show(&resp, &row.doing, None);
        }
        // A labelled command's command, on hover.
        if row.kind == RowKind::Process
            && look.density != Density::Compact
            && resp.hovered()
            && let Some(p) = row.proc.as_deref().and_then(|id| state.process(id))
            && p.label.is_some()
        {
            tooltip::show(&resp, p.command.trim(), None);
        }
    }
}

/// What a row says after its name: a turn's count and time, a sub-agent's state, tokens
/// and time, a step's details.
fn spoken(state: &AppState, row: &TreeRow, now: u64) -> String {
    match row.kind {
        RowKind::Turn => {
            let turn = row
                .key
                .strip_prefix("turn/")
                .and_then(|n| n.parse::<u32>().ok())
                .unwrap_or(0);
            let n = state.agents.of_turn(turn).count();
            let count = if n == 1 {
                words::SUB_AGENT_ONE.to_string()
            } else {
                words::fill(words::SUB_AGENT_MANY, &[("n", &n.to_string())])
            };
            let time = row.meta.rsplit(" · ").next().unwrap_or_default();
            if time.is_empty() || time == count {
                count
            } else {
                format!("{count}, {time}")
            }
        }
        RowKind::Agent => row
            .call
            .as_deref()
            .and_then(|c| state.agents.get(c))
            .map(|e| model::node_words(&e.node, now).value)
            .unwrap_or_default(),
        RowKind::Step => row.doing.clone(),
        RowKind::Earlier => String::new(),
        // "2 running", after the section's name.
        RowKind::Section => row
            .title
            .strip_prefix(row.name.as_str())
            .unwrap_or_default()
            .trim_start_matches(" · ")
            .to_string(),
        RowKind::Process => row
            .proc
            .as_deref()
            .and_then(|id| state.process(id))
            .map(|p| procs::words(p, now).value)
            .unwrap_or_default(),
    }
}

/// The lines a row carries: the trunk, the elbows and a sub-agent's own rail (4.3).
fn rails(p: &egui::Painter, row: &TreeRow, rect: Rect, indent: f32, stroke: Stroke) {
    let x = |dx: f32| (rect.left() + dx).round() + 0.5;
    let mid = rect.center().y;
    match row.kind {
        RowKind::Turn | RowKind::Section => {}
        RowKind::Process => {
            let bottom = if row.last { mid } else { rect.bottom() };
            p.vline(x(TRUNK), rect.top()..=bottom, stroke);
            p.hline(x(TRUNK)..=x(TRUNK + ELBOW), mid, stroke);
        }
        RowKind::Agent => {
            let bottom = if row.last { mid } else { rect.bottom() };
            p.vline(x(TRUNK), rect.top()..=bottom, stroke);
            p.hline(x(TRUNK)..=x(TRUNK + ELBOW), mid, stroke);
            if row.open == Some(true) {
                // Its steps' rail, from under its glyph.
                let g = x(glyph_x(1, indent) + GLYPH_COL / 2.0);
                p.vline(g, (mid + GLYPH_COL / 2.0)..=rect.bottom(), stroke);
            }
        }
        RowKind::Step | RowKind::Earlier => {
            if row.rails.first().copied().unwrap_or(false) {
                p.vline(x(TRUNK), rect.top()..=rect.bottom(), stroke);
            }
            let g = x(glyph_x(1, indent) + GLYPH_COL / 2.0);
            let last = row.kind == RowKind::Step && row.last;
            let bottom = if last { mid } else { rect.bottom() };
            p.vline(g, rect.top()..=bottom, stroke);
            if row.kind == RowKind::Step {
                p.hline(g..=g + ELBOW, mid, stroke);
            }
        }
    }
}

/// A row's look: the hover and selected layers (and the focus ring), the lines, its glyph
/// and words.
fn paint_row(
    ui: &Ui,
    (row, node): (&TreeRow, Option<&low_types::ProcessNode>),
    rect: Rect,
    resp: &egui::Response,
    (selected, ring): (bool, bool),
    indent: f32,
    stroke: Stroke,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let p = painter(ui);
    let radius = theme::corner(t.radius.sm);
    let lit = Motion::fade(&ctx, resp.id.with("lit"), resp.hovered(), t.motion.micro_ms);
    if selected {
        p.rect_filled(rect, radius, c.selected);
        let rail = Rect::from_min_size(rect.min, vec2(2.0, rect.height()));
        p.rect_filled(rail, 0.0, c.accent);
    } else if lit > 0.0 {
        p.rect_filled(rect, radius, c.hover.gamma_multiply(lit));
    }
    rails(&p, row, rect, indent, stroke);
    let size = t.size.fixed.status_glyph;
    let icon = t.size.fixed.icon_sm;
    let right = rect.right() - t.space.sp8;
    let cy = rect.center().y;
    let chevron = |p: &egui::Painter, x: f32, open: bool| {
        let ink = motion::mix(c.text_disabled, c.text_muted, lit);
        let i = if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        icons::paint(p, i, pos2(x, cy), icon, ink);
    };
    match row.kind {
        RowKind::Process => paint_process(ui, row, node, rect, selected, indent),
        RowKind::Turn | RowKind::Section => {
            chevron(
                &p,
                rect.left() + t.space.sp8 + icon / 2.0,
                row.open == Some(true),
            );
            let tx = rect.left() + t.space.sp8 + icon + t.space.sp8;
            let m = look.layout(&ctx, &row.meta, Type::Micro, c.text_muted, Fit::Extend);
            let mx = right - m.size().x;
            p.galley(pos2(mx, cy - m.size().y / 2.0), m, c.text_muted);
            let g = look.layout(
                &ctx,
                &row.title,
                Type::SmallStrong,
                c.text_muted,
                Fit::Truncate((mx - t.space.sp8 - tx).max(20.0)),
            );
            p.galley(pos2(tx, cy - g.size().y / 2.0), g, c.text_muted);
        }
        RowKind::Agent => {
            let gx = rect.left() + glyph_x(1, indent) + GLYPH_COL / 2.0;
            if let Some(g) = row.glyph {
                let (m, ink) = mark(g, &c);
                icons::paint(&p, m, pos2(gx, cy), size, ink);
            }
            let tx = rect.left() + glyph_x(1, indent) + GLYPH_COL + t.space.sp8;
            let mut end = right;
            if let Some(open) = row.open {
                chevron(&p, end - icon / 2.0, open);
                end -= icon + t.space.sp8;
            }
            let compact = look.density == Density::Compact;
            let (ty, ink) = if selected {
                (Type::UiMedium, c.text_strong)
            } else {
                (Type::Ui, c.text)
            };
            let line1 = look.line(ty);
            let line2 = look.line(Type::Small);
            let top = if compact {
                cy - line1 / 2.0
            } else {
                cy - (line1 + 2.0 + line2) / 2.0
            };
            let tm = look.layout_numbers(
                &ctx,
                row.meta.clone(),
                Type::Micro,
                c.text_muted,
                Fit::Extend,
            );
            let tmx = end - tm.size().x;
            p.galley(
                pos2(tmx, top + (line1 - tm.size().y) / 2.0),
                tm,
                c.text_muted,
            );
            let room = (tmx - t.space.sp8 - tx).max(20.0);
            let g = look.layout(&ctx, &row.title, ty, ink, Fit::Truncate(room));
            p.galley(pos2(tx, top), g, ink);
            if !compact {
                let waiting = row.glyph == Some(model::Glyph::Waiting);
                let d_ink = if waiting { c.text } else { c.quiet };
                let g = look.layout(
                    &ctx,
                    &row.doing,
                    Type::Small,
                    d_ink,
                    Fit::Truncate((end - tx).max(20.0)),
                );
                p.galley(pos2(tx, top + line1 + 2.0), g, d_ink);
            }
        }
        RowKind::Step => {
            let gx = rect.left() + glyph_x(2, indent) + GLYPH_COL / 2.0;
            if let Some(g) = row.glyph {
                let (m, ink) = mark(g, &c);
                icons::paint(&p, m, pos2(gx, cy), size, ink);
            }
            let tx = rect.left() + glyph_x(2, indent) + GLYPH_COL + t.space.sp8;
            let d = look.layout(&ctx, &row.doing, Type::Small, c.text_muted, Fit::Extend);
            let dw = d.size().x.min((right - tx) / 3.0);
            let d = look.layout(
                &ctx,
                &row.doing,
                Type::Small,
                c.text_muted,
                Fit::Truncate(dw.max(1.0)),
            );
            let dx = right - d.size().x;
            if !row.doing.is_empty() {
                p.galley(pos2(dx, cy - d.size().y / 2.0), d, c.text_muted);
            }
            let (verb, arg) = low_view::group::verb_and_argument(&row.title);
            let verb_g = look.layout(&ctx, verb, Type::CodeSmall, c.tool, Fit::Extend);
            let vw = verb_g.size().x;
            p.galley(pos2(tx, cy - verb_g.size().y / 2.0), verb_g, c.tool);
            let ax = tx + vw + t.space.sp8;
            let room = (dx - t.space.sp8 - ax).max(0.0);
            if !arg.is_empty() && room > 8.0 {
                let shown =
                    theme::elide_middle(arg, room, |s| look.text_width(&ctx, s, Type::CodeSmall));
                let a = look.layout(&ctx, &shown, Type::CodeSmall, c.quiet, Fit::Truncate(room));
                p.galley(pos2(ax, cy - a.size().y / 2.0), a, c.quiet);
            }
        }
        RowKind::Earlier => {
            let tx = rect.left() + glyph_x(2, indent) + GLYPH_COL + t.space.sp8;
            let g = look.layout(
                &ctx,
                &row.title,
                Type::Small,
                c.accent,
                Fit::Truncate((right - tx).max(20.0)),
            );
            p.galley(pos2(tx, cy - g.size().y / 2.0), g, c.accent);
        }
    }
    if ring {
        focus_ring_inside(&p, rect, t.radius.sm, &look);
    }
}

/// A background command's row, as a sub-agent's: its glyph; its label, or its command in
/// mono; its id at the right; under them its state, then the command after a label.
fn paint_process(
    ui: &Ui,
    row: &TreeRow,
    node: Option<&low_types::ProcessNode>,
    rect: Rect,
    selected: bool,
    indent: f32,
) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let p = painter(ui);
    let cy = rect.center().y;
    let right = rect.right() - t.space.sp8;
    if let Some(g) = row.glyph {
        let (m, ink) = mark(g, &c);
        let gx = rect.left() + glyph_x(1, indent) + GLYPH_COL / 2.0;
        icons::paint(&p, m, pos2(gx, cy), t.size.fixed.status_glyph, ink);
    }
    let tx = rect.left() + glyph_x(1, indent) + GLYPH_COL + t.space.sp8;
    let words = node.map(|n| procs::words(n, 0));
    let command = words.as_ref().and_then(|w| w.command.clone());
    let compact = look.density == Density::Compact;
    let ink = if selected { c.text_strong } else { c.text };
    // A label in the interface's type, a command in mono.
    let ty = match (&command, selected) {
        (None, _) => Type::CodeSmall,
        (Some(_), true) => Type::UiMedium,
        (Some(_), false) => Type::Ui,
    };
    let line1 = look.line(Type::Ui);
    let line2 = look.line(Type::Small);
    let top = if compact {
        cy - line1 / 2.0
    } else {
        cy - (line1 + 2.0 + line2) / 2.0
    };
    let id = look.layout_numbers(
        &ctx,
        row.meta.clone(),
        Type::Micro,
        c.text_muted,
        Fit::Extend,
    );
    let idx = right - id.size().x;
    p.galley(
        pos2(idx, top + (line1 - id.size().y) / 2.0),
        id,
        c.text_muted,
    );
    let room = (idx - t.space.sp8 - tx).max(20.0);
    let g = look.layout(&ctx, &row.title, ty, ink, Fit::Truncate(room));
    p.galley(pos2(tx, top + (line1 - g.size().y) / 2.0), g, ink);
    if compact {
        return;
    }
    let y = top + line1 + 2.0;
    let s = look.layout(
        &ctx,
        &row.doing,
        Type::Small,
        c.quiet,
        Fit::Truncate((right - tx).max(20.0)),
    );
    let after = tx + s.size().x + t.space.sp8;
    p.galley(pos2(tx, y), s, c.quiet);
    // The command after a label, where there is room.
    if let Some(cmd) = command
        && right - after > 40.0
    {
        let dot = look.layout(&ctx, "·", Type::Small, c.quiet, Fit::Extend);
        let dw = dot.size().x;
        p.galley(pos2(after, y), dot, c.quiet);
        let cx = after + dw + t.space.sp8;
        let g = look.layout(
            &ctx,
            &cmd,
            Type::CodeSmall,
            c.quiet,
            Fit::Truncate((right - cx).max(1.0)),
        );
        p.galley(pos2(cx, y + (line2 - g.size().y) / 2.0), g, c.quiet);
    }
}

/// The skeleton row of a finished sub-agent whose steps are being read: from 150 ms after
/// they were asked for (4.9).
fn reading_row(
    ui: &mut Ui,
    st: &AgentsUi,
    call: &str,
    rails_on: &[bool],
    rect: Rect,
    indent: f32,
    stroke: Stroke,
) {
    let row = TreeRow {
        key: format!("reading/{call}"),
        kind: RowKind::Step,
        depth: 2,
        glyph: None,
        title: String::new(),
        doing: String::new(),
        meta: String::new(),
        open: None,
        last: true,
        rails: rails_on.to_vec(),
        call: None,
        step: None,
        name: String::new(),
        proc: None,
    };
    rails(&painter(ui), &row, rect, indent, stroke);
    let Some(&since) = st.reading.get(call) else {
        return;
    };
    let tx = rect.left() + glyph_x(2, indent) + GLYPH_COL + 8.0;
    let r = Rect::from_min_max(
        pos2(tx, rect.top() + 3.0),
        pos2(rect.left() + rect.width() * 0.7, rect.bottom()),
    );
    let mut slot = ui.new_child(
        UiBuilder::new()
            .max_rect(r)
            .id_salt(("agents-reading", call)),
    );
    slot.add(Skeleton::lines(1).after(since));
}

// ---------------------------------------------------------------------------------------
// The detail and the foot

/// The selected row's detail, scrolling, and the foot under it: one group, named by the
/// row, so its buttons are read as the selected sub-agent's.
fn detail_part(
    ui: &mut Ui,
    input: &InspectorInput<'_>,
    st: &mut AgentsUi,
    key: &str,
    d: &Detail,
    foot_h: f32,
    out: &mut Vec<InspectorAction>,
) {
    let state = input.state;
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let r = ui.max_rect();
    let body_r = Rect::from_min_max(r.min, pos2(r.right(), r.bottom() - foot_h));
    let foot_r = Rect::from_min_max(pos2(r.left(), body_r.bottom()), r.max);
    let hair = Stroke::new(t.stroke.hairline, c.border_subtle);
    ui.painter().hline(
        body_r.x_range(),
        body_r.top() + t.stroke.hairline / 2.0,
        hair,
    );
    ui.painter().hline(
        foot_r.x_range(),
        foot_r.top() + t.stroke.hairline / 2.0,
        hair,
    );
    let call = call_of(key).map(str::to_string);
    let mut body = ui.new_child(
        UiBuilder::new()
            .max_rect(body_r)
            .id_salt("agents-detail-body"),
    );
    scroll::show(
        &mut body,
        scroll::vertical("inspector-agents-detail"),
        |ui| {
            let pad = t.space.sp12;
            ui.add_space(pad);
            ui.horizontal(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - pad).max(0.0));
                    ui.spacing_mut().item_spacing.y = 0.0;
                    detail_body(ui, state, st, key, call.as_deref(), d, out);
                });
            });
            ui.add_space(pad);
        },
    );
    let mut foot = ui.new_child(
        UiBuilder::new()
            .max_rect(foot_r.shrink2(vec2(t.space.sp12, 0.0)))
            .id_salt("agents-foot")
            .layout(Layout::left_to_right(Align::Center)),
    );
    let sub_agent = key.starts_with("agent/");
    foot_buttons(&mut foot, state, call.as_deref(), sub_agent, d, out);
}

/// A section's head: "Task", "Report", "So far" in `micro` `text_muted`, 12 above it.
pub(super) fn section(ui: &mut Ui, head: &str) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    ui.add_space(t.space.sp12);
    text(ui, head, Type::Micro, c.text_muted, Fit::Extend);
    ui.add_space(t.space.sp4);
}

/// Text in `small` `text`, at most `lines` lines until "Show all".
fn limited(ui: &mut Ui, st: &mut AgentsUi, key: String, body: &str, lines: usize) {
    let look = look(ui);
    let c = look.colors();
    let w = ui.available_width();
    let g = look.layout(ui.ctx(), body, Type::Small, c.text, Fit::Wrap(w));
    let n = g.rows.len();
    let all = st.shown_all.contains(&key);
    let line = look.line(Type::Small);
    let cut = !all && n > lines;
    let h = if cut { lines as f32 * line } else { g.size().y };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter()
            .with_clip_rect(rect)
            .galley(rect.min, g, c.text);
    }
    let label = body.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &label));
    if cut {
        ui.add_space(look.tokens().space.sp4);
        if ui.add(Button::new("Show all").small().ghost()).clicked() {
            st.shown_all.insert(key);
        }
    }
}

/// A fact row, 22 high: the label at the left in `small` `text_muted`, the value at the
/// right, tabular, cut in the middle when long. Read as one text.
pub(super) fn fact_row(ui: &mut Ui, label: &str, value: &str) {
    let look = look(ui);
    let c = look.colors();
    let t = look.tokens();
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, FACT_H), Sense::hover());
    let l = look.layout(&ctx, label, Type::Small, c.text_muted, Fit::Extend);
    let room = (w - l.size().x - t.space.sp8).max(0.0);
    // Figures are tabular ("12.4K of 300K"); words are not ("Done · 0:32").
    let figures = numeric(value);
    let width = |s: &str| {
        if figures {
            look.numbers_width(&ctx, s, Type::Small)
        } else {
            look.text_width(&ctx, s, Type::Small)
        }
    };
    let shown = theme::elide_middle(value, room, width);
    let cut = shown != value;
    let v = if figures {
        look.layout_numbers(&ctx, shown, Type::Small, c.text, Fit::Extend)
    } else {
        look.layout(&ctx, &shown, Type::Small, c.text, Fit::Extend)
    };
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cy = rect.center().y;
        p.galley(pos2(rect.left(), cy - l.size().y / 2.0), l, c.text_muted);
        p.galley(
            pos2(rect.right() - v.size().x, cy - v.size().y / 2.0),
            v,
            c.text,
        );
    }
    let (label, value) = (label.to_string(), value.to_string());
    resp.widget_info(|| WidgetInfo {
        label: Some(label.clone()),
        current_text_value: Some(value.clone()),
        ..WidgetInfo::new(Role::Label)
    });
    if cut {
        tooltip::show(&resp, &value, None);
    }
}

/// A value made of figures: each word a number ("12.4K", "$0.006", "0:42"), "of" or "+".
fn numeric(value: &str) -> bool {
    value
        .split_whitespace()
        .all(|w| w == "of" || w == "+" || w.starts_with(|c: char| c.is_ascii_digit() || c == '$'))
}

/// The detail of a sub-agent or a step (4.3), in order: its glyph and title; the waiting
/// strip; the task; the report; the facts; a failure; the notice of a log that is gone; a
/// step's result.
fn detail_body(
    ui: &mut Ui,
    state: &AppState,
    st: &mut AgentsUi,
    key: &str,
    call: Option<&str>,
    d: &Detail,
    out: &mut Vec<InspectorAction>,
) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let step = key.starts_with("step/");
    let limits = &t.limits;
    // Its glyph and its task (a step's call in mono).
    let w = ui.available_width();
    let size = t.size.fixed.status_glyph;
    let (ty, ink) = if step {
        (Type::CodeSmall, c.text_strong)
    } else {
        (Type::UiStrong, c.text_strong)
    };
    let tx = size + t.space.sp8;
    let g = look.layout(ui.ctx(), &d.title, ty, ink, Fit::Wrap((w - tx).max(40.0)));
    let line = look.line(ty);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, g.size().y.max(line)), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        let (m, gink) = mark(d.glyph, &c);
        icons::paint(
            &p,
            m,
            pos2(rect.left() + size / 2.0, rect.top() + line / 2.0),
            size,
            gink,
        );
        p.galley(pos2(rect.left() + tx, rect.top()), g, ink);
    }
    let title = d.title.clone();
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &title));
    // It waits: the request, and the way to it.
    if let Some((request, said)) = &d.needs {
        ui.add_space(t.space.sp8);
        needs(ui, state, call, *request, said, out);
    }
    if let Some(notice) = &d.notice {
        ui.add_space(t.space.sp8);
        text(ui, notice, Type::Small, c.text_muted, Fit::Wrap(w));
    }
    if let (Some(task), Some(call)) = (&d.task, call) {
        section(ui, words::TASK);
        limited(
            ui,
            st,
            format!("task/{call}"),
            task,
            limits.agent_task_lines,
        );
    }
    if let (Some(report), Some(call)) = (&d.report, call) {
        section(ui, words::REPORT);
        limited(
            ui,
            st,
            format!("report/{call}"),
            report,
            limits.agent_report_lines,
        );
    }
    let (facts, result): (Vec<_>, Vec<_>) = d
        .facts
        .iter()
        .partition(|(label, _)| !(step && label == words::FACT_RESULT));
    if !d.facts_head.is_empty() {
        section(ui, &d.facts_head);
    } else {
        ui.add_space(t.space.sp8);
    }
    for (label, value) in facts {
        fact_row(ui, label, value);
    }
    if let Some(failure) = &d.failure {
        ui.add_space(t.space.sp8);
        text(ui, failure, Type::Small, c.text, Fit::Wrap(w));
    }
    for (_, sentence) in result {
        section(ui, words::FACT_RESULT);
        text(ui, sentence, Type::Small, c.text, Fit::Wrap(w));
    }
}

/// The strip of a sub-agent that waits (4.3): "Needs approval · bash cargo test lexer" on
/// `warning_soft`, and "Review in chat", which puts that request on the card and goes to
/// it (4.7).
fn needs(
    ui: &mut Ui,
    state: &AppState,
    call: Option<&str>,
    request: low_types::RequestId,
    said: &str,
    out: &mut Vec<InspectorAction>,
) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let pad = t.space.sp8;
    let w = ui.available_width();
    let button = Button::new(words::REVIEW_IN_CHAT).small();
    let bw = button.width(ui);
    let text_w = (w - 2.0 * pad - bw - pad).max(40.0);
    let g = look.layout(ui.ctx(), said, Type::Small, c.text, Fit::Wrap(text_w));
    let h = g.size().y.max(t.size.fixed.hit_min) + 2.0 * pad;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let p = painter(ui);
    p.rect_filled(rect, theme::corner(t.radius.sm), c.warning_soft);
    p.galley(
        pos2(rect.left() + pad, rect.center().y - g.size().y / 2.0),
        g,
        c.text,
    );
    let label = said.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &label));
    let at = Rect::from_min_size(
        pos2(
            rect.right() - pad - bw,
            rect.center().y - t.size.fixed.hit_min / 2.0,
        ),
        vec2(bw, t.size.fixed.hit_min),
    );
    let mut slot = ui.new_child(UiBuilder::new().max_rect(at).id_salt("agents-needs"));
    if slot.add(button).clicked() {
        out.push(InspectorAction::ShowRequest {
            request,
            cell: call.and_then(|c| cell_of(state, c)),
        });
    }
}

/// The foot (4.3): "Stop this sub-agent" at the left while it is live; "Open transcript"
/// (a sub-agent's row), "Show in chat" and "Open log" at the right, the log's menu with
/// "Reveal in Finder" and "Copy path".
fn foot_buttons(
    ui: &mut Ui,
    state: &AppState,
    call: Option<&str>,
    sub_agent: bool,
    d: &Detail,
    out: &mut Vec<InspectorAction>,
) {
    if d.can_stop
        && let Some(call) = call
        && ui
            .add(Button::new(words::STOP_AGENT).small().tooltip("S"))
            .clicked()
    {
        stop(ui, call, out);
    }
    let cell = call.and_then(|c| cell_of(state, c));
    // A sub-agent's own row (not one of its steps') opens its transcript.
    let sub_agent = call.filter(|_| sub_agent);
    trailing(ui, "agents-foot", |ui| {
        if let Some(call) = sub_agent
            && ui
                .add(
                    Button::new(words::OPEN_TRANSCRIPT)
                        .small()
                        .ghost()
                        .tooltip("T"),
                )
                .clicked()
        {
            open_transcript(ui, state, call);
        }
        let show = ui.add(
            Button::new(words::SHOW_IN_CHAT)
                .small()
                .ghost()
                .enabled(cell.is_some())
                .tooltip("C"),
        );
        if show.clicked()
            && let Some(cell) = cell
        {
            out.push(InspectorAction::ShowInChat(cell));
        }
        if let Some(log) = &d.log {
            let open = ui.add(Button::new(words::OPEN_LOG).small().ghost().tooltip("L"));
            if open.clicked() {
                out.push(InspectorAction::OpenLog(log.clone()));
            }
            let reveal = reveal_words(ui.ctx().os());
            let entries = [
                MenuEntry::from(MenuItem::new(reveal)),
                MenuItem::new("Copy path").into(),
            ];
            let chosen = Menu::new(&entries).context(ui, &open);
            // The menu is the secondary button's: a click opens the log, so the button
            // is a button, not a menu button (outline-agents.txt).
            ui.ctx()
                .accesskit_node_builder(open.id, |n| n.clear_has_popup());
            match chosen {
                Some(0) => out.push(InspectorAction::RevealLog(log.clone())),
                Some(1) => out.push(InspectorAction::Copy(log.clone())),
                _ => {}
            }
        }
    });
}

/// "Reveal in Finder", by the file manager's name.
pub fn reveal_words(os: OperatingSystem) -> &'static str {
    match os {
        OperatingSystem::Mac => "Reveal in Finder",
        OperatingSystem::Windows => "Show in File Explorer",
        _ => "Show in file manager",
    }
}
