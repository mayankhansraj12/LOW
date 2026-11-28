//! One view task per attached session (package R1): it holds the session's
//! `low_view` state and the engine's event receiver, folds events in, and emits at most one
//! `session.update` every 33 ms (250 ms when only reading progress changed). It reserves a
//! writer slot before building an update, so a slow client gets the latest state once
//! instead of a backlog, and it never wakes up when nothing happens.
//!
//! [`SessionView`] is the pure part (state in, updates out), used by the task and by the
//! property test in `patch.rs`; [`Views`] is the registry of running tasks.
//!
//! What the view adds to `low_view::AppState`:
//! - a reasoning cell stops streaming when the next block begins, and carries how long it
//!   streamed (`elapsed_ms`), known only for cells that streamed while attached;
//! - user cells replayed from a session log get their transcript item back, so the app
//!   can rewind to them;
//! - an answered approval or question leaves `pending` at once (and an allowed call shows
//!   as running), and so does a question whose tool call ended;
//! - the local server's status, which `AppState` does not keep;
//! - each answer to `Op::RewindPreview`, sent once in the next update (`rewind_preview`).

use crate::md;
use crate::patch::{self, Sent, len32};
use crate::stdio::{Out, Reserve};
use crate::wire::{
    self, Cell, CellKind, CellPatch, ChangedFile, DiffKind, DiffLine, Notification, PendingView,
    SessionState, SessionUpdate, Status, TOOL_TEXT_TAIL,
};
use low_core::engine::EngineHandle;
use low_types::{
    Event, FileChangeSummary, ItemId, Origin, Pending, Pin, PreviewKind, QueuedMessage, RequestId,
    ServerEvent, ServerStatus, SessionId, Snapshot, Todo,
};
use low_view::AppState;
use low_view::state as vs;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

/// At most one update this often while something changes.
pub(crate) const UPDATE_INTERVAL: Duration = Duration::from_millis(33);
/// At most one update this often when only reading progress changed.
pub(crate) const READING_INTERVAL: Duration = Duration::from_millis(250);
/// Events folded in before the task looks at its other inputs again.
const DRAIN: usize = 512;

/// How soon a change should reach the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Urgency {
    /// Only reading progress changed.
    Reading,
    Major,
}

impl Urgency {
    fn interval(self) -> Duration {
        match self {
            Urgency::Reading => READING_INTERVAL,
            Urgency::Major => UPDATE_INTERVAL,
        }
    }
}

fn mark(dirty: &mut Option<Urgency>, u: Option<Urgency>) {
    if u > *dirty {
        *dirty = u;
    }
}

/// What the view knows about a cell beyond `low_view`.
#[derive(Clone, Debug, Default)]
struct Overlay {
    /// When the cell began streaming, if that happened while attached.
    since: Option<Instant>,
    /// How long it streamed (reasoning cells).
    elapsed: Option<u64>,
    /// A reasoning cell closed by the block after it (`low_view` keeps it streaming until
    /// the whole message is committed).
    cut: bool,
}

fn streaming(c: &vs::Cell, ov: &Overlay) -> bool {
    c.streaming && !ov.cut
}

fn elapsed(c: &vs::Cell, ov: &Overlay) -> Option<u64> {
    (c.kind == vs::CellKind::Thinking)
        .then_some(ov.elapsed)
        .flatten()
}

/// The wire form of a cell, with version 0 (the caller sets it).
fn wire_cell(index: usize, c: &vs::Cell, ov: &Overlay) -> Cell {
    let (kind, level) = match c.kind {
        vs::CellKind::User => (CellKind::User, None),
        vs::CellKind::Assistant => (CellKind::Assistant, None),
        vs::CellKind::Thinking => (CellKind::Thinking, None),
        vs::CellKind::Tool => (CellKind::Tool, None),
        vs::CellKind::Notice(l) => (CellKind::Notice, Some(l)),
        vs::CellKind::Report => (CellKind::Report, None),
        vs::CellKind::Divider => (CellKind::Divider, None),
    };
    let text = match kind {
        CellKind::Assistant => String::new(),
        CellKind::Tool => patch::tail(&c.text, TOOL_TEXT_TAIL).to_string(),
        _ => c.text.clone(),
    };
    Cell {
        index: u32::try_from(index).unwrap_or(u32::MAX),
        version: 0,
        kind,
        level,
        title: c.title.clone(),
        text,
        text_len: len32(&c.text),
        blocks: if kind == CellKind::Assistant {
            md::blocks(&c.md)
        } else {
            Vec::new()
        },
        streaming: streaming(c, ov),
        item: c.item,
        summary: c.summary.clone(),
        elapsed_ms: elapsed(c, ov),
        attachments: c.attachments.clone(),
    }
}

