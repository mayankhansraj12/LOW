//! Transcript state built from engine events. Both frontends render this.

use crate::markdown::{self, MdBlock};
use low_types::{
    Attachment, BlockKind, Compaction, ContentBlock, ContextMeter, EpochReason, Event,
    FileChangeSummary, Handle, Level, Origin, Pending, PermissionMode, Pin, QueuedMessage,
    ReadProgressInfo, ReasoningControl, ReasoningLevel, ServerEvent, SessionInfo, SessionStats,
    Snapshot, Timings, Todo, ToolSummary, TurnStats, result_text,
};
use std::borrow::Cow;
use std::collections::VecDeque;
use std::sync::OnceLock;
use std::time::Instant;

const MAX_TOOL_OUTPUT: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellKind {
    User,
    Assistant,
    Thinking,
    /// A progress note the model wrote between tool calls (a thinking block the engine
    /// marked as one, plan-frontier 3.2): narration, which titles a step
    /// ([`crate::group::steps`]). Shown whatever `show_thinking` says.
    Note,
    Tool,
    Notice(Level),
    Report,
    Divider,
}

#[derive(Clone, Debug)]
pub struct Cell {
    pub kind: CellKind,
    pub text: String,
    /// Tool title or report title.
    pub title: String,
    pub call: Option<String>,
    pub summary: Option<ToolSummary>,
    pub streaming: bool,
    pub expanded: bool,
    /// Parsed markdown (assistant cells), made on first read ([`Cell::md`]): a replayed
    /// session parses only the answers someone looks at.
    md: OnceLock<Vec<MdBlock>>,
    /// Bumped on every change; renderers cache by it.
    pub version: u64,
    /// Transcript item behind a user cell (used by rewind).
    pub item: Option<low_types::ItemId>,
    /// User cells: the files and lines the message's `@` mentions attached (its file
    /// chips). The cell's text is the message as typed, without them.
    pub attachments: Vec<Attachment>,
    /// Reasoning cells: how long the block took, in milliseconds, as the committed answer
    /// says ("Thought for 14 s").
    pub elapsed_ms: Option<u64>,
    /// Tool cells: how many lines the whole output has, also past what `text` keeps
    /// ("212 lines · last 60 shown").
    pub lines: u32,
    /// Tool cells: what the call does in the model's words (`bash`'s `description`), the
    /// row's label in place of its title's verb and argument. `None` when it has none.
    pub label: Option<String>,
    /// The cell's reference (plan-frontier 3.5): `#6` on turn 6's user and answer cells,
    /// `#6.3` on its third tool call. `None` for other cells and for a steered message.
    pub handle: Option<Handle>,
    /// User cells: how many images the message carried inline (old sessions' image chips).
    pub images: u32,
    /// User cells: the files attached to the message (plan-attachments 7.8), in order:
    /// the group above the bubble. The host fills each card's `thumb` and `state`.
    pub files: Vec<low_types::FileCard>,
    /// A user cell the user steered the running turn with ("Send now", `Shown.steer`): it
    /// sits after the step's tool results and cannot be rewound to on its own.
    pub steered: bool,
    /// Tool cells: a web search the provider ran ([`crate::search`]), drawn as "Searched the
    /// web · query · 5 results" with its results as links. `None` for other cells.
    pub search: Option<low_types::WebSearch>,
    /// Assistant cells: the pages the answer cited (`Shown.sources`), the "Sources" row
    /// under it. Empty for other cells.
    pub sources: Vec<low_types::WebSource>,
    /// Tool cells: the background command this `bash` call started (`b1`), for "Started
    /// in the background · b1" and **Show output** (plan-windows-shell 2.3). `None` for
    /// other cells.
    pub process: Option<String>,
    /// The output so far ends inside a line (counted in `lines`).
    open_line: bool,
    /// Assistant cells while they stream: how far `md` is parsed for good, so a delta
    /// parses only the tail again ([`markdown::parse_tail`]). Default when `md` was
    /// parsed whole, or not yet.
    md_tail: markdown::Tail,
}

/// Text from the model or a tool as the views can show it: terminal escape sequences and
/// control characters other than the newline and the tab go (plan 4.1). A carriage return
/// before a newline goes; one alone becomes a newline. Tabs stay, for the apps' tab stops
/// and the views' own copies; the terminal interface draws them as four spaces.
pub fn clean(text: &str) -> Cow<'_, str> {
    if !needs_cleaning(text) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(strip_controls(text))
}

/// [`clean`]'s work on a text that needs it.
fn strip_controls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\n' | '\t' => out.push(c),
            '\r' => {
                if chars.peek() != Some(&'\n') {
                    out.push('\n');
                }
            }
            // ESC: a CSI sequence (`ESC [ … final`), an OSC one (`ESC ] … BEL` or
            // `ESC \\`), or a two-character one.
            '\u{1b}' => match chars.next() {
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Whether `text` holds a control character other than the newline and the tab, decided
/// by its bytes: one below 0x20, a DEL (0x7F), or a C1 control (U+0080 to U+009F, which
/// UTF-8 writes as 0xC2 then 0x80 to 0x9F). The same answer as asking each `char`
/// [`char::is_control`], without decoding: a long tool output is scanned at memory speed,
/// in blocks the compiler can vectorise, and only a text with a suspect byte (a control,
/// or the 0xC2 that `µ` and `°` also start with) is looked at again byte by byte.
fn needs_cleaning(text: &str) -> bool {
    let suspect = |b: u8| (b < 0x20 && b != b'\n' && b != b'\t') || b == 0x7f || b == 0xc2;
    let bytes = text.as_bytes();
    if !bytes
        .chunks(64)
        .any(|block| block.iter().fold(false, |seen, &b| seen | suspect(b)))
    {
        return false;
    }
    bytes.iter().enumerate().any(|(i, &b)| match b {
        b'\n' | b'\t' => false,
        0x00..=0x1f | 0x7f => true,
        0xc2 => bytes.get(i + 1).is_some_and(|n| (0x80..=0x9f).contains(n)),
        _ => false,
    })
}

/// A replayed tool result's text parts, joined by newlines as [`result_text`] joins them:
/// borrowed from the result when it has one, which is nearly always.
fn result_parts(parts: &[low_types::ResultPart]) -> Cow<'_, str> {
    let mut texts = parts.iter().filter_map(|p| match p {
        low_types::ResultPart::Text { text } => Some(text.as_str()),
        _ => None,
    });
    match (texts.next(), texts.next()) {
        (None, _) => Cow::Borrowed(""),
        (Some(one), None) => Cow::Borrowed(one),
        _ => Cow::Owned(result_text(parts)),
    }
}

/// What a tool cell keeps of an output: its first [`MAX_TOOL_OUTPUT`] characters. A text of
/// at most that many bytes has at most that many characters and is kept whole.
fn kept_output(text: &str) -> String {
    if text.len() <= MAX_TOOL_OUTPUT {
        return text.to_owned();
    }
    let end = text
        .char_indices()
        .nth(MAX_TOOL_OUTPUT)
        .map_or(text.len(), |(at, _)| at);
    text[..end].to_owned()
}

impl Cell {
    /// A cell of `kind` with `text` as the views can show it ([`clean`]; a user's text is
    /// kept as typed). Frontends get cells from [`AppState`]; this is for tests and
    /// parity vectors.
    pub fn new(kind: CellKind, text: impl Into<String>) -> Self {
        let mut text = text.into();
        if kind != CellKind::User
            && let Cow::Owned(t) = clean(&text)
        {
            text = t;
        }
        Self {
            kind,
            text,
            title: String::new(),
            call: None,
            summary: None,
            streaming: false,
            expanded: false,
            md: OnceLock::new(),
            version: 0,
            item: None,
            attachments: Vec::new(),
            elapsed_ms: None,
            lines: 0,
            label: None,
            handle: None,
            images: 0,
            files: Vec::new(),
            steered: false,
            search: None,
            sources: Vec::new(),
            process: None,
            open_line: false,
            md_tail: markdown::Tail::default(),
        }
    }

    /// The answer's markdown (assistant cells; empty for other kinds), parsed on the first
    /// read and kept until the text changes. While the answer streams it is kept up to
    /// date a delta at a time.
    pub fn md(&self) -> &[MdBlock] {
        if self.kind != CellKind::Assistant {
            return &[];
        }
        self.md.get_or_init(|| markdown::parse(&self.text))
    }

    /// Count the lines of `chunk`, the next part of a tool's output.
    fn count_lines(&mut self, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        let breaks = chunk.bytes().filter(|b| *b == b'\n').count() as u32;
        let open_before = u32::from(self.open_line);
        self.open_line = !chunk.ends_with('\n');
        // A line left open before is closed by the chunk's first break, or goes on.
        self.lines = self.lines - open_before + breaks + u32::from(self.open_line);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Idle,
    Reading,
    Thinking,
    Writing,
    Tool(String),
    Waiting,
}

/// The last diff the engine sent ([`Event::Diff`]): what the Review tab shows, and the
/// `rev` a hunk revert names ([`low_types::Op::RevertHunks`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShownDiff {
    pub path: String,
    pub unified: String,
    /// Empty from an older engine.
    pub rev: String,
}

#[derive(Clone)]
pub struct AppState {
    pub cells: Vec<Cell>,
    next_version: u64,
    pub busy: bool,
    pub phase: Phase,
    pub phase_since: Instant,
    pub reading: Option<ReadProgressInfo>,
    pub meter: ContextMeter,
    pub mode: PermissionMode,
    pub model: String,
    pub reasoning: Option<ReasoningLevel>,
    /// What the model accepts for `Op::SetReasoning`: the effort picker's levels, or no
    /// picker when it is not adjustable. `None` when not known: offer every level.
    pub reasoning_control: Option<ReasoningControl>,
    pub todos: Vec<Todo>,
    /// Files the session changed and has not reverted (the Changes panel), in the order it
    /// first changed them.
    pub changes: Vec<FileChangeSummary>,
    /// The last `Event::Diff`. Dropped when that file changes again.
    pub diff: Option<ShownDiff>,
    /// The last `Event::RewindPreview`: (checkpoint, files a rewind would change). Dropped
    /// when any file changes.
    pub rewind_preview: Option<(low_types::ItemId, Vec<FileChangeSummary>)>,
    /// What else that rewind does or cannot do, in sentences (`Event::RewindPreview`'s
    /// `notes`: "Also undoes what 2 commands changed (5 files)."). Kept and dropped with
    /// [`Self::rewind_preview`].
    pub rewind_notes: Vec<String>,
    /// The session's background commands, running or ended, in the order they started
    /// (`Snapshot::processes`, then `Event::Process`, each put by `id`; plan-windows-shell
    /// 2.3). A rewind keeps them: the engine says when it stopped one.
    pub processes: Vec<low_types::ProcessNode>,
    /// The pinned notes, numbered from 1 (`Command::Unpin` takes the number).
    pub pins: Vec<Pin>,
    /// Messages sent during the turn that wait for it to end, oldest first; `Op::Unqueue`
    /// takes one back.
    pub queued: Vec<QueuedMessage>,
    pub pending: VecDeque<Pending>,
    pub stats: SessionStats,
    pub last_turn: Option<TurnStats>,
    pub last_timings: Option<Timings>,
    pub session: SessionInfo,
    pub show_thinking: bool,
    /// Bumped whenever anything visible changes.
    pub generation: u64,
    /// The call of the user's own `!` command while it runs outside a turn (the session is
    /// busy until it ends, so it can be stopped).
    shell: Option<String>,
    /// The compaction that runs now: the session is busy, the phase follows the summary as
    /// the model reads and writes it, and no cell shows it. A divider and a notice follow.
    pub compaction: Option<Compaction>,
    /// The session's local model loads (from `Event::Server`): until it is ready, it
    /// exits, or the turn ends.
    pub loading: Option<Loading>,
    /// The session's local model has a server ready (the snapshot's, then
    /// `Event::Server`). A local model that has none loads with the next message.
    pub loaded: bool,
    /// What keeps the session from going on as it is, for its banner (ui-spec.md 6.11),
    /// from the snapshot and `Event::Problem`.
    pub problem: Option<low_types::SessionProblem>,
    /// Where the model runs, for its icon; `None` when the host does not say.
    pub place: Option<low_types::ModelPlace>,
    /// Whether this session offers auto mode (the OS sandbox is verified, or the host was
    /// started with `--dangerously-auto`); `None` when the engine does not say, and the
    /// frontend's own answer stands.
    pub auto_allowed: Option<bool>,
    /// The modes this session offers, in ladder order (`Snapshot::modes`); empty when the
    /// engine does not say, and the frontend offers plan, ask, accept-edits and auto by
    /// `auto_allowed`.
    pub modes: Vec<low_types::PermissionMode>,
    /// Who pays for the model (`low_view::usage` words its cost); `None` from an engine
    /// that does not say.
    pub billing: Option<low_types::Billing>,
    /// The session's profile; `None` is `code` (or an engine that does not say).
    pub profile: Option<String>,
    /// Whether the model reads images; `None` when not known (offer none).
    pub vision: Option<bool>,
    /// What the model takes of attached files (`Snapshot::inputs`); `None` when the engine
    /// does not say.
    pub inputs: Option<low_types::InputLimits>,
    /// Why the session's model is not offered sub-agents (`Snapshot::agents_off`, then
    /// `Event::ModelChanged`): the Agents tab's empty state says so. `None` when it is
    /// offered, or the engine does not say.
    pub agents_off: Option<low_types::AgentsOff>,
    /// The turn the cells reached, and the ids of its tool calls in the order the model
    /// made them: a call's handle is its place there (`#turn.n`).
    turn: u32,
    turn_calls: Vec<String>,
    /// The web calls the provider runs in the answer that streams now
    /// ([`Event::HostedTool`]), by id: their cells are live steps until the answer is
    /// committed, which keeps them in place, finished.
    hosted: Vec<String>,
    /// The model's price, when one applies.
    pub price: Option<low_types::Rate>,
    /// The session's sub-agents (the snapshot's, then `Event::Agent` and
    /// `Event::AgentStep`).
    pub agents: crate::agents::AgentTree,
    /// The request the user stepped to with "Next request", while it still waits.
    shown_pending: Option<low_types::RequestId>,
    /// The prompts of the `task` calls the answers made, by call, for their sub-agents'
    /// nodes, which may come after the answer.
    task_prompts: std::collections::HashMap<String, String>,
    /// When the calls that run side by side now began: a batch keeps its time while its
    /// calls start, end and wait.
    batch_since: Option<Instant>,
    /// How the session runs its commands (`low_types::SessionSandbox`), as the host says;
    /// `None` when it does not. The frontend sets it ([`AppState::set_sandbox`]).
    pub sandbox: Option<low_types::SessionSandbox>,
    /// The `bash` calls that asked to run outside the sandbox, by id.
    outside: std::collections::BTreeSet<String>,
}

/// A local model that loads, and the memory it needs of the budget, in MiB, once the
/// server's own projection is read.
#[derive(Clone, Debug, PartialEq)]
pub struct Loading {
    pub model: String,
    pub needed_mib: Option<u64>,
    pub budget_mib: Option<u64>,
    /// The stage reached (`ServerEvent::Stage`); `None` before the first.
    pub stage: Option<low_types::LoadStage>,
    /// The share of the load done, 0 to 1, against the last recorded load of the model.
    pub progress: Option<f32>,
    /// The time left against the same record.
    pub eta_ms: Option<u64>,
}

