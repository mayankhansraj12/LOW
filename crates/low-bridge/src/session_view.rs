//! One view task per attached session (package R1): it holds the session's
//! `low_view` state and the engine's event receiver, folds events in, and emits at most one
//! `session.update` every 33 ms (250 ms when only reading progress changed). It reserves a
//! writer slot before building an update, so a slow client gets the latest state once
//! instead of a backlog, and it never wakes up when nothing happens.
//!
//! [`SessionView`] is the pure part (state in, updates out), used by the task and by the
//! property test in `patch.rs`; [`Views`] is the registry of running tasks.
//!
//! A view is built on a blocking thread (a long session's replay takes milliseconds). A
//! session the app keeps but does not show is parked (`session.visible`): its task folds
//! events in as it does while the window is hidden and sends nothing; shown again, one
//! update brings what changed, when anything did. A view parked for as long as the host
//! keeps an idle engine ([`low_core::host::Host::hibernate_after`]) stops itself.
//!
//! What the view adds to `low_view::AppState`:
//! - a reasoning cell stops streaming when the next block begins, and carries how long it
//!   took (`elapsed_ms`): as long as it streamed, when it began while attached (the client
//!   has that time already, so the commit sends no second one), else as the engine timed it
//!   (`Shown.reasoning_ms` of the answer, also for answers replayed from the log);
//! - user cells replayed from a session log get their transcript item back, so the app
//!   can rewind to them;
//! - an answered approval or question leaves `pending` at once (and an allowed call shows
//!   as running), and so does a question whose tool call ended;
//! - the local server's status, which `AppState` does not keep: `server` once it is ready
//!   (gone when it stops, or the session moves to another model), and `loading` with the
//!   memory words while it loads;
//! - each answer to `Op::RewindPreview`, sent once in the next update (`rewind_preview`);
//! - the sub-agents (plan-parallel-agents 3.5): each node with its `task` cell, sent when it
//!   changed (`agents`), the steps that started or changed (`agent_steps`), the `task` call
//!   an approval comes from (`call`), and one sub-agent in full for `session.agent`;
//! - the background commands (plan-windows-shell 2.3): each node with its `bash` cell, sent
//!   when it changed (`processes`), how many run (`status.processes`), and one node for
//!   `session.process_output`.
//!
//! A sub-agent's transcript (`session.agent_attach`) is a view of its own, addressed by the
//! sub-agent's session id: a guest of its parent's view. It is read-only: its requests are
//! answered in the parent's chat, so it never shows them as pending. A running one's folds
//! in the child engine's events and, when that engine stops, says once that nothing runs
//! any more and stays for paging; a finished one's is its log read, and sends no update.
//! Either stays until it is detached, or its parent is, or another sub-agent's view of the
//! same parent replaces it.

use crate::md;
use crate::patch::{self, Sent, len32};
use crate::stdio::{Out, Reserve};
use crate::wire::{
    self, AgentSteps, AgentView, Cell, CellKind, CellPatch, ChangedFile, DiffKind, DiffLine,
    LoadingInfo, Notification, PendingView, ProcessView, SessionState, SessionUpdate, Status,
    TOOL_TEXT_TAIL, Tok,
};
use low_core::attach::Store;
use low_core::engine::EngineHandle;
use low_types::{
    AgentNode, AgentStep, BlobId, ContentBlock, Event, FileCard, FileChangeSummary, FileState,
    ItemId, Origin, Pending, Pin, PreviewKind, ProcessNode, QueuedMessage, RequestId, ServerEvent,
    ServerStatus, SessionId, Snapshot, Todo, TranscriptItem,
};
use low_view::AppState;
use low_view::agents::Trace;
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
    reasoning(c.kind).then_some(ov.elapsed).flatten()
}

/// A cell a thinking block streams into: reasoning, or a progress note.
fn reasoning(kind: vs::CellKind) -> bool {
    matches!(kind, vs::CellKind::Thinking | vs::CellKind::Note)
}

/// Fill in what the store says of each card: its thumbnail, or that the file is gone.
fn fill_cards(cards: &mut [FileCard], store: &Store) {
    for card in cards {
        if store.has(&card.blob) {
            card.thumb = store
                .thumb_path(&card.blob)
                .map(|p| p.display().to_string());
            card.state = None;
        } else {
            card.thumb = None;
            card.state = Some(if store.is_removed(&card.blob) {
                FileState::Removed
            } else {
                FileState::Missing
            });
        }
    }
}

/// The wire form of a cell, with version 0 (the caller sets it). `files` fills in its
/// file cards.
fn wire_cell(index: usize, c: &vs::Cell, ov: &Overlay, files: Option<&Store>) -> Cell {
    let (kind, level) = match c.kind {
        vs::CellKind::User => (CellKind::User, None),
        vs::CellKind::Assistant => (CellKind::Assistant, None),
        vs::CellKind::Thinking => (CellKind::Thinking, None),
        vs::CellKind::Note => (CellKind::Note, None),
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
        handle: c.handle.map(|h| h.to_string()),
        images: c.images,
        steered: c.steered,
        index: u32::try_from(index).unwrap_or(u32::MAX),
        version: 0,
        kind,
        level,
        title: c.title.clone(),
        text,
        text_len: len32(&c.text),
        blocks: if kind == CellKind::Assistant {
            md::blocks(c.md())
        } else {
            Vec::new()
        },
        streaming: streaming(c, ov),
        item: c.item,
        summary: c.summary.clone(),
        elapsed_ms: elapsed(c, ov),
        attachments: c.attachments.clone(),
        // Only when `text` is a tail, so the client cannot count them itself, and once the
        // call ends: while it streams the count changes with every line.
        lines: (kind == CellKind::Tool && !streaming(c, ov) && c.text.len() > TOOL_TEXT_TAIL)
            .then_some(c.lines),
        label: c.label.clone(),
        search: c.search.clone().map(Box::new),
        sources: c.sources.clone().into_boxed_slice(),
        files: {
            let mut cards = c.files.clone().into_boxed_slice();
            if let Some(store) = files {
                fill_cards(&mut cards, store);
            }
            cards
        },
        process: c.process.clone(),
        call: (kind == CellKind::Tool).then(|| c.call.clone()).flatten(),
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
            // A sub-agent's request carries its parent's `task` call.
            call: r.agent.as_ref().map(|_| r.call.id.clone()),
            id: r.id,
            title: r.title.clone(),
            label: r.label.clone(),
            kind: r.kind,
            preview_kind: r.preview_kind,
            preview: match (&r.preview, r.preview_kind) {
                (None, _) => Vec::new(),
                // No classes on previews until `chat_tools_approval.jsonl` is re-blessed
                // with them (plan-finish C0); the apps colour them as before.
                (Some(diff), PreviewKind::Diff) => diff_lines(diff, None),
                (Some(text), _) => text
                    .lines()
                    .map(|l| DiffLine {
                        c: None,
                        k: DiffKind::Ctx,
                        t: l.to_string(),
                        o: None,
                        n: None,
                    })
                    .collect(),
            },
            risk: r.risk.clone(),
            suggested_rule: r.suggested_rule.clone(),
            scopes: r.scopes.clone(),
            rules: r.rules.clone(),
            why: r.why.clone(),
            agent: r.agent.clone(),
        },
        Pending::Ask(a) => PendingView::Ask {
            id: a.id,
            question: a.question.clone(),
            options: a.options.clone(),
        },
    }
}

/// A unified diff as [`DiffLine`]s, with old and new line numbers from the hunk headers.
/// Lines outside a hunk (file headers, notes) are `meta`. With the file's `path`, the
/// `ctx`, `add` and `del` lines carry syntax classes ([`classify`]).
pub(crate) fn diff_lines(unified: &str, path: Option<&str>) -> Vec<DiffLine> {
    let mut out = diff_lines_plain(unified);
    if let Some(path) = path {
        classify(&mut out, path);
    }
    out
}