fn phase(p: &vs::Phase) -> (wire::Phase, Option<String>) {
    match p {
        vs::Phase::Idle => (wire::Phase::Idle, None),
        vs::Phase::Reading => (wire::Phase::Reading, None),
        vs::Phase::Thinking => (wire::Phase::Thinking, None),
        vs::Phase::Writing => (wire::Phase::Writing, None),
        vs::Phase::Tool(t) => (wire::Phase::Tool, Some(t.clone())),
        vs::Phase::Waiting => (wire::Phase::Waiting, None),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// An approval or a question as the app shows it.
pub(crate) fn pending_view(p: &Pending) -> PendingView {
    match p {
        Pending::Approval(r) => PendingView::Approval {
            id: r.id,
            title: r.title.clone(),
            kind: r.kind,
            preview_kind: r.preview_kind,
            preview: match (&r.preview, r.preview_kind) {
                (None, _) => Vec::new(),
                (Some(diff), PreviewKind::Diff) => diff_lines(diff),
                (Some(text), _) => text
                    .lines()
                    .map(|l| DiffLine {
                        k: DiffKind::Ctx,
                        t: l.to_string(),
                        o: None,
                        n: None,
                    })
                    .collect(),
            },
            risk: r.risk.clone(),
            suggested_rule: r.suggested_rule.clone(),
        },
        Pending::Ask(a) => PendingView::Ask {
            id: a.id,
            question: a.question.clone(),
            options: a.options.clone(),
        },
    }
}

/// A unified diff as [`DiffLine`]s, with old and new line numbers from the hunk headers.
/// Lines outside a hunk (file headers, notes) are `meta`.
pub(crate) fn diff_lines(unified: &str) -> Vec<DiffLine> {
    fn range(s: &str) -> (u32, u32) {
        let s = &s[1..];
        let (start, count) = s.split_once(',').unwrap_or((s, "1"));
        (start.parse().unwrap_or(0), count.parse().unwrap_or(0))
    }
    let line = |k: DiffKind, t: &str, o: Option<u32>, n: Option<u32>| DiffLine {
        k,
        t: t.to_string(),
        o,
        n,
    };
    let mut out = Vec::new();
    let (mut o, mut n, mut old_left, mut new_left) = (0u32, 0u32, 0u32, 0u32);
    for l in unified.lines() {
        if old_left > 0 || new_left > 0 {
            match l.as_bytes().first() {
                Some(b' ') | None => {
                    out.push(line(
                        DiffKind::Ctx,
                        l.get(1..).unwrap_or(""),
                        Some(o),
                        Some(n),
                    ));
                    o += 1;
                    n += 1;
                    old_left = old_left.saturating_sub(1);
                    new_left = new_left.saturating_sub(1);
                    continue;
                }
                Some(b'-') => {
                    out.push(line(DiffKind::Del, &l[1..], Some(o), None));
                    o += 1;
                    old_left = old_left.saturating_sub(1);
                    continue;
                }
                Some(b'+') => {
                    out.push(line(DiffKind::Add, &l[1..], None, Some(n)));
                    n += 1;
                    new_left = new_left.saturating_sub(1);
                    continue;
                }
                Some(b'\\') => {
                    out.push(line(DiffKind::Meta, l, None, None));
                    continue;
                }
                _ => {
                    old_left = 0;
                    new_left = 0;
                }
            }
        }
        if let Some(rest) = l.strip_prefix("@@ ") {
            let mut parts = rest.split_whitespace();
            let old = parts.next().filter(|p| p.starts_with('-')).map(range);
            let new = parts.next().filter(|p| p.starts_with('+')).map(range);
            if let (Some((os, oc)), Some((ns, nc))) = (old, new) {
                (o, old_left, n, new_left) = (os, oc, ns, nc);
                out.push(line(DiffKind::Hunk, l, None, None));
                continue;
            }
        }
        out.push(line(DiffKind::Meta, l, None, None));
    }
    out
}

/// Give user cells replayed from the transcript their item ids (`low_view` keeps them only
/// for messages sent while it watches), so the app can rewind to them.
fn restore_items(state: &mut AppState, snap: &Snapshot) {
    let items: Vec<_> = snap
        .items
        .iter()
        .filter(|i| matches!(i.origin, Origin::User | Origin::Mention))
        .filter(|i| !vs::typed_text(i).trim().is_empty())
        .map(|i| i.id)
        .collect();
    let users: Vec<usize> = (0..state.cells.len())
        .filter(|&i| state.cells[i].kind == vs::CellKind::User)
        .collect();
    if items.len() != users.len() {
        return;
    }
    for (i, item) in users.into_iter().zip(items) {
        if state.cells[i].item.is_none() {
            state.cells[i].item = Some(item);
        }
    }
}

/// One attached session: `low_view` state in, protocol updates out.
pub(crate) struct SessionView {
    id: SessionId,
    state: AppState,
    overlay: Vec<Overlay>,
    /// Reasoning cells still streaming.
    live: Vec<usize>,
    /// One per cell sent: what the client holds.
    sent: Vec<Sent>,
    /// The last version handed out.
    version: u64,
    seq: u64,
    /// Cells from this index on were replaced since the last update (a rewind).
    truncate: Option<usize>,
    sent_status: Status,
    sent_pending: Vec<Pending>,
    sent_todos: Vec<Todo>,
    sent_changes: Vec<FileChangeSummary>,
    sent_pins: Vec<Pin>,
    sent_queued: Vec<QueuedMessage>,
    /// The engine's last answer to `Op::RewindPreview`, until an update carries it.
    rewind_preview: Option<(ItemId, Vec<FileChangeSummary>)>,
    server: Option<ServerStatus>,
    /// `low_view`'s phase start and the same moment in Unix milliseconds.
    phase_clock: (std::time::Instant, i64),
    /// Questions by the tool call that asked them.
    asks: Vec<(String, RequestId)>,
    ask_call: Option<String>,
    /// A run of text or reasoning deltas not folded in yet. `low_view` parses an answer's
    /// markdown again on every delta, so a run is folded in once, when the state is read.
    deferred: Option<Event>,
    /// Updates leave out cell patches (the terminal view shows the session).
    cells_paused: bool,
}

impl SessionView {
    /// The view of a session just attached, and the state the attach reply carries: the
    /// last `window` cells.
    pub fn new(snap: &Snapshot, window: u32) -> (Self, SessionState) {
        let mut state = AppState::new(snap, false);
        restore_items(&mut state, snap);
        let n = state.cells.len();
        let live = (0..n)
            .filter(|&i| state.cells[i].kind == vs::CellKind::Thinking && state.cells[i].streaming)
            .collect();
        let mut view = SessionView {
            id: snap.session.id.clone(),
            phase_clock: (state.phase_since, now_ms()),
            overlay: vec![Overlay::default(); n],
            live,
            sent: Vec::with_capacity(n),
            version: n as u64,
            seq: 0,
            truncate: None,
            sent_status: placeholder_status(),
            sent_pending: state.pending.iter().cloned().collect(),
            sent_todos: state.todos.clone(),
            sent_changes: state.changes.clone(),
            sent_pins: state.pins.clone(),
            sent_queued: state.queued.clone(),
            rewind_preview: None,
            server: snap.server.clone(),
            asks: Vec::new(),
            ask_call: None,
            deferred: None,
            cells_paused: false,
            state,
        };
        view.sync_overlay();
        let start = n.saturating_sub(window as usize);
        let mut cells = Vec::with_capacity(n - start);
        for i in 0..n {
            let (c, ov) = (&view.state.cells[i], &view.overlay[i]);
            let version = i as u64 + 1;
            if i < start {
                view.sent.push(Sent::unheld(
                    c.version,
                    version,
                    streaming(c, ov),
                    elapsed(c, ov),
                ));
            } else {
                let mut cell = wire_cell(i, c, ov);
                cell.version = version;
                view.sent.push(Sent::held(c.version, &cell, &c.text));
                cells.push(cell);
            }
        }
        view.sent_status = view.status();
        let attached = SessionState {
            id: view.id.clone(),
            seq: 0,
            title: view.state.session.title.clone(),
            cwd: view.state.session.cwd.clone(),
            total_cells: len_u32(n),
            cells,
            status: view.sent_status.clone(),
            pending: view.sent_pending.iter().map(pending_view).collect(),
            todos: view.sent_todos.clone(),
            changes: view.sent_changes.iter().map(changed_file).collect(),
            pins: view.sent_pins.clone(),
            queued: view.sent_queued.clone(),
        };
        (view, attached)
    }

    /// Take in one engine event; says how soon the client should hear of it (`None`:
    /// nothing it sees changed).
    pub fn apply(&mut self, ev: &Event) -> Option<Urgency> {
        match (ev, &mut self.deferred) {
            (
                Event::TextDelta { index, text },
                Some(Event::TextDelta {
                    index: i,
                    text: run,
                }),
            )
            | (
                Event::ThinkingDelta { index, text },
                Some(Event::ThinkingDelta {
                    index: i,
                    text: run,
                }),
            ) if index == i => {
                run.push_str(text);
                return Some(Urgency::Major);
            }
            _ => {}
        }
        self.flush();
        if matches!(ev, Event::TextDelta { .. } | Event::ThinkingDelta { .. }) {
            self.deferred = Some(ev.clone());
            return Some(Urgency::Major);
        }
        self.fold(ev)
    }

    /// Fold in the deltas taken in but not folded yet.
    fn flush(&mut self) {
        if let Some(e) = self.deferred.take() {
            self.fold(&e);
        }
    }

    fn fold(&mut self, ev: &Event) -> Option<Urgency> {
        let was_reading = self.state.phase == vs::Phase::Reading;
        let mut cut_at = None;
        match ev {
            Event::Rewound { to } => {
                cut_at = self.state.cells.iter().position(|c| c.item == Some(*to));
            }
            Event::ToolStarted { call, name, .. } if name == "ask" => {
                self.ask_call = Some(call.clone());
            }
            Event::AskRequested(r) => {
                if let Some(call) = self.ask_call.take() {
                    self.asks.push((call, r.id));
                }
            }
            Event::ToolFinished { call, .. } => {
                if let Some(i) = self.asks.iter().position(|(c, _)| c == call) {
                    let (_, id) = self.asks.remove(i);
                    self.answered(id, None);
                }
            }
            Event::Server(e) => self.server_event(e),
            Event::RewindPreview { to, files } => {
                self.rewind_preview = Some((*to, files.clone()));
            }
            _ => {}
        }
        self.state.apply(ev);
        if let Some(i) = cut_at {
            self.truncate = Some(self.truncate.map_or(i, |t| t.min(i)));
            self.overlay.truncate(i);
            self.live.retain(|&j| j < i);
        }
        if matches!(ev, Event::TurnFinished { .. }) {
            // Nothing waits for the user once a turn is over.
            self.state.pending.clear();
            self.asks.clear();
        }
        self.sync_overlay();
        match ev {
            Event::ReadProgress(_) if was_reading => Some(Urgency::Reading),
            Event::ToolInputDelta { .. }
            | Event::Usage { .. }
            | Event::CheckpointCreated { .. }
            | Event::Suspended
            | Event::Diff { .. } => None,
            _ => Some(Urgency::Major),
        }
    }

    /// The user answered an approval (`allowed` says how) or a question: it leaves
    /// `pending`, and an allowed call shows as running, as the engine's
    /// `Event::ApprovalDecided` will say a moment later.
    pub fn answered(&mut self, request: RequestId, allowed: Option<bool>) -> bool {
        self.flush();
        let before = (self.state.pending.len(), self.state.phase.clone());
        let call = self.state.pending.iter().find_map(|p| match p {
            Pending::Approval(a) if a.id == request => Some(a.call.id.clone()),
            _ => None,
        });
        match (call, allowed) {
            (Some(call), Some(allowed)) => self.state.decided(request, &call, allowed),
            _ => self.state.pending.retain(|p| match p {
                Pending::Approval(a) => a.id != request,
                Pending::Ask(a) => a.id != request,
            }),
        }
        before != (self.state.pending.len(), self.state.phase.clone())
    }

    fn server_event(&mut self, e: &ServerEvent) {
        match e {
            ServerEvent::Loading { model } => {
                let s = self.server.get_or_insert_with(|| ServerStatus {
                    model: model.clone(),
                    port: 0,
                    ctx: 0,
                    ready: false,
                });
                s.ready = false;
            }
            ServerEvent::Ready { ctx, port } => {
                let s = self.server.get_or_insert_with(|| ServerStatus {
                    model: String::new(),
                    port: *port,
                    ctx: *ctx,
                    ready: true,
                });
                (s.ctx, s.port, s.ready) = (*ctx, *port, true);
            }
            ServerEvent::Exited { .. } => {
                if let Some(s) = self.server.as_mut() {
                    s.ready = false;
                }
            }
            ServerEvent::Projection { .. } | ServerEvent::Log { .. } => {}
        }
    }

    /// Keep one overlay per cell, and close reasoning cells that stopped.
    fn sync_overlay(&mut self) {
        let n = self.state.cells.len();
        if self.overlay.len() > n {
            self.overlay.truncate(n);
            self.live.retain(|&j| j < n);
        }
        let now = Instant::now();
        while self.overlay.len() < n {
            let i = self.overlay.len();
            let c = &self.state.cells[i];
            let live = c.kind == vs::CellKind::Thinking && c.streaming;
            self.overlay.push(Overlay {
                since: live.then_some(now),
                ..Default::default()
            });
            if live {
                self.live.push(i);
            }
        }
        let (cells, overlay) = (&self.state.cells, &mut self.overlay);
        self.live.retain(|&i| {
            let later = i + 1 < cells.len();
            if cells[i].streaming && !later {
                return true;
            }
            let ov = &mut overlay[i];
            ov.cut = cells[i].streaming;
            ov.elapsed = ov
                .since
                .map(|s| now.saturating_duration_since(s).as_millis() as u64);
            false
        });
    }

    fn phase_since_ms(&mut self) -> i64 {
        if self.phase_clock.0 != self.state.phase_since {
            let ago = self.state.phase_since.elapsed().as_millis() as i64;
            self.phase_clock = (self.state.phase_since, now_ms() - ago);
        }
        self.phase_clock.1
    }

    fn status(&mut self) -> Status {
        let phase_since_ms = self.phase_since_ms();
        let s = &self.state;
        let (phase, phase_label) = phase(&s.phase);
        Status {
            busy: s.busy,
            phase,
            phase_label,
            phase_since_ms,
            reading: s.reading.clone(),
            mode: s.mode,
            model: s.model.clone(),
            reasoning: s.reasoning,
            reasoning_control: s.reasoning_control.clone(),
            meter: s.meter.clone(),
            stats: s.stats.clone(),
            last_turn: s.last_turn.clone(),
            server: self.server.clone(),
            // Seam S1: the local models hub fills this (Wave 1).
            loading: None,
        }
    }

    /// Leave cell patches (and `truncate`) out of updates while `paused`, and keep sending
    /// the rest: the terminal view shows the session meanwhile, and the sidebar and the
    /// inspector stay live. Once resumed, the next update brings the cells up to date from
    /// what the client holds.
    pub fn pause_cells(&mut self, paused: bool) {
        self.cells_paused = paused;
    }

    /// Everything that changed since the last update, or `None` when the client is up to
    /// date.
    pub fn update(&mut self) -> Option<SessionUpdate> {
        self.flush();
        let (truncate, patches) = if self.cells_paused {
            (None, Vec::new())
        } else {
            self.cell_patches()
        };

        let status = self.status();
        let status = (status != self.sent_status).then(|| {
            self.sent_status = status.clone();
            status
        });
        let pending = (!self.state.pending.iter().eq(self.sent_pending.iter())).then(|| {
            self.sent_pending = self.state.pending.iter().cloned().collect();
            self.sent_pending.iter().map(pending_view).collect()
        });
        let todos = (self.state.todos != self.sent_todos).then(|| {
            self.sent_todos = self.state.todos.clone();
            self.sent_todos.clone()
        });
        let changes = (self.state.changes != self.sent_changes).then(|| {
            self.sent_changes = self.state.changes.clone();
            self.sent_changes.iter().map(changed_file).collect()
        });
        let pins = (self.state.pins != self.sent_pins).then(|| {
            self.sent_pins = self.state.pins.clone();
            self.sent_pins.clone()
        });
        let queued = (self.state.queued != self.sent_queued).then(|| {
            self.sent_queued = self.state.queued.clone();
            self.sent_queued.clone()
        });
        let rewind_preview = self
            .rewind_preview
            .take()
            .map(|(to, files)| wire::RewindPreview {
                to,
                files: files.iter().map(changed_file).collect(),
            });
        if truncate.is_none()
            && patches.is_empty()
            && status.is_none()
            && pending.is_none()
            && todos.is_none()
            && changes.is_none()
            && pins.is_none()
            && queued.is_none()
            && rewind_preview.is_none()
        {
            return None;
        }
        self.seq += 1;
        Some(SessionUpdate {
            id: self.id.clone(),
            seq: self.seq,
            truncate,
            cells: patches,
            status,
            pending,
            todos,
            changes,
            pins,
            queued,
            rewind_preview,
        })
    }

    /// The `truncate` and the patches that bring the client's cells up to date.
    fn cell_patches(&mut self) -> (Option<u32>, Vec<CellPatch>) {
        let n = self.state.cells.len();
        let mut cut = self.truncate.take();
        if n < self.sent.len() {
            cut = Some(cut.map_or(n, |t| t.min(n)));
        }
        let mut truncate = None;
        if let Some(t) = cut
            && t < self.sent.len()
        {
            self.sent.truncate(t);
            truncate = Some(len_u32(t));
        }
        let mut patches = Vec::new();
        let mut version = self.version;
        let mut next = || {
            version += 1;
            version
        };
        for i in 0..n {
            let (c, ov) = (&self.state.cells[i], &self.overlay[i]);
            match self.sent.get_mut(i) {
                Some(s) if !s.stale(c.version, streaming(c, ov), elapsed(c, ov)) => {}
                Some(s) => {
                    let mut cell = wire_cell(i, c, ov);
                    s.sync(c.version, &mut cell, &c.text, &mut next, &mut patches);
                }
                None => {
                    let mut cell = wire_cell(i, c, ov);
                    let mut s = Sent::unheld(0, 0, false, None);
                    s.put(c.version, &mut cell, &c.text, &mut next, &mut patches);
                    self.sent.push(s);
                }
            }
        }
        self.version = version;
        (truncate, patches)
    }

    /// Older cells for `session.cells`: those below `before`, at most `limit`, ascending.
    /// The client holds them from now on, at the versions returned.
    pub fn cells(&mut self, before: u32, limit: u32) -> Vec<Cell> {
        self.flush();
        let end = (before as usize)
            .min(self.sent.len())
            .min(self.state.cells.len());
        let start = end.saturating_sub(limit as usize);
        let mut out = Vec::with_capacity(end - start);
        for i in start..end {
            let (c, ov) = (&self.state.cells[i], &self.overlay[i]);
            let mut cell = wire_cell(i, c, ov);
            let s = &mut self.sent[i];
            if s.stale(c.version, cell.streaming, cell.elapsed_ms) {
                self.version += 1;
                cell.version = self.version;
            } else {
                cell.version = s.version;
            }
            *s = Sent::held(c.version, &cell, &c.text);
            out.push(cell);
        }
        out
    }

    /// The whole text of a cell: all of a tool's output (up to the host's cap), the
    /// markdown source of an answer.
    pub fn cell_text(&mut self, index: u32) -> Option<String> {
        self.flush();
        self.state.cells.get(index as usize).map(|c| c.text.clone())
    }

    #[cfg(test)]
    pub(crate) fn wire_cells(&mut self) -> Vec<Cell> {
        self.flush();
        (0..self.state.cells.len())
            .map(|i| {
                let mut c = wire_cell(i, &self.state.cells[i], &self.overlay[i]);
                c.version = self.sent.get(i).map_or(0, |s| s.version);
                c
            })
            .collect()
    }
}

fn len_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn changed_file(c: &FileChangeSummary) -> ChangedFile {
    ChangedFile {
        path: c.path.clone(),
        created: c.created,
        added: c.added,
        removed: c.removed,
        edits: c.edits,
    }
}

fn placeholder_status() -> Status {
    Status {
        busy: false,
        phase: wire::Phase::Idle,
        phase_label: None,
        phase_since_ms: 0,
        reading: None,
        mode: Default::default(),
        model: String::new(),
        reasoning: None,
        reasoning_control: None,
        meter: Default::default(),
        stats: Default::default(),
        last_turn: None,
        server: None,
        loading: None,
    }
}

// ---------------------------------------------------------------------------------------
// The task and the registry
// ---------------------------------------------------------------------------------------

enum Cmd {
    /// The attach reply is queued: updates may follow.
    Start,
    Cells {
        before: u32,
        limit: u32,
        reply: oneshot::Sender<Vec<Cell>>,
        /// Dropped once the page's reply is queued; no update goes out before that, so
        /// none can patch a cell the client does not have yet.
        queued: oneshot::Receiver<()>,
    },
    CellText {
        index: u32,
        reply: oneshot::Sender<Option<String>>,
    },
    /// An approval (with whether it was allowed) or a question was answered.
    Answered(RequestId, Option<bool>),
    Pause(bool),
    Stop,
}

struct Entry {
    generation: u64,
    tx: mpsc::UnboundedSender<Cmd>,
}

/// The attached sessions.
#[derive(Default)]
pub(crate) struct Views {
    map: Arc<Mutex<HashMap<SessionId, Entry>>>,
    generation: AtomicU64,
}

impl Views {
    pub fn is_attached(&self, id: &SessionId) -> bool {
        self.map.lock().unwrap().contains_key(id)
    }

    fn sender(&self, id: &SessionId) -> Option<mpsc::UnboundedSender<Cmd>> {
        self.map.lock().unwrap().get(id).map(|e| e.tx.clone())
    }

    /// Attach to a running engine: the state for the reply, and the call that lets updates
    /// follow once that reply is queued. Attaching again replaces the earlier view. `None`
    /// when the engine has stopped.
    pub async fn attach(
        &self,
        engine: &EngineHandle,
        window: u32,
        out: Out,
        visible: watch::Receiver<bool>,
    ) -> Option<(SessionState, impl FnOnce() + Send + 'static)> {
        let (snap, events) = engine.attach().await?;
        let (view, state) = SessionView::new(&snap, window);
        let id = state.id.clone();
        let (tx, rx) = mpsc::unbounded_channel();
        let generation = self.generation.fetch_add(1, Ordering::Relaxed);
        let old = self.map.lock().unwrap().insert(
            id.clone(),
            Entry {
                generation,
                tx: tx.clone(),
            },
        );
        if let Some(old) = old {
            let _ = old.tx.send(Cmd::Stop);
        }
        let map = self.map.clone();
        let task = ViewTask {
            view,
            events,
            cmds: rx,
            out,
            visible,
        };
        tokio::spawn(async move {
            task.run().await;
            let mut m = map.lock().unwrap();
            if m.get(&id).is_some_and(|e| e.generation == generation) {
                m.remove(&id);
            }
        });
        Some((state, move || {
            let _ = tx.send(Cmd::Start);
        }))
    }

    /// Stop the view; the engine keeps running. False when it was not attached.
    pub fn detach(&self, id: &SessionId) -> bool {
        match self.map.lock().unwrap().remove(id) {
            Some(e) => {
                let _ = e.tx.send(Cmd::Stop);
                true
            }
            None => false,
        }
    }

    pub fn detach_all(&self) {
        for (_, e) in self.map.lock().unwrap().drain() {
            let _ = e.tx.send(Cmd::Stop);
        }
    }

    /// A page of older cells, and the handle to drop once its reply is queued. `None`
    /// when the session is not attached.
    pub async fn cells(
        &self,
        id: &SessionId,
        before: u32,
        limit: u32,
    ) -> Option<(Vec<Cell>, oneshot::Sender<()>)> {
        let tx = self.sender(id)?;
        let (reply, wait) = oneshot::channel();
        let (queued, hold) = oneshot::channel();
        tx.send(Cmd::Cells {
            before,
            limit,
            reply,
            queued: hold,
        })
        .ok()?;
        Some((wait.await.ok()?, queued))
    }

    /// `None` when the session is not attached; `Some(None)` when there is no such cell.
    pub async fn cell_text(&self, id: &SessionId, index: u32) -> Option<Option<String>> {
        let tx = self.sender(id)?;
        let (reply, wait) = oneshot::channel();
        tx.send(Cmd::CellText { index, reply }).ok()?;
        wait.await.ok()
    }

    /// The user answered `request`: drop it from `pending` now rather than when the engine
    /// moves on.
    pub fn answered(&self, id: &SessionId, request: RequestId) {
        if let Some(tx) = self.sender(id) {
            let _ = tx.send(Cmd::Answered(request, None));
        }
    }

    /// The user answered the approval `request`: [`Self::answered`], and when `allowed` the
    /// call shows as running at once, in the same update.
    pub fn decided(&self, id: &SessionId, request: RequestId, allowed: bool) {
        if let Some(tx) = self.sender(id) {
            let _ = tx.send(Cmd::Answered(request, Some(allowed)));
        }
    }

    /// Hold back a session's cell patches while its terminal view is open (package R3),
    /// still sending its status, pending, todos and changes, and catch the cells up in one
    /// update when released. False when the session is not attached.
    pub fn set_paused(&self, id: &SessionId, paused: bool) -> bool {
        self.sender(id)
            .is_some_and(|tx| tx.send(Cmd::Pause(paused)).is_ok())
    }
}

struct ViewTask {
    view: SessionView,
    events: mpsc::UnboundedReceiver<Event>,
    cmds: mpsc::UnboundedReceiver<Cmd>,
    out: Out,
    visible: watch::Receiver<bool>,
}

impl ViewTask {
    /// Fold in what is queued, up to [`DRAIN`] events. False once the engine is gone.
    fn drain(&mut self, dirty: &mut Option<Urgency>) -> bool {
        for _ in 0..DRAIN {
            match self.events.try_recv() {
                Ok(e) => mark(dirty, self.view.apply(&e)),
                Err(mpsc::error::TryRecvError::Empty) => return true,
                Err(mpsc::error::TryRecvError::Disconnected) => return false,
            }
        }
        true
    }

    async fn run(mut self) {
        let mut started = false;
        // Cell patches are held back (the terminal view is open).
        let mut paused = false;
        let mut hold: Option<oneshot::Receiver<()>> = None;
        let mut dirty: Option<Urgency> = None;
        let mut last_emit: Option<Instant> = None;
        let mut reserving: Option<Reserve> = None;
        let mut in_flight: Option<oneshot::Receiver<()>> = None;
        let mut engine_open = true;
        loop {
            let shown = started && hold.is_none() && *self.visible.borrow();
            if !shown {
                reserving = None;
            }
            let now = Instant::now();
            let due = match dirty {
                Some(u) if shown && in_flight.is_none() && reserving.is_none() => {
                    Some(last_emit.map_or(now, |t| t + u.interval()))
                }
                _ => None,
            };
            if due.is_some_and(|d| d <= now) {
                reserving = Some(self.out.reserve());
            }
            let wake = due.filter(|d| *d > now);
            if !engine_open && in_flight.is_none() && !(shown && dirty.is_some()) {
                break;
            }
            tokio::select! {
                biased;
                cmd = self.cmds.recv() => match cmd {
                    None | Some(Cmd::Stop) => break,
                    Some(Cmd::Start) => started = true,
                    Some(Cmd::Pause(p)) => {
                        self.view.pause_cells(p);
                        if paused && !p {
                            // The cells catch up.
                            mark(&mut dirty, Some(Urgency::Major));
                        }
                        paused = p;
                    }
                    Some(Cmd::Cells { before, limit, reply, queued }) => {
                        let _ = reply.send(self.view.cells(before, limit));
                        hold = Some(queued);
                    }
                    Some(Cmd::CellText { index, reply }) => {
                        let _ = reply.send(self.view.cell_text(index));
                    }
                    Some(Cmd::Answered(r, allowed)) => {
                        if self.view.answered(r, allowed) {
                            mark(&mut dirty, Some(Urgency::Major));
                        }
                    }
                },
                permit = async { reserving.as_mut().expect("reserving").await }, if reserving.is_some() => {
                    reserving = None;
                    let Some(permit) = permit else { break };
                    engine_open &= self.drain(&mut dirty);
                    dirty = None;
                    if let Some(u) = self.view.update() {
                        in_flight = Some(permit.send(Notification::SessionUpdate(u).to_line()));
                        last_emit = Some(Instant::now());
                    } else if paused {
                        // Only held-back cells changed: look again after the usual
                        // interval, not on every event of the stream.
                        last_emit = Some(Instant::now());
                    }
                }
                _ = async { in_flight.as_mut().expect("in flight").await }, if in_flight.is_some() => {
                    in_flight = None;
                }
                _ = async { hold.as_mut().expect("held").await }, if hold.is_some() => {
                    hold = None;
                }
                ev = self.events.recv(), if engine_open => match ev {
                    Some(e) => {
                        mark(&mut dirty, self.view.apply(&e));
                        engine_open &= self.drain(&mut dirty);
                    }
                    None => engine_open = false,
                },
                changed = self.visible.changed() => {
                    if changed.is_err() {
                        break;
                    }
                }
                _ = tokio::time::sleep_until(wake.unwrap_or(now)), if wake.is_some() => {}
            }
        }
    }
}