/// First text block of a user message (reminders are separate blocks and not shown).
fn user_text(m: &low_types::Message) -> String {
    m.content
        .iter()
        .find_map(|b| match b {
            ContentBlock::Text { text } => Some(text.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

/// A user message as its bubble shows it: as typed, without the files its mentions
/// attached (the message the model reads has them after the text).
pub fn typed_text(item: &low_types::TranscriptItem) -> String {
    item.shown
        .text
        .clone()
        .unwrap_or_else(|| user_text(&item.message))
}

/// The cards of the files attached to a user message, each saying the form it was sent in
/// (`Shown::files`). The host fills `thumb` and `state`.
pub fn file_cards(item: &low_types::TranscriptItem) -> Vec<low_types::FileCard> {
    let sent = &item.shown.files;
    item.message
        .content
        .iter()
        .filter_map(|b| match b {
            ContentBlock::File(f) => Some(f),
            _ => None,
        })
        .enumerate()
        .map(|(i, f)| crate::attach::card(item.turn, f, sent.get(i)))
        .collect()
}

/// The cell of a user message, with its attachments; `None` when it has neither text nor
/// files to show.
fn user_cell(item: &low_types::TranscriptItem) -> Option<Cell> {
    let text = typed_text(item);
    let files = file_cards(item);
    if text.trim().is_empty() && files.is_empty() {
        return None;
    }
    let mut c = Cell::new(CellKind::User, text);
    // Its item, to rewind to: a message replayed from the log too (`/rewind` after a
    // resume).
    c.item = Some(item.id);
    c.attachments = item.shown.attachments.clone();
    c.images = item.shown.images;
    c.files = files;
    if item.origin == Origin::User {
        c.handle = Some(Handle::turn(item.turn));
    }
    Some(c)
}

/// The user cell of a message steered into a step ([`low_types::Shown::steer`]).
fn steered_cell(text: &str) -> Option<Cell> {
    if text.trim().is_empty() {
        return None;
    }
    let mut c = Cell::new(CellKind::User, text);
    c.steered = true;
    Some(c)
}

impl AppState {
    pub fn new(snap: &Snapshot, show_thinking: bool) -> Self {
        let mut s = Self {
            cells: Vec::new(),
            next_version: 1,
            busy: snap.busy,
            phase: if snap.busy {
                Phase::Reading
            } else {
                Phase::Idle
            },
            phase_since: Instant::now(),
            reading: None,
            meter: snap.meter.clone(),
            mode: snap.mode,
            model: snap.model.to_string(),
            reasoning: snap.reasoning,
            reasoning_control: snap.reasoning_control.clone(),
            todos: snap.todos.clone(),
            changes: snap.changes.clone(),
            diff: None,
            rewind_preview: None,
            rewind_notes: Vec::new(),
            processes: snap.processes.clone(),
            pins: snap.pins.clone(),
            queued: snap.queued.clone(),
            pending: snap.pending.iter().cloned().collect(),
            stats: snap.stats.clone(),
            last_turn: None,
            last_timings: None,
            session: snap.session.clone(),
            show_thinking,
            generation: 1,
            shell: None,
            compaction: None,
            loading: None,
            loaded: snap.server.as_ref().is_some_and(|s| s.ready),
            problem: snap.problem.clone(),
            place: snap.place,
            auto_allowed: snap.auto_allowed,
            modes: snap.modes.clone(),
            billing: snap.billing,
            price: snap.price.clone(),
            profile: snap.profile.clone(),
            vision: snap.vision,
            inputs: snap.inputs.clone(),
            agents_off: snap.agents_off,
            turn: 0,
            turn_calls: Vec::new(),
            hosted: Vec::new(),
            agents: crate::agents::AgentTree::default(),
            shown_pending: None,
            task_prompts: Default::default(),
            batch_since: None,
            sandbox: None,
            outside: Default::default(),
        };
        for item in &snap.items {
            s.replay_item(item);
        }
        // The running turn's sub-agents, newer than what its answers kept.
        for a in &snap.agents {
            s.agents.put(a.node.clone());
            for step in &a.steps {
                s.agents.step(&a.node.call, step.clone());
            }
        }
        match &snap.live {
            // A compaction's summary is no answer: no cells for it.
            Some(live) if live.compaction.is_some() => s.compaction = live.compaction,
            Some(live) => {
                if !live.thinking.is_empty() {
                    let mut c = Cell::new(CellKind::Thinking, live.thinking.clone());
                    c.streaming = true;
                    s.push(c);
                }
                for call in &live.hosted {
                    s.hosted_tool(call);
                }
                if !live.text.is_empty() {
                    let mut c = Cell::new(CellKind::Assistant, live.text.clone());
                    c.streaming = true;
                    s.push(c);
                }
            }
            None => {}
        }
        if snap.busy {
            let running: Vec<&str> = match &snap.live {
                Some(l) if !l.tools.is_empty() => l.tools.iter().map(String::as_str).collect(),
                Some(l) => l.tool.as_deref().into_iter().collect(),
                None => Vec::new(),
            };
            s.calls_in_flight(&running);
        }
        s.place_agents();
        let calls: Vec<(String, String)> = s
            .processes
            .iter()
            .map(|p| (p.call.clone(), p.id.clone()))
            .collect();
        for (call, id) in calls {
            s.place_process(&call, &id);
        }
        s
    }

    /// Give the `bash` cell of `call` the background command `id` it started; nothing
    /// when the cell is not there (or has it already).
    fn place_process(&mut self, call: &str, id: &str) {
        let Some(i) = self
            .cells
            .iter()
            .rposition(|c| c.kind == CellKind::Tool && c.call.as_deref() == Some(call))
        else {
            return;
        };
        if self.cells[i].process.as_deref() != Some(id) {
            self.cells[i].process = Some(id.to_string());
            self.bump(i);
        }
    }

    /// A background command started or changed: put by its `id`.
    fn put_process(&mut self, node: &low_types::ProcessNode) {
        match self.processes.iter_mut().find(|p| p.id == node.id) {
            Some(p) => *p = node.clone(),
            None => self.processes.push(node.clone()),
        }
        self.place_process(&node.call, &node.id);
    }

    /// The background commands that still run.
    pub fn running_processes(&self) -> usize {
        self.processes.iter().filter(|p| p.running()).count()
    }

    /// A background command by its id (`b1`).
    pub fn process(&self, id: &str) -> Option<&low_types::ProcessNode> {
        self.processes.iter().find(|p| p.id == id)
    }

    /// A snapshot taken while an answer's calls run: of its calls that have not finished,
    /// those `running` (one, or a batch of sub-agents) stream as they do live, and those
    /// after them have not started, so they get their cells when they start. (Calls that
    /// finished have their summary or result.)
    fn calls_in_flight(&mut self, running: &[&str]) {
        let turn = self
            .cells
            .iter()
            .rposition(|c| c.kind == CellKind::User)
            .map_or(0, |i| i + 1);
        let mut i = turn;
        while i < self.cells.len() {
            let c = &self.cells[i];
            // A web search the provider runs is not one of the answer's calls.
            if c.kind != CellKind::Tool || c.summary.is_some() || c.search.is_some() {
                i += 1;
            } else if c
                .call
                .as_deref()
                .is_some_and(|call| running.contains(&call))
            {
                self.cells[i].streaming = true;
                i += 1;
            } else {
                self.cells.remove(i);
            }
        }
        if let Some(first) = self.running_call() {
            self.batch_since = Some(Instant::now());
            if self.pending.is_empty() {
                self.set_tool_phase(first);
            } else {
                self.set_phase(Phase::Waiting);
            }
        }
    }

    /// The oldest tool call of the turn that still runs (not a web search the provider
    /// runs, not the user's own command).
    fn running_call(&self) -> Option<usize> {
        self.cells.iter().position(|c| {
            c.kind == CellKind::Tool
                && c.streaming
                && c.search.is_none()
                && c.call.is_some()
                && c.call != self.shell
        })
    }

    /// The phase of the call in cell `i`, whose time is the batch's while calls run side
    /// by side.
    fn set_tool_phase(&mut self, i: usize) {
        self.set_phase(Phase::Tool(self.cells[i].title.clone()));
        if let Some(since) = self.batch_since {
            self.phase_since = since;
        }
    }

    /// The turn waits for the user to answer an approval, which a call that starts or
    /// ends meanwhile does not change.
    fn waits_for_approval(&self) -> bool {
        self.phase == Phase::Waiting
            && self
                .pending
                .iter()
                .any(|p| matches!(p, Pending::Approval(_)))
    }

    /// A call of an answer, as it is replayed or committed: a `task` call's prompt for its
    /// sub-agent, and the sub-agent's final node when the log kept it; a `bash` call that
    /// asked to run outside the sandbox.
    fn note_task(
        &mut self,
        id: &str,
        name: &str,
        input: &serde_json::Value,
        node: Option<&low_types::AgentNode>,
    ) {
        if crate::sandbox::asks_outside(name, input) {
            self.outside.insert(id.to_string());
        }
        if name != crate::group::TASK {
            return;
        }
        if let Some(prompt) = input.get("prompt").and_then(|p| p.as_str()) {
            self.task_prompts.insert(id.to_string(), prompt.to_string());
        }
        if let Some(node) = node {
            self.agents.put(node.clone());
        }
    }

    /// How the session runs its commands, as the host says now.
    pub fn set_sandbox(&mut self, s: Option<low_types::SessionSandbox>) {
        self.sandbox = s;
    }

    /// The mark on a command row that ran outside the sandbox in a session whose commands
    /// start inside it: "outside the sandbox" ([`crate::sandbox::outside_mark`]). A call
    /// that was denied did not run, and has none.
    pub fn outside_mark(&self, cell: &Cell) -> Option<&'static str> {
        crate::sandbox::outside_mark(self.sandbox.as_ref(), self.ran_outside(cell))
    }

    /// The `bash` call of `cell` asked to run outside the sandbox and was not denied,
    /// whatever the session's sandbox (a frontend with its own state says the mark).
    pub fn ran_outside(&self, cell: &Cell) -> bool {
        let denied = cell
            .summary
            .as_ref()
            .is_some_and(|s| s.detail.as_deref() == Some("denied"));
        !denied && cell.call.as_ref().is_some_and(|c| self.outside.contains(c))
    }

    /// Give every sub-agent its `task` cell, where it is now, and its prompt.
    fn place_agents(&mut self) {
        if self.agents.is_empty() {
            return;
        }
        let calls: Vec<String> = self.agents.iter().map(|e| e.node.call.clone()).collect();
        for call in calls {
            self.place_agent(&call);
        }
    }

    /// Give `call`'s sub-agent its `task` cell, where it is now, and its prompt.
    fn place_agent(&mut self, call: &str) {
        if self.agents.get(call).is_none() {
            return;
        }
        let cell = self
            .cells
            .iter()
            .rposition(|c| c.kind == CellKind::Tool && c.call.as_deref() == Some(call));
        let prompt = self.task_prompts.get(call);
        if let Some(e) = self.agents.get_mut(call) {
            e.cell = cell;
            if e.prompt.is_none() {
                e.prompt = prompt.cloned();
            }
        }
    }

    fn replay_item(&mut self, item: &low_types::TranscriptItem) {
        match item.origin {
            Origin::User | Origin::Mention => {
                if let Some(c) = user_cell(item) {
                    self.push(c);
                }
            }
            Origin::Summary => self.push(Cell::new(
                CellKind::Divider,
                "earlier conversation compacted",
            )),
            Origin::Assistant
                if !low_types::search::web_searches(&item.message.content).is_empty() =>
            {
                self.replay_searched(item)
            }
            Origin::Assistant => {
                self.note_calls(item);
                let mut timed = item.shown.reasoning_ms.iter().copied();
                for (at, b) in item.message.content.iter().enumerate() {
                    match b {
                        ContentBlock::Thinking { text, .. } => {
                            let ms = timed.next();
                            if !text.trim().is_empty() {
                                let kind = match item.shown.is_note(at) {
                                    true => CellKind::Note,
                                    false => CellKind::Thinking,
                                };
                                let mut c = Cell::new(kind, text.clone());
                                c.elapsed_ms = ms;
                                self.push(c);
                            }
                        }
                        ContentBlock::Text { text } if !text.trim().is_empty() => {
                            let mut c = Cell::new(CellKind::Assistant, text.clone());
                            c.handle = Some(Handle::turn(item.turn));
                            c.sources = item.shown.sources.clone();
                            self.push(c)
                        }
                        ContentBlock::ToolUse {
                            id, name, input, ..
                        } => {
                            // As it was shown live, when the session log kept that; titled
                            // the way the engine titles a call otherwise.
                            let kept = item.shown.tools.iter().find(|t| t.call == *id);
                            self.note_task(id, name, input, kept.and_then(|t| t.agent.as_ref()));
                            let mut c = Cell::new(CellKind::Tool, "");
                            c.title = kept.map_or_else(
                                || low_types::tool_title(name, input),
                                |t| t.summary.title.clone(),
                            );
                            c.summary = kept.map(|t| t.summary.clone());
                            c.label = kept.and_then(|t| t.label.clone());
                            c.handle = self.call_handle(id);
                            c.call = Some(id.clone());
                            self.push(c);
                        }
                        _ => {}
                    }
                }
            }
            Origin::ToolResults => {
                self.attach_results(&item.message);
                if let Some(c) = item.shown.steer.as_deref().and_then(steered_cell) {
                    self.push(c);
                }
            }
            Origin::Reminder | Origin::Pin | Origin::Control => {}
        }
    }

    /// An answer with web searches, replayed as it was shown live: its reasoning, notes and
    /// calls in order, and its text in one cell (the provider splits it around the searches
    /// and their citations), the searches just before it, the sources on it.
    fn replay_searched(&mut self, item: &low_types::TranscriptItem) {
        self.note_calls(item);
        let mut searches: Vec<low_types::WebSearch> =
            low_types::search::web_searches(&item.message.content)
                .into_iter()
                .map(|(_, s)| s)
                .collect();
        let mut timed = item.shown.reasoning_ms.iter().copied();
        let mut text = String::new();
        let flush = |me: &mut Self, text: &mut String, searches: &mut Vec<low_types::WebSearch>| {
            for s in searches.drain(..) {
                me.push(crate::search::cell(&s));
            }
            let t = std::mem::take(text);
            if !t.trim().is_empty() {
                let mut c = Cell::new(CellKind::Assistant, t);
                c.handle = Some(Handle::turn(item.turn));
                c.sources = item.shown.sources.clone();
                me.push(c);
            }
        };
        for (at, b) in item.message.content.iter().enumerate() {
            match b {
                ContentBlock::Text { text: t } => text.push_str(t),
                ContentBlock::Opaque { .. } => {}
                ContentBlock::Thinking { text: t, .. } => {
                    let ms = timed.next();
                    if !t.trim().is_empty() {
                        let kind = match item.shown.is_note(at) {
                            true => CellKind::Note,
                            false => CellKind::Thinking,
                        };
                        let mut c = Cell::new(kind, t.clone());
                        c.elapsed_ms = ms;
                        self.push(c);
                    }
                }
                ContentBlock::ToolUse {
                    id, name, input, ..
                } => {
                    flush(self, &mut text, &mut searches);
                    let kept = item.shown.tools.iter().find(|t| t.call == *id);
                    self.note_task(id, name, input, kept.and_then(|t| t.agent.as_ref()));
                    let mut c = Cell::new(CellKind::Tool, "");
                    c.title = kept.map_or_else(
                        || low_types::tool_title(name, input),
                        |t| t.summary.title.clone(),
                    );
                    c.summary = kept.map(|t| t.summary.clone());
                    c.label = kept.and_then(|t| t.label.clone());
                    c.handle = self.call_handle(id);
                    c.call = Some(id.clone());
                    self.push(c);
                }
                _ => {}
            }
        }
        flush(self, &mut text, &mut searches);
    }

    /// A web call the provider runs ([`Event::HostedTool`]): its live step, made the first
    /// time just before the answer's text that streams now (where the committed answer puts
    /// its searches) and changed in place after.
    fn hosted_tool(&mut self, call: &low_types::HostedCall) {
        let id = call.search.id.as_str();
        let new = crate::search::live_cell(call);
        let at = self
            .cells
            .iter()
            .rposition(|c| c.search.is_some() && !id.is_empty() && c.call.as_deref() == Some(id));
        match at {
            Some(i) => {
                if self.restep(i, new) {
                    self.bump(i);
                }
            }
            None => {
                let at = match self.cells.last() {
                    Some(c) if c.kind == CellKind::Assistant && c.streaming => self.cells.len() - 1,
                    _ => self.cells.len(),
                };
                self.insert(at, new);
                if !id.is_empty() {
                    self.hosted.push(id.to_string());
                }
            }
        }
        self.reading = None;
        if call.phase.live() {
            let title = crate::search::cell(&call.search).title;
            self.set_phase(Phase::Tool(title));
        } else if matches!(self.phase, Phase::Tool(_)) {
            self.set_phase(Phase::Reading);
        }
    }

    /// Make cell `i` the search step `new` says, keeping its place and handle. Whether
    /// anything changed.
    fn restep(&mut self, i: usize, new: Cell) -> bool {
        let c = &mut self.cells[i];
        if c.search == new.search
            && c.streaming == new.streaming
            && c.summary == new.summary
            && c.title == new.title
            && c.text == new.text
        {
            return false;
        }
        c.title = new.title;
        c.text = new.text;
        c.lines = new.lines;
        c.summary = new.summary;
        c.search = new.search;
        c.streaming = new.streaming;
        true
    }

    /// The live steps of web calls that the answer `kept` does not have (the provider
    /// dropped them, or the answer was cut off): gone. The others are the answer's now.
    fn drop_hosted(&mut self, kept: &[String]) {
        for id in std::mem::take(&mut self.hosted) {
            if kept.contains(&id) {
                continue;
            }
            if let Some(i) = self
                .cells
                .iter()
                .rposition(|c| c.search.is_some() && c.call.as_deref() == Some(id.as_str()))
            {
                self.cells.remove(i);
                self.generation += 1;
            }
        }
    }

    /// Learn the tool calls of an answer, in order, for their handles; a new turn starts
    /// the count again.
    fn note_calls(&mut self, item: &low_types::TranscriptItem) {
        if item.turn != self.turn {
            self.turn = item.turn;
            self.turn_calls.clear();
        }
        for b in &item.message.content {
            if let ContentBlock::ToolUse { id, .. } = b
                && !self.turn_calls.contains(id)
            {
                self.turn_calls.push(id.clone());
            }
        }
    }

    /// The handle of tool call `call` of the current turn, once its answer is known.
    fn call_handle(&self, call: &str) -> Option<Handle> {
        let at = self.turn_calls.iter().position(|c| c == call)?;
        let n = u32::try_from(at + 1).ok()?;
        (self.turn > 0).then(|| Handle::call(self.turn, n))
    }

    /// The handle of an answer cell of the current turn.
    fn turn_handle(&self) -> Option<Handle> {
        (self.turn > 0).then(|| Handle::turn(self.turn))
    }

    fn attach_results(&mut self, m: &low_types::Message) {
        for b in &m.content {
            if let ContentBlock::ToolResult {
                tool_use_id,
                content,
                is_error,
            } = b
                && let Some(i) = self
                    .cells
                    .iter()
                    .rposition(|c| c.call.as_deref() == Some(tool_use_id))
            {
                let cell = &mut self.cells[i];
                if cell.text.is_empty() {
                    let parts = result_parts(content);
                    let cleaned = clean(&parts);
                    // The model reads the result's handle on its first line; the cell
                    // shows the result without it.
                    let shown = Handle::strip(&cleaned).1;
                    cell.count_lines(shown);
                    cell.text = kept_output(shown);
                }
                if cell.summary.is_none() {
                    cell.summary = Some(ToolSummary {
                        ok: !is_error,
                        title: cell.title.clone(),
                        ..Default::default()
                    });
                }
                self.bump(i);
            }
        }
    }

    fn push(&mut self, c: Cell) {
        let at = self.cells.len();
        self.insert(at, c);
    }

    fn insert(&mut self, at: usize, mut c: Cell) {
        c.version = self.next_version;
        self.next_version += 1;
        self.cells.insert(at, c);
        self.generation += 1;
    }

    fn bump(&mut self, i: usize) {
        let c = &mut self.cells[i];
        if c.kind == CellKind::Assistant {
            if c.streaming {
                // The text only grows while it streams: parse the tail again.
                let mut blocks = c.md.take().unwrap_or_default();
                markdown::parse_tail(&c.text, &mut blocks, &mut c.md_tail);
                c.md = OnceLock::from(blocks);
            } else {
                // Parsed whole by the next reader.
                c.md = OnceLock::new();
                c.md_tail = markdown::Tail::default();
            }
        }
        c.version = self.next_version;
        self.next_version += 1;
        self.generation += 1;
    }

    fn set_phase(&mut self, p: Phase) {
        if self.phase != p {
            self.phase = p;
            self.phase_since = Instant::now();
        }
    }

    fn streaming_index(&self, kind: CellKind) -> Option<usize> {
        self.cells
            .iter()
            .rposition(|c| c.kind == kind && c.streaming)
    }

    /// The reasoning or note cell that streams now: thinking deltas go to it.
    fn streaming_thinking(&self) -> Option<usize> {
        self.cells
            .iter()
            .rposition(|c| matches!(c.kind, CellKind::Thinking | CellKind::Note) && c.streaming)
    }

    pub fn apply(&mut self, ev: &Event) {
        self.generation += 1;
        match ev {
            Event::TurnStarted { turn } => {
                if *turn != self.turn {
                    self.turn = *turn;
                    self.turn_calls.clear();
                }
                self.busy = true;
                self.shell = None;
                self.set_phase(Phase::Reading);
            }
            Event::ReadProgress(p) => {
                self.reading = Some(p.clone());
                self.set_phase(Phase::Reading);
            }
            // A compaction's summary: its progress shows in the phase, not in cells.
            Event::BlockStart { kind, .. } if self.compaction.is_some() => {
                self.reading = None;
                self.set_phase(match kind {
                    BlockKind::Thinking => Phase::Thinking,
                    _ => Phase::Writing,
                });
            }
            Event::TextDelta { .. } | Event::ThinkingDelta { .. } if self.compaction.is_some() => {}
            Event::BlockStart {
                kind: BlockKind::Thinking,
                note: true,
                ..
            } => {
                // A progress note: narration, written as text is.
                self.reading = None;
                let mut c = Cell::new(CellKind::Note, "");
                c.streaming = true;
                self.push(c);
                self.set_phase(Phase::Writing);
            }
            Event::BlockStart { kind, .. } => {
                self.reading = None;
                match kind {
                    BlockKind::Thinking => {
                        let mut c = Cell::new(CellKind::Thinking, "");
                        c.streaming = true;
                        self.push(c);
                        self.set_phase(Phase::Thinking);
                    }
                    // The answer's text goes on in the cell it streams into when nothing came
                    // between (a provider splits it around web searches and citations).
                    BlockKind::Text
                        if self
                            .cells
                            .last()
                            .is_some_and(|c| c.kind == CellKind::Assistant && c.streaming) =>
                    {
                        self.set_phase(Phase::Writing)
                    }
                    BlockKind::Text => {
                        let mut c = Cell::new(CellKind::Assistant, "");
                        c.streaming = true;
                        c.handle = self.turn_handle();
                        self.push(c);
                        self.set_phase(Phase::Writing);
                    }
                    BlockKind::ToolUse { .. } => self.set_phase(Phase::Writing),
                }
            }
            Event::TextDelta { text, .. } => {
                let i = match self.streaming_index(CellKind::Assistant) {
                    Some(i) => i,
                    None => {
                        let mut c = Cell::new(CellKind::Assistant, "");
                        c.streaming = true;
                        c.handle = self.turn_handle();
                        self.push(c);
                        self.cells.len() - 1
                    }
                };
                self.cells[i].text.push_str(&clean(text));
                self.bump(i);
            }
            Event::ThinkingDelta { text, .. } => {
                let i = match self.streaming_thinking() {
                    Some(i) => i,
                    None => {
                        let mut c = Cell::new(CellKind::Thinking, "");
                        c.streaming = true;
                        self.push(c);
                        self.cells.len() - 1
                    }
                };
                self.cells[i].text.push_str(&clean(text));
                self.bump(i);
            }
            Event::ToolInputDelta { .. } => {}
            Event::HostedTool(_) if self.compaction.is_some() => {}
            Event::HostedTool(call) => self.hosted_tool(call),
            Event::ItemCommitted(item) => match item.origin {
                Origin::User | Origin::Mention => {
                    if let Some(c) = user_cell(item) {
                        self.push(c);
                    }
                }
                Origin::Assistant => {
                    self.note_calls(item);
                    for b in &item.message.content {
                        if let ContentBlock::ToolUse {
                            id, name, input, ..
                        } = b
                        {
                            let node = item
                                .shown
                                .tools
                                .iter()
                                .find(|t| t.call == *id)
                                .and_then(|t| t.agent.as_ref());
                            self.note_task(id, name, input, node);
                        }
                    }
                    self.place_agents();
                    // The searches the provider ran. Those shown live stay where they are,
                    // finished as the answer says; live ones it does not have go.
                    let mut searches = low_types::search::web_searches(&item.message.content);
                    let ids: Vec<String> = searches.iter().map(|(_, s)| s.id.clone()).collect();
                    let live = std::mem::take(&mut self.hosted);
                    searches.retain(|(_, s)| {
                        let at = (!s.id.is_empty() && live.contains(&s.id))
                            .then(|| {
                                self.cells.iter().rposition(|c| {
                                    c.search.is_some() && c.call.as_deref() == Some(s.id.as_str())
                                })
                            })
                            .flatten();
                        match at {
                            Some(i) => {
                                if self.restep(i, crate::search::cell(s)) {
                                    self.bump(i);
                                }
                                false
                            }
                            None => true,
                        }
                    });
                    self.hosted = live;
                    self.drop_hosted(&ids);
                    // The last answer cell that streamed until now, if any.
                    let mut streamed = None;
                    let mut saw_thinking = false;
                    // The answer's reasoning blocks took this long, in order.
                    let mut timed = item.shown.reasoning_ms.iter().copied();
                    for i in 0..self.cells.len() {
                        if self.cells[i].streaming
                            && matches!(
                                self.cells[i].kind,
                                CellKind::Assistant | CellKind::Thinking | CellKind::Note
                            )
                        {
                            if self.cells[i].kind == CellKind::Assistant {
                                streamed = Some(i);
                            } else {
                                self.cells[i].elapsed_ms = timed.next();
                            }
                            saw_thinking |= self.cells[i].kind != CellKind::Assistant;
                            self.cells[i].streaming = false;
                            self.bump(i);
                        }
                    }
                    let saw_text = streamed.is_some();
                    let text = clean(&item.message.text()).into_owned();
                    if let Some(i) = streamed
                        && self.cells[i].text != text
                        && !text.is_empty()
                    {
                        // e.g. "(interrupted)" appended by the engine
                        self.cells[i].text = text.clone();
                        self.bump(i);
                    }
                    if !saw_thinking {
                        // Reasoning in one cell for every block (they took as long
                        // together), then each progress note as its own.
                        let (mut th, mut notes) = (String::new(), Vec::new());
                        for (at, b) in item.message.content.iter().enumerate() {
                            if let ContentBlock::Thinking { text, .. } = b {
                                match item.shown.is_note(at) {
                                    true if !text.trim().is_empty() => notes.push(text.clone()),
                                    true => {}
                                    false => th.push_str(text),
                                }
                            }
                        }
                        if !th.trim().is_empty() {
                            let mut c = Cell::new(CellKind::Thinking, th);
                            let ms = &item.shown.reasoning_ms;
                            c.elapsed_ms = (!ms.is_empty()).then(|| ms.iter().sum());
                            self.push(c);
                        }
                        for note in notes {
                            self.push(Cell::new(CellKind::Note, note));
                        }
                    }
                    // The searches not shown live, as steps just before the answer's text.
                    if !searches.is_empty() {
                        let last = streamed.filter(|&i| i + 1 == self.cells.len());
                        let moved = last.map(|_| self.cells.pop().expect("the last cell"));
                        for (_, s) in &searches {
                            self.push(crate::search::cell(s));
                        }
                        if let Some(c) = moved {
                            self.push(c);
                            streamed = Some(self.cells.len() - 1);
                        }
                    }
                    if !saw_text && !text.trim().is_empty() {
                        let mut c = Cell::new(CellKind::Assistant, text);
                        c.handle = Some(Handle::turn(item.turn));
                        c.sources = item.shown.sources.clone();
                        self.push(c);
                    } else if let Some(i) = streamed
                        && !item.shown.sources.is_empty()
                    {
                        self.cells[i].sources = item.shown.sources.clone();
                        self.bump(i);
                    }
                }
                Origin::ToolResults => {
                    self.attach_results(&item.message);
                    if let Some(c) = item.shown.steer.as_deref().and_then(steered_cell) {
                        self.push(c);
                    }
                }
                Origin::Summary => self.push(Cell::new(
                    CellKind::Divider,
                    "earlier conversation compacted",
                )),
                _ => {}
            },
            Event::ApprovalRequested(r) => {
                self.pending.push_back(Pending::Approval(r.clone()));
                self.set_phase(Phase::Waiting);
            }
            Event::AskRequested(r) => {
                self.pending.push_back(Pending::Ask(r.clone()));
                self.set_phase(Phase::Waiting);
            }
            Event::ApprovalDecided {
                request,
                call,
                allowed,
            } => self.decided(*request, call, *allowed),
            Event::ToolStarted {
                call, title, label, ..
            } => {
                if !self.busy {
                    // Outside a turn: the user's own `!` command.
                    self.busy = true;
                    self.shell = Some(call.clone());
                }
                let mut c = Cell::new(CellKind::Tool, "");
                c.title = title.clone();
                c.label = label.clone();
                // The user's own `!` command is not one of the turn's calls.
                if self.shell.as_deref() != Some(call.as_str()) {
                    c.handle = self.call_handle(call);
                }
                c.call = Some(call.clone());
                c.streaming = true;
                let first = self.running_call().is_none();
                self.push(c);
                if first {
                    self.batch_since = Some(Instant::now());
                }
                if !self.waits_for_approval() {
                    let oldest = self.running_call().unwrap_or(self.cells.len() - 1);
                    self.set_tool_phase(oldest);
                }
                self.place_agent(call);
            }
            Event::ToolOutput { call, chunk } => {
                if let Some(i) = self
                    .cells
                    .iter()
                    .rposition(|c| c.call.as_deref() == Some(call.as_str()))
                {
                    let chunk = clean(chunk);
                    if self.cells[i].text.len() < MAX_TOOL_OUTPUT {
                        self.cells[i].text.push_str(&chunk);
                    }
                    self.cells[i].count_lines(&chunk);
                    self.bump(i);
                }
            }
            Event::ToolFinished { call, summary } => {
                self.pending.retain(|p| match p {
                    Pending::Approval(a) => a.call.id != *call,
                    Pending::Ask(_) => true,
                });
                if let Some(i) = self
                    .cells
                    .iter()
                    .rposition(|c| c.call.as_deref() == Some(call.as_str()))
                {
                    self.cells[i].summary = Some(summary.clone());
                    self.cells[i].streaming = false;
                    self.bump(i);
                }
                if self.shell.as_deref() == Some(call.as_str()) {
                    self.shell = None;
                    self.busy = false;
                    self.set_phase(Phase::Idle);
                } else if let Some(i) = self.running_call() {
                    // A batch goes on until its last call ends, at its own time.
                    if !self.waits_for_approval() {
                        self.set_tool_phase(i);
                    }
                } else {
                    self.batch_since = None;
                    self.set_phase(Phase::Reading);
                }
            }
            Event::Usage { timings, .. } => {
                if timings.is_some() {
                    self.last_timings = timings.clone();
                }
            }
            Event::Context(m) => self.meter = m.clone(),
            Event::Todos { todos } => self.todos = todos.clone(),
            Event::Pins { pins } => self.pins = pins.clone(),
            Event::Queued { messages } => self.queued = messages.clone(),
            Event::ModeChanged { mode } => self.mode = *mode,
            Event::ModelChanged {
                model,
                reasoning_control,
                place,
                billing,
                price,
                vision,
                inputs,
                agents_off,
            } => {
                self.model = model.to_string();
                self.agents_off = *agents_off;
                // The old model's answer is not the new one's: unknown until it is said.
                self.vision = *vision;
                self.inputs = inputs.clone();
                // An engine that says who pays says the price with it.
                if billing.is_some() {
                    self.billing = *billing;
                    self.price = price.clone();
                }
                // The effort picker offers the new model's levels at once; when they are
                // not known, what it offered stays.
                if reasoning_control.is_some() {
                    self.reasoning_control = reasoning_control.clone();
                }
                self.place = *place;
                // Another model: a local one loads with the next message.
                self.loaded = false;
            }
            Event::Problem(p) => self.problem = p.clone(),
            Event::Agent(node) => {
                self.agents.put(node.clone());
                self.place_agent(&node.call);
            }
            Event::AgentStep { call, step } => self.agents.step(call, step.clone()),
            // The engine's own wait, read by a parent from its sub-agents: their nodes say it.
            Event::Held(_) => {}
            Event::Process(node) => self.put_process(node),
            Event::ReasoningChanged { level } => self.reasoning = *level,
            Event::CompactionStarted(c) => {
                self.compaction = Some(*c);
                self.busy = true;
                self.reading = None;
                self.set_phase(Phase::Reading);
            }
            Event::CompactionFinished { stats, .. } => {
                if let Some(s) = stats {
                    self.stats = s.clone();
                }
                if let Some(c) = self.compaction.take() {
                    self.reading = None;
                    if c.in_turn {
                        // The turn goes on: the model reads the new epoch next.
                        self.set_phase(Phase::Reading);
                    } else {
                        self.busy = false;
                        self.set_phase(Phase::Idle);
                    }
                }
            }
            Event::EpochStarted { epoch, reason } => {
                let what = match reason {
                    EpochReason::Compaction => format!("context compacted · epoch {epoch}"),
                    EpochReason::Clear => "context cleared".to_string(),
                    EpochReason::ReasoningChange => {
                        "reasoning level changed · context restarted".to_string()
                    }
                    EpochReason::MemoryReload => "memory reloaded".to_string(),
                    EpochReason::ModelChange => "model changed".to_string(),
                    _ => format!("epoch {epoch}"),
                };
                self.push(Cell::new(CellKind::Divider, what));
            }
            Event::Server(e) => self.server(e),
            Event::CheckpointCreated { .. } | Event::Suspended => {}
            Event::Notice { level, text } => {
                self.push(Cell::new(CellKind::Notice(*level), text.clone()))
            }
            Event::Report { title, body } => {
                let mut c = Cell::new(CellKind::Report, body.clone());
                c.title = title.clone();
                self.push(c);
            }
            Event::Rewound { to } => {
                if let Some(i) = self.cells.iter().position(|c| c.item == Some(*to)) {
                    self.agents.truncate(i);
                    self.cells.truncate(i);
                }
                self.push(Cell::new(CellKind::Divider, "rewound"));
                self.rewind_preview = None;
                self.rewind_notes.clear();
            }
            Event::FileChanged {
                path,
                call,
                created,
                added,
                removed,
                hunks,
                deleted,
                binary,
            } => {
                // A `bash` call's change, as the command checkpoints find it (plan-windows-
                // shell 2.4): counted among the edits and as a command's.
                let command = u32::from(self.cells.iter().any(|c| {
                    c.kind == CellKind::Tool
                        && c.call.as_deref() == Some(call.as_str())
                        && (c.title == "bash" || c.title.starts_with("bash "))
                }));
                match self.changes.iter_mut().find(|c| c.path == *path) {
                    Some(c) => {
                        c.created = *created;
                        c.added = *added;
                        c.removed = *removed;
                        c.hunks = *hunks;
                        c.deleted = *deleted;
                        c.binary = *binary;
                        c.edits += 1;
                        c.commands += command;
                    }
                    None => self.changes.push(FileChangeSummary {
                        commands: command,
                        unkept: None,
                        path: path.clone(),
                        created: *created,
                        added: *added,
                        removed: *removed,
                        edits: 1,
                        hunks: *hunks,
                        deleted: *deleted,
                        binary: *binary,
                    }),
                }
                self.drop_stale(path);
            }
            Event::FileReverted { path } => {
                self.changes.retain(|c| c.path != *path);
                self.drop_stale(path);
            }
            Event::Changes { files } => {
                self.changes = files.clone();
                self.diff = None;
                self.rewind_preview = None;
                self.rewind_notes.clear();
            }
            Event::Diff { path, unified, rev } => {
                self.diff = Some(ShownDiff {
                    path: path.clone(),
                    unified: unified.clone(),
                    rev: rev.clone(),
                })
            }
            Event::RewindPreview { to, files, notes } => {
                self.rewind_preview = Some((*to, files.clone()));
                self.rewind_notes = notes.clone();
            }
            Event::TurnFinished { stats, .. } => {
                // Web calls no answer kept: the turn ended before its answer.
                self.drop_hosted(&[]);
                self.busy = false;
                self.shell = None;
                self.reading = None;
                self.loading = None;
                for i in 0..self.cells.len() {
                    if self.cells[i].streaming {
                        self.cells[i].streaming = false;
                        self.bump(i);
                    }
                }
                self.stats.absorb(stats);
                self.last_turn = Some(stats.clone());
                self.batch_since = None;
                self.set_phase(Phase::Idle);
            }
        }
    }

    /// A local model's server: while it loads, the status line says so, with the memory
    /// it needs once the server's projection is read.
    fn server(&mut self, e: &ServerEvent) {
        match e {
            ServerEvent::Loading { model } => {
                self.loaded = false;
                self.loading = Some(Loading {
                    model: model.clone(),
                    needed_mib: None,
                    budget_mib: None,
                    stage: None,
                    progress: None,
                    eta_ms: None,
                });
            }
            ServerEvent::Projection {
                needed_mib,
                free_mib,
            } => {
                if let Some(l) = &mut self.loading {
                    l.needed_mib = Some(*needed_mib);
                    l.budget_mib = Some(*free_mib);
                }
            }
            ServerEvent::Ready { .. } => {
                self.loading = None;
                self.loaded = true;
            }
            ServerEvent::Exited { .. } => {
                self.loading = None;
                self.loaded = false;
            }
            ServerEvent::Stage {
                stage,
                progress,
                eta_ms,
            } => {
                if let Some(l) = &mut self.loading {
                    l.stage = Some(*stage);
                    l.progress = *progress;
                    l.eta_ms = *eta_ms;
                }
            }
            ServerEvent::Log { .. } => {}
        }
    }

    /// The turn the cells reached (`Event::TurnStarted`); 0 before the first.
    pub fn turn(&self) -> u32 {
        self.turn
    }

    /// The request the approval card shows: the one the user stepped to while it still
    /// waits, else the oldest.
    pub fn current_pending(&self) -> Option<&Pending> {
        let id = |p: &Pending| match p {
            Pending::Approval(a) => a.id,
            Pending::Ask(q) => q.id,
        };
        self.shown_pending
            .and_then(|want| self.pending.iter().find(|p| id(p) == want))
            .or_else(|| self.pending.front())
    }

    /// Show the next request in the queue (or the one before), without answering the one
    /// shown. It wraps around.
    pub fn step_pending(&mut self, forward: bool) {
        let n = self.pending.len();
        if n < 2 {
            return;
        }
        let at = self
            .current_pending()
            .and_then(|c| self.pending.iter().position(|p| p == c))
            .unwrap_or(0);
        let next = if forward {
            (at + 1) % n
        } else {
            (at + n - 1) % n
        };
        self.show_pending(match &self.pending[next] {
            Pending::Approval(a) => a.id,
            Pending::Ask(q) => q.id,
        });
    }

    /// Show this request on the card ("Review in chat").
    pub fn show_pending(&mut self, request: low_types::RequestId) {
        self.shown_pending = Some(request);
        self.generation += 1;
    }

    /// An approval was answered: it leaves `pending`, and an allowed call shows as running
    /// from now on (a denied one finishes next).
    ///
    /// While other requests wait the turn still waits. Else the call runs on when it was
    /// allowed, or when a sub-agent asked (its step was denied, it goes on); a denied call
    /// of the session's own ends next, so the phase waits for that.
    pub fn decided(&mut self, request: low_types::RequestId, call: &str, allowed: bool) {
        let relayed = self
            .pending
            .iter()
            .any(|p| matches!(p, Pending::Approval(a) if a.id == request && a.agent.is_some()));
        self.pending
            .retain(|p| !matches!(p, Pending::Approval(a) if a.id == request));
        if self.waits_for_approval() || !(allowed || relayed) {
            return;
        }
        let this = self
            .cells
            .iter()
            .rposition(|c| c.call.as_deref() == Some(call));
        let runs = this
            .filter(|&i| allowed || self.cells[i].streaming)
            .or_else(|| self.running_call());
        if let Some(i) = runs {
            self.set_tool_phase(i);
        }
    }

    /// A file's content changed: a diff of it and any rewind preview are out of date.
    fn drop_stale(&mut self, path: &str) {
        if self.diff.as_ref().is_some_and(|d| d.path == *path) {
            self.diff = None;
        }
        self.rewind_preview = None;
        self.rewind_notes.clear();
    }

    /// Toggle the expanded view of the most recent tool cell.
    pub fn toggle_last_tool(&mut self) {
        if let Some(i) = self.cells.iter().rposition(|c| c.kind == CellKind::Tool) {
            self.cells[i].expanded = !self.cells[i].expanded;
            self.bump(i);
        }
    }

    pub fn toggle_thinking(&mut self) {
        self.show_thinking = !self.show_thinking;
        for i in 0..self.cells.len() {
            if self.cells[i].kind == CellKind::Thinking {
                self.bump(i);
            }
        }
    }

    /// Seconds left reading the prompt, if known.
    pub fn read_eta(&self) -> Option<f32> {
        let r = self.reading.as_ref()?;
        if r.tok_per_s <= 0.0 || r.total <= r.processed {
            return None;
        }
        Some((r.total - r.processed) as f32 / r.tok_per_s)
    }

    /// The user cell `n` turns back (1 = the last one): (item id, text).
    pub fn user_turn_back(&self, n: usize) -> Option<(low_types::ItemId, String)> {
        self.cells
            .iter()
            .rev()
            .filter(|c| c.kind == CellKind::User && c.item.is_some())
            .nth(n.saturating_sub(1))
            .map(|c| (c.item.unwrap(), c.text.clone()))
    }

    pub fn note(&mut self, level: Level, text: impl Into<String>) {
        self.push(Cell::new(CellKind::Notice(level), text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{ItemId, Message, ModelRef, Role, StopReason, TokenCount, TranscriptItem};

    fn snap() -> Snapshot {
        Snapshot {
            processes: Vec::new(),
            agents_off: None,
            agents: Vec::new(),
            inputs: None,
            profile: None,
            vision: None,
            session: SessionInfo {
                id: low_types::SessionId("s".into()),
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
            mode: PermissionMode::Ask,
            model: ModelRef::new("local", "m"),
            reasoning: None,
            reasoning_control: None,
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

    /// A resumed session's messages can be rewound to: their cells carry their items
    /// (`/rewind` in the terminal after a resume).
    #[test]
    fn replayed_messages_keep_their_items() {
        let mut first = item(Origin::User, Message::user_text("Fix the lexer"));
        first.id = ItemId(4);
        let mut snapshot = snap();
        snapshot.items = vec![first];
        let s = AppState::new(&snapshot, false);
        assert_eq!(
            s.user_turn_back(1),
            Some((ItemId(4), "Fix the lexer".to_string()))
        );
    }

    fn item(origin: Origin, m: Message) -> TranscriptItem {
        TranscriptItem {
            id: ItemId(1),
            epoch: 0,
            turn: 1,
            origin,
            message: m,
            tokens: TokenCount::default(),
            shown: Default::default(),
        }
    }

    fn answer(turn: u32, calls: &[&str]) -> TranscriptItem {
        let mut content = vec![ContentBlock::Text {
            text: "Looking.".into(),
        }];
        for c in calls {
            content.push(ContentBlock::ToolUse {
                id: (*c).into(),
                name: "read".into(),
                input: serde_json::json!({"path": "a.rs"}),
                raw: None,
            });
        }
        let mut it = item(Origin::Assistant, Message::new(Role::Assistant, content));
        it.turn = turn;
        it
    }

    fn results(turn: u32, calls: &[(&str, &str)], steer: Option<&str>) -> TranscriptItem {
        let content = calls
            .iter()
            .map(|(id, text)| ContentBlock::ToolResult {
                tool_use_id: (*id).into(),
                content: vec![low_types::ResultPart::text(*text)],
                is_error: false,
            })
            .collect();
        let mut it = item(Origin::ToolResults, Message::new(Role::User, content));
        it.turn = turn;
        it.shown.steer = steer.map(str::to_string);
        it
    }

    fn handles(s: &AppState) -> Vec<(CellKind, Option<String>)> {
        s.cells
            .iter()
            .map(|c| (c.kind, c.handle.map(|h| h.to_string())))
            .collect()
    }

    /// A `bash` call that ran outside the sandbox says so on its row, live and replayed, in
    /// a session whose commands start inside it; one that was denied did not run.
    #[test]
    fn a_command_outside_the_sandbox_is_marked() {
        let bash = |id: &str, outside: bool| ContentBlock::ToolUse {
            id: id.into(),
            name: "bash".into(),
            input: serde_json::json!({"command": "npm i", "outside_sandbox": outside}),
            raw: None,
        };
        let mut it = item(
            Origin::Assistant,
            Message::new(
                Role::Assistant,
                vec![bash("in", false), bash("out", true), bash("no", true)],
            ),
        );
        it.turn = 1;
        let mut snap = snap();
        snap.items = vec![it.clone()];
        let replayed = AppState::new(&snap, false);
        let mut live = AppState::new(&self::snap(), false);
        live.apply(&Event::ItemCommitted(it));
        for id in ["in", "out", "no"] {
            live.apply(&Event::ToolStarted {
                call: id.into(),
                name: "bash".into(),
                title: "bash npm i".into(),
                label: None,
            });
        }
        live.apply(&Event::ToolFinished {
            call: "no".into(),
            summary: low_types::ToolSummary {
                detail: Some("denied".into()),
                ..Default::default()
            },
        });
        for mut s in [replayed, live] {
            let marks = |s: &AppState| -> Vec<Option<&str>> {
                ["in", "out"]
                    .iter()
                    .map(|id| {
                        let c = s.cells.iter().find(|c| c.call.as_deref() == Some(*id));
                        c.and_then(|c| s.outside_mark(c))
                    })
                    .collect()
            };
            assert_eq!(marks(&s), [None, None], "the host has not said");
            s.set_sandbox(Some(low_types::SessionSandbox {
                state: low_types::SandboxState::Verified,
                ..Default::default()
            }));
            assert_eq!(marks(&s), [None, Some("outside the sandbox")]);
            s.set_sandbox(Some(low_types::SessionSandbox::default()));
            assert_eq!(
                marks(&s),
                [None, None],
                "every command runs outside: no mark"
            );
        }
    }

    /// A background command that runs outside the sandbox says so in its detail, in a
    /// session whose commands start inside it.
    #[test]
    fn a_background_command_outside_the_sandbox_is_marked() {
        let node = |id: &str, sandboxed: bool| low_types::ProcessNode {
            id: id.into(),
            command: "npm run dev".into(),
            sandboxed,
            ..Default::default()
        };
        let mut snap = snap();
        snap.processes = vec![node("b1", true), node("b2", false)];
        let mut s = AppState::new(&snap, false);
        let status =
            |s: &AppState, id: &str| crate::procs::detail(s, id, 0).unwrap().facts[0].1.clone();
        assert!(!status(&s, "b2").contains("outside the sandbox"));
        s.set_sandbox(Some(low_types::SessionSandbox {
            state: low_types::SandboxState::Verified,
            ..Default::default()
        }));
        assert!(!status(&s, "b1").contains("outside the sandbox"));
        assert!(
            status(&s, "b2").ends_with(" · outside the sandbox"),
            "{}",
            status(&s, "b2")
        );
    }

    #[test]
    fn replayed_cells_carry_their_handles_and_a_steered_message_follows_its_step() {
        let mut user = item(Origin::User, Message::user_text("Read the files"));
        user.turn = 2;
        user.shown.images = 2;
        let mut snap = snap();
        snap.items = vec![
            user,
            answer(2, &["c1", "c2"]),
            results(
                2,
                &[("c1", "[#2.1]\nfn main() {}"), ("c2", "no handle here")],
                Some("Only main, please"),
            ),
            answer(2, &["c3"]),
        ];
        let s = AppState::new(&snap, false);
        use CellKind::*;
        let h = |k, v: Option<&str>| (k, v.map(str::to_string));
        assert_eq!(
            handles(&s),
            [
                h(User, Some("#2")),
                h(Assistant, Some("#2")),
                h(Tool, Some("#2.1")),
                h(Tool, Some("#2.2")),
                h(User, None),
                h(Assistant, Some("#2")),
                h(Tool, Some("#2.3")),
            ]
        );
        assert_eq!(s.cells[0].images, 2);
        assert_eq!(
            s.cells[2].text, "fn main() {}",
            "the handle line is not shown"
        );
        assert_eq!(s.cells[3].text, "no handle here");
        assert!(s.cells[4].steered && s.cells[4].item.is_none());
        assert_eq!(s.cells[4].text, "Only main, please");
    }

    #[test]
    fn live_cells_get_the_same_handles_and_a_new_turn_counts_again() {
        let mut s = AppState::new(&snap(), false);
        let mut user = item(Origin::User, Message::user_text("go"));
        user.turn = 3;
        s.apply(&Event::ItemCommitted(user));
        s.apply(&Event::TurnStarted { turn: 3 });
        s.apply(&Event::BlockStart {
            index: 0,
            kind: BlockKind::Text,
            note: false,
        });
        s.apply(&Event::TextDelta {
            index: 0,
            text: "Looking.".into(),
        });
        s.apply(&Event::ItemCommitted(answer(3, &["a", "b"])));
        for call in ["a", "b"] {
            s.apply(&Event::ToolStarted {
                call: call.into(),
                name: "read".into(),
                title: "read a.rs".into(),
                label: None,
            });
        }
        s.apply(&Event::ItemCommitted(results(
            3,
            &[("a", "[#3.1]\nok"), ("b", "[#3.2]\nok")],
            Some("and b.rs"),
        )));
        s.apply(&Event::TurnStarted { turn: 4 });
        s.apply(&Event::ItemCommitted(answer(4, &["c"])));
        s.apply(&Event::ToolStarted {
            call: "c".into(),
            name: "read".into(),
            title: "read c.rs".into(),
            label: None,
        });
        use CellKind::*;
        let h = |k, v: Option<&str>| (k, v.map(str::to_string));
        assert_eq!(
            handles(&s),
            [
                h(User, Some("#3")),
                h(Assistant, Some("#3")),
                h(Tool, Some("#3.1")),
                h(Tool, Some("#3.2")),
                h(User, None),
                h(Assistant, Some("#4")),
                h(Tool, Some("#4.1")),
            ]
        );
        assert_eq!(s.cells[2].text, "ok");
        assert!(s.cells[4].steered);
    }

    #[test]
    fn the_profile_and_vision_come_from_the_snapshot_and_a_load_reports_its_stage() {
        let mut snap = snap();
        snap.profile = Some("research".into());
        snap.vision = Some(true);
        let mut s = AppState::new(&snap, false);
        assert_eq!(s.profile.as_deref(), Some("research"));
        assert_eq!(s.vision, Some(true));
        s.apply(&Event::Server(ServerEvent::Loading { model: "m".into() }));
        s.apply(&Event::Server(ServerEvent::Stage {
            stage: low_types::LoadStage::Weights,
            progress: Some(0.25),
            eta_ms: Some(9_000),
        }));
        let l = s.loading.clone().unwrap();
        assert_eq!(l.stage, Some(low_types::LoadStage::Weights));
        assert_eq!((l.progress, l.eta_ms), (Some(0.25), Some(9_000)));
        s.apply(&Event::Server(ServerEvent::Ready { ctx: 1, port: 2 }));
        assert_eq!(s.loading, None);
    }

    #[test]
    fn streaming_turn_builds_cells() {
        let mut s = AppState::new(&snap(), false);
        s.apply(&Event::ItemCommitted(item(
            Origin::User,
            Message::user_text("hi"),
        )));
        s.apply(&Event::TurnStarted { turn: 1 });
        s.apply(&Event::BlockStart {
            index: 0,
            kind: BlockKind::Thinking,
            note: false,
        });
        s.apply(&Event::ThinkingDelta {
            index: 0,
            text: "hmm".into(),
        });
        s.apply(&Event::BlockStart {
            index: 1,
            kind: BlockKind::Text,
            note: false,
        });
        s.apply(&Event::TextDelta {
            index: 1,
            text: "**Hello**".into(),
        });
        s.apply(&Event::ItemCommitted(item(
            Origin::Assistant,
            Message::new(
                Role::Assistant,
                vec![ContentBlock::Text {
                    text: "**Hello**".into(),
                }],
            ),
        )));
        s.apply(&Event::ToolStarted {
            call: "c1".into(),
            name: "read".into(),
            title: "read a.rs".into(),
            label: None,
        });
        s.apply(&Event::ToolFinished {
            call: "c1".into(),
            summary: ToolSummary {
                ok: true,
                title: "read a.rs".into(),
                ..Default::default()
            },
        });
        s.apply(&Event::TurnFinished {
            reason: StopReason::EndTurn,
            stats: TurnStats::default(),
        });
        let kinds: Vec<CellKind> = s.cells.iter().map(|c| c.kind).collect();
        assert_eq!(
            kinds,
            vec![
                CellKind::User,
                CellKind::Thinking,
                CellKind::Assistant,
                CellKind::Tool
            ]
        );
        assert!(s.cells.iter().all(|c| !c.streaming));
        assert!(s.cells[2].md()[0].spans[0].style.bold);
        assert!(!s.busy);
        assert_eq!(s.phase, Phase::Idle);
    }

    #[test]
    fn snapshot_replay_reconstructs_tools() {
        let mut sn = snap();
        sn.items
            .push(item(Origin::User, Message::user_text("list")));
        sn.items.push(item(
            Origin::Assistant,
            Message::new(
                Role::Assistant,
                vec![ContentBlock::ToolUse {
                    id: "c1".into(),
                    name: "glob".into(),
                    input: serde_json::json!({"pattern": "*.rs"}),
                    raw: None,
                }],
            ),
        ));
        sn.items.push(item(
            Origin::ToolResults,
            Message::new(
                Role::User,
                vec![ContentBlock::ToolResult {
                    tool_use_id: "c1".into(),
                    content: vec![low_types::ResultPart::text("a.rs")],
                    is_error: false,
                }],
            ),
        ));
        let s = AppState::new(&sn, false);
        assert_eq!(s.cells[1].title, "glob *.rs");
        assert_eq!(s.cells[1].text, "a.rs");
        assert!(s.cells[1].summary.as_ref().unwrap().ok);
    }

    #[test]
    fn a_replayed_sub_agents_row_shows_its_report_only() {
        let mut sn = snap();
        sn.items.push(item(
            Origin::Assistant,
            Message::new(
                Role::Assistant,
                vec![ContentBlock::ToolUse {
                    id: "t1".into(),
                    name: "task".into(),
                    input: serde_json::json!({"description": "Find the parser", "prompt": "…"}),
                    raw: None,
                }],
            ),
        ));
        sn.items.push(item(
            Origin::ToolResults,
            Message::new(
                Role::User,
                vec![ContentBlock::ToolResult {
                    tool_use_id: "t1".into(),
                    content: vec![low_types::ResultPart::text("It is in src/parse.rs:12.")],
                    is_error: false,
                }],
            ),
        ));
        let s = AppState::new(&sn, false);
        assert_eq!(s.cells[0].title, "task Find the parser");
        assert_eq!(s.cells[0].text, "It is in src/parse.rs:12.");
    }

    /// An answer that calls `todo` and `read`, then its results.
    fn answer_with_calls() -> (TranscriptItem, TranscriptItem) {
        let call = |id: &str, name: &str, input| ContentBlock::ToolUse {
            id: id.into(),
            name: name.into(),
            input,
            raw: None,
        };
        let answer = item(
            Origin::Assistant,
            Message::new(
                Role::Assistant,
                vec![
                    call(
                        "t1",
                        "todo",
                        serde_json::json!({"todos": [{"text": "a"}, {"text": "b"}]}),
                    ),
                    call(
                        "r1",
                        "read",
                        serde_json::json!({"path": "src/lib.rs", "offset": 40, "limit": 13}),
                    ),
                ],
            ),
        );
        let result = |id: &str, text: &str| ContentBlock::ToolResult {
            tool_use_id: id.into(),
            content: vec![low_types::ResultPart::text(text)],
            is_error: false,
        };
        let results = item(
            Origin::ToolResults,
            Message::new(
                Role::User,
                vec![
                    result("t1", "Task list updated"),
                    result("r1", "    40\tfn a() {}"),
                ],
            ),
        );
        (answer, results)
    }

    #[test]
    fn replayed_calls_are_titled_as_the_engine_titles_them() {
        // From a log without summaries: titled as live, and summed up from the results.
        let (answer, results) = answer_with_calls();
        let mut sn = snap();
        sn.items = vec![answer, results];
        let s = AppState::new(&sn, false);
        let titles: Vec<&str> = s.cells.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["todo (2 items)", "read src/lib.rs:40-52"]);
        let summary = s.cells[1].summary.clone().unwrap();
        assert!(summary.ok && summary.detail.is_none() && summary.tokens == 0);
        assert_eq!(summary.title, "read src/lib.rs:40-52");
    }

    #[test]
    fn replayed_calls_have_the_summaries_they_had_live() {
        // With the summaries the log kept: exactly as they were shown.
        let (mut answer, results) = answer_with_calls();
        let mut sn = snap();
        let kept = ToolSummary {
            ok: true,
            title: "read src/lib.rs:40-52".into(),
            detail: Some("13 of 212 lines".into()),
            tokens: 180,
            elapsed_ms: 4,
            spilled: None,
            ..Default::default()
        };
        answer.shown.tools = vec![low_types::CallSummary {
            agent: None,
            call: "r1".into(),
            summary: kept.clone(),
            label: None,
        }];
        sn.items = vec![answer, results];
        let s = AppState::new(&sn, false);
        assert_eq!(s.cells[1].summary, Some(kept));
        assert_eq!(s.cells[1].text, "    40\tfn a() {}");
        assert!(s.cells.iter().all(|c| !c.streaming));
    }

    #[test]
    fn a_snapshot_taken_while_calls_run_shows_only_the_calls_that_started() {
        let (mut answer, _) = answer_with_calls();
        answer.shown.tools = vec![low_types::CallSummary {
            agent: None,
            call: "t1".into(),
            summary: ToolSummary {
                ok: true,
                title: "todo (2 items)".into(),
                detail: Some("0/2 done".into()),
                ..Default::default()
            },
            label: None,
        }];
        let mut sn = snap();
        sn.busy = true;
        sn.items = vec![item(Origin::User, Message::user_text("go")), answer];
        // The plan is done, the read runs: it streams, and the phase is the tool.
        sn.live = Some(low_types::LiveTurn {
            tool: Some("r1".into()),
            ..Default::default()
        });
        let s = AppState::new(&sn, false);
        let rows: Vec<(&str, bool)> = s.cells[1..]
            .iter()
            .map(|c| (c.title.as_str(), c.streaming))
            .collect();
        assert_eq!(
            rows,
            [("todo (2 items)", false), ("read src/lib.rs:40-52", true)]
        );
        assert_eq!(s.phase, Phase::Tool("read src/lib.rs:40-52".into()));

        // Earlier in the answer: the plan runs, the read has not started, so it has no cell
        // until it starts, as live.
        let (answer, _) = answer_with_calls();
        sn.items[1] = answer;
        sn.live = Some(low_types::LiveTurn {
            tool: Some("t1".into()),
            ..Default::default()
        });
        let mut s = AppState::new(&sn, false);
        assert_eq!(s.cells.len(), 2);
        assert!(s.cells[1].streaming && s.cells[1].call.as_deref() == Some("t1"));
        s.apply(&Event::ToolFinished {
            call: "t1".into(),
            summary: ToolSummary {
                ok: true,
                title: "todo (2 items)".into(),
                ..Default::default()
            },
        });
        s.apply(&Event::ToolStarted {
            call: "r1".into(),
            name: "read".into(),
            title: "read src/lib.rs:40-52".into(),
            label: None,
        });
        let calls: Vec<Option<&str>> = s.cells.iter().map(|c| c.call.as_deref()).collect();
        assert_eq!(calls, [None, Some("t1"), Some("r1")]);
    }

    #[test]
    fn a_users_shell_command_is_busy_until_it_ends() {
        let mut s = AppState::new(&snap(), false);
        let started = |call: &str| Event::ToolStarted {
            call: call.into(),
            name: "bash".into(),
            title: "bash ls".into(),
            label: None,
        };
        let finished = |call: &str| Event::ToolFinished {
            call: call.into(),
            summary: ToolSummary {
                ok: true,
                title: "bash ls".into(),
                ..Default::default()
            },
        };
        s.apply(&started("user-shell-1"));
        assert!(s.busy, "so it can be stopped");
        assert_eq!(s.phase, Phase::Tool("bash ls".into()));
        s.apply(&Event::ToolOutput {
            call: "user-shell-1".into(),
            chunk: "a.rs\n".into(),
        });
        s.apply(&finished("user-shell-1"));
        assert!(!s.busy);
        assert_eq!(s.phase, Phase::Idle);
        let cell = s.cells.last().unwrap();
        assert_eq!((cell.kind, cell.text.as_str()), (CellKind::Tool, "a.rs\n"));
        assert!(!cell.streaming && cell.summary.as_ref().unwrap().ok);

        // Inside a turn a finished tool leaves the turn going.
        s.apply(&Event::TurnStarted { turn: 1 });
        s.apply(&started("c1"));
        s.apply(&finished("c1"));
        assert!(s.busy);
        assert_eq!(s.phase, Phase::Reading);
    }

    #[test]
    fn a_tool_cell_counts_every_line_of_its_output_past_the_cap() {
        let mut s = AppState::new(&snap(), false);
        s.apply(&Event::ToolStarted {
            call: "c1".into(),
            name: "bash".into(),
            title: "bash cargo test".into(),
            label: None,
        });
        let out = |chunk: &str| Event::ToolOutput {
            call: "c1".into(),
            chunk: chunk.into(),
        };
        let lines = |s: &AppState| s.cells.last().unwrap().lines;
        assert_eq!(lines(&s), 0);
        s.apply(&out("a\nb"));
        assert_eq!(lines(&s), 2);
        s.apply(&out("c\n"));
        assert_eq!(lines(&s), 2, "b goes on as bc");
        s.apply(&out(""));
        s.apply(&out("d"));
        assert_eq!(lines(&s), 3);
        // Far past what the cell keeps: still counted (`d` goes on as `dx`).
        let long = "x\n".repeat(MAX_TOOL_OUTPUT);
        s.apply(&out(&long));
        assert_eq!(lines(&s) as usize, 2 + MAX_TOOL_OUTPUT);
    }

    /// Background commands (plan-windows-shell 2.3): the snapshot's, then each
    /// `Event::Process` put by `id`; the `bash` cell that started one names it.
    #[test]
    fn background_commands_are_kept_by_id_and_name_their_cell() {
        use low_types::{ProcessNode, ProcessState, ProcessStop};
        let node = |id: &str, call: &str, state| ProcessNode {
            id: id.into(),
            call: call.into(),
            command: "npm run dev".into(),
            state,
            started_ms: 1,
            ..Default::default()
        };
        let mut sn = snap();
        sn.processes = vec![node("b1", "old", ProcessState::Exited)];
        let mut s = AppState::new(&sn, false);
        assert_eq!(s.processes.len(), 1);
        assert_eq!(s.running_processes(), 0);

        s.apply(&Event::TurnStarted { turn: 1 });
        s.apply(&Event::ToolStarted {
            call: "c7".into(),
            name: "bash".into(),
            title: "bash npm run dev".into(),
            label: None,
        });
        let i = s
            .cells
            .iter()
            .position(|c| c.call.as_deref() == Some("c7"))
            .unwrap();
        let before = s.cells[i].version;
        s.apply(&Event::Process(node("b2", "c7", ProcessState::Running)));
        assert_eq!(s.cells[i].process.as_deref(), Some("b2"));
        assert!(s.cells[i].version > before, "the cell is drawn again");
        assert_eq!(s.running_processes(), 1);
        assert_eq!(
            s.processes
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            ["b1", "b2"]
        );

        // Its counters, then its end: the same node, put again; the cell is not touched.
        let v = s.cells[i].version;
        let mut busy = node("b2", "c7", ProcessState::Running);
        busy.lines = 42;
        s.apply(&Event::Process(busy));
        assert_eq!(s.process("b2").unwrap().lines, 42);
        assert_eq!(s.cells[i].version, v);
        let mut stopped = node("b2", "c7", ProcessState::Stopped);
        stopped.why = Some(ProcessStop::User);
        s.apply(&Event::Process(stopped));
        assert_eq!(s.processes.len(), 2);
        assert_eq!(s.running_processes(), 0);
        assert_eq!(s.process("b2").unwrap().why, Some(ProcessStop::User));

        // A state built from a snapshot names the cell too.
        let mut sn = snap();
        sn.processes = s.processes.clone();
        let mut t = AppState::new(&sn, false);
        t.apply(&Event::ToolStarted {
            call: "c9".into(),
            name: "bash".into(),
            title: "bash cargo watch".into(),
            label: None,
        });
        t.apply(&Event::Process(node("b3", "c9", ProcessState::Running)));
        assert_eq!(t.cells.last().unwrap().process.as_deref(), Some("b3"));
    }

    /// A command's change counts among the edits and as a command's (plan-windows-shell
    /// 2.4); a rewind preview's notes come and go with it.
    #[test]
    fn a_commands_change_is_counted_and_the_preview_keeps_its_notes() {
        let mut s = AppState::new(&snap(), false);
        s.apply(&Event::TurnStarted { turn: 1 });
        for (call, name, title) in [("e1", "edit", "edit a.rs"), ("x1", "bash", "bash make")] {
            s.apply(&Event::ToolStarted {
                call: call.into(),
                name: name.into(),
                title: title.into(),
                label: None,
            });
        }
        let changed = |call: &str| Event::FileChanged {
            path: "a.rs".into(),
            call: call.into(),
            created: false,
            added: 1,
            removed: 0,
            hunks: None,
            deleted: false,
            binary: false,
        };
        s.apply(&changed("e1"));
        assert_eq!((s.changes[0].edits, s.changes[0].commands), (1, 0));
        s.apply(&changed("x1"));
        assert_eq!((s.changes[0].edits, s.changes[0].commands), (2, 1));

        s.apply(&Event::RewindPreview {
            to: ItemId(1),
            files: s.changes.clone(),
            notes: vec!["Also undoes what 1 command changed (1 file).".into()],
        });
        assert_eq!(s.rewind_notes.len(), 1);
        s.apply(&changed("e1"));
        assert!(s.rewind_preview.is_none() && s.rewind_notes.is_empty());
    }

    #[test]
    fn file_events_keep_the_changes_list() {
        let row = |path: &str, created, added, removed, edits| FileChangeSummary {
            path: path.into(),
            created,
            added,
            removed,
            edits,
            ..Default::default()
        };
        let mut sn = snap();
        sn.changes = vec![row("a.rs", false, 1, 1, 1)];
        let mut s = AppState::new(&sn, false);
        assert_eq!(s.changes, sn.changes);
        let changed = |path: &str, created, added, removed| Event::FileChanged {
            path: path.into(),
            call: "c1".into(),
            created,
            added,
            removed,
            hunks: None,
            deleted: false,
            binary: false,
        };
        s.apply(&changed("a.rs", false, 3, 1));
        s.apply(&changed("new.rs", true, 4, 0));
        assert_eq!(
            s.changes,
            vec![row("a.rs", false, 3, 1, 2), row("new.rs", true, 4, 0, 1)]
        );

        s.apply(&Event::Diff {
            path: "a.rs".into(),
            unified: "--- a/a.rs\n".into(),
            rev: "absent".into(),
        });
        s.apply(&Event::RewindPreview {
            notes: Vec::new(),
            to: ItemId(1),
            files: vec![row("new.rs", true, 4, 0, 1)],
        });
        assert_eq!(s.diff.as_ref().map(|d| d.path.as_str()), Some("a.rs"));
        assert_eq!(s.diff.as_ref().map(|d| d.rev.as_str()), Some("absent"));
        assert!(s.rewind_preview.is_some());
        // A change to another file keeps the diff but not the preview.
        s.apply(&changed("new.rs", true, 5, 0));
        assert!(s.diff.is_some());
        assert!(s.rewind_preview.is_none());

        s.apply(&Event::FileReverted {
            path: "a.rs".into(),
        });
        assert_eq!(s.changes, vec![row("new.rs", true, 5, 0, 2)]);
        assert!(s.diff.is_none(), "the diff of a reverted file is stale");

        s.apply(&Event::Changes {
            files: vec![row("b.rs", false, 0, 2, 1)],
        });
        assert_eq!(s.changes, vec![row("b.rs", false, 0, 2, 1)]);
    }

    #[test]
    fn pins_come_from_the_snapshot_and_follow_their_event() {
        let pin = |id, text: &str| Pin {
            id,
            text: text.into(),
        };
        let mut sn = snap();
        sn.pins = vec![pin(1, "Always run cargo fmt")];
        let mut s = AppState::new(&sn, false);
        assert_eq!(s.pins, sn.pins);
        s.apply(&Event::Pins {
            pins: vec![
                pin(1, "Always run cargo fmt"),
                pin(2, "Keep the API stable"),
            ],
        });
        assert_eq!(s.pins.len(), 2);
        s.apply(&Event::Pins {
            pins: vec![pin(1, "Keep the API stable")],
        });
        assert_eq!(s.pins, vec![pin(1, "Keep the API stable")]);
    }

    #[test]
    fn queued_messages_come_from_the_snapshot_and_follow_their_event() {
        let queued = |id, text: &str| QueuedMessage {
            id: low_types::QueueId(id),
            text: text.into(),
        };
        let mut sn = snap();
        sn.busy = true;
        sn.queued = vec![queued(1, "then run the tests")];
        let mut s = AppState::new(&sn, false);
        assert_eq!(s.queued, sn.queued);
        s.apply(&Event::Queued {
            messages: vec![queued(1, "then run the tests"), queued(2, "and commit")],
        });
        assert_eq!(s.queued.len(), 2);
        s.apply(&Event::Queued {
            messages: vec![queued(2, "and commit")],
        });
        assert_eq!(s.queued, vec![queued(2, "and commit")]);
    }

    #[test]
    fn the_reasoning_levels_come_from_the_snapshot() {
        assert_eq!(AppState::new(&snap(), false).reasoning_control, None);
        let mut sn = snap();
        let control = ReasoningControl::levels([ReasoningLevel::Off, ReasoningLevel::Medium]);
        sn.reasoning_control = Some(control.clone());
        assert_eq!(AppState::new(&sn, false).reasoning_control, Some(control));
    }

    #[test]
    fn a_mention_shows_the_text_as_typed_with_its_attachments() {
        let typed = "Fix the test in @src/parse.rs";
        let mut m = item(
            Origin::User,
            Message::user_text(format!(
                "{typed}\n\n<file path=\"src/parse.rs\">\n     1\tuse crate::Error;\n</file>"
            )),
        );
        let chips = vec![Attachment {
            path: "src/parse.rs".into(),
            range: Some([40, 48]),
            lines: 9,
        }];
        m.shown = low_types::Shown {
            text: Some(typed.into()),
            attachments: chips.clone(),
            ..Default::default()
        };
        // Live, and rebuilt from a snapshot.
        let mut s = AppState::new(&snap(), false);
        s.apply(&Event::ItemCommitted(m.clone()));
        let mut sn = snap();
        sn.items.push(m.clone());
        let replayed = AppState::new(&sn, false);
        for c in [&s.cells[0], &replayed.cells[0]] {
            assert_eq!((c.kind, c.text.as_str()), (CellKind::User, typed));
            assert_eq!(c.attachments, chips);
        }
        assert_eq!(s.cells[0].item, Some(m.id));
        assert_eq!(s.user_turn_back(1).unwrap().1, typed);
        // Without `shown` (no mentions, or an older log) the message is the text.
        m.shown = Default::default();
        s.apply(&Event::ItemCommitted(m));
        assert!(s.cells[1].text.contains("<file path="));
        assert!(s.cells[1].attachments.is_empty());
    }

    #[test]
    fn a_files_card_says_the_form_it_was_sent_in() {
        let file = |n: u32, kind, media_type: &str, facts| low_types::FileBlock {
            blob: low_types::BlobId(format!("{n}").repeat(64)),
            name: format!("f{n}"),
            media_type: media_type.into(),
            kind,
            bytes: 1_000,
            facts,
            n,
            form: low_types::FileForm::Auto,
            part: None,
            edge: None,
        };
        let pdf = file(
            1,
            low_types::FileKind::Pdf,
            "application/pdf",
            low_types::FileFacts {
                pages: Some(120),
                ..Default::default()
            },
        );
        let img = file(
            2,
            low_types::FileKind::Image,
            "image/png",
            low_types::FileFacts {
                width: Some(3840),
                height: Some(2160),
                ..Default::default()
            },
        );
        let mut m = item(
            Origin::User,
            Message {
                role: Role::User,
                content: vec![
                    ContentBlock::File(pdf),
                    ContentBlock::File(img),
                    ContentBlock::Text { text: "Sum".into() },
                ],
                control: None,
            },
        );
        let facts = |m: &TranscriptItem| -> Vec<String> {
            file_cards(m).into_iter().map(|c| c.facts).collect()
        };
        // An older log says nothing of how they went.
        assert_eq!(facts(&m), ["PDF · 120 pages", "3840 × 2160"]);
        m.shown.files = vec![
            low_types::Sent::Text { part: None },
            low_types::Sent::Native {
                width: Some(2576),
                height: Some(1449),
            },
        ];
        assert_eq!(facts(&m), ["PDF · 120 pages · as text", "2576 × 1449"]);
        let cards = file_cards(&m);
        assert_eq!((cards[1].width, cards[1].height), (Some(3840), Some(2160)));
        assert_eq!(cards[1].handle.to_string(), format!("#{}.f2", m.turn));
    }

    #[test]
    fn an_allowed_call_shows_as_running_at_once_and_its_approval_leaves_pending() {
        let started = |call: &str, title: &str| Event::ToolStarted {
            call: call.into(),
            name: "bash".into(),
            title: title.into(),
            label: None,
        };
        let approval = |id, call: &str| {
            Event::ApprovalRequested(low_types::ApprovalRequest {
                id: low_types::RequestId(id),
                call: low_types::ToolCall {
                    id: call.into(),
                    name: "bash".into(),
                    input: serde_json::json!({}),
                },
                kind: low_types::ToolKind::Execute,
                title: format!("bash {call}"),
                label: None,
                preview: None,
                preview_kind: low_types::PreviewKind::Command,
                risk: Vec::new(),
                suggested_rule: None,
                scopes: Vec::new(),
                rules: Vec::new(),
                why: None,
                agent: None,
            })
        };
        let decided = |id, call: &str, allowed| Event::ApprovalDecided {
            request: low_types::RequestId(id),
            call: call.into(),
            allowed,
        };
        let mut s = AppState::new(&snap(), false);
        s.apply(&Event::TurnStarted { turn: 1 });
        s.apply(&started("c1", "bash cargo test"));
        s.apply(&approval(1, "c1"));
        assert_eq!(s.phase, Phase::Waiting);
        assert_eq!(s.pending.len(), 1);
        s.apply(&decided(1, "c1", true));
        assert_eq!(s.phase, Phase::Tool("bash cargo test".into()));
        assert!(s.pending.is_empty());
        assert!(s.cells.last().unwrap().streaming, "it runs");
        s.apply(&Event::ToolFinished {
            call: "c1".into(),
            summary: ToolSummary {
                ok: true,
                title: "bash cargo test".into(),
                ..Default::default()
            },
        });

        // Denied: it is not shown running; it finishes next.
        s.apply(&started("c2", "bash git push --force"));
        s.apply(&approval(2, "c2"));
        s.apply(&decided(2, "c2", false));
        assert!(s.pending.is_empty());
        assert_eq!(s.phase, Phase::Waiting);
        s.apply(&Event::ToolFinished {
            call: "c2".into(),
            summary: ToolSummary {
                ok: false,
                title: "bash git push --force".into(),
                detail: Some("denied".into()),
                ..Default::default()
            },
        });
        assert_eq!(s.phase, Phase::Reading);
    }

    fn compaction(in_turn: bool) -> Event {
        Event::CompactionStarted(Compaction {
            tokens: 1940,
            in_turn,
        })
    }

    /// A compaction's summary as the engine streams it: reading, then block starts.
    fn summary_progress(s: &mut AppState) {
        s.apply(&Event::ReadProgress(ReadProgressInfo {
            processed: 40,
            total: 80,
            cached: 0,
            tok_per_s: 120.0,
        }));
        assert_eq!(s.phase, Phase::Reading);
        s.apply(&Event::BlockStart {
            index: 0,
            kind: BlockKind::Thinking,
            note: false,
        });
        assert_eq!(s.phase, Phase::Thinking);
        s.apply(&Event::BlockStart {
            index: 1,
            kind: BlockKind::Text,
            note: false,
        });
        assert_eq!(s.phase, Phase::Writing);
        // Deltas the engine does not send while compacting change nothing either.
        s.apply(&Event::TextDelta {
            index: 1,
            text: "## Goal".into(),
        });
    }

    #[test]
    fn a_compaction_shows_progress_then_a_divider_and_no_cell_of_its_summary() {
        let mut s = AppState::new(&snap(), false);
        s.apply(&compaction(false));
        assert!(s.busy, "a message sent now waits, and Esc stops it");
        assert_eq!(s.phase, Phase::Reading);
        let before = s.cells.len();
        summary_progress(&mut s);
        assert_eq!(s.cells.len(), before, "no cell for the summary");
        s.apply(&Event::EpochStarted {
            epoch: 2,
            reason: EpochReason::Compaction,
        });
        s.note(Level::Info, "Compacted 1940 → 1906 tokens.");
        s.apply(&Event::CompactionFinished {
            ok: true,
            stats: None,
        });
        assert!(!s.busy);
        assert_eq!(s.phase, Phase::Idle);
        assert!(s.compaction.is_none() && s.reading.is_none());
        let kinds: Vec<CellKind> = s.cells.iter().map(|c| c.kind).collect();
        assert_eq!(kinds, [CellKind::Divider, CellKind::Notice(Level::Info)]);
        assert_eq!(s.cells[0].text, "context compacted · epoch 2");

        // The next turn's interrupted answer gets a cell of its own.
        s.apply(&Event::ItemCommitted(item(
            Origin::User,
            Message::user_text("Summarise the README."),
        )));
        s.apply(&Event::TurnStarted { turn: 2 });
        s.apply(&Event::ItemCommitted(item(
            Origin::Assistant,
            Message::assistant_text("(interrupted)"),
        )));
        s.apply(&Event::TurnFinished {
            reason: StopReason::Interrupted,
            stats: TurnStats::default(),
        });
        let last = s.cells.last().unwrap();
        assert_eq!(
            (last.kind, last.text.as_str()),
            (CellKind::Assistant, "(interrupted)")
        );
        assert_eq!(s.cells[0].text, "context compacted · epoch 2");
        assert!(s.cells.iter().all(|c| !c.streaming));
    }

    #[test]
    fn a_compaction_in_a_turn_leaves_the_turn_going() {
        let mut s = AppState::new(&snap(), false);
        // Before the message it makes room for: the turn has not started yet.
        s.apply(&compaction(true));
        assert!(s.busy);
        summary_progress(&mut s);
        s.apply(&Event::CompactionFinished {
            ok: true,
            stats: None,
        });
        assert!(s.busy, "the turn goes on");
        assert_eq!(s.phase, Phase::Reading);
        s.apply(&Event::TurnStarted { turn: 1 });
        assert!(s.cells.is_empty());
        // A failed one too.
        s.apply(&compaction(true));
        s.apply(&Event::CompactionFinished {
            ok: false,
            stats: None,
        });
        assert!(s.busy && s.compaction.is_none());
    }

    #[test]
    fn attaching_during_a_compaction_shows_no_summary_and_ends_idle() {
        let mut sn = snap();
        sn.busy = true;
        sn.live = Some(low_types::LiveTurn {
            compaction: Some(Compaction {
                tokens: 1940,
                in_turn: false,
            }),
            ..Default::default()
        });
        let mut s = AppState::new(&sn, false);
        assert!(s.busy && s.compaction.is_some());
        assert!(s.cells.is_empty());
        s.apply(&Event::BlockStart {
            index: 0,
            kind: BlockKind::Text,
            note: false,
        });
        assert!(s.cells.is_empty());
        s.apply(&Event::CompactionFinished {
            ok: true,
            stats: None,
        });
        assert!(!s.busy);
        assert_eq!(s.phase, Phase::Idle);
    }
    #[test]
    fn a_model_change_brings_its_effort_levels_when_known() {
        let mut s = AppState::new(&snap(), false);
        s.reasoning_control = Some(ReasoningControl::fixed());
        let levels = ReasoningControl::levels([ReasoningLevel::Low, ReasoningLevel::High]);
        s.apply(&Event::ModelChanged {
            agents_off: None,
            inputs: None,
            model: ModelRef::new("local", "granite-4.2-3b"),
            reasoning_control: Some(levels.clone()),
            place: None,
            billing: None,
            price: None,
            vision: Some(true),
        });
        assert_eq!(s.model, "local/granite-4.2-3b");
        assert_eq!(s.reasoning_control, Some(levels.clone()));
        assert_eq!(s.vision, Some(true));
        // Not known: what was offered stays.
        s.apply(&Event::ModelChanged {
            agents_off: None,
            inputs: None,
            model: ModelRef::new("anthropic", "claude-opus-5-5"),
            reasoning_control: None,
            place: None,
            billing: None,
            price: None,
            vision: None,
        });
        assert_eq!(s.model, "anthropic/claude-opus-5-5");
        assert_eq!(s.reasoning_control, Some(levels));
        // Whether it reads images is the new model's, unknown until it is said.
        assert_eq!(s.vision, None);
    }

    #[test]
    fn the_problem_and_the_place_come_from_the_snapshot_and_their_events() {
        let mut snapshot = snap();
        snapshot.problem = Some(low_types::SessionProblem::LlamaMissing);
        snapshot.place = Some(low_types::ModelPlace::Local);
        let mut s = AppState::new(&snapshot, false);
        assert_eq!(s.problem, Some(low_types::SessionProblem::LlamaMissing));
        assert_eq!(s.place, Some(low_types::ModelPlace::Local));
        s.apply(&Event::Problem(None));
        assert_eq!(s.problem, None);
        s.apply(&Event::ModelChanged {
            agents_off: None,
            inputs: None,
            model: ModelRef::new("anthropic", "claude-opus-5-5"),
            reasoning_control: None,
            place: Some(low_types::ModelPlace::Cloud),
            billing: None,
            price: None,
            vision: None,
        });
        assert_eq!(s.place, Some(low_types::ModelPlace::Cloud));
    }

    #[test]
    fn a_loading_model_shows_until_it_is_ready_exits_or_the_turn_ends() {
        let mut s = AppState::new(&snap(), false);
        s.apply(&Event::TurnStarted { turn: 1 });
        s.apply(&Event::Server(ServerEvent::Loading { model: "m".into() }));
        assert_eq!(
            s.loading,
            Some(Loading {
                eta_ms: None,
                progress: None,
                stage: None,
                model: "m".into(),
                needed_mib: None,
                budget_mib: None
            })
        );
        s.apply(&Event::Server(ServerEvent::Projection {
            needed_mib: 2900,
            free_mib: 10_854,
        }));
        let l = s.loading.clone().unwrap();
        assert_eq!((l.needed_mib, l.budget_mib), (Some(2900), Some(10_854)));
        s.apply(&Event::Server(ServerEvent::Ready {
            ctx: 32768,
            port: 41231,
        }));
        assert_eq!(s.loading, None);
        s.apply(&Event::Server(ServerEvent::Loading { model: "m".into() }));
        s.apply(&Event::Server(ServerEvent::Exited { code: Some(1) }));
        assert_eq!(s.loading, None);
        s.apply(&Event::Server(ServerEvent::Loading { model: "m".into() }));
        s.apply(&Event::TurnFinished {
            reason: StopReason::EndTurn,
            stats: Default::default(),
        });
        assert_eq!(s.loading, None);
    }

    #[test]
    fn reasoning_cells_take_their_times_from_the_committed_answer() {
        let thought = |text: &str| ContentBlock::Thinking {
            text: text.into(),
            signature: None,
            origin: low_types::ProviderKind::Anthropic,
        };
        let answer = Message::new(
            Role::Assistant,
            vec![
                thought("first"),
                ContentBlock::Text { text: "a".into() },
                thought("second"),
            ],
        );
        let mut committed = item(Origin::Assistant, answer);
        committed.shown.reasoning_ms = vec![14_200, 3_000];
        // Live: the streamed reasoning cells get their times in order.
        let mut s = AppState::new(&snap(), false);
        s.apply(&Event::TurnStarted { turn: 1 });
        for (i, kind) in [BlockKind::Thinking, BlockKind::Text, BlockKind::Thinking]
            .into_iter()
            .enumerate()
        {
            s.apply(&Event::BlockStart {
                index: i as u32,
                kind,
                note: false,
            });
            let text = format!("piece {i}");
            s.apply(&match i {
                1 => Event::TextDelta {
                    index: 1,
                    text: "a".into(),
                },
                _ => Event::ThinkingDelta {
                    index: i as u32,
                    text,
                },
            });
        }
        s.apply(&Event::ItemCommitted(committed.clone()));
        let times: Vec<Option<u64>> = s
            .cells
            .iter()
            .filter(|c| c.kind == CellKind::Thinking)
            .map(|c| c.elapsed_ms)
            .collect();
        assert_eq!(times, [Some(14_200), Some(3_000)]);
        // Replayed from the log.
        let mut snapshot = snap();
        snapshot.items = vec![committed];
        let s = AppState::new(&snapshot, false);
        let times: Vec<Option<u64>> = s
            .cells
            .iter()
            .filter(|c| c.kind == CellKind::Thinking)
            .map(|c| c.elapsed_ms)
            .collect();
        assert_eq!(times, [Some(14_200), Some(3_000)]);
    }

    /// While an answer streams only its tail is parsed again, and what it shows is what
    /// the whole text parses to, at every delta.
    #[test]
    fn a_streaming_answer_parses_as_the_whole_text() {
        let mut s = AppState::new(&snap(), false);
        s.apply(&Event::TurnStarted { turn: 1 });
        s.apply(&Event::BlockStart {
            index: 0,
            kind: BlockKind::Text,
            note: false,
        });
        let mut text = String::new();
        for i in 0..40 {
            let line = match i % 5 {
                0 => format!("Paragraph {i} with **bold**.\n\n"),
                1 => format!("- item {i}\n"),
                2 => "```\ncode\n\nmore\n".to_string(),
                3 => "```\n\n".to_string(),
                _ => format!("{i}. ordered\n\nAfter.\n\n"),
            };
            text.push_str(&line);
            s.apply(&Event::TextDelta {
                index: 0,
                text: line,
            });
            let c = s.cells.last().unwrap();
            assert_eq!(c.md(), markdown::parse(&text), "after {i} deltas");
        }
    }

    /// Tool output and model text lose escape sequences and control characters; tabs
    /// stay.
    #[test]
    fn control_characters_do_not_reach_the_views() {
        assert_eq!(clean("plain\ntext"), Cow::Borrowed("plain\ntext"));
        assert_eq!(
            clean(
                "\u{1b}[31mred\u{1b}[0m\ta\r\nb\rc\u{7}d\u{1b}]0;title\u{7}e\u{1b}]8;;x\u{1b}\\f"
            ),
            "red\ta\nb\ncdef"
        );
        let mut s = AppState::new(&snap(), false);
        s.apply(&Event::TurnStarted { turn: 1 });
        s.apply(&Event::ToolStarted {
            call: "c".into(),
            name: "bash".into(),
            title: "bash ls".into(),
            label: None,
        });
        s.apply(&Event::ToolOutput {
            call: "c".into(),
            chunk: "\u{1b}[1mbold\u{1b}[0m\tout\n".into(),
        });
        assert_eq!(s.cells.last().unwrap().text, "bold\tout\n");
        assert_eq!(s.cells.last().unwrap().lines, 1);
        s.apply(&Event::BlockStart {
            index: 0,
            kind: BlockKind::Text,
            note: false,
        });
        s.apply(&Event::TextDelta {
            index: 0,
            text: "a\u{8}b\u{1b}[2Jc".into(),
        });
        assert_eq!(s.cells.last().unwrap().text, "abc");
    }

    /// An answer of a progress note, reasoning and a labelled command, as committed.
    fn narrated() -> TranscriptItem {
        let thinking = |text: &str| ContentBlock::Thinking {
            text: text.into(),
            signature: None,
            origin: low_types::ProviderKind::Anthropic,
        };
        let mut answer = item(
            Origin::Assistant,
            Message::new(
                Role::Assistant,
                vec![
                    thinking("Checking how the lexer handles comments."),
                    thinking("hidden reasoning"),
                    ContentBlock::ToolUse {
                        id: "c1".into(),
                        name: "bash".into(),
                        input: serde_json::json!({"command": "cargo test parser"}),
                        raw: None,
                    },
                ],
            ),
        );
        answer.shown.notes = vec![0];
        answer.shown.reasoning_ms = vec![300, 2000];
        answer.shown.tools = vec![low_types::CallSummary {
            agent: None,
            call: "c1".into(),
            summary: ToolSummary {
                ok: true,
                title: "bash cargo test parser".into(),
                ..Default::default()
            },
            label: Some("Run the parser tests".into()),
        }];
        answer
    }

    #[test]
    fn a_progress_note_streams_into_a_note_cell_and_a_label_into_its_tool_cell() {
        let mut s = AppState::new(&snap(), false);
        s.apply(&Event::TurnStarted { turn: 1 });
        s.apply(&Event::BlockStart {
            index: 0,
            kind: BlockKind::Thinking,
            note: true,
        });
        s.apply(&Event::ThinkingDelta {
            index: 0,
            text: "Checking how the lexer handles comments.".into(),
        });
        s.apply(&Event::BlockStart {
            index: 1,
            kind: BlockKind::Thinking,
            note: false,
        });
        s.apply(&Event::ThinkingDelta {
            index: 1,
            text: "hidden reasoning".into(),
        });
        s.apply(&Event::ItemCommitted(narrated()));
        s.apply(&Event::ToolStarted {
            call: "c1".into(),
            name: "bash".into(),
            title: "bash cargo test parser".into(),
            label: Some("Run the parser tests".into()),
        });
        let kinds: Vec<CellKind> = s.cells.iter().map(|c| c.kind).collect();
        assert_eq!(kinds, [CellKind::Note, CellKind::Thinking, CellKind::Tool]);
        assert_eq!(s.cells[0].text, "Checking how the lexer handles comments.");
        assert!(!s.cells[0].streaming && !s.cells[1].streaming);
        assert_eq!(
            (s.cells[0].elapsed_ms, s.cells[1].elapsed_ms),
            (Some(300), Some(2000))
        );
        assert_eq!(s.cells[2].label.as_deref(), Some("Run the parser tests"));
    }

    #[test]
    fn a_replayed_answer_keeps_its_notes_and_labels() {
        let mut sn = snap();
        sn.items = vec![narrated()];
        let s = AppState::new(&sn, false);
        let kinds: Vec<CellKind> = s.cells.iter().map(|c| c.kind).collect();
        assert_eq!(kinds, [CellKind::Note, CellKind::Thinking, CellKind::Tool]);
        assert_eq!(s.cells[2].label.as_deref(), Some("Run the parser tests"));

        // Committed without streaming first: the reasoning in one cell, then the note.
        let mut s = AppState::new(&snap(), false);
        s.apply(&Event::ItemCommitted(narrated()));
        let kinds: Vec<CellKind> = s.cells.iter().map(|c| c.kind).collect();
        assert_eq!(kinds, [CellKind::Thinking, CellKind::Note]);
    }

    /// An Anthropic answer that searched once: text before, the call and its two results,
    /// then the text in two blocks (split at a citation), citing two pages.
    fn searched() -> TranscriptItem {
        let opaque = |raw: serde_json::Value| ContentBlock::Opaque {
            origin: low_types::ProviderKind::Anthropic,
            raw: raw.to_string(),
        };
        let mut it = item(
            Origin::Assistant,
            Message::new(
                Role::Assistant,
                vec![
                    ContentBlock::Text {
                        text: "Let me check. ".into(),
                    },
                    opaque(
                        serde_json::json!({"type": "server_tool_use", "id": "srvtoolu_1",
                        "name": "web_search", "input": {"query": "rust 2027 edition"}}),
                    ),
                    opaque(serde_json::json!({"type": "web_search_tool_result",
                        "tool_use_id": "srvtoolu_1", "content": [
                            {"type": "web_search_result", "url": "https://blog.rust-lang.org/a",
                             "title": "Rust 2027"},
                            {"type": "web_search_result", "url": "https://lwn.net/b",
                             "title": "LWN"}]})),
                    ContentBlock::Text {
                        text: "Rust 2027 is out".into(),
                    },
                    ContentBlock::Text {
                        text: ", with a new edition.".into(),
                    },
                ],
            ),
        );
        it.shown.sources = vec![low_types::WebSource::new(
            "https://blog.rust-lang.org/a",
            "Rust 2027",
        )];
        it
    }

    fn shape(s: &AppState) -> Vec<(CellKind, String)> {
        s.cells
            .iter()
            .map(|c| {
                let what = match &c.search {
                    Some(w) => crate::search::line(w),
                    None => c.text.clone(),
                };
                (c.kind, what)
            })
            .collect()
    }

    #[test]
    fn a_web_search_is_a_step_before_the_answer_live_and_replayed() {
        let expected = vec![
            (
                CellKind::Tool,
                "Searched the web · rust 2027 edition · 2 results".to_string(),
            ),
            (
                CellKind::Assistant,
                "Let me check. Rust 2027 is out, with a new edition.".to_string(),
            ),
        ];
        // Live: the text blocks stream into one cell; the search comes with the answer.
        let mut live = AppState::new(&snap(), false);
        live.apply(&Event::TurnStarted { turn: 1 });
        for (index, text) in [
            (0, "Let me check. "),
            (3, "Rust 2027 is out"),
            (4, ", with a new edition."),
        ] {
            live.apply(&Event::BlockStart {
                index,
                kind: BlockKind::Text,
                note: false,
            });
            live.apply(&Event::TextDelta {
                index,
                text: text.into(),
            });
        }
        assert_eq!(live.cells.len(), 1, "one answer cell while it streams");
        live.apply(&Event::ItemCommitted(searched()));
        assert_eq!(shape(&live), expected);
        let answer = live.cells.last().unwrap();
        assert!(!answer.streaming);
        assert_eq!(answer.sources.len(), 1);
        // Replayed from the session log: the same.
        let mut snapshot = snap();
        snapshot.items = vec![searched()];
        let replayed = AppState::new(&snapshot, false);
        assert_eq!(shape(&replayed), expected);
        assert_eq!(replayed.cells[1].sources, answer.sources);
        let search = replayed.cells[0].search.as_ref().unwrap();
        assert_eq!(search.results.as_ref().unwrap()[1].domain(), "lwn.net");
        // In the Steps view it is a step of its own, then the answer as prose.
        let rows = crate::group::steps(
            &live.cells,
            &crate::agents::AgentTree::default(),
            &Default::default(),
            false,
        );
        match &rows[0] {
            crate::group::StepRow::Step(step) => {
                assert_eq!(step.title, "Searched the web");
                assert_eq!(step.cells, [0]);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(rows[1], crate::group::StepRow::Cell(1));
    }

    fn hosted(phase: low_types::HostedPhase, search: low_types::WebSearch) -> Event {
        Event::HostedTool(low_types::HostedCall {
            index: 1,
            phase,
            search,
        })
    }

    #[test]
    fn a_web_search_shows_live_then_stays_the_step_the_answer_commits() {
        use low_types::{HostedPhase, WebSearch};
        let query = |q: &str| WebSearch {
            id: "srvtoolu_1".into(),
            query: q.into(),
            ..Default::default()
        };
        let mut live = AppState::new(&snap(), false);
        live.apply(&Event::TurnStarted { turn: 1 });
        live.apply(&Event::BlockStart {
            index: 0,
            kind: BlockKind::Text,
            note: false,
        });
        live.apply(&Event::TextDelta {
            index: 0,
            text: "Let me check. ".into(),
        });
        // The query as it is typed: one live row, before the answer's text.
        live.apply(&hosted(HostedPhase::Started, query("")));
        let row = |s: &AppState| crate::search::cell_line(&s.cells[0]).unwrap();
        assert_eq!(row(&live), "Searching the web…");
        live.apply(&hosted(HostedPhase::Started, query("rust 20")));
        assert_eq!(row(&live), "Searching the web · rust 20…");
        live.apply(&hosted(HostedPhase::Running, query("rust 2027 edition")));
        assert_eq!(row(&live), "Searching the web · rust 2027 edition…");
        assert_eq!(live.cells.len(), 2);
        assert!(crate::search::running(&live.cells[0]));
        assert_eq!(live.cells[1].kind, CellKind::Assistant);
        assert!(live.cells[1].streaming);
        assert_eq!(
            live.phase,
            Phase::Tool("web_search rust 2027 edition".into())
        );
        // In the Steps view it is a running step already.
        let rows = crate::group::steps(
            &live.cells,
            &crate::agents::AgentTree::default(),
            &Default::default(),
            false,
        );
        assert!(matches!(&rows[0], crate::group::StepRow::Step(s) if s.cells == [0]));
        // Its results: the step as the answer will keep it.
        let done = low_types::search::web_searches(&searched().message.content)
            .remove(0)
            .1;
        live.apply(&hosted(HostedPhase::Done, done));
        assert_eq!(
            row(&live),
            "Searched the web · rust 2027 edition · 2 results"
        );
        assert!(!live.cells[0].streaming);
        let version = live.cells[0].version;
        // The answer goes on in the same cell.
        for (index, text) in [(3, "Rust 2027 is out"), (4, ", with a new edition.")] {
            live.apply(&Event::BlockStart {
                index,
                kind: BlockKind::Text,
                note: false,
            });
            live.apply(&Event::TextDelta {
                index,
                text: text.into(),
            });
        }
        assert_eq!(live.cells.len(), 2);
        // Committed: the same rows, the step unchanged (no second row, nothing moves).
        live.apply(&Event::ItemCommitted(searched()));
        assert_eq!(
            shape(&live),
            [
                (
                    CellKind::Tool,
                    "Searched the web · rust 2027 edition · 2 results".to_string()
                ),
                (
                    CellKind::Assistant,
                    "Let me check. Rust 2027 is out, with a new edition.".to_string()
                ),
            ]
        );
        assert_eq!(live.cells[0].version, version, "the step did not change");
        assert_eq!(live.cells[0].call.as_deref(), Some("srvtoolu_1"));
        // As the session log replays it.
        let mut snapshot = snap();
        snapshot.items = vec![searched()];
        assert_eq!(shape(&AppState::new(&snapshot, false)), shape(&live));
    }

    #[test]
    fn a_session_attached_mid_search_shows_it_live() {
        use low_types::{HostedCall, HostedPhase, WebSearch};
        let mut sn = snap();
        sn.busy = true;
        sn.live = Some(low_types::LiveTurn {
            turn: 1,
            text: "Let me look.".into(),
            hosted: vec![HostedCall {
                index: 1,
                phase: HostedPhase::Running,
                search: WebSearch {
                    id: "ws_1".into(),
                    query: "rust 2027".into(),
                    ..Default::default()
                },
            }],
            ..Default::default()
        });
        let s = AppState::new(&sn, false);
        assert_eq!(s.cells.len(), 2);
        assert!(crate::search::running(&s.cells[0]));
        assert_eq!(
            crate::search::cell_line(&s.cells[0]).unwrap(),
            "Searching the web · rust 2027…"
        );
        assert_eq!(s.cells[1].kind, CellKind::Assistant);
    }

    #[test]
    fn several_live_searches_come_in_order_and_unkept_ones_go() {
        use low_types::{HostedPhase, WebSearch};
        let call = |id: &str, q: &str| WebSearch {
            id: id.into(),
            query: q.into(),
            ..Default::default()
        };
        let mut live = AppState::new(&snap(), false);
        live.apply(&Event::TurnStarted { turn: 1 });
        live.apply(&hosted(HostedPhase::Started, call("ws_1", "")));
        live.apply(&hosted(HostedPhase::Started, call("ws_2", "")));
        assert_eq!(live.cells.len(), 2, "one row per search, as each starts");
        let open = WebSearch {
            id: "ws_2".into(),
            query: "https://www.docs.rs/serde".into(),
            action: low_types::WebAction::OpenPage,
            url: "https://www.docs.rs/serde".into(),
            ..Default::default()
        };
        live.apply(&hosted(HostedPhase::Started, open.clone()));
        assert_eq!(
            crate::search::cell_line(&live.cells[1]).unwrap(),
            "Opening docs.rs…"
        );
        live.apply(&hosted(HostedPhase::Done, open));
        assert_eq!(
            crate::search::cell_line(&live.cells[1]).unwrap(),
            "Opened docs.rs"
        );
        // The turn ends without an answer that keeps them: the unfinished one goes, and so
        // does the finished one no answer kept.
        live.apply(&Event::TurnFinished {
            reason: low_types::StopReason::Interrupted,
            stats: Default::default(),
        });
        assert!(live.cells.is_empty());
    }

    // -- Sub-agents (the plan for parallel sub-agents, 6.3) ---------------------------

    /// An answer that hands `tasks` (call, description) to sub-agents.
    fn tasks(turn: u32, tasks: &[(&str, &str)]) -> TranscriptItem {
        let content = tasks
            .iter()
            .map(|(id, what)| ContentBlock::ToolUse {
                id: (*id).into(),
                name: "task".into(),
                input: serde_json::json!({"description": what, "prompt": format!("Please {what}.")}),
                raw: None,
            })
            .collect();
        let mut it = item(Origin::Assistant, Message::new(Role::Assistant, content));
        it.turn = turn;
        it
    }

    fn node(call: &str, status: low_types::AgentStatus) -> low_types::AgentNode {
        low_types::AgentNode {
            status,
            started_ms: Some(1_000),
            ..low_types::AgentNode::queued(call, 1, format!("Task {call}"))
        }
    }

    fn relayed(id: u64, call: &str) -> low_types::ApprovalRequest {
        low_types::ApprovalRequest {
            id: low_types::RequestId(id),
            call: low_types::ToolCall {
                id: call.into(),
                name: "bash".into(),
                input: serde_json::json!({}),
            },
            kind: low_types::ToolKind::Execute,
            title: format!("bash test {call}"),
            label: None,
            preview: None,
            preview_kind: low_types::PreviewKind::Command,
            risk: Vec::new(),
            suggested_rule: None,
            scopes: Vec::new(),
            rules: Vec::new(),
            why: None,
            agent: Some(format!("Task {call}")),
        }
    }

    fn start_task(s: &mut AppState, call: &str) {
        s.apply(&Event::ToolStarted {
            call: call.into(),
            name: "task".into(),
            title: format!("task Task {call}"),
            label: None,
        });
    }

    fn finish(s: &mut AppState, call: &str) {
        s.apply(&Event::ToolFinished {
            call: call.into(),
            summary: ToolSummary {
                ok: true,
                title: format!("task Task {call}"),
                ..Default::default()
            },
        });
    }

    /// A batch of three under way: the answer, its calls started, their nodes.
    fn batch() -> AppState {
        let mut s = AppState::new(&snap(), false);
        s.apply(&Event::TurnStarted { turn: 1 });
        s.apply(&Event::ItemCommitted(tasks(
            1,
            &[("t1", "Find a"), ("t2", "Find b"), ("t3", "Find c")],
        )));
        for call in ["t1", "t2", "t3"] {
            start_task(&mut s, call);
            s.apply(&Event::Agent(node(call, low_types::AgentStatus::Running)));
        }
        s
    }

    #[test]
    fn a_batch_keeps_its_phase_and_its_time_until_its_last_call_ends() {
        let mut s = batch();
        let since = s.phase_since;
        assert_eq!(s.phase, Phase::Tool("task Task t1".into()));
        std::thread::sleep(std::time::Duration::from_millis(2));
        finish(&mut s, "t1");
        assert_eq!(s.phase, Phase::Tool("task Task t2".into()), "two still run");
        assert_eq!(s.phase_since, since);
        // One asks: the turn waits; answered, the batch's time goes on.
        s.apply(&Event::ApprovalRequested(relayed(7, "t2")));
        assert_eq!(s.phase, Phase::Waiting);
        s.apply(&Event::ApprovalDecided {
            request: low_types::RequestId(7),
            call: "t2".into(),
            allowed: false,
        });
        assert_eq!(
            s.phase,
            Phase::Tool("task Task t2".into()),
            "it goes on, denied"
        );
        assert_eq!(s.phase_since, since);
        finish(&mut s, "t2");
        assert!(matches!(s.phase, Phase::Tool(_)));
        finish(&mut s, "t3");
        assert_eq!(s.phase, Phase::Reading);
    }

    #[test]
    fn a_row_waits_only_when_a_request_names_its_call() {
        use crate::group::{ToolState, tool_state};
        let mut s = batch();
        s.apply(&Event::ApprovalRequested(relayed(7, "t2")));
        s.apply(&Event::ApprovalRequested(relayed(8, "t3")));
        let states: Vec<ToolState> = s
            .cells
            .iter()
            .filter(|c| c.kind == CellKind::Tool)
            .map(|c| tool_state(c, &s.pending))
            .collect();
        assert_eq!(
            states,
            [ToolState::Running, ToolState::Waiting, ToolState::Waiting]
        );
        // The first answered: the other still waits, and so does the turn.
        s.apply(&Event::ApprovalDecided {
            request: low_types::RequestId(7),
            call: "t2".into(),
            allowed: true,
        });
        assert_eq!(s.phase, Phase::Waiting);
        let t3 = s.cells.iter().position(|c| c.call.as_deref() == Some("t3"));
        assert_eq!(
            tool_state(&s.cells[t3.unwrap()], &s.pending),
            ToolState::Waiting
        );
    }

    #[test]
    fn nodes_follow_their_events_keep_their_prompts_and_cells_and_a_rewind_drops_them() {
        let mut s = batch();
        let e = s.agents.get("t2").unwrap();
        assert_eq!(e.prompt.as_deref(), Some("Please Find b."));
        assert_eq!(e.cell, Some(1));
        s.apply(&Event::AgentStep {
            call: "t2".into(),
            step: low_types::AgentStep {
                id: "x1".into(),
                title: "grep b src".into(),
                label: None,
                state: low_types::AgentStepState::Running,
                detail: None,
                at_ms: 2_000,
                elapsed_ms: None,
            },
        });
        s.apply(&Event::Agent(low_types::AgentNode {
            steps: 2,
            ..node("t2", low_types::AgentStatus::Done)
        }));
        let e = s.agents.get("t2").unwrap();
        assert_eq!((e.node.steps, e.steps.len()), (2, 1));
        assert_eq!(e.node.status, low_types::AgentStatus::Done);

        // A rewind to before the batch drops its sub-agents.
        let mut ask = item(Origin::User, Message::user_text("Again"));
        ask.id = ItemId(9);
        s.apply(&Event::ItemCommitted(ask));
        s.apply(&Event::ItemCommitted(tasks(2, &[("t4", "Find d")])));
        start_task(&mut s, "t4");
        s.apply(&Event::Agent(low_types::AgentNode {
            turn: 2,
            ..node("t4", low_types::AgentStatus::Running)
        }));
        assert_eq!(s.agents.len(), 4);
        s.apply(&Event::Rewound { to: ItemId(9) });
        assert_eq!(s.agents.len(), 3);
        assert!(s.agents.get("t4").is_none());
    }

    #[test]
    fn a_replayed_answer_brings_its_sub_agents_nodes_and_prompts() {
        let mut answer = tasks(3, &[("t1", "Find a"), ("t2", "Find b")]);
        answer.shown.tools = ["t1", "t2"]
            .iter()
            .map(|call| low_types::CallSummary {
                call: (*call).into(),
                summary: ToolSummary {
                    ok: true,
                    title: format!("task Find {call}"),
                    ..Default::default()
                },
                label: None,
                agent: Some(low_types::AgentNode {
                    turn: 3,
                    ended_ms: Some(9_000),
                    ..node(call, low_types::AgentStatus::Done)
                }),
            })
            .collect();
        let mut sn = snap();
        sn.items = vec![
            item(Origin::User, Message::user_text("Look")),
            answer,
            results(3, &[("t1", "a"), ("t2", "b")], None),
        ];
        let s = AppState::new(&sn, false);
        assert_eq!(s.agents.len(), 2);
        let e = s.agents.get("t2").unwrap();
        assert_eq!(e.prompt.as_deref(), Some("Please Find b."));
        assert_eq!(e.cell, Some(2));
        assert_eq!(e.trace, crate::agents::Trace::NotAsked);
        assert_eq!(s.agents.counts(3).done, 2);

        // A session from before nodes: its task rows have none, and the tree lists nothing.
        let mut sn = snap();
        sn.items = vec![
            item(Origin::User, Message::user_text("Look")),
            tasks(1, &[("t1", "Find a")]),
        ];
        assert!(AppState::new(&sn, false).agents.is_empty());
    }

    #[test]
    fn a_snapshot_mid_batch_streams_every_call_of_the_list() {
        let mut sn = snap();
        sn.busy = true;
        sn.items = vec![
            item(Origin::User, Message::user_text("Look")),
            tasks(1, &[("t1", "Find a"), ("t2", "Find b"), ("t3", "Find c")]),
        ];
        sn.items[1].shown.tools = vec![low_types::CallSummary {
            call: "t1".into(),
            summary: ToolSummary {
                ok: true,
                title: "task Find a".into(),
                ..Default::default()
            },
            label: None,
            agent: Some(node("t1", low_types::AgentStatus::Done)),
        }];
        sn.live = Some(low_types::LiveTurn {
            tool: Some("t2".into()),
            tools: vec!["t2".into(), "t3".into()],
            ..Default::default()
        });
        sn.agents = ["t2", "t3"]
            .iter()
            .map(|c| low_types::AgentSnapshot {
                node: node(c, low_types::AgentStatus::Running),
                steps: Vec::new(),
            })
            .collect();
        let s = AppState::new(&sn, false);
        let streaming: Vec<&str> = s
            .cells
            .iter()
            .filter(|c| c.streaming)
            .filter_map(|c| c.call.as_deref())
            .collect();
        assert_eq!(streaming, ["t2", "t3"]);
        assert_eq!(s.phase, Phase::Tool("task Find b".into()));
        assert_eq!(s.agents.counts(1).working, 2);
        assert_eq!(s.agents.get("t3").unwrap().cell, Some(3));
        assert_eq!(
            s.agents.get("t1").unwrap().node.status,
            low_types::AgentStatus::Done
        );
    }

    #[test]
    fn the_card_shows_the_request_stepped_to_and_falls_back_to_the_oldest() {
        let id = |p: Option<&Pending>| match p {
            Some(Pending::Approval(a)) => a.id.0,
            _ => 0,
        };
        let mut s = batch();
        for (n, call) in [(7, "t1"), (8, "t2"), (9, "t3")] {
            s.apply(&Event::ApprovalRequested(relayed(n, call)));
        }
        assert_eq!(id(s.current_pending()), 7);
        s.step_pending(true);
        assert_eq!(id(s.current_pending()), 8);
        s.step_pending(false);
        s.step_pending(false);
        assert_eq!(id(s.current_pending()), 9, "it wraps");
        s.show_pending(low_types::RequestId(8));
        assert_eq!(id(s.current_pending()), 8);
        // Answered, the card falls back to the oldest that waits.
        s.apply(&Event::ApprovalDecided {
            request: low_types::RequestId(8),
            call: "t2".into(),
            allowed: true,
        });
        assert_eq!(id(s.current_pending()), 7);
    }

    /// The tool cell's text and line count as replay made them before its fast path: every
    /// result joined, checked and cleaned a `char` at a time, copied, and cut by characters.
    fn before_fast_path(content: &[low_types::ResultPart]) -> (String, u32, bool) {
        let joined = result_text(content);
        let text = if joined
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
        {
            strip_controls(&joined)
        } else {
            joined
        };
        let text = match Handle::strip(&text) {
            (Some(_), rest) => rest.to_string(),
            (None, _) => text,
        };
        let mut c = Cell::new(CellKind::Tool, "");
        c.text = text.chars().take(MAX_TOOL_OUTPUT).collect();
        c.count_lines(&text);
        (c.text, c.lines, c.open_line)
    }

    /// The replayed tool cell of one call whose result is `content`.
    fn replayed_tool(content: Vec<low_types::ResultPart>) -> (String, u32, bool) {
        let mut results = item(
            Origin::ToolResults,
            Message::new(
                Role::User,
                vec![ContentBlock::ToolResult {
                    tool_use_id: "c1".into(),
                    content,
                    is_error: false,
                }],
            ),
        );
        results.turn = 3;
        let mut snapshot = snap();
        snapshot.items = vec![answer(3, &["c1"]), results];
        let s = AppState::new(&snapshot, false);
        let c = s.cells.iter().find(|c| c.kind == CellKind::Tool).unwrap();
        assert!(c.summary.as_ref().is_some_and(|s| s.ok));
        (c.text.clone(), c.lines, c.open_line)
    }

    /// Replay takes a tool result's text without copying it a `char` at a time, and the
    /// cells are the ones it made before.
    #[test]
    fn replayed_tool_results_are_the_cells_they_were() {
        use low_types::ResultPart;
        let text = |t: &str| ResultPart::text(t);
        let image = ResultPart::Image {
            media_type: "image/png".into(),
            data: "AAAA".into(),
        };
        // A two-byte character across the 64 K cut, and four-byte ones after it.
        let mut at_cut = "x".repeat(MAX_TOOL_OUTPUT - 1);
        at_cut.push_str("é🦀🦀 and more\n");
        let cases: Vec<(&str, Vec<ResultPart>)> = vec![
            ("plain", vec![text("one\ntwo\n")]),
            ("no newline at the end", vec![text("one\ntwo")]),
            ("empty", vec![text("")]),
            ("no parts", vec![]),
            ("CR alone", vec![text("10%\r20%\r30%\ndone")]),
            ("CRLF", vec![text("line one\r\nline two\r\n")]),
            (
                "ESC sequences",
                vec![text(
                    "\u{1b}[31mred\u{1b}[0m and \u{1b}]0;title\u{7} and \u{1b}]8;;x\u{1b}\\link\n",
                )],
            ),
            ("C1 controls", vec![text("before\u{85}after\u{9b}31m x\n")]),
            ("DEL and a bell", vec![text("a\u{7f}b\u{7}c\n")]),
            ("0xC2 that is no control", vec![text("2.07 µs ± 3 °C ©\n")]),
            ("tabs", vec![text("a\tb\n\tc\n")]),
            ("a handle line", vec![text("[#3.1]\nthe result\n")]),
            (
                "a handle line with CRLF",
                vec![text("[#3.1]\r\nthe result\r\n")],
            ),
            ("only a handle", vec![text("[#3.1]")]),
            ("no handle", vec![text("[#nope]\nkept\n")]),
            (
                "two text parts",
                vec![text("[#3.1]\nfirst"), text("second\n")],
            ),
            (
                "text, image, text",
                vec![text("a"), image.clone(), text("b\u{1b}[0m")],
            ),
            ("an image only", vec![image]),
            ("a multibyte character at the cut", vec![text(&at_cut)]),
            (
                "long, in characters",
                vec![text(&"é".repeat(MAX_TOOL_OUTPUT + 5))],
            ),
            (
                "long, in bytes only",
                vec![text(&"é".repeat(MAX_TOOL_OUTPUT / 2 + 9))],
            ),
            (
                "many lines",
                vec![text(&"line\n".repeat(MAX_TOOL_OUTPUT / 2))],
            ),
            (
                "long with a control",
                vec![text(&format!(
                    "{}\u{1b}[2K\r{}",
                    "ab\n".repeat(30_000),
                    "z".repeat(9)
                ))],
            ),
        ];
        for (name, content) in cases {
            assert_eq!(
                replayed_tool(content.clone()),
                before_fast_path(&content),
                "{name}"
            );
        }
    }

    /// The byte test of [`clean`] answers as asking each `char` does.
    #[test]
    fn control_characters_are_found_by_their_bytes() {
        let by_char = |t: &str| t.chars().any(|c| c.is_control() && c != '\n' && c != '\t');
        for c in (0..=0x2ffu32).chain([0x2028, 0x2029, 0xfeff, 0x1f980]) {
            let Some(c) = char::from_u32(c) else { continue };
            for t in [
                format!("{c}"),
                format!("ab{c}"),
                format!("{c}cd"),
                format!("a{c}b"),
            ] {
                assert_eq!(needs_cleaning(&t), by_char(&t), "{:?}", c as u32);
            }
        }
        // Past a 64-byte block.
        let t = format!("{}\u{9b}", "a".repeat(200));
        assert!(needs_cleaning(&t));
        assert!(!needs_cleaning(&format!("{}µ", "a".repeat(200))));
    }

    /// A replayed answer's markdown is parsed when it is first read, not before; other
    /// cells have none.
    #[test]
    fn markdown_is_parsed_on_first_read() {
        let text = "Some **bold** text.\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
        let mut snapshot = snap();
        snapshot.items = vec![
            item(Origin::User, Message::user_text("Hello **there**")),
            item(
                Origin::Assistant,
                Message::new(
                    Role::Assistant,
                    vec![ContentBlock::Text { text: text.into() }],
                ),
            ),
        ];
        let s = AppState::new(&snapshot, false);
        let c = &s.cells[1];
        assert_eq!(c.kind, CellKind::Assistant);
        assert!(c.md.get().is_none(), "not parsed by the replay");
        assert_eq!(c.md(), markdown::parse(text));
        assert!(c.md.get().is_some());
        assert!(s.cells[0].md().is_empty(), "a user cell has no markdown");
        // A clone keeps what was parsed.
        assert_eq!(c.clone().md(), c.md());
    }

    /// An answer that stops streaming is parsed whole again by its next reader, also when
    /// the engine's committed text differs from what streamed.
    #[test]
    fn an_answer_that_ends_is_parsed_whole() {
        let mut s = AppState::new(&snap(), false);
        s.apply(&Event::TurnStarted { turn: 1 });
        s.apply(&Event::BlockStart {
            index: 0,
            kind: BlockKind::Text,
            note: false,
        });
        for d in ["# Title\n\nSome ", "text with `code`", "\n\n- one\n- two"] {
            s.apply(&Event::TextDelta {
                index: 0,
                text: d.into(),
            });
        }
        let i = s.cells.len() - 1;
        assert!(s.cells[i].streaming);
        assert!(
            s.cells[i].md.get().is_some(),
            "kept up to date while it streams"
        );
        assert_eq!(s.cells[i].md(), markdown::parse(&s.cells[i].text));
        s.cells[i].text.push_str("\n\n(interrupted)");
        s.cells[i].streaming = false;
        s.bump(i);
        assert!(s.cells[i].md.get().is_none());
        assert_eq!(
            s.cells[i].md(),
            markdown::parse("# Title\n\nSome text with `code`\n\n- one\n- two\n\n(interrupted)")
        );
    }

    /// R5K, the long session of the plan for seamless history, replays within 15 ms in a
    /// release build (50 to 57 ms before its fast path and markdown on first read). A
    /// measurement: `cargo test -p low-view --profile perf -- --ignored replay`.
    #[test]
    #[ignore = "a measurement, for the perf profile"]
    fn replay_r5k_within_15_ms() {
        let snapshot = crate::fixtures::long_session(715);
        let mut times: Vec<std::time::Duration> = (0..9)
            .map(|_| {
                let t = Instant::now();
                let s = AppState::new(&snapshot, false);
                let took = t.elapsed();
                assert_eq!(s.cells.len(), 5_005);
                took
            })
            .collect();
        times.sort();
        let median = times[times.len() / 2];
        eprintln!(
            "replay of R5K: median {median:?}, fastest {:?}, slowest {:?}",
            times[0],
            times[times.len() - 1]
        );
        if !cfg!(debug_assertions) {
            assert!(median.as_millis() <= 15, "replay of R5K took {median:?}");
        }
    }
}