/// Fill `c` on the code lines of a diff of `path` (D2-17): each side is highlighted as
/// the file it is (context and removed lines the old side, context and added lines the
/// new), so a string or comment that spans lines stays right, and each line gets its runs
/// over its UTF-8 bytes. Nothing for a language the highlighter does not know, or a side
/// longer than it highlights.
pub(crate) fn classify(lines: &mut [DiffLine], path: &str) {
    use low_view::highlight::{self, Class};
    if !highlight::known(path) {
        return;
    }
    let tok = |c: Class| match c {
        Class::Plain => None,
        Class::Keyword => Some(Tok::Keyword),
        Class::String => Some(Tok::String),
        Class::Number => Some(Tok::Number),
        Class::Type => Some(Tok::Type),
        Class::Func => Some(Tok::Func),
        Class::Comment => Some(Tok::Comment),
        Class::Punct => Some(Tok::Punct),
    };
    for old in [true, false] {
        let side: Vec<usize> = (0..lines.len())
            .filter(|&i| match lines[i].k {
                DiffKind::Ctx => true,
                DiffKind::Del => old,
                DiffKind::Add => !old,
                DiffKind::Hunk | DiffKind::Meta => false,
            })
            .collect();
        if side.is_empty() || side.len() > highlight::MAX_LINES {
            continue;
        }
        let code = side
            .iter()
            .map(|&i| lines[i].t.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let tokens = highlight::highlight(path, &code);
        for (row, &i) in highlight::by_line(&code, &tokens).iter().zip(&side) {
            // Context lines take the new side's classes.
            if old && lines[i].k == DiffKind::Ctx {
                continue;
            }
            let mut runs: Vec<(u32, Option<Tok>)> = Vec::new();
            for t in row {
                let len = u32::try_from(t.end - t.start).unwrap_or(u32::MAX);
                let class = tok(t.class);
                match runs.last_mut() {
                    Some((n, c)) if *c == class => *n += len,
                    _ => runs.push((len, class)),
                }
            }
            lines[i].c = (!runs.is_empty()).then_some(runs);
        }
    }
}

fn diff_lines_plain(unified: &str) -> Vec<DiffLine> {
    fn range(s: &str) -> (u32, u32) {
        let s = &s[1..];
        let (start, count) = s.split_once(',').unwrap_or((s, "1"));
        (start.parse().unwrap_or(0), count.parse().unwrap_or(0))
    }
    let line = |k: DiffKind, t: &str, o: Option<u32>, n: Option<u32>| DiffLine {
        c: None,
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

/// How long each reasoning cell an answer shows took, as the engine timed its blocks
/// (`Shown.reasoning_ms`), in the order the cells come: one per reasoning block with text.
/// `None` for each when the times do not match the blocks.
fn reasoning_times(item: &TranscriptItem) -> Vec<Option<u64>> {
    let blocks: Vec<bool> = item
        .message
        .content
        .iter()
        .filter_map(|b| match b {
            ContentBlock::Thinking { text, .. } => Some(!text.trim().is_empty()),
            _ => None,
        })
        .collect();
    let shown = blocks.iter().filter(|b| **b).count();
    let ms = &item.shown.reasoning_ms;
    if ms.len() == blocks.len() {
        blocks
            .iter()
            .zip(ms)
            .filter(|(b, _)| **b)
            .map(|(_, m)| Some(*m))
            .collect()
    } else if ms.len() == shown {
        ms.iter().map(|m| Some(*m)).collect()
    } else {
        vec![None; shown]
    }
}

/// Give replayed reasoning cells the times the engine kept for them.
fn restore_reasoning(state: &AppState, overlay: &mut [Overlay], snap: &Snapshot) {
    let times: Vec<Option<u64>> = snap
        .items
        .iter()
        .filter(|i| i.origin == Origin::Assistant)
        .flat_map(reasoning_times)
        .collect();
    let cells: Vec<usize> = (0..state.cells.len())
        .filter(|&i| reasoning(state.cells[i].kind) && !state.cells[i].streaming)
        .collect();
    if cells.len() != times.len() {
        return;
    }
    for (i, t) in cells.into_iter().zip(times) {
        if t.is_some() {
            overlay[i].elapsed = t;
        }
    }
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
    /// The engine's last answer to `Op::RewindPreview` (with its notes), until an update
    /// carries it.
    rewind_preview: Option<(ItemId, Vec<FileChangeSummary>, Vec<String>)>,
    server: Option<ServerStatus>,
    /// The session's local model loads.
    loading: Option<LoadingInfo>,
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
    /// The attached files' store, for the cards' thumbnails and whether a file is gone.
    files: Option<Arc<Store>>,
    /// The sub-agents' nodes as the client holds them.
    sent_agents: Vec<AgentView>,
    /// Each sub-agent's steps as the client holds them, by its `task` call.
    sent_steps: HashMap<String, Vec<AgentStep>>,
    /// The background commands as the client holds them.
    sent_processes: Vec<ProcessView>,
    /// The `task` calls' prompts, from the answers that made them.
    prompts: HashMap<String, String>,
    /// A sub-agent's view (`session.agent_attach`): its requests are never pending here.
    guest: bool,
}

/// One sub-agent as the view holds it, for `session.agent`.
#[derive(Clone, Debug)]
pub(crate) struct AgentFound {
    pub node: AgentNode,
    pub prompt: Option<String>,
    /// Its steps, when this process saw them (it runs, or ran, here); `None` when they are
    /// to be read from its log.
    pub steps: Option<Vec<AgentStep>>,
}

/// The `task` calls of an answer, with their prompts.
fn task_prompts(item: &TranscriptItem) -> impl Iterator<Item = (String, String)> + '_ {
    item.message.content.iter().filter_map(|b| match b {
        ContentBlock::ToolUse {
            id, name, input, ..
        } if name == "task" => input
            .get("prompt")
            .and_then(|p| p.as_str())
            .map(|p| (id.clone(), p.to_string())),
        _ => None,
    })
}

impl SessionView {
    /// The view of a session just attached, and the state the attach reply carries: the
    /// last `window` cells.
    #[cfg(test)]
    pub fn new(snap: &Snapshot, window: u32) -> (Self, SessionState) {
        Self::build(snap, window, None, false)
    }

    /// [`Self::new`], with the store the cards are filled from; a sub-agent's view when
    /// `guest` (`session.agent_attach`, from its own engine's snapshot or its log), which
    /// leaves out the requests it waits on, now and later: the parent's chat answers them,
    /// under the parent's ids.
    fn build(
        snap: &Snapshot,
        window: u32,
        files: Option<Arc<Store>>,
        guest: bool,
    ) -> (Self, SessionState) {
        let mut state = AppState::new(snap, false);
        if guest {
            state.pending.clear();
        }
        restore_items(&mut state, snap);
        let n = state.cells.len();
        let live = (0..n)
            .filter(|&i| reasoning(state.cells[i].kind) && state.cells[i].streaming)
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
            loading: None,
            asks: Vec::new(),
            ask_call: None,
            deferred: None,
            cells_paused: false,
            files,
            sent_agents: Vec::new(),
            sent_steps: HashMap::new(),
            sent_processes: Vec::new(),
            prompts: snap
                .items
                .iter()
                .filter(|i| i.origin == Origin::Assistant)
                .flat_map(task_prompts)
                .collect(),
            guest,
            state,
        };
        view.sync_overlay();
        restore_reasoning(&view.state, &mut view.overlay, snap);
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
                let mut cell = wire_cell(i, c, ov, view.files.as_deref());
                cell.version = version;
                view.sent.push(Sent::held(c.version, &cell, &c.text));
                cells.push(cell);
            }
        }
        view.sent_status = view.status();
        // The client asks for a sub-agent's steps (`session.agent`) and applies the
        // changes after this on top.
        view.sent_agents = view.agent_views();
        view.sent_steps = view
            .state
            .agents
            .iter()
            .map(|e| (e.node.call.clone(), e.steps.clone()))
            .collect();
        view.sent_processes = view.process_views();
        let attached = SessionState {
            processes: view.sent_processes.clone(),
            agents: view.sent_agents.clone(),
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
            // `dispatch::attach` fills in the user's commands.
            commands: Vec::new(),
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
            // The new model's server is not the old one's.
            Event::ModelChanged { .. } => {
                self.server = None;
                self.loading = None;
            }
            Event::RewindPreview { to, files, notes } => {
                self.rewind_preview = Some((*to, files.clone(), notes.clone()));
            }
            Event::ItemCommitted(item) if item.origin == Origin::Assistant => {
                self.prompts.extend(task_prompts(item));
            }
            _ => {}
        }
        // The reasoning cells an answer streamed, to give them the engine's times.
        let answer = match ev {
            Event::ItemCommitted(item)
                if item.origin == Origin::Assistant && !item.shown.reasoning_ms.is_empty() =>
            {
                let streamed: Vec<usize> = (0..self.state.cells.len())
                    .filter(|&i| {
                        let c = &self.state.cells[i];
                        reasoning(c.kind) && c.streaming
                    })
                    .collect();
                Some((item, streamed, self.state.cells.len()))
            }
            _ => None,
        };
        self.state.apply(ev);
        if self.guest {
            // Answered in the parent's chat, not here.
            self.state.pending.clear();
        }
        if let Some(i) = cut_at {
            self.truncate = Some(self.truncate.map_or(i, |t| t.min(i)));
            self.overlay.truncate(i);
            self.live.retain(|&j| j < i);
        }
        if matches!(ev, Event::TurnFinished { .. }) {
            // Nothing waits for the user once a turn is over.
            self.state.pending.clear();
            self.asks.clear();
            self.loading = None;
        }
        self.sync_overlay();
        if let Some((item, streamed, before)) = answer {
            self.timed(item, streamed, before);
        }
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

    /// The engine behind a sub-agent's view stopped: nothing runs any more, as its turn's
    /// end would say (without counting a turn). False when it said so already.
    pub fn ended(&mut self) -> bool {
        self.flush();
        if !self.state.busy && !self.state.cells.iter().any(|c| c.streaming) {
            return false;
        }
        let (stats, last_turn) = (self.state.stats.clone(), self.state.last_turn.clone());
        self.state.apply(&Event::TurnFinished {
            reason: low_types::StopReason::EndTurn,
            stats: Default::default(),
        });
        (self.state.stats, self.state.last_turn) = (stats, last_turn);
        self.state.pending.clear();
        self.asks.clear();
        self.loading = None;
        self.sync_overlay();
        true
    }

    /// Give the reasoning cells of the answer `item` the engine's times: those that
    /// streamed (`streamed`), else the one cell the commit added after `before`. A cell
    /// that began streaming while attached keeps the time it was seen to take: the client
    /// has it already, and the engine's own clock differs from it by a few milliseconds,
    /// which would only send the same cell again.
    fn timed(&mut self, item: &TranscriptItem, streamed: Vec<usize>, before: usize) {
        let times = reasoning_times(item);
        let cells = if streamed.is_empty() {
            (before..self.state.cells.len())
                .filter(|&i| reasoning(self.state.cells[i].kind))
                .collect()
        } else {
            streamed
        };
        let watched = |ov: &Overlay| ov.since.is_some() && ov.elapsed.is_some();
        if cells.len() == times.len() {
            for (i, t) in cells.into_iter().zip(times) {
                if t.is_some()
                    && let Some(ov) = self.overlay.get_mut(i)
                    && !watched(ov)
                {
                    ov.elapsed = t;
                }
            }
        } else if cells.len() == 1 && times.iter().all(Option::is_some) {
            // All the reasoning in one cell: all its time.
            if let Some(ov) = self.overlay.get_mut(cells[0])
                && !watched(ov)
            {
                ov.elapsed = Some(times.iter().flatten().sum());
            }
        }
    }

    fn server_event(&mut self, e: &ServerEvent) {
        match e {
            ServerEvent::Loading { model } => {
                self.loading = Some(LoadingInfo {
                    eta_ms: None,
                    progress: None,
                    stage: None,
                    model: model.clone(),
                    needed_mb: None,
                    budget_mb: None,
                });
                // Not answering until it is ready: `loading` says so meanwhile.
                self.server = None;
            }
            ServerEvent::Ready { ctx, port } => {
                let model = match &self.loading {
                    Some(l) => l.model.clone(),
                    None => {
                        let m = &self.state.model;
                        m.strip_prefix("local/").unwrap_or(m).to_string()
                    }
                };
                let s = self.server.get_or_insert(ServerStatus {
                    model,
                    port: *port,
                    ctx: *ctx,
                    ready: true,
                });
                (s.ctx, s.port, s.ready) = (*ctx, *port, true);
                self.loading = None;
            }
            // Stopped, failed or gone: no server, and nothing loads.
            ServerEvent::Exited { .. } => {
                self.server = None;
                self.loading = None;
            }
            // What the server projects it needs, against the memory a local model may use
            // (the host's hub says the budget there).
            ServerEvent::Projection {
                needed_mib,
                free_mib,
            } => {
                if let Some(l) = self.loading.as_mut() {
                    l.needed_mb = Some(*needed_mib);
                    l.budget_mb = Some(*free_mib);
                }
            }
            // The load sequence: the stage reached, and the share and time left when the
            // host has a recorded load to measure against.
            ServerEvent::Stage {
                stage,
                progress,
                eta_ms,
            } => {
                if let Some(l) = self.loading.as_mut() {
                    l.stage = Some(*stage);
                    l.progress = *progress;
                    l.eta_ms = *eta_ms;
                }
            }
            ServerEvent::Log { .. } => {}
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
            let live = reasoning(c.kind) && c.streaming;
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
            profile: s.profile.clone(),
            vision: s.vision,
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
            loading: self.loading.clone(),
            compacting: s.compaction.is_some(),
            problem: s.problem.clone(),
            auto_allowed: s.auto_allowed,
            modes: s.modes.clone(),
            billing: s.billing,
            price: s.price.clone(),
            pdf: s.inputs.as_ref().map(|i| i.pdf),
            inputs: s.inputs.clone().map(Box::new),
            agents_off: s.agents_off,
            processes: len_u32(s.running_processes()),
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
        let rewind_preview =
            self.rewind_preview
                .take()
                .map(|(to, files, notes)| wire::RewindPreview {
                    to,
                    files: files.iter().map(changed_file).collect(),
                    notes,
                });
        let (agents, agent_steps) = self.agent_changes();
        let processes = self.process_changes();
        if truncate.is_none()
            && patches.is_empty()
            && status.is_none()
            && pending.is_none()
            && todos.is_none()
            && changes.is_none()
            && pins.is_none()
            && queued.is_none()
            && rewind_preview.is_none()
            && agents.is_none()
            && agent_steps.is_none()
            && processes.is_none()
        {
            return None;
        }
        self.seq += 1;
        Some(SessionUpdate {
            processes,
            agent_steps,
            agents,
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

    /// Every sub-agent of the session in wire form, in order, each with its `task` cell.
    fn agent_views(&self) -> Vec<AgentView> {
        self.state
            .agents
            .iter()
            .map(|e| AgentView {
                node: e.node.clone(),
                cell: e
                    .cell
                    .or_else(|| {
                        self.state.cells.iter().position(|c| {
                            c.kind == vs::CellKind::Tool && c.call.as_deref() == Some(&e.node.call)
                        })
                    })
                    .map(len_u32),
            })
            .collect()
    }

    /// Every background command of the session in wire form, in order, each with the
    /// `bash` cell that started it.
    fn process_views(&self) -> Vec<ProcessView> {
        self.state
            .processes
            .iter()
            .map(|p| ProcessView {
                node: p.clone(),
                cell: self
                    .state
                    .cells
                    .iter()
                    .rposition(|c| {
                        c.kind == vs::CellKind::Tool && c.call.as_deref() == Some(&p.call)
                    })
                    .map(len_u32),
            })
            .collect()
    }

    /// The background commands that started or changed since the last update; `None`
    /// when none did.
    fn process_changes(&mut self) -> Option<Vec<ProcessView>> {
        if self.state.processes.is_empty() && self.sent_processes.is_empty() {
            return None;
        }
        let views = self.process_views();
        let changed: Vec<ProcessView> = views
            .iter()
            .filter(|v| !self.sent_processes.contains(v))
            .cloned()
            .collect();
        self.sent_processes = views;
        (!changed.is_empty()).then_some(changed)
    }

    /// The background command `id` (`b1`), for `session.process_output`; `None` when the
    /// session has none of that id.
    pub fn process(&mut self, id: &str) -> Option<ProcessNode> {
        self.flush();
        self.state.process(id).cloned()
    }

    /// The nodes that changed since the last update, and the steps that started or
    /// changed; `None` for each when nothing did.
    fn agent_changes(&mut self) -> (Option<Vec<AgentView>>, Option<Vec<AgentSteps>>) {
        if self.state.agents.is_empty() && self.sent_agents.is_empty() {
            return (None, None);
        }
        let views = self.agent_views();
        let nodes: Vec<AgentView> = views
            .iter()
            .filter(|v| !self.sent_agents.contains(v))
            .cloned()
            .collect();
        self.sent_agents = views;
        let mut steps = Vec::new();
        for e in self.state.agents.iter() {
            let sent = self.sent_steps.entry(e.node.call.clone()).or_default();
            let changed: Vec<AgentStep> = e
                .steps
                .iter()
                .filter(|s| !sent.contains(s))
                .cloned()
                .collect();
            if !changed.is_empty() {
                sent.clone_from(&e.steps);
                steps.push(AgentSteps {
                    call: e.node.call.clone(),
                    steps: changed,
                });
            }
        }
        // A rewind or `/clear` dropped some: the client drops them with the cells.
        let agents = &self.state.agents;
        self.sent_steps.retain(|call, _| agents.get(call).is_some());
        (
            (!nodes.is_empty()).then_some(nodes),
            (!steps.is_empty()).then_some(steps),
        )
    }

    /// The sub-agent of the `task` call `call`, for `session.agent`; `None` when the
    /// session has none of that call.
    pub fn agent(&mut self, call: &str) -> Option<AgentFound> {
        self.flush();
        let e = self.state.agents.get(call)?;
        // Seen here: what this process has of it, which grows with `agent_steps`.
        let here = e.node.status.is_live() || e.trace == Trace::Live || !e.steps.is_empty();
        Some(AgentFound {
            node: e.node.clone(),
            prompt: e.prompt.clone().or_else(|| self.prompts.get(call).cloned()),
            steps: here.then(|| e.steps.clone()),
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
        let files = self.files.as_deref();
        for i in 0..n {
            let (c, ov) = (&self.state.cells[i], &self.overlay[i]);
            match self.sent.get_mut(i) {
                Some(s) if !s.stale(c.version, streaming(c, ov), elapsed(c, ov)) => {}
                Some(s) => {
                    let mut cell = wire_cell(i, c, ov, files);
                    s.sync(c.version, &mut cell, &c.text, &mut next, &mut patches);
                }
                None => {
                    let mut cell = wire_cell(i, c, ov, files);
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
            let mut cell = wire_cell(i, c, ov, self.files.as_deref());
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

    /// The store no longer has `blob` (it was removed): the cells whose cards name it are
    /// sent again. False when none does.
    pub fn files_changed(&mut self, blob: &BlobId) -> bool {
        let mut any = false;
        for (c, s) in self.state.cells.iter().zip(self.sent.iter_mut()) {
            if c.files.iter().any(|f| f.blob == *blob) {
                // `low_view` did not change the cell: what the client holds is stale all
                // the same.
                s.av = u64::MAX;
                any = true;
            }
        }
        any
    }

    #[cfg(test)]
    pub(crate) fn wire_cells(&mut self) -> Vec<Cell> {
        self.flush();
        (0..self.state.cells.len())
            .map(|i| {
                let mut c = wire_cell(
                    i,
                    &self.state.cells[i],
                    &self.overlay[i],
                    self.files.as_deref(),
                );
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
        hunks: c.hunks,
        deleted: c.deleted,
        binary: c.binary,
        commands: c.commands,
        unkept: c.unkept,
    }
}

fn placeholder_status() -> Status {
    Status {
        profile: None,
        vision: None,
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
        compacting: false,
        problem: None,
        auto_allowed: None,
        modes: Vec::new(),
        billing: None,
        price: None,
        pdf: None,
        inputs: None,
        agents_off: None,
        processes: 0,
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
    Agent {
        call: String,
        reply: oneshot::Sender<Option<AgentFound>>,
    },
    Process {
        id: String,
        reply: oneshot::Sender<Option<ProcessNode>>,
    },
    /// An approval (with whether it was allowed) or a question was answered.
    Answered(RequestId, Option<bool>),
    /// The store no longer has this file.
    Files(BlobId),
    Pause(bool),
    /// Show the view again (`shown`) or park it (`session.visible`). `done` answers once
    /// the task has taken it in, so no update goes out after a park's reply; a view shown
    /// again holds its catch-up update until `queued` is dropped (the reply is queued).
    Show {
        shown: bool,
        done: oneshot::Sender<()>,
        queued: oneshot::Receiver<()>,
    },
    Stop,
}

struct Entry {
    generation: u64,
    tx: mpsc::UnboundedSender<Cmd>,
    /// A sub-agent's view: the session it is a sub-agent of.
    parent: Option<SessionId>,
}

/// What a view folds in.
pub(crate) enum Feed {
    /// A session's engine: the view ends when its events do.
    Engine(mpsc::UnboundedReceiver<Event>),
    /// A running sub-agent's own engine: when its events end, the view says that nothing
    /// runs any more and stays for paging.
    Agent(mpsc::UnboundedReceiver<Event>),
    /// Nothing: a finished sub-agent, read from its log. The view stays for paging.
    Saved,
}

/// The attached sessions, and the sub-agents' views (by the sub-agent's own session id).
#[derive(Default)]
pub(crate) struct Views {
    map: Arc<Mutex<HashMap<SessionId, Entry>>>,
    generation: AtomicU64,
}

/// How long a sub-agent's view would stay parked: it is never parked.
const NEVER: Duration = Duration::from_secs(365 * 24 * 60 * 60);

/// Build a view of `snap` (a sub-agent's, `guest`) on a blocking thread: the replay of a
/// long session takes milliseconds, not to be spent on the reactor's threads. `None` when
/// the runtime shuts down.
async fn build(
    snap: Snapshot,
    window: u32,
    files: Arc<Store>,
    guest: bool,
) -> Option<(SessionView, SessionState)> {
    let built =
        tokio::task::spawn_blocking(move || SessionView::build(&snap, window, Some(files), guest))
            .await;
    match built {
        Ok(built) => Some(built),
        Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        // The runtime shuts down.
        Err(_) => None,
    }
}

/// Stop the sub-agents' views of `parent`.
fn drop_guests(map: &mut HashMap<SessionId, Entry>, parent: &SessionId) {
    map.retain(|_, e| {
        let guest = e.parent.as_ref() == Some(parent);
        if guest {
            let _ = e.tx.send(Cmd::Stop);
        }
        !guest
    });
}

impl Views {
    pub fn is_attached(&self, id: &SessionId) -> bool {
        self.map.lock().unwrap().contains_key(id)
    }

    /// `id` is a sub-agent's view: read-only, and no session of the host.
    pub fn is_guest(&self, id: &SessionId) -> bool {
        self.map
            .lock()
            .unwrap()
            .get(id)
            .is_some_and(|e| e.parent.is_some())
    }

    fn sender(&self, id: &SessionId) -> Option<mpsc::UnboundedSender<Cmd>> {
        self.map.lock().unwrap().get(id).map(|e| e.tx.clone())
    }

    /// Attach to a running engine: the state for the reply, and the call that lets updates
    /// follow once that reply is queued. Attaching again replaces the earlier view. `None`
    /// when the engine has stopped. A view parked for `park_after` stops itself.
    pub async fn attach(
        &self,
        engine: &EngineHandle,
        window: u32,
        out: Out,
        visible: watch::Receiver<bool>,
        files: Arc<Store>,
        park_after: Duration,
    ) -> Option<(SessionState, impl FnOnce() + Send + 'static)> {
        let (snap, events) = engine.attach().await?;
        let (view, state) = build(snap, window, files, false).await?;
        let start = self.spawn(view, Feed::Engine(events), out, visible, park_after, None);
        Some((state, start))
    }

    /// Serve a sub-agent of `parent` as a view of its own, addressed by its own session id
    /// (`snap.session.id`), from its engine's snapshot and events (`Feed::Agent`) or its
    /// log (`Feed::Saved`): the state for the reply, and the call that lets updates follow
    /// once it is queued. It replaces the parent's earlier sub-agent view. `None` when the
    /// runtime shuts down.
    #[allow(clippy::too_many_arguments)]
    pub async fn attach_agent(
        &self,
        parent: &SessionId,
        snap: Snapshot,
        feed: Feed,
        window: u32,
        out: Out,
        visible: watch::Receiver<bool>,
        files: Arc<Store>,
    ) -> Option<(SessionState, impl FnOnce() + Send + 'static)> {
        let (view, state) = build(snap, window, files, true).await?;
        self.detach_guests(parent);
        // Never parked: `session.visible` is not for it.
        let start = self.spawn(view, feed, out, visible, NEVER, Some(parent.clone()));
        Some((state, start))
    }

    /// Run `view` as its session's attached view, in place of an earlier one: the call that
    /// lets updates follow once the attach reply is queued. `parent`: a sub-agent's view,
    /// of that session.
    fn spawn(
        &self,
        view: SessionView,
        feed: Feed,
        out: Out,
        visible: watch::Receiver<bool>,
        park_after: Duration,
        parent: Option<SessionId>,
    ) -> impl FnOnce() + Send + 'static {
        let id = view.id.clone();
        let (tx, rx) = mpsc::unbounded_channel();
        let generation = self.generation.fetch_add(1, Ordering::Relaxed);
        let guest = parent.is_some();
        let old = self.map.lock().unwrap().insert(
            id.clone(),
            Entry {
                generation,
                tx: tx.clone(),
                parent,
            },
        );
        if let Some(old) = old {
            let _ = old.tx.send(Cmd::Stop);
        }
        let map = self.map.clone();
        let (events, linger, keep) = match feed {
            Feed::Engine(events) => (events, false, None),
            Feed::Agent(events) => (events, true, None),
            // Its own sender, so its stream never ends.
            Feed::Saved => {
                let (keep, events) = mpsc::unbounded_channel();
                (events, true, Some(keep))
            }
        };
        let task = ViewTask {
            view,
            events,
            _keep: keep,
            linger,
            said_ended: false,
            cmds: rx,
            out,
            visible,
            park_after,
        };
        tokio::spawn(async move {
            task.run().await;
            let mut m = map.lock().unwrap();
            if m.get(&id).is_some_and(|e| e.generation == generation) {
                m.remove(&id);
                // A session's view that ended by itself takes its sub-agent's with it.
                if !guest {
                    drop_guests(&mut m, &id);
                }
            }
        });
        move || {
            let _ = tx.send(Cmd::Start);
        }
    }

    /// Stop the view, and the sub-agents' views of the session; the engine keeps running.
    /// False when it was not attached.
    pub fn detach(&self, id: &SessionId) -> bool {
        let mut map = self.map.lock().unwrap();
        drop_guests(&mut map, id);
        match map.remove(id) {
            Some(e) => {
                let _ = e.tx.send(Cmd::Stop);
                true
            }
            None => false,
        }
    }

    /// Stop the sub-agents' views of `parent` (one at most: attaching another replaces it).
    pub fn detach_guests(&self, parent: &SessionId) {
        drop_guests(&mut self.map.lock().unwrap(), parent);
    }

    /// Park the session's view, or show it again (`session.visible`). `None` when it is not
    /// attached (a parked view stops itself in time); else the handle to drop once the
    /// reply is queued. Parked, the view sends nothing from the moment this returns; shown
    /// again, one update with what changed while it was parked follows the reply, when
    /// anything did. Parking a parked view keeps the time it stops at.
    pub async fn set_shown(&self, id: &SessionId, shown: bool) -> Option<oneshot::Sender<()>> {
        if self.is_guest(id) {
            return None;
        }
        let tx = self.sender(id)?;
        let (done, taken) = oneshot::channel();
        let (queued, hold) = oneshot::channel();
        tx.send(Cmd::Show {
            shown,
            done,
            queued: hold,
        })
        .ok()?;
        taken.await.ok()?;
        Some(queued)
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

    /// `None` when the session is not attached; `Some(None)` when it has no sub-agent of
    /// the `task` call `call`.
    pub async fn agent(&self, id: &SessionId, call: &str) -> Option<Option<AgentFound>> {
        let tx = self.sender(id)?;
        let (reply, wait) = oneshot::channel();
        tx.send(Cmd::Agent {
            call: call.to_string(),
            reply,
        })
        .ok()?;
        wait.await.ok()
    }

    /// `None` when the session is not attached; `Some(None)` when it has no background
    /// command `proc`.
    pub async fn process(&self, id: &SessionId, proc: &str) -> Option<Option<ProcessNode>> {
        let tx = self.sender(id)?;
        let (reply, wait) = oneshot::channel();
        tx.send(Cmd::Process {
            id: proc.to_string(),
            reply,
        })
        .ok()?;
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

    /// The store no longer has `blob`: every attached session sends the cards that name
    /// it again, marked `removed`.
    pub fn files_changed(&self, blob: &BlobId) {
        for e in self.map.lock().unwrap().values() {
            let _ = e.tx.send(Cmd::Files(blob.clone()));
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
    /// The sender of `events`, kept so they never end (a saved sub-agent's view).
    _keep: Option<mpsc::UnboundedSender<Event>>,
    /// The view stays when `events` end (a sub-agent's view), until it is detached.
    linger: bool,
    /// A lingering view said its engine stopped.
    said_ended: bool,
    cmds: mpsc::UnboundedReceiver<Cmd>,
    out: Out,
    visible: watch::Receiver<bool>,
    /// How long the view may stay parked before it stops itself.
    park_after: Duration,
}

impl ViewTask {
    /// The events ended: a lingering view says, once, that nothing runs any more.
    fn feed_ended(&mut self, dirty: &mut Option<Urgency>) {
        if self.linger && !self.said_ended {
            self.said_ended = true;
            if self.view.ended() {
                mark(dirty, Some(Urgency::Major));
            }
        }
    }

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
        // Parked (`session.visible`): when the view stops itself.
        let mut parked: Option<Instant> = None;
        let mut dirty: Option<Urgency> = None;
        let mut last_emit: Option<Instant> = None;
        let mut reserving: Option<Reserve> = None;
        let mut in_flight: Option<oneshot::Receiver<()>> = None;
        let mut engine_open = true;
        loop {
            if !engine_open {
                self.feed_ended(&mut dirty);
            }
            let shown = started && hold.is_none() && parked.is_none() && *self.visible.borrow();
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
            if !engine_open && !self.linger && in_flight.is_none() && !(shown && dirty.is_some()) {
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
                    Some(Cmd::Agent { call, reply }) => {
                        let _ = reply.send(self.view.agent(&call));
                    }
                    Some(Cmd::Process { id, reply }) => {
                        let _ = reply.send(self.view.process(&id));
                    }
                    Some(Cmd::Answered(r, allowed)) => {
                        if self.view.answered(r, allowed) {
                            mark(&mut dirty, Some(Urgency::Major));
                        }
                    }
                    Some(Cmd::Files(blob)) => {
                        if self.view.files_changed(&blob) {
                            mark(&mut dirty, Some(Urgency::Major));
                        }
                    }
                    Some(Cmd::Show { shown, done, queued }) => {
                        match (shown, parked) {
                            (false, None) => parked = Some(Instant::now() + self.park_after),
                            (true, Some(_)) => {
                                parked = None;
                                // One update with the net change, after the reply; none
                                // when nothing changed.
                                mark(&mut dirty, Some(Urgency::Major));
                                hold = Some(queued);
                            }
                            _ => {}
                        }
                        let _ = done.send(());
                    }
                },
                // Parked as long as the host keeps an idle engine: the app attaches again.
                _ = tokio::time::sleep_until(parked.unwrap_or(now)), if parked.is_some() => break,
                permit = async { reserving.as_mut().expect("reserving").await }, if reserving.is_some() => {
                    reserving = None;
                    let Some(permit) = permit else { break };
                    engine_open &= self.drain(&mut dirty);
                    if !engine_open {
                        self.feed_ended(&mut dirty);
                    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{
        ContextMeter, Message, ModelRef, PermissionMode, ProviderKind, Role, SessionInfo,
        SessionStats, Shown, TokenCount,
    };

    fn thinking(text: &str) -> ContentBlock {
        ContentBlock::Thinking {
            text: text.into(),
            signature: None,
            origin: ProviderKind::Mock,
        }
    }

    fn answer(id: u64, blocks: Vec<ContentBlock>, reasoning_ms: Vec<u64>) -> TranscriptItem {
        TranscriptItem {
            id: ItemId(id),
            epoch: 0,
            turn: 1,
            origin: Origin::Assistant,
            message: Message::new(Role::Assistant, blocks),
            tokens: TokenCount::default(),
            shown: Shown {
                reasoning_ms,
                ..Default::default()
            },
        }
    }

    fn snapshot(items: Vec<TranscriptItem>) -> Snapshot {
        Snapshot {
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
            items,
            live: None,
            pending: Vec::new(),
            meter: ContextMeter::default(),
            todos: Vec::new(),
            changes: Vec::new(),
            pins: Vec::new(),
            queued: Vec::new(),
            reasoning_control: None,
            mode: PermissionMode::Ask,
            model: ModelRef::new("local", "granite-4.2-3b"),
            reasoning: None,
            stats: SessionStats::default(),
            server: None,
            busy: false,
            problem: None,
            place: None,
            auto_allowed: None,
            modes: Vec::new(),
            billing: None,
            price: None,
        }
    }

    #[test]
    fn replayed_reasoning_carries_the_engines_times() {
        let snap = snapshot(vec![
            answer(
                1,
                vec![
                    thinking("first"),
                    ContentBlock::Text { text: "a".into() },
                    thinking(" "),
                    thinking("second"),
                ],
                vec![1400, 5, 2600],
            ),
            // Times that do not match the blocks are left out.
            answer(2, vec![thinking("third")], vec![1, 2]),
        ]);
        let (_, state) = SessionView::new(&snap, 100);
        let times: Vec<Option<u64>> = state
            .cells
            .iter()
            .filter(|c| c.kind == CellKind::Thinking)
            .map(|c| c.elapsed_ms)
            .collect();
        assert_eq!(times, [Some(1400), Some(2600), None]);
    }

    #[test]
    fn a_replayed_note_goes_out_as_a_note_cell_with_its_time_and_a_tool_with_its_label() {
        let mut a = answer(
            1,
            vec![
                thinking("Checking the lexer."),
                thinking("reasoning"),
                ContentBlock::ToolUse {
                    id: "c1".into(),
                    name: "bash".into(),
                    input: serde_json::json!({"command": "cargo test"}),
                    raw: None,
                },
            ],
            vec![300, 2000],
        );
        a.shown.notes = vec![0];
        a.shown.tools = vec![low_types::CallSummary {
            agent: None,
            call: "c1".into(),
            summary: low_types::ToolSummary {
                ok: true,
                title: "bash cargo test".into(),
                ..Default::default()
            },
            label: Some("Run the tests".into()),
        }];
        let (_, state) = SessionView::new(&snapshot(vec![a]), 100);
        let cells: Vec<(CellKind, Option<u64>, Option<&str>)> = state
            .cells
            .iter()
            .map(|c| (c.kind, c.elapsed_ms, c.label.as_deref()))
            .collect();
        assert_eq!(
            cells,
            [
                (CellKind::Note, Some(300), None),
                (CellKind::Thinking, Some(2000), None),
                (CellKind::Tool, None, Some("Run the tests")),
            ]
        );
    }

    #[test]
    fn a_web_search_goes_out_as_a_tool_cell_before_its_answer_with_the_sources() {
        let opaque = |raw: serde_json::Value| ContentBlock::Opaque {
            origin: ProviderKind::Anthropic,
            raw: raw.to_string(),
        };
        let mut a = answer(
            1,
            vec![
                opaque(
                    serde_json::json!({"type": "server_tool_use", "id": "srvtoolu_1",
                    "name": "web_search", "input": {"query": "rust 2027"}}),
                ),
                opaque(serde_json::json!({"type": "web_search_tool_result",
                    "tool_use_id": "srvtoolu_1", "content": [{"type": "web_search_result",
                    "url": "https://blog.rust-lang.org/a", "title": "Rust 2027"}]})),
                ContentBlock::Text {
                    text: "Rust 2027 is out.".into(),
                },
            ],
            Vec::new(),
        );
        a.shown.sources = vec![low_types::WebSource::new(
            "https://blog.rust-lang.org/a",
            "Rust 2027",
        )];
        // Live: the answer streams, then comes whole with its search.
        let (mut v, _) = SessionView::new(&snapshot(Vec::new()), 100);
        v.apply(&Event::TurnStarted { turn: 1 });
        v.apply(&Event::BlockStart {
            index: 2,
            kind: low_types::BlockKind::Text,
            note: false,
        });
        v.apply(&Event::TextDelta {
            index: 2,
            text: "Rust 2027 is out.".into(),
        });
        let _ = v.update();
        v.apply(&Event::ItemCommitted(a.clone()));
        let u = v.update().expect("an update");
        let puts: Vec<&Cell> = u
            .cells
            .iter()
            .filter_map(|p| match p {
                CellPatch::Put { cell } => Some(cell),
                _ => None,
            })
            .collect();
        assert_eq!(puts.len(), 2, "{:?}", u.cells);
        assert_eq!(puts[0].index, 0);
        assert_eq!(puts[0].kind, CellKind::Tool);
        assert_eq!(puts[0].title, "web_search rust 2027");
        let search = puts[0].search.as_ref().unwrap();
        assert_eq!(
            search.results.as_ref().unwrap()[0].url,
            "https://blog.rust-lang.org/a"
        );
        assert_eq!(puts[1].index, 1);
        assert_eq!(puts[1].kind, CellKind::Assistant);
        assert_eq!(*puts[1].sources, *a.shown.sources);
        assert!(!puts[1].streaming);
        let live = v.wire_cells();
        // Replayed: the same cells.
        let (mut r, _) = SessionView::new(&snapshot(vec![a]), 100);
        let replayed = r.wire_cells();
        let strip = |cells: Vec<Cell>| -> Vec<Cell> {
            cells
                .into_iter()
                .map(|mut c| {
                    c.version = 0;
                    c.handle = None;
                    c
                })
                .collect()
        };
        assert_eq!(strip(live), strip(replayed));
        // On the wire, the fields as the protocol names them.
        let json = serde_json::to_value(puts[0]).unwrap();
        assert_eq!(json["search"]["query"], "rust 2027");
        assert_eq!(json["search"]["results"][0]["title"], "Rust 2027");
        assert!(json["search"].get("error").is_none());
        assert!(json.get("sources").is_none());
    }

    #[test]
    fn a_web_search_goes_out_live_then_finished_in_the_same_cell() {
        use low_types::{HostedCall, HostedPhase, WebSearch};
        let opaque = |raw: serde_json::Value| ContentBlock::Opaque {
            origin: ProviderKind::Anthropic,
            raw: raw.to_string(),
        };
        let a = answer(
            1,
            vec![
                ContentBlock::Text {
                    text: "Let me look. ".into(),
                },
                opaque(
                    serde_json::json!({"type": "server_tool_use", "id": "srvtoolu_1",
                    "name": "web_search", "input": {"query": "rust 2027"}}),
                ),
                opaque(serde_json::json!({"type": "web_search_tool_result",
                    "tool_use_id": "srvtoolu_1", "content": [{"type": "web_search_result",
                    "url": "https://blog.rust-lang.org/a", "title": "Rust 2027"}]})),
                ContentBlock::Text {
                    text: "Rust 2027 is out.".into(),
                },
            ],
            Vec::new(),
        );
        let hosted = |phase, query: &str| {
            Event::HostedTool(HostedCall {
                index: 1,
                phase,
                search: WebSearch {
                    id: "srvtoolu_1".into(),
                    query: query.into(),
                    ..Default::default()
                },
            })
        };
        let puts = |u: &SessionUpdate| -> Vec<Cell> {
            u.cells
                .iter()
                .filter_map(|p| match p {
                    CellPatch::Put { cell } => Some(cell.clone()),
                    _ => None,
                })
                .collect()
        };
        let (mut v, _) = SessionView::new(&snapshot(Vec::new()), 100);
        v.apply(&Event::TurnStarted { turn: 1 });
        v.apply(&Event::BlockStart {
            index: 0,
            kind: low_types::BlockKind::Text,
            note: false,
        });
        v.apply(&Event::TextDelta {
            index: 0,
            text: "Let me look. ".into(),
        });
        let _ = v.update();
        // It starts: a live tool cell before the text that streams.
        v.apply(&hosted(HostedPhase::Started, ""));
        let u = v.update().expect("an update");
        let p = puts(&u);
        assert_eq!(p[0].index, 0);
        assert_eq!(p[0].kind, CellKind::Tool);
        assert!(p[0].streaming && p[0].summary.is_none());
        assert_eq!(p[0].search.as_ref().unwrap().id, "srvtoolu_1");
        assert_eq!(p[1].index, 1);
        assert_eq!(p[1].kind, CellKind::Assistant);
        // Its query, typed: the same cell again.
        v.apply(&hosted(HostedPhase::Running, "rust 2027"));
        let u = v.update().expect("an update");
        let p = puts(&u);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].index, 0);
        assert_eq!(p[0].title, "web_search rust 2027");
        let json = serde_json::to_value(&p[0]).unwrap();
        assert_eq!(json["streaming"], true);
        assert_eq!(
            json["search"],
            serde_json::json!({"id": "srvtoolu_1", "query": "rust 2027"})
        );
        // Done: finished, as the answer will give it.
        let done = low_types::search::web_searches(&a.message.content)
            .remove(0)
            .1;
        v.apply(&Event::HostedTool(HostedCall {
            index: 1,
            phase: HostedPhase::Done,
            search: done,
        }));
        let u = v.update().expect("an update");
        let p = puts(&u);
        assert_eq!(p[0].index, 0);
        assert!(!p[0].streaming);
        assert_eq!(
            p[0].summary.as_ref().unwrap().detail.as_deref(),
            Some("1 result")
        );
        // The answer goes on, and commits: the search cell is not sent again.
        v.apply(&Event::BlockStart {
            index: 3,
            kind: low_types::BlockKind::Text,
            note: false,
        });
        v.apply(&Event::TextDelta {
            index: 3,
            text: "Rust 2027 is out.".into(),
        });
        let _ = v.update();
        v.apply(&Event::ItemCommitted(a.clone()));
        if let Some(u) = v.update() {
            assert!(u.truncate.is_none());
            assert!(
                u.cells.iter().all(|p| match p {
                    CellPatch::Put { cell } => cell.index == 1,
                    _ => true,
                }),
                "{:?}",
                u.cells
            );
        }
        let cells = v.wire_cells();
        assert_eq!(cells.len(), 2);
        let (mut r, _) = SessionView::new(&snapshot(vec![a]), 100);
        let strip = |cells: Vec<Cell>| -> Vec<Cell> {
            cells
                .into_iter()
                .map(|mut c| {
                    c.version = 0;
                    c.handle = None;
                    c
                })
                .collect()
        };
        assert_eq!(strip(cells), strip(r.wire_cells()), "as replayed");
    }

    #[test]
    fn reasoning_seen_whole_keeps_its_time_and_the_commit_does_not_send_it_again() {
        // The engine times the block by its own clock: a few milliseconds off, and here
        // far off, so the test would see a second time if one were sent.
        let a = answer(
            1,
            vec![
                thinking("Looking at the lexer."),
                ContentBlock::Text {
                    text: "Done.".into(),
                },
            ],
            vec![987_654],
        );
        let (mut v, _) = SessionView::new(&snapshot(Vec::new()), 100);
        v.apply(&Event::TurnStarted { turn: 1 });
        v.apply(&Event::BlockStart {
            index: 0,
            kind: low_types::BlockKind::Thinking,
            note: false,
        });
        v.apply(&Event::ThinkingDelta {
            index: 0,
            text: "Looking at the lexer.".into(),
        });
        let _ = v.update();
        // The answer begins: the reasoning cell stops, with the time it was seen to take.
        v.apply(&Event::BlockStart {
            index: 1,
            kind: low_types::BlockKind::Text,
            note: false,
        });
        v.apply(&Event::TextDelta {
            index: 1,
            text: "Done.".into(),
        });
        let u = v.update().expect("an update");
        let seen = u
            .cells
            .iter()
            .find_map(|p| match p {
                CellPatch::Meta {
                    index: 0,
                    elapsed_ms,
                    streaming: false,
                    ..
                } => Some(*elapsed_ms),
                _ => None,
            })
            .expect("the reasoning cell stopped")
            .expect("with its time");
        assert!(seen < 60_000, "{seen}");
        // The commit sends nothing more for it.
        v.apply(&Event::ItemCommitted(a.clone()));
        if let Some(u) = v.update() {
            assert!(
                u.cells.iter().all(|p| match p {
                    CellPatch::Put { cell } => cell.index != 0,
                    CellPatch::Append { index, .. }
                    | CellPatch::Blocks { index, .. }
                    | CellPatch::Meta { index, .. } => *index != 0,
                }),
                "{:?}",
                u.cells
            );
        }
        assert_eq!(v.wire_cells()[0].elapsed_ms, Some(seen));
        // Opened again from the log, it has the engine's time: nothing saw it stream.
        let (_, state) = SessionView::new(&snapshot(vec![a]), 100);
        assert_eq!(state.cells[0].elapsed_ms, Some(987_654));
    }

    #[test]
    fn the_status_says_a_local_model_loads_then_has_its_server() {
        let (mut v, state) = SessionView::new(&snapshot(Vec::new()), 100);
        assert!(state.status.server.is_none() && state.status.loading.is_none());
        let server = |v: &mut SessionView| v.status().server;
        v.apply(&Event::Server(ServerEvent::Loading {
            model: "granite-4.2-3b".into(),
        }));
        assert_eq!(
            v.status().loading,
            Some(LoadingInfo {
                eta_ms: None,
                progress: None,
                stage: None,
                model: "granite-4.2-3b".into(),
                needed_mb: None,
                budget_mb: None,
            })
        );
        v.apply(&Event::Server(ServerEvent::Projection {
            needed_mib: 2949,
            free_mib: 4437,
        }));
        let l = v.status().loading.unwrap();
        assert_eq!((l.needed_mb, l.budget_mb), (Some(2949), Some(4437)));
        assert!(server(&mut v).is_none(), "not until it is ready");
        v.apply(&Event::Server(ServerEvent::Ready {
            ctx: 32768,
            port: 41231,
        }));
        assert!(v.status().loading.is_none());
        assert_eq!(
            server(&mut v),
            Some(ServerStatus {
                model: "granite-4.2-3b".into(),
                port: 41231,
                ctx: 32768,
                ready: true,
            })
        );
        // Stopped: the server goes, it does not read as loading.
        v.apply(&Event::Server(ServerEvent::Exited { code: None }));
        assert!(server(&mut v).is_none() && v.status().loading.is_none());
        // Another model: the old one's server is not this session's.
        v.apply(&Event::Server(ServerEvent::Ready {
            ctx: 32768,
            port: 41231,
        }));
        v.apply(&Event::ModelChanged {
            agents_off: None,
            inputs: None,
            model: ModelRef::new("local", "other"),
            reasoning_control: None,
            place: None,
            billing: None,
            price: None,
            vision: None,
        });
        assert!(server(&mut v).is_none());
    }

    /// Background commands (plan-windows-shell 2.3): the attach reply lists them, an
    /// update puts those that changed, the `bash` cell names its command, the status
    /// counts those that run, and a rewind preview carries its notes.
    #[test]
    fn background_commands_go_out_as_changed_nodes_with_their_cell_and_count() {
        use low_types::{ProcessNode, ProcessState, ProcessStop};
        let node = |id: &str, call: &str, state| ProcessNode {
            id: id.into(),
            call: call.into(),
            command: "npm run dev".into(),
            state,
            started_ms: 1,
            ..Default::default()
        };
        let mut snap = snapshot(Vec::new());
        snap.processes = vec![node("b1", "old", ProcessState::Exited)];
        let (mut v, attached) = SessionView::new(&snap, 200);
        assert_eq!(attached.processes.len(), 1);
        assert_eq!(attached.processes[0].cell, None, "no cell for it");
        assert_eq!(attached.status.processes, 0);

        v.apply(&Event::TurnStarted { turn: 1 });
        v.apply(&Event::ToolStarted {
            call: "toolu_07".into(),
            name: "bash".into(),
            title: "bash npm run dev".into(),
            label: None,
        });
        let _ = v.update();
        v.apply(&Event::Process(node(
            "b2",
            "toolu_07",
            ProcessState::Running,
        )));
        let u = v.update().expect("an update");
        let sent = u.processes.expect("the new node");
        assert_eq!(sent.len(), 1, "only what changed");
        let cell = sent[0].cell.expect("its cell");
        assert_eq!(sent[0].node.id, "b2");
        assert_eq!(u.status.expect("the count").processes, 1);
        let put = u
            .cells
            .iter()
            .find_map(|p| match p {
                CellPatch::Put { cell: c } if c.index == cell => Some(c),
                _ => None,
            })
            .expect("the cell is put again");
        assert_eq!(put.process.as_deref(), Some("b2"));
        assert!(v.update().is_none(), "nothing more");

        let mut stopped = node("b2", "toolu_07", ProcessState::Stopped);
        stopped.why = Some(ProcessStop::User);
        v.apply(&Event::Process(stopped.clone()));
        let u = v.update().expect("an update");
        assert_eq!(u.processes.unwrap()[0].node, stopped);
        assert_eq!(u.status.unwrap().processes, 0);
        assert_eq!(v.process("b2"), Some(stopped));
        assert_eq!(v.process("b9"), None);

        v.apply(&Event::RewindPreview {
            to: ItemId(1),
            files: Vec::new(),
            notes: vec!["Stops 1 background command started after this message.".into()],
        });
        let p = v.update().unwrap().rewind_preview.unwrap();
        assert_eq!(p.notes.len(), 1);
    }

    #[test]
    fn sub_agents_go_out_as_changed_nodes_and_steps_and_their_requests_name_the_call() {
        use low_types::{AgentStatus, AgentStepState, ApprovalRequest, ToolCall};
        let (mut v, attached) = SessionView::new(&snapshot(Vec::new()), 200);
        assert!(attached.agents.is_empty());
        let task = |id: &str, prompt: &str| ContentBlock::ToolUse {
            id: id.into(),
            name: "task".into(),
            input: serde_json::json!({"description": "Find the lexer", "prompt": prompt}),
            raw: None,
        };
        v.apply(&Event::TurnStarted { turn: 1 });
        v.apply(&Event::ItemCommitted(answer(
            1,
            vec![task("toolu_01", "Where is the lexer?")],
            Vec::new(),
        )));
        v.apply(&Event::ToolStarted {
            call: "toolu_01".into(),
            name: "task".into(),
            title: "task Find the lexer".into(),
            label: None,
        });
        let cell = v
            .state
            .cells
            .iter()
            .position(|c| c.call.as_deref() == Some("toolu_01"))
            .unwrap() as u32;
        let _ = v.update();
        let mut node = AgentNode::queued("toolu_01", 1, "Find the lexer");
        node.status = AgentStatus::Running;
        let step = |id: &str, state: AgentStepState| AgentStep {
            id: id.into(),
            title: format!("grep {id}"),
            label: None,
            state,
            detail: None,
            at_ms: 1,
            elapsed_ms: None,
        };
        v.apply(&Event::Agent(node.clone()));
        v.apply(&Event::AgentStep {
            call: "toolu_01".into(),
            step: step("a", AgentStepState::Running),
        });
        let u = v.update().expect("an update");
        let agents = u.agents.expect("the new node");
        assert_eq!(agents.len(), 1);
        assert_eq!((&agents[0].node, agents[0].cell), (&node, Some(cell)));
        let steps = u.agent_steps.expect("its step");
        assert_eq!(steps[0].call, "toolu_01");
        assert_eq!(steps[0].steps, [step("a", AgentStepState::Running)]);
        // Nothing changed: nothing goes out.
        assert!(v.update().is_none());

        // A step ends and another starts: only those two; the node did not change.
        v.apply(&Event::AgentStep {
            call: "toolu_01".into(),
            step: step("a", AgentStepState::Done),
        });
        v.apply(&Event::AgentStep {
            call: "toolu_01".into(),
            step: step("b", AgentStepState::Waiting),
        });
        // Its request names the `task` call; the session's own would not.
        node.status = AgentStatus::Waiting;
        node.pending = vec![RequestId(7)];
        v.apply(&Event::Agent(node.clone()));
        v.apply(&Event::ApprovalRequested(ApprovalRequest {
            id: RequestId(7),
            call: ToolCall {
                id: "toolu_01".into(),
                name: "bash".into(),
                input: serde_json::json!({"command": "cargo test lexer"}),
            },
            kind: low_types::ToolKind::Execute,
            title: "bash cargo test lexer".into(),
            label: None,
            preview: None,
            preview_kind: PreviewKind::Command,
            risk: Vec::new(),
            suggested_rule: None,
            scopes: Vec::new(),
            rules: Vec::new(),
            why: None,
            agent: Some("Find the lexer".into()),
        }));
        let u = v.update().expect("an update");
        assert_eq!(u.agents.unwrap()[0].node.status, AgentStatus::Waiting);
        assert_eq!(
            u.agent_steps.unwrap()[0].steps,
            [
                step("a", AgentStepState::Done),
                step("b", AgentStepState::Waiting)
            ]
        );
        match &u.pending.unwrap()[0] {
            PendingView::Approval { call, agent, .. } => {
                assert_eq!(call.as_deref(), Some("toolu_01"));
                assert_eq!(agent.as_deref(), Some("Find the lexer"));
            }
            other => panic!("{other:?}"),
        }

        // `session.agent`: what this process saw, with the prompt from the answer.
        let found = v.agent("toolu_01").expect("a sub-agent");
        assert_eq!(found.prompt.as_deref(), Some("Where is the lexer?"));
        assert_eq!(
            found.steps.unwrap(),
            [
                step("a", AgentStepState::Done),
                step("b", AgentStepState::Waiting)
            ]
        );
        assert!(v.agent("toolu_99").is_none());

        // Attached again: the node comes with the state, its steps through
        // `session.agent`, and only later changes in updates.
        let mut snap = snapshot(Vec::new());
        snap.agents = vec![low_types::AgentSnapshot {
            node: node.clone(),
            steps: vec![step("a", AgentStepState::Done)],
        }];
        let (mut v, attached) = SessionView::new(&snap, 200);
        assert_eq!(attached.agents.len(), 1);
        assert_eq!(attached.agents[0].node, node);
        assert!(v.update().is_none());
        // A finished node that this process never saw a step of reads its log.
        let mut done = AgentNode::queued("toolu_02", 1, "Read the docs");
        done.status = AgentStatus::Done;
        done.log = Some("/nowhere/agents/x.jsonl".into());
        v.apply(&Event::Agent(done));
        assert!(v.agent("toolu_02").unwrap().steps.is_none());
        let u = v.update().expect("the new node");
        assert_eq!(u.agents.unwrap()[0].cell, None);
        assert!(u.agent_steps.is_none());
    }

    /// A view task on an empty session, its engine's end and the lines it writes held by
    /// the test.
    struct Task {
        views: Views,
        id: SessionId,
        events: mpsc::UnboundedSender<Event>,
        lines: mpsc::Receiver<String>,
        /// The window, on screen.
        _window: watch::Sender<bool>,
    }

    fn task(park_after: Duration) -> Task {
        let views = Views::default();
        let (view, _) = SessionView::new(&snapshot(Vec::new()), 100);
        let id = view.id.clone();
        let (events, rx) = mpsc::unbounded_channel();
        let (out, lines) = mpsc::channel(64);
        let (window, visible) = watch::channel(true);
        let start = views.spawn(
            view,
            Feed::Engine(rx),
            Out::Plain(out),
            visible,
            park_after,
            None,
        );
        start();
        Task {
            views,
            id,
            events,
            lines,
            _window: window,
        }
    }

    /// The next update within `wait`, if one comes.
    async fn next_update(
        lines: &mut mpsc::Receiver<String>,
        wait: Duration,
    ) -> Option<SessionUpdate> {
        let line = tokio::time::timeout(wait, lines.recv()).await.ok()??;
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["method"], "session.update", "{line}");
        Some(serde_json::from_value(v["params"].clone()).unwrap())
    }

    /// How long cell `index` is, as the update's patches say.
    fn text_len(u: &SessionUpdate, index: u32) -> Option<u32> {
        u.cells.iter().rev().find_map(|p| match p {
            CellPatch::Put { cell } if cell.index == index => Some(cell.text_len),
            CellPatch::Blocks {
                index: i, text_len, ..
            } if *i == index => Some(*text_len),
            _ => None,
        })
    }

    #[tokio::test]
    async fn a_parked_view_sends_nothing_then_one_update_with_the_net_change() {
        let Task {
            views,
            id,
            events,
            mut lines,
            _window,
        } = task(Duration::from_secs(600));
        let delta = |text: &str| Event::TextDelta {
            index: 0,
            text: text.into(),
        };
        events.send(Event::TurnStarted { turn: 1 }).unwrap();
        events
            .send(Event::BlockStart {
                index: 0,
                kind: low_types::BlockKind::Text,
                note: false,
            })
            .unwrap();
        events.send(delta("a")).unwrap();
        let first = next_update(&mut lines, Duration::from_secs(5))
            .await
            .expect("an update while shown");
        let mut seq = first.seq;
        while let Some(u) = next_update(&mut lines, Duration::from_millis(100)).await {
            seq = u.seq;
        }

        // Parked: the deltas are folded in, and nothing goes out.
        drop(views.set_shown(&id, false).await.expect("attached"));
        let mut full = "a".to_string();
        for i in 0..200 {
            let piece = format!(" w{i}");
            full.push_str(&piece);
            events.send(delta(&piece)).unwrap();
        }
        assert!(
            next_update(&mut lines, Duration::from_millis(300))
                .await
                .is_none(),
            "no update while parked"
        );

        // Shown again: one update with everything, after the reply is queued.
        let queued = views.set_shown(&id, true).await.expect("still attached");
        assert!(
            next_update(&mut lines, Duration::from_millis(100))
                .await
                .is_none(),
            "nothing before the reply"
        );
        drop(queued);
        let u = next_update(&mut lines, Duration::from_secs(5))
            .await
            .expect("the catch-up update");
        assert_eq!(u.seq, seq + 1);
        assert_eq!(text_len(&u, 0), Some(full.len() as u32), "{:?}", u.cells);
        assert!(
            next_update(&mut lines, Duration::from_millis(200))
                .await
                .is_none(),
            "one update"
        );

        // Shown with nothing changed, already shown or after a park: no update.
        drop(views.set_shown(&id, true).await.unwrap());
        drop(views.set_shown(&id, false).await.unwrap());
        drop(views.set_shown(&id, true).await.unwrap());
        assert!(
            next_update(&mut lines, Duration::from_millis(200))
                .await
                .is_none()
        );
        // And it goes on sending as before.
        events.send(delta(" end")).unwrap();
        let u = next_update(&mut lines, Duration::from_secs(5))
            .await
            .expect("an update");
        assert_eq!(u.seq, seq + 2);
    }

    #[tokio::test]
    async fn a_parked_view_stops_itself_in_time_and_a_shown_one_does_not() {
        let after = Duration::from_millis(300);
        let t = task(after);
        let (views, id) = (&t.views, &t.id);
        tokio::time::sleep(after * 2).await;
        assert!(views.is_attached(id), "a shown view stays");

        let parked = Instant::now();
        drop(views.set_shown(id, false).await.expect("attached"));
        // Parking again keeps the time it stops at: it would stop at 500 ms else.
        tokio::time::sleep(after * 2 / 3).await;
        drop(views.set_shown(id, false).await.expect("still attached"));
        while views.is_attached(id) {
            assert!(
                parked.elapsed() < Duration::from_secs(5),
                "it never stopped"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let stopped = parked.elapsed();
        assert!(
            stopped >= after && stopped < after * 3 / 2,
            "stopped {stopped:?} after it was parked"
        );
        assert!(views.set_shown(id, true).await.is_none(), "not attached");
    }

    /// A sub-agent of the parent `s`: its own session `child`, busy, its task the first
    /// user cell.
    fn child(busy: bool) -> Snapshot {
        let mut snap = snapshot(vec![TranscriptItem {
            id: ItemId(1),
            epoch: 0,
            turn: 1,
            origin: Origin::User,
            message: Message::user_text("Read the notes, then report."),
            tokens: TokenCount::default(),
            shown: Shown::default(),
        }]);
        snap.session.id = SessionId("child".into());
        snap.busy = busy;
        snap
    }

    /// A parent `s` and the views registry, the lines both write held by the test.
    struct Parent {
        views: Views,
        id: SessionId,
        events: mpsc::UnboundedSender<Event>,
        out: Out,
        lines: mpsc::Receiver<String>,
        visible: watch::Receiver<bool>,
        window: watch::Sender<bool>,
    }

    fn parent() -> Parent {
        let views = Views::default();
        let (view, _) = SessionView::new(&snapshot(Vec::new()), 100);
        let id = view.id.clone();
        let (events, rx) = mpsc::unbounded_channel();
        let (out, lines) = mpsc::channel(64);
        let (window, visible) = watch::channel(true);
        let out = Out::Plain(out);
        let start = views.spawn(
            view,
            Feed::Engine(rx),
            out.clone(),
            visible.clone(),
            Duration::from_secs(600),
            None,
        );
        start();
        Parent {
            views,
            id,
            events,
            out,
            lines,
            visible,
            window,
        }
    }

    impl Parent {
        /// Attach the sub-agent of `snap` (its id the snapshot's), fed as `feed`.
        fn guest(&self, snap: &Snapshot, feed: Feed) -> SessionState {
            let (view, state) = SessionView::build(snap, 200, None, true);
            let start = self.views.spawn(
                view,
                feed,
                self.out.clone(),
                self.visible.clone(),
                NEVER,
                Some(self.id.clone()),
            );
            start();
            state
        }
    }

    /// Wait until the registry no longer has `id`.
    async fn gone(views: &Views, id: &SessionId) {
        let t = Instant::now();
        while views.is_attached(id) {
            assert!(t.elapsed() < Duration::from_secs(5), "{id} stays attached");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    #[tokio::test]
    async fn a_sub_agents_view_says_once_that_it_ended_and_stays_for_paging() {
        let mut p = parent();
        let child_id = SessionId("child".into());
        let (events, rx) = mpsc::unbounded_channel();
        let state = p.guest(&child(true), Feed::Agent(rx));
        assert_eq!(state.id, child_id);
        assert!(state.status.busy);
        assert!(p.views.is_guest(&child_id) && !p.views.is_guest(&p.id));

        // Its engine stops: one last update says nothing runs, and the view stays.
        drop(events);
        let u = next_update(&mut p.lines, Duration::from_secs(5))
            .await
            .expect("the last update");
        assert_eq!(u.id, child_id);
        assert_eq!(u.seq, 1);
        assert!(!u.status.expect("its status").busy);
        assert!(
            next_update(&mut p.lines, Duration::from_millis(200))
                .await
                .is_none(),
            "said once"
        );
        assert!(p.views.is_attached(&child_id), "it stays for paging");
        let cells = p.views.cells(&child_id, 1, 10).await.expect("attached").0;
        assert_eq!(cells.len(), 1);
        assert_eq!(cells[0].kind, CellKind::User);
        assert_eq!(
            p.views.cell_text(&child_id, 0).await,
            Some(Some("Read the notes, then report.".into()))
        );
        // It is not parked or shown by `session.visible`.
        assert!(p.views.set_shown(&child_id, false).await.is_none());
        // Detached alone, the parent stays.
        assert!(p.views.detach(&child_id));
        gone(&p.views, &child_id).await;
        assert!(p.views.is_attached(&p.id));
        drop(p.window);
    }

    #[test]
    fn a_sub_agents_view_never_has_a_request_to_answer() {
        let ask = |id: u64| {
            Pending::Ask(low_types::AskRequest {
                id: RequestId(id),
                question: "Which file?".into(),
                options: Vec::new(),
            })
        };
        let mut snap = child(true);
        snap.pending = vec![ask(1)];
        let (_, state) = SessionView::new(&snap, 100);
        assert_eq!(state.pending.len(), 1, "a session's view shows it");
        let (mut v, state) = SessionView::build(&snap, 100, None, true);
        assert!(state.pending.is_empty());
        let started = Event::ToolStarted {
            call: "c1".into(),
            name: "ask".into(),
            title: "ask Which file?".into(),
            label: None,
        };
        v.apply(&started);
        v.apply(&Event::AskRequested(match ask(2) {
            Pending::Ask(a) => a,
            _ => unreachable!(),
        }));
        let u = v.update().expect("the call runs");
        assert!(u.pending.is_none(), "{u:?}");
        assert!(v.state.pending.is_empty());
    }

    #[tokio::test]
    async fn a_saved_sub_agents_view_sends_nothing_and_stays() {
        let mut p = parent();
        let child_id = SessionId("child".into());
        let state = p.guest(&child(false), Feed::Saved);
        assert!(!state.status.busy);
        assert!(
            next_update(&mut p.lines, Duration::from_millis(300))
                .await
                .is_none()
        );
        assert!(p.views.is_attached(&child_id));
        // A file the store removed is no change to it either.
        p.views.files_changed(&BlobId("b".into()));
        assert!(
            next_update(&mut p.lines, Duration::from_millis(200))
                .await
                .is_none()
        );
    }

    /// Without a sub-agent's view, nothing in the host holds the child's events: its view
    /// was its one more subscriber, and it lets go when the parent is detached, when the
    /// parent's view ends by itself, and when another sub-agent's view replaces it.
    #[tokio::test]
    async fn a_sub_agents_view_goes_with_its_parent_or_another_and_lets_go_of_its_events() {
        let p = parent();
        let child_id = SessionId("child".into());

        // The parent detached.
        let (events, rx) = mpsc::unbounded_channel::<Event>();
        p.guest(&child(true), Feed::Agent(rx));
        assert!(!events.is_closed(), "it listens while attached");
        assert!(p.views.detach(&p.id));
        gone(&p.views, &child_id).await;
        events.closed().await;

        // Another sub-agent's view of the same parent replaces it.
        let p = parent();
        let (events, rx) = mpsc::unbounded_channel::<Event>();
        p.guest(&child(true), Feed::Agent(rx));
        let mut other = child(true);
        other.session.id = SessionId("other".into());
        let (_more, rx) = mpsc::unbounded_channel::<Event>();
        p.views.detach_guests(&p.id);
        p.guest(&other, Feed::Agent(rx));
        gone(&p.views, &child_id).await;
        events.closed().await;
        assert!(p.views.is_attached(&SessionId("other".into())));

        // The parent's view ends by itself (its engine stopped).
        let Parent {
            views,
            id,
            events: parent_events,
            window: _window,
            lines: _lines,
            ..
        } = p;
        drop(parent_events);
        gone(&views, &id).await;
        gone(&views, &SessionId("other".into())).await;
    }

    #[tokio::test]
    async fn a_hidden_window_holds_a_sub_agents_updates_until_shown() {
        let mut p = parent();
        let (events, rx) = mpsc::unbounded_channel();
        p.guest(&child(true), Feed::Agent(rx));
        p.window.send_replace(false);
        events.send(Event::TurnStarted { turn: 2 }).unwrap();
        events
            .send(Event::BlockStart {
                index: 0,
                kind: low_types::BlockKind::Text,
                note: false,
            })
            .unwrap();
        events
            .send(Event::TextDelta {
                index: 0,
                text: "Report.".into(),
            })
            .unwrap();
        assert!(
            next_update(&mut p.lines, Duration::from_millis(300))
                .await
                .is_none(),
            "nothing while hidden"
        );
        p.window.send_replace(true);
        let u = next_update(&mut p.lines, Duration::from_secs(5))
            .await
            .expect("the catch-up");
        assert_eq!(u.id, SessionId("child".into()));
        assert_eq!(text_len(&u, 1), Some(7), "{:?}", u.cells);
    }
}
