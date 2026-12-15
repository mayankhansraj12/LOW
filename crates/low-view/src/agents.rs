//! The sub-agents of a session (the plan for parallel sub-agents, 3 and 4): the tree the
//! engine's [`low_types::Event::Agent`] and [`low_types::Event::AgentStep`] build, and the
//! words every interface draws from it: the header's chip ([`chip`]), the status line
//! ([`status_words`]), a sub-agent's row ([`node_words`]), the Agents tab's rows
//! ([`tree`]), its detail ([`detail`]), and the sub-agent sheet's head, body and
//! announcement ([`sheet`], [`sheet_notice`], [`sheet_ended`]; ui-spec.md 6.18).
//!
//! `tests/fixtures/ui/agents.json` is the contract between this module and the Mac's port
//! (`AgentsWordsTests.swift`).
//!
//! A row's key says what it is: `turn/6` a turn, `agent/<call>` a sub-agent (the parent's
//! `task` call), `step/<call>/<step id>` one of its steps, `earlier/<call>` the row that
//! shows its earlier steps. [`Open`] and the frontends' selection keep these keys.
//!
use crate::state::{AppState, Cell};
use crate::tokens::Tokens;
use crate::{format, words};
use low_types::{
    AgentCounts, AgentLimit, AgentNode, AgentPhase, AgentStatus, AgentStep, AgentStepState,
    AgentTrace, Pending, RequestId,
};
use std::collections::BTreeMap;

/// Every sub-agent of a session, in the order the engine first told of each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentTree {
    entries: Vec<AgentEntry>,
}

/// One sub-agent: its node, the steps known of it, and where they come from.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentEntry {
    pub node: AgentNode,
    /// Its steps, oldest first: live from [`low_types::Event::AgentStep`], or read from its
    /// log ([`AgentTree::loaded`]).
    pub steps: Vec<AgentStep>,
    pub trace: Trace,
    /// The task's prompt, from the parent's `task` call.
    pub prompt: Option<String>,
    /// The index of its `task` cell in [`AppState::cells`], once that cell is there.
    pub cell: Option<usize>,
}

/// Where a sub-agent's steps come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trace {
    /// It runs in this process: its steps arrive as it takes them.
    Live,
    /// Its steps were read from its log.
    Loaded,
    /// It ended before this frontend saw its steps, and nobody asked for them yet.
    #[default]
    NotAsked,
    /// Its log is being read.
    Asked,
    /// Its log is gone.
    Missing,
}

impl AgentEntry {
    fn new(node: AgentNode) -> Self {
        let trace = if node.status.is_live() {
            Trace::Live
        } else {
            Trace::NotAsked
        };
        AgentEntry {
            node,
            steps: Vec::new(),
            trace,
            prompt: None,
            cell: None,
        }
    }
}

impl AgentTree {
    /// A node's newest state: it replaces the node with the same call, or is added at the
    /// end.
    pub fn put(&mut self, node: AgentNode) {
        match self.entries.iter_mut().find(|e| e.node.call == node.call) {
            Some(e) => e.node = node,
            None => self.entries.push(AgentEntry::new(node)),
        }
    }

    /// A step of `call`'s sub-agent started or changed: put by its id.
    pub fn step(&mut self, call: &str, step: AgentStep) {
        let Some(e) = self.entries.iter_mut().find(|e| e.node.call == call) else {
            return;
        };
        e.trace = Trace::Live;
        match e.steps.iter_mut().find(|s| s.id == step.id) {
            Some(s) => *s = step,
            None => e.steps.push(step),
        }
    }

    /// `call`'s steps as read from its log; `None` when its log is gone.
    pub fn loaded(&mut self, call: &str, trace: Option<AgentTrace>) {
        let Some(e) = self.entries.iter_mut().find(|e| e.node.call == call) else {
            return;
        };
        match trace {
            Some(t) => {
                e.steps = t.steps;
                e.trace = Trace::Loaded;
            }
            None => {
                e.steps.clear();
                e.trace = Trace::Missing;
            }
        }
    }

    pub fn get(&self, call: &str) -> Option<&AgentEntry> {
        self.entries.iter().find(|e| e.node.call == call)
    }

    /// The entry of `call`, to change what the frontend keeps with it (its prompt, its
    /// cell, the trace it asked for).
    pub fn get_mut(&mut self, call: &str) -> Option<&mut AgentEntry> {
        self.entries.iter_mut().find(|e| e.node.call == call)
    }

    /// Every sub-agent, in order.
    pub fn iter(&self) -> impl Iterator<Item = &AgentEntry> {
        self.entries.iter()
    }

    /// The sub-agents a turn started, in order.
    pub fn of_turn(&self, turn: u32) -> impl Iterator<Item = &AgentEntry> {
        self.entries.iter().filter(move |e| e.node.turn == turn)
    }

    pub fn counts(&self, turn: u32) -> AgentCounts {
        AgentCounts::of(self.of_turn(turn).map(|e| &e.node))
    }

    /// The newest turn that has sub-agents.
    pub fn last_turn(&self) -> Option<u32> {
        self.entries.iter().map(|e| e.node.turn).max()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Drop the sub-agents whose `task` cell is at or past `cell` (a rewind).
    pub fn truncate(&mut self, cell: usize) {
        self.entries.retain(|e| e.cell.is_none_or(|c| c < cell));
    }

    /// Forget everything (`/clear` keeps the log, not the view).
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

// ---------------------------------------------------------------------------------------
// The chip (4.2)

/// The chip's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipTone {
    /// Some are live and nobody waits: `accent`, `ring_dot`.
    Live,
    /// At least one waits for the user: `warn`, `diamond_filled`.
    Waiting,
    /// All ended well: `quiet`, `check`.
    Done,
    /// All ended, at least one failed: `quiet`, `cross`.
    Failed,
    /// All ended, none failed, at least one stopped: `quiet`, `dash`.
    Stopped,
}

/// The header's chip: "3 sub-agents · 1 waiting".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub tone: ChipTone,
    /// "3 sub-agents", "3 sub-agents · 1 waiting".
    pub label: String,
    /// The label in a compact window: "3".
    pub compact: String,
    /// As spoken: "2 working, 1 waiting for you".
    pub value: String,
}

/// `n` with a template of `{n}`.
fn n_of(template: &str, n: impl ToString) -> String {
    words::fill(template, &[("n", &n.to_string())])
}

/// "1 sub-agent", "3 sub-agents".
pub(crate) fn sub_agents(n: u32) -> String {
    match n {
        1 => words::SUB_AGENT_ONE.to_string(),
        n => n_of(words::SUB_AGENT_MANY, n),
    }
}

/// The Agents tab's empty state (4.9), its title and line: none yet, or why the session's
/// model is not offered sub-agents (`AppState::agents_off`). The apps add "Open Settings"
/// when it is not offered.
pub fn empty_words(off: Option<low_types::AgentsOff>) -> (&'static str, &'static str) {
    match off {
        Some(low_types::AgentsOff::Model) => {
            (words::AGENTS_OFF_MODEL, words::AGENTS_OFF_MODEL_LINE)
        }
        Some(low_types::AgentsOff::Off) => (words::AGENTS_OFF, words::AGENTS_OFF_LINE),
        None => (words::AGENTS_EMPTY, words::AGENTS_EMPTY_LINE),
    }
}

/// The chip's tooltip before its chord (4.2): its value, then the batch's time since
/// `since_ms` (its first sub-agent's start): "2 working · 1 waiting for you · 0:42".
pub fn chip_tip(chip: &Chip, since_ms: Option<u64>, now_ms: u64) -> String {
    let mut tip = chip.value.replace(", ", " · ");
    if let Some(at) = since_ms {
        tip += " · ";
        tip += &clock(now_ms.saturating_sub(at));
    }
    tip
}

/// The chip for the running turn's sub-agents; `None` when no turn runs or it has none.
pub fn chip(counts: &AgentCounts, busy: bool) -> Option<Chip> {
    let total = counts.total();
    if !busy || total == 0 {
        return None;
    }
    let tone = if counts.waiting > 0 {
        ChipTone::Waiting
    } else if counts.live() > 0 {
        ChipTone::Live
    } else if counts.failed > 0 {
        ChipTone::Failed
    } else if counts.stopped > 0 {
        ChipTone::Stopped
    } else {
        ChipTone::Done
    };
    let mut label = sub_agents(total);
    let marked = match tone {
        ChipTone::Waiting => Some((words::AGENTS_CHIP_WAITING, counts.waiting)),
        ChipTone::Failed => Some((words::AGENTS_CHIP_FAILED, counts.failed)),
        ChipTone::Stopped => Some((words::AGENTS_CHIP_STOPPED, counts.stopped)),
        ChipTone::Live | ChipTone::Done => None,
    };
    if let Some((template, n)) = marked {
        label += &format!(" · {}", n_of(template, n));
    }
    let value = [
        (words::AGENTS_WORKING_N, counts.working),
        (words::AGENTS_WAITING_YOU, counts.waiting),
        (words::AGENTS_QUEUED, counts.queued),
        (words::AGENTS_RETRYING, counts.retrying),
        (words::AGENTS_DONE_N, counts.done),
        (words::AGENTS_CHIP_FAILED, counts.failed),
        (words::AGENTS_CHIP_STOPPED, counts.stopped),
    ]
    .into_iter()
    .filter(|(_, n)| *n > 0)
    .map(|(t, n)| n_of(t, n))
    .collect::<Vec<_>>()
    .join(", ");
    Some(Chip {
        tone,
        label,
        compact: total.to_string(),
        value,
    })
}

/// The status line's words while the turn's sub-agents are live (4.5): the text in
/// `text` and what follows it in `text_muted`, without the separator before it or the
/// time after it ("3 sub-agents working", "1 waiting for you"). `step` is the newest
/// step of the one working, when one is. `None` when none works, retries or waits.
pub fn status_words(counts: &AgentCounts, step: Option<&str>) -> Option<(String, String)> {
    let c = counts;
    if c.working + c.retrying + c.waiting == 0 {
        return None;
    }
    let part = |template: &str, n: u32| (n > 0).then(|| n_of(template, n));
    let join =
        |parts: Vec<Option<String>>| parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    if c.working > 0 {
        let text = match c.working {
            1 => words::AGENTS_WORKING_ONE.to_string(),
            n => n_of(words::AGENTS_WORKING_MANY, n),
        };
        let mut detail = join(vec![
            part(words::AGENTS_WAITING_YOU, c.waiting),
            part(words::AGENTS_QUEUED, c.queued),
            part(words::AGENTS_RETRYING, c.retrying),
        ]);
        if detail.is_empty() && c.working == 1 {
            detail = step.unwrap_or_default().to_string();
        }
        return Some((text, detail));
    }
    if c.waiting > 0 {
        let text = match c.waiting {
            1 => WAITING_FOR_APPROVAL.to_string(),
            n => n_of(words::AGENTS_ALL_WAITING, n),
        };
        let detail = join(vec![
            part(words::AGENTS_QUEUED, c.queued),
            part(words::AGENTS_RETRYING, c.retrying),
        ]);
        return Some((text, detail));
    }
    let text = match c.retrying {
        1 => format!("{} {}", words::SUB_AGENT_ONE, words::AGENT_RETRY),
        n => n_of(words::AGENTS_ALL_RETRYING, n),
    };
    Some((text, join(vec![part(words::AGENTS_QUEUED, c.queued)])))
}

/// The status line's words when the only one waits, as for any approval.
const WAITING_FOR_APPROVAL: &str = "Waiting for your approval";

// ---------------------------------------------------------------------------------------
// Rows (4.3, 4.4)

/// A row's still glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    /// `clock`, `text_muted`.
    Queued,
    /// `ring_dot`, `accent`.
    Running,
    /// `diamond_filled`, `warning`.
    Waiting,
    /// `check`, `success_quiet`.
    Done,
    /// `cross`, `error_quiet`.
    Failed,
    /// `dash`, `text_muted`: stopped, denied.
    Stopped,
    /// `spinner`, `accent`, still: a running step, a running sub-agent's transcript line.
    Spinner,
}

/// What a sub-agent's rows say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeWords {
    /// The tree's glyph (a transcript line draws [`Glyph::Spinner`] for
    /// [`Glyph::Running`]).
    pub glyph: Glyph,
    /// The task.
    pub title: String,
    /// The tree row's second line: "grep Token:: src · 18.2K tok", "queued · starts when
    /// one ends", "12 steps · 48K tok".
    pub doing: String,
    /// At the right of the tree row: "0:42"; empty while queued or not started.
    pub time: String,
    /// The transcript line's details: "grep Token:: src · 0:42", "12 steps · 48K tok ·
    /// 32.0 s".
    pub row_details: String,
    /// As spoken: "waiting for approval, 12.4K tokens, 0:40".
    pub value: String,
}

/// A node's glyph in the tree.
fn glyph_of(status: AgentStatus) -> Glyph {
    match status {
        AgentStatus::Queued => Glyph::Queued,
        AgentStatus::Running => Glyph::Running,
        AgentStatus::Waiting => Glyph::Waiting,
        AgentStatus::Done => Glyph::Done,
        AgentStatus::Failed => Glyph::Failed,
        AgentStatus::Stopped => Glyph::Stopped,
    }
}

/// A step's glyph in the tree.
fn step_glyph(state: AgentStepState) -> Glyph {
    match state {
        AgentStepState::Running => Glyph::Spinner,
        AgentStepState::Waiting => Glyph::Waiting,
        AgentStepState::Done => Glyph::Done,
        AgentStepState::Failed => Glyph::Failed,
        AgentStepState::Denied | AgentStepState::Stopped => Glyph::Stopped,
    }
}

/// How long a sub-agent ran at `now_ms`, in ms: from its start to its end, or to now
/// while it runs; `None` before it started.
fn ran_ms(node: &AgentNode, now_ms: u64) -> Option<u64> {
    let start = node.started_ms?;
    Some(node.ended_ms.unwrap_or(now_ms).saturating_sub(start))
}

/// Milliseconds on a clock: "0:42".
fn clock(ms: u64) -> String {
    format::elapsed(ms as f64 / 1000.0)
}

/// A whole number of seconds as a limit of the turn's time: "30 min", "1 h", "90 s".
fn duration_limit(secs: u64) -> String {
    match secs {
        s if s >= 3600 && s % 3600 == 0 => format!("{} h", s / 3600),
        s if s >= 60 && s % 60 == 0 => format!("{} min", s / 60),
        s => format!("{s} s"),
    }
}

/// What stopped a sub-agent, as the row says after "stopped · " or "not started · ";
/// `None` for the user and the turn, which have words of their own.
fn limit_words(limit: AgentLimit) -> Option<String> {
    Some(match limit {
        AgentLimit::Steps(n) => n_of(words::LIMIT_STEPS, n),
        AgentLimit::Time(s) => n_of(words::LIMIT_TIME, s),
        AgentLimit::Tokens(n) => n_of(words::LIMIT_TOKENS, format::token_limit(n)),
        AgentLimit::TurnTokens(n) => n_of(words::LIMIT_TURN_TOKENS, format::token_limit(n)),
        AgentLimit::TurnTime(s) => n_of(words::LIMIT_TURN_TIME, duration_limit(s)),
        AgentLimit::TurnCost(usd) => {
            words::fill(words::LIMIT_TURN_COST, &[("money", &format::money(usd))])
        }
        AgentLimit::UsageLimit => words::LIMIT_USAGE.to_string(),
        AgentLimit::TooMany(n) => n_of(words::LIMIT_TOO_MANY, n),
        AgentLimit::User | AgentLimit::Turn => return None,
    })
}

/// What stopped a sub-agent, as the detail's "Stopped by" row says it.
fn stopped_by(limit: AgentLimit) -> String {
    let n = |template: &str, n: &str| words::fill(template, &[("n", n)]);
    match limit {
        AgentLimit::Steps(s) => n(words::STOPPED_BY_STEPS, &s.to_string()),
        AgentLimit::Time(s) => n(words::STOPPED_BY_TIME, &s.to_string()),
        AgentLimit::Tokens(t) => n(words::STOPPED_BY_TOKENS, &format::token_limit(t)),
        AgentLimit::TurnTokens(t) => n(words::STOPPED_BY_TURN_TOKENS, &format::token_limit(t)),
        AgentLimit::TurnTime(s) => n(words::STOPPED_BY_TURN_TIME, &duration_limit(s)),
        AgentLimit::TurnCost(usd) => words::fill(
            words::STOPPED_BY_TURN_COST,
            &[("money", &format::money(usd))],
        ),
        AgentLimit::User => words::STOPPED_BY_USER.into(),
        AgentLimit::Turn => words::STOPPED_BY_TURN.into(),
        AgentLimit::UsageLimit => words::LIMIT_USAGE.into(),
        AgentLimit::TooMany(n) => n_of(words::LIMIT_TOO_MANY, n),
    }
}

/// "12 steps · 48K tok", "1 step · 4K tok".
pub(crate) fn steps_tok(steps: u32, tokens_in: u64) -> String {
    let tokens = format::tokens(tokens_in);
    match steps {
        1 => words::fill(words::AGENT_STEP_TOK, &[("tokens", &tokens)]),
        n => words::fill(
            words::AGENT_STEPS_TOK,
            &[("n", &n.to_string()), ("tokens", &tokens)],
        ),
    }
}

/// The words of a template before its " · {why}": "failed", "not started".
pub(crate) fn head(template: &str) -> &str {
    template.split(" · ").next().unwrap_or(template)
}

/// The first line of a failure, cut as a step's title is.
fn first_line(error: &str) -> String {
    crate::group::cut_title(error.lines().next().unwrap_or("").trim())
}

/// A sub-agent's words at `now_ms` (Unix ms).
pub fn node_words(node: &AgentNode, now_ms: u64) -> NodeWords {
    let ran = ran_ms(node, now_ms);
    let time = ran.map(clock).unwrap_or_default();
    let tok = format::tokens(node.tokens_in);
    // What it does now (running, waiting): the tree's line ends in its tokens, the
    // transcript's in its time, the spoken value in both.
    let live = |what: &str, tree: String| {
        (
            tree,
            format!("{what} · {time}"),
            format!("{what}, {tok} tokens, {time}"),
        )
    };
    // How it ended: one set of words for every place, the time after it where it has one.
    let ended = |parts: Vec<String>| {
        let doing = parts.join(" · ");
        let mut spoken = parts;
        if !time.is_empty() {
            spoken.push(time.clone());
        }
        (doing.clone(), doing, spoken.join(", "))
    };
    let (doing, row_details, value) = match node.status {
        AgentStatus::Queued => (
            words::AGENT_QUEUED_LONG.to_string(),
            words::AGENT_QUEUED.to_string(),
            words::AGENT_QUEUED.to_string(),
        ),
        AgentStatus::Waiting => (
            words::AGENT_WAITING.to_string(),
            words::AGENT_WAITING.to_string(),
            format!("{}, {tok} tokens, {time}", words::AGENT_WAITING),
        ),
        AgentStatus::Running if node.phase == Some(AgentPhase::Retry) => {
            let left = node.retry_at_ms.map(|at| clock(at.saturating_sub(now_ms)));
            let with = |w: &str| match &left {
                Some(l) => format!("{w} · {l}"),
                None => w.to_string(),
            };
            (
                with(words::AGENT_RETRY_LINE),
                with(words::AGENT_RETRY),
                format!("{}, {tok} tokens, {time}", words::AGENT_RETRY),
            )
        }
        AgentStatus::Running => {
            let what = match node.phase {
                Some(AgentPhase::Tool) => node.step.as_deref().unwrap_or(words::AGENT_MODEL),
                Some(AgentPhase::Thinking) => words::AGENT_THINKING,
                Some(AgentPhase::Writing) => words::AGENT_WRITING,
                Some(AgentPhase::Compacting) => words::AGENT_COMPACTING,
                Some(AgentPhase::Turn) => words::AGENT_BASH_TURN,
                Some(AgentPhase::Model | AgentPhase::Retry) | None => words::AGENT_MODEL,
            };
            live(what, format!("{what} · {tok} tok"))
        }
        AgentStatus::Done => {
            let doing = steps_tok(node.steps, node.tokens_in);
            let row = match ran {
                Some(ms) => format!("{doing} · {}", format::took(ms)),
                None => doing.clone(),
            };
            let steps = match node.steps {
                1 => "1 step".to_string(),
                n => format!("{n} steps"),
            };
            let mut spoken = vec!["done".to_string(), steps, format!("{tok} tokens")];
            if !time.is_empty() {
                spoken.push(time.clone());
            }
            (doing, row, spoken.join(", "))
        }
        AgentStatus::Failed => {
            let mut parts = vec![head(words::AGENT_FAILED).to_string()];
            match node.error.as_deref().map(first_line) {
                Some(why) if !why.is_empty() => parts.push(why),
                _ => {
                    if let Some(why) = node.limit.and_then(limit_words) {
                        parts.push(why);
                    }
                }
            }
            ended(parts)
        }
        AgentStatus::Stopped => {
            let started = node.started_ms.is_some();
            let parts = match node.limit {
                Some(AgentLimit::User) | None => vec![words::AGENT_STOPPED.to_string()],
                Some(AgentLimit::Turn) if started => vec![words::LIMIT_TURN.to_string()],
                Some(AgentLimit::Turn) => vec![words::AGENT_STOPPED.to_string()],
                Some(limit) => {
                    let head = if started {
                        words::AGENT_STOPPED
                    } else {
                        head(words::AGENT_NOT_STARTED)
                    };
                    vec![head.to_string(), limit_words(limit).unwrap_or_default()]
                }
            };
            ended(parts)
        }
    };
    NodeWords {
        glyph: glyph_of(node.status),
        title: node.title.clone(),
        doing,
        time,
        row_details,
        value,
    }
}

/// What a row of the Agents tab is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Turn,
    Agent,
    Step,
    /// "Show 9 earlier steps".
    Earlier,
    /// The "Background commands" section's title row ([`crate::procs::rows`]), before the
    /// turns.
    Section,
    /// A background command's row (`proc/b1`).
    Process,
}

/// One row of the Agents tab's tree, as both apps and the terminal draw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeRow {
    /// `turn/6`, `agent/<call>`, `step/<call>/<id>`, `earlier/<call>`.
    pub key: String,
    pub kind: RowKind,
    /// 0 a turn, 1 a sub-agent, 2 a step.
    pub depth: u8,
    pub glyph: Option<Glyph>,
    /// "Turn 6", the task, a step's title, "Show 9 earlier steps".
    pub title: String,
    /// A sub-agent's second line; a step's details.
    pub doing: String,
    /// At the right: a turn's "0:42" or "3 sub-agents · 1:12", a sub-agent's time.
    pub meta: String,
    /// `None`: it has nothing to open.
    pub open: Option<bool>,
    /// The last of its siblings: its elbow is `└`.
    pub last: bool,
    /// For each level above it, whether a line goes on down past this row.
    pub rails: Vec<bool>,
    /// The sub-agent's call, on its row and its steps' rows.
    pub call: Option<String>,
    /// The step's id, on a step's row.
    pub step: Option<String>,
    /// The accessible name: "Turn 6", "Sub-agent: Check the lexer tests", a step's
    /// "{verb} {argument}".
    pub name: String,
    /// The background command's id (`b1`), on its row.
    pub proc: Option<String>,
}

/// The rows the user opened or closed, by key. A row not in it has its default: the
/// newest turn with sub-agents open, every other row closed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Open {
    keys: BTreeMap<String, bool>,
}

impl Open {
    /// What the user chose for `key`, if anything.
    pub fn get(&self, key: &str) -> Option<bool> {
        self.keys.get(key).copied()
    }

    pub fn set(&mut self, key: impl Into<String>, open: bool) {
        self.keys.insert(key.into(), open);
    }

    /// Whether `key` is open: the user's choice, else `default`.
    pub fn is_open(&self, key: &str, default: bool) -> bool {
        self.get(key).unwrap_or(default)
    }
}

/// The tree's rows at `now_ms`: the turns with sub-agents, newest first; each open turn's
/// sub-agents in call order; each open sub-agent's steps (its newest
/// `limits.agent_steps_shown`, after an [`RowKind::Earlier`] row when it has more).
pub fn tree(tree: &AgentTree, open: &Open, now_ms: u64) -> Vec<TreeRow> {
    let mut turns: Vec<u32> = tree.iter().map(|e| e.node.turn).collect();
    turns.sort_unstable_by(|a, b| b.cmp(a));
    turns.dedup();
    let newest = turns.first().copied();
    let shown = Tokens::get().limits.agent_steps_shown.max(1);
    let mut rows = Vec::new();
    for (t, &turn) in turns.iter().enumerate() {
        let entries: Vec<&AgentEntry> = tree.of_turn(turn).collect();
        let key = format!("turn/{turn}");
        let is_open = open.is_open(&key, Some(turn) == newest);
        let title = n_of(words::TURN_N, turn);
        rows.push(TreeRow {
            key,
            kind: RowKind::Turn,
            depth: 0,
            glyph: None,
            title: title.clone(),
            doing: String::new(),
            meta: turn_meta(&entries, now_ms),
            open: Some(is_open),
            last: t + 1 == turns.len(),
            rails: Vec::new(),
            call: None,
            step: None,
            name: title,
            proc: None,
        });
        if !is_open {
            continue;
        }
        for (a, e) in entries.iter().enumerate() {
            let call = e.node.call.clone();
            let last_agent = a + 1 == entries.len();
            let w = node_words(&e.node, now_ms);
            let key = format!("agent/{call}");
            let agent_open = has_steps(e).then(|| open.is_open(&key, false));
            rows.push(TreeRow {
                key,
                kind: RowKind::Agent,
                depth: 1,
                glyph: Some(w.glyph),
                name: words::fill(words::SUB_AGENT_NAME, &[("task", &w.title)]),
                title: w.title,
                doing: w.doing,
                meta: w.time,
                open: agent_open,
                last: last_agent,
                rails: Vec::new(),
                call: Some(call.clone()),
                step: None,
                proc: None,
            });
            if agent_open != Some(true) {
                continue;
            }
            let rails = vec![!last_agent];
            let earlier_key = format!("earlier/{call}");
            let hidden = if open.is_open(&earlier_key, false) {
                0
            } else {
                e.steps.len().saturating_sub(shown)
            };
            if hidden > 0 {
                let title = match hidden {
                    1 => words::EARLIER_STEP.to_string(),
                    n => n_of(words::EARLIER_STEPS, n),
                };
                rows.push(TreeRow {
                    key: earlier_key,
                    kind: RowKind::Earlier,
                    depth: 2,
                    glyph: None,
                    title: title.clone(),
                    doing: String::new(),
                    meta: String::new(),
                    open: None,
                    last: false,
                    rails: rails.clone(),
                    call: Some(call.clone()),
                    step: None,
                    name: title,
                    proc: None,
                });
            }
            let steps = &e.steps[hidden..];
            for (s, step) in steps.iter().enumerate() {
                rows.push(TreeRow {
                    key: format!("step/{call}/{}", step.id),
                    kind: RowKind::Step,
                    depth: 2,
                    glyph: Some(step_glyph(step.state)),
                    title: step.title.clone(),
                    doing: step_doing(step),
                    meta: String::new(),
                    open: None,
                    last: s + 1 == steps.len(),
                    rails: rails.clone(),
                    call: Some(call.clone()),
                    step: Some(step.id.clone()),
                    name: step.title.clone(),
                    proc: None,
                });
            }
        }
    }
    rows
}

/// The Agents tab's rows at `now_ms`: the "Background commands" section first, when the
/// session has had one ([`crate::procs::rows`], plan-windows-shell 2.3), then [`tree`].
pub fn all_rows(
    processes: &[low_types::ProcessNode],
    tree_: &AgentTree,
    open: &Open,
    now_ms: u64,
) -> Vec<TreeRow> {
    let mut rows = crate::procs::rows(processes, open, !tree_.is_empty(), now_ms);
    rows.extend(tree(tree_, open, now_ms));
    rows
}

/// The Agents tab has something to show: a sub-agent or a background command.
pub fn has_rows(state: &AppState) -> bool {
    !state.agents.is_empty() || !state.processes.is_empty()
}

/// A sub-agent row opens once it has a step to show: steps it took live or read from its
/// log, or, ended with steps nobody has read yet, the ones its log holds.
fn has_steps(e: &AgentEntry) -> bool {
    !e.steps.is_empty()
        || (!e.node.status.is_live()
            && e.node.actions > 0
            && matches!(e.trace, Trace::NotAsked | Trace::Asked))
}

/// A step's details in the tree: what its result says, "waiting for approval" while it
/// waits without one.
fn step_doing(step: &AgentStep) -> String {
    match step.detail.as_deref() {
        Some(d) if !d.is_empty() => d.to_string(),
        _ if step.state == AgentStepState::Waiting => words::AGENT_WAITING.to_string(),
        _ => String::new(),
    }
}

/// The time a turn's sub-agents took together: from the first start to the last end (or
/// now, while one is live); `None` before any started.
pub(crate) fn wall_ms<'e>(nodes: impl Iterator<Item = &'e AgentNode>, now_ms: u64) -> Option<u64> {
    let (mut start, mut end): (Option<u64>, Option<u64>) = (None, None);
    for n in nodes {
        if let Some(s) = n.started_ms {
            start = Some(start.map_or(s, |v| v.min(s)));
            let e = if n.status.is_live() {
                now_ms
            } else {
                n.ended_ms.unwrap_or(s)
            };
            end = Some(end.map_or(e, |v| v.max(e)));
        }
    }
    Some(end?.saturating_sub(start?))
}

/// A turn row's meta: the batch's time while one is live ("0:42"), else the count and the
/// time they took ("3 sub-agents · 1:12").
fn turn_meta(entries: &[&AgentEntry], now_ms: u64) -> String {
    let nodes = || entries.iter().map(|e| &e.node);
    let wall = wall_ms(nodes(), now_ms).map(clock);
    if nodes().any(|n| n.status.is_live()) {
        return wall.unwrap_or_default();
    }
    let count = sub_agents(entries.len() as u32);
    match wall {
        Some(w) => format!("{count} · {w}"),
        None => count,
    }
}

/// The detail of the selected row (4.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detail {
    pub glyph: Glyph,
    /// The task, or a step's title.
    pub title: String,
    /// It waits: the request and the strip's words, "Needs approval · bash cargo test
    /// lexer".
    pub needs: Option<(RequestId, String)>,
    /// The prompt.
    pub task: Option<String>,
    /// The report, once it ended (what it wrote, with the marker, when stopped or failed).
    pub report: Option<String>,
    /// "So far" while live, "In all" after.
    pub facts_head: String,
    /// (label, value): "Status", "Working · 0:42"; "Steps", "2 of 25"; …
    pub facts: Vec<(String, String)>,
    /// "Failed: " and the error's first lines.
    pub failure: Option<String>,
    /// A sentence in place of the steps: its log is gone.
    pub notice: Option<String>,
    /// "Stop this sub-agent" is offered.
    pub can_stop: bool,
    /// Its log, for "Open log".
    pub log: Option<String>,
}

/// The detail of the row `key` at `now_ms`; `None` when there is no such row (or it is a
/// turn's, or "Show earlier steps", which have none).
pub fn detail(state: &AppState, key: &str, now_ms: u64) -> Option<Detail> {
    if let Some(call) = key.strip_prefix("agent/") {
        let e = state.agents.get(call)?;
        return Some(agent_detail(state, e, now_ms));
    }
    let (call, id) = key.strip_prefix("step/")?.split_once('/')?;
    let e = state.agents.get(call)?;
    let at = e.steps.iter().position(|s| s.id == id)?;
    Some(step_detail(state, e, at))
}

/// The request one of `e`'s calls waits on, and the strip's words for it.
fn needs(state: &AppState, e: &AgentEntry) -> Option<(RequestId, String)> {
    state.pending.iter().find_map(|p| match p {
        Pending::Approval(a) if e.node.pending.contains(&a.id) || a.call.id == e.node.call => {
            Some((
                a.id,
                words::fill(words::NEEDS_APPROVAL_FOR, &[("title", &a.title)]),
            ))
        }
        _ => None,
    })
}

/// The `task` cell of `e`, where it still is.
fn task_cell<'s>(state: &'s AppState, e: &AgentEntry) -> Option<&'s Cell> {
    let call = Some(e.node.call.as_str());
    e.cell
        .and_then(|i| state.cells.get(i))
        .filter(|c| c.call.as_deref() == call)
        .or_else(|| state.cells.iter().rfind(|c| c.call.as_deref() == call))
}

fn agent_detail(state: &AppState, e: &AgentEntry, now_ms: u64) -> Detail {
    let n = &e.node;
    let live = n.status.is_live();
    let time = ran_ms(n, now_ms).map(clock);
    let at = |word: &str| match &time {
        Some(t) => format!("{word} · {t}"),
        None => word.to_string(),
    };
    let status = match n.status {
        AgentStatus::Queued => "Queued".to_string(),
        AgentStatus::Running => at("Working"),
        AgentStatus::Waiting => {
            // How long it has waited: from the step that asks, else from its start.
            let since = e
                .steps
                .iter()
                .rev()
                .find(|s| s.state == AgentStepState::Waiting)
                .map(|s| s.at_ms)
                .or(n.started_ms);
            match since {
                Some(s) => format!(
                    "Waiting for your approval · {}",
                    format::waited(now_ms.saturating_sub(s) as f64 / 1000.0)
                ),
                None => "Waiting for your approval".to_string(),
            }
        }
        AgentStatus::Done => at("Done"),
        AgentStatus::Failed => at("Failed"),
        AgentStatus::Stopped => at("Stopped"),
    };
    let mut facts = vec![(words::FACT_STATUS.to_string(), status)];
    if n.status == AgentStatus::Stopped
        && let Some(limit) = n.limit
    {
        facts.push((words::FACT_STOPPED_BY.to_string(), stopped_by(limit)));
    }
    let of = |part: String, whole: Option<String>| match whole {
        Some(m) => words::fill(words::N_OF_M, &[("n", &part), ("m", &m)]),
        None => part,
    };
    facts.push((
        words::FACT_STEPS.to_string(),
        of(n.steps.to_string(), n.max_steps.map(|m| m.to_string())),
    ));
    facts.push((
        words::FACT_INPUT.to_string(),
        of(
            format::tokens(n.tokens_in),
            n.max_tokens.map(format::token_limit),
        ),
    ));
    facts.push((words::FACT_OUTPUT.to_string(), format::tokens(n.tokens_out)));
    let cost = match (n.cost_usd, state.billing) {
        (Some(c), _) if n.unpriced => format!("{} +", format::money(c)),
        (Some(c), _) => format::money(c),
        (None, Some(low_types::Billing::Plan)) => crate::words::TILE_CHATGPT.to_string(),
        (None, Some(low_types::Billing::Local)) => format::UNKNOWN.to_string(),
        (None, _) => "no price".to_string(),
    };
    facts.push((words::FACT_COST.to_string(), cost));
    // Its output streamed here (its steps, then the report), or it is the result a log
    // kept (the report alone).
    let report = (!live)
        .then(|| task_cell(state, e))
        .flatten()
        .and_then(|c| match e.trace {
            Trace::Live => crate::group::task_report(c),
            _ => crate::group::without_log(&c.text),
        })
        .map(str::to_string);
    let failure = (n.status == AgentStatus::Failed)
        .then_some(n.error.as_deref())
        .flatten()
        .map(|err| format!("Failed: {}", err.trim()));
    let missing = e.trace == Trace::Missing;
    Detail {
        glyph: glyph_of(n.status),
        title: n.title.clone(),
        needs: (n.status == AgentStatus::Waiting)
            .then(|| needs(state, e))
            .flatten(),
        task: e.prompt.clone(),
        report,
        facts_head: if live { words::SO_FAR } else { words::IN_ALL }.to_string(),
        facts,
        failure,
        notice: missing.then(|| words::AGENT_LOG_GONE.to_string()),
        can_stop: live,
        log: n.log.clone().filter(|_| !missing),
    }
}

fn step_detail(state: &AppState, e: &AgentEntry, at: usize) -> Detail {
    let n = &e.node;
    let step = &e.steps[at];
    let mut place = words::fill(
        words::N_OF_M,
        &[
            ("n", &(at + 1).to_string()),
            ("m", &e.steps.len().to_string()),
        ],
    );
    if let Some(ms) = step.elapsed_ms {
        place += &format!(" · {}", format::took(ms));
    }
    let mut facts = vec![
        (words::FACT_SUB_AGENT.to_string(), n.title.clone()),
        (words::FACT_STEP.to_string(), place),
    ];
    if let Some(result) = step_result(e, at) {
        facts.push((words::FACT_RESULT.to_string(), result));
    }
    Detail {
        glyph: step_glyph(step.state),
        title: step.title.clone(),
        needs: (step.state == AgentStepState::Waiting)
            .then(|| needs(state, e))
            .flatten(),
        task: None,
        report: None,
        facts_head: String::new(),
        facts,
        failure: None,
        notice: None,
        can_stop: n.status.is_live(),
        log: n.log.clone().filter(|_| e.trace != Trace::Missing),
    }
}

/// A step's result in a sentence: "23 matches.", "src/lexer/num.rs was not found. The
/// sub-agent went on."; `None` while it has none.
fn step_result(e: &AgentEntry, at: usize) -> Option<String> {
    let step = &e.steps[at];
    let went_on = at + 1 < e.steps.len() || e.node.status == AgentStatus::Done;
    let sentence = |s: &str| {
        let s = s.trim().trim_end_matches('.');
        let mut cs = s.chars();
        cs.next()
            .map(|c| format!("{}{}.", c.to_uppercase(), cs.as_str()))
    };
    let detail = step.detail.as_deref().filter(|d| !d.trim().is_empty());
    let said = match step.state {
        AgentStepState::Waiting => Some("It waits for your approval.".to_string()),
        AgentStepState::Running => None,
        AgentStepState::Denied => Some("Denied.".to_string()),
        AgentStepState::Stopped => Some("Stopped.".to_string()),
        AgentStepState::Done => detail.and_then(sentence),
        AgentStepState::Failed => {
            let arg = crate::group::verb_and_argument(&step.title).1;
            Some(match detail {
                Some("not found") if !arg.is_empty() => format!("{arg} was not found."),
                Some(d) => sentence(&format!("failed: {d}")).unwrap_or_default(),
                None => "It failed.".to_string(),
            })
        }
    }?;
    Some(match step.state {
        AgentStepState::Failed | AgentStepState::Denied if went_on => {
            format!("{said} The sub-agent went on.")
        }
        _ => said,
    })
}

// ---------------------------------------------------------------------------------------
// The sub-agent sheet (ui-spec.md 6.18)

/// The sheet's chip: where the sub-agent is, in words as well as colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetChip {
    /// Running: `accent`, `ring_dot`.
    Live,
    /// `quiet`, `clock`.
    Queued,
    /// One of its requests waits for the user: `warn`, `diamond_filled`.
    NeedsApproval,
    /// `quiet`, `check`.
    Done,
    /// `quiet`, `cross`.
    Failed,
    /// `quiet`, `dash`.
    Stopped,
}

impl SheetChip {
    /// The chip of a sub-agent in `status`.
    pub fn of(status: AgentStatus) -> SheetChip {
        match status {
            AgentStatus::Queued => SheetChip::Queued,
            AgentStatus::Running => SheetChip::Live,
            AgentStatus::Waiting => SheetChip::NeedsApproval,
            AgentStatus::Done => SheetChip::Done,
            AgentStatus::Failed => SheetChip::Failed,
            AgentStatus::Stopped => SheetChip::Stopped,
        }
    }

    /// Its word: "Live", "Needs approval".
    pub fn label(self) -> &'static str {
        match self {
            SheetChip::Live => words::SHEET_LIVE,
            SheetChip::Queued => words::SHEET_QUEUED,
            SheetChip::NeedsApproval => words::SHEET_NEEDS_APPROVAL,
            SheetChip::Done => words::SHEET_DONE,
            SheetChip::Failed => words::SHEET_FAILED,
            SheetChip::Stopped => words::SHEET_STOPPED,
        }
    }
}

/// What one part of the sheet head's second line says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fact {
    /// "Sub-agent · Turn 6".
    Turn,
    /// Its model: "fable-5.2".
    Model,
    /// How long it ran: "0:42", once a second only while it is live.
    Time,
    /// "12 of 25 steps", "12 steps".
    Steps,
    /// "18.2K of 300K tok", "48K tok".
    Tokens,
    /// What stopped it, or kept it from starting: "step limit of 25".
    Reason,
}

impl Fact {
    /// Kept below 640 wide (`layout.breakpoint_compact`): the model and the time.
    pub fn narrow(self) -> bool {
        matches!(self, Fact::Model | Fact::Time)
    }
}

/// The sub-agent sheet's head and its foot's words (ui-spec.md 6.18), as both apps draw
/// them from the node the parent's updates bring.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetHead {
    /// The status glyph at 12, as the Agents tab draws it.
    pub glyph: Glyph,
    /// The task, on one line with an ellipsis; its tooltip is the whole of it.
    pub title: String,
    pub chip: SheetChip,
    /// The second line's parts in order, in `small` `text_muted`, tabular
    /// ([`SheetHead::line`] joins them).
    pub facts: Vec<(Fact, String)>,
    /// The foot's left: while it is live, [`NodeWords::doing`] beside the working
    /// indicator; once it ended, [`NodeWords::row_details`] beside its glyph.
    pub foot: String,
    /// As spoken: the dialog's value, [`NodeWords::value`].
    pub value: String,
}

impl SheetHead {
    /// The second line, its parts joined by " · "; `narrow` (below 640 wide) keeps the
    /// model and the time.
    pub fn line(&self, narrow: bool) -> String {
        self.facts
            .iter()
            .filter(|(f, _)| !narrow || f.narrow())
            .map(|(_, text)| text.as_str())
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

/// The sheet's head for `node` at `now_ms` (Unix ms). `model` is the sub-agent's model as
/// the status line names it (its own session's once attached, else the parent's); `None`
/// leaves it out.
pub fn sheet(node: &AgentNode, model: Option<&str>, now_ms: u64) -> SheetHead {
    let w = node_words(node, now_ms);
    let mut facts = vec![(Fact::Turn, n_of(words::SHEET_TURN, node.turn))];
    if let Some(m) = model.filter(|m| !m.is_empty()) {
        facts.push((Fact::Model, m.to_string()));
    }
    if node.started_ms.is_some() {
        if !w.time.is_empty() {
            facts.push((Fact::Time, w.time.clone()));
        }
        let steps = match (node.steps, node.max_steps.filter(|m| *m > 0)) {
            (n, Some(m)) => words::fill(
                words::SHEET_STEPS_OF,
                &[("n", &n.to_string()), ("m", &m.to_string())],
            ),
            (1, None) => words::SHEET_STEP.to_string(),
            (n, None) => n_of(words::SHEET_STEPS, n),
        };
        facts.push((Fact::Steps, steps));
        let tokens = format::tokens(node.tokens_in);
        let tokens = match node.max_tokens.filter(|m| *m > 0) {
            Some(m) => words::fill(
                words::SHEET_TOKENS_OF,
                &[("tokens", &tokens), ("m", &format::token_limit(m))],
            ),
            None => words::fill(words::SHEET_TOKENS, &[("tokens", &tokens)]),
        };
        facts.push((Fact::Tokens, tokens));
    }
    if node.status == AgentStatus::Stopped
        && let Some(why) = node.limit.and_then(limit_words)
    {
        facts.push((Fact::Reason, why));
    }
    SheetHead {
        glyph: w.glyph,
        title: w.title,
        chip: SheetChip::of(node.status),
        facts,
        foot: if node.status.is_live() {
            w.doing
        } else {
            w.row_details
        },
        value: w.value,
    }
}

/// What the sheet's body says in place of a transcript (6.18's states).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetNotice {
    /// The glyph above the words, at 20 in `text_disabled`: `clock` while queued.
    pub glyph: Option<Glyph>,
    pub title: String,
    /// The sentence under it; empty when there is none.
    pub line: String,
}

/// The sheet's body for `node` when it shows no transcript: queued, never started, or
/// `missing` (its log is gone, as `session.agent_attach` answered). `None`: the transcript.
pub fn sheet_notice(node: &AgentNode, missing: bool) -> Option<SheetNotice> {
    if node.status == AgentStatus::Queued {
        return Some(SheetNotice {
            glyph: Some(Glyph::Queued),
            title: words::SHEET_QUEUED.to_string(),
            line: words::SHEET_QUEUED_LINE.to_string(),
        });
    }
    if !node.status.is_live() && node.started_ms.is_none() && node.session.is_none() {
        let why = match node.error.as_deref().map(first_line) {
            Some(e) if !e.is_empty() => Some(e),
            _ => node.limit.and_then(limit_words),
        };
        return Some(SheetNotice {
            glyph: None,
            title: words::SHEET_NOT_STARTED.to_string(),
            line: why.map(|w| sentence(&w)).unwrap_or_default(),
        });
    }
    missing.then(|| SheetNotice {
        glyph: None,
        title: words::SHEET_LOG_GONE.to_string(),
        line: String::new(),
    })
}

/// What is said once when the sub-agent of an open sheet ends: "Sub-agent finished",
/// "Sub-agent failed", "Sub-agent stopped"; `None` while it is live.
pub fn sheet_ended(status: AgentStatus) -> Option<&'static str> {
    match status {
        AgentStatus::Done => Some(words::SHEET_FINISHED_SAID),
        AgentStatus::Failed => Some(words::SHEET_FAILED_SAID),
        AgentStatus::Stopped => Some(words::SHEET_STOPPED_SAID),
        AgentStatus::Queued | AgentStatus::Running | AgentStatus::Waiting => None,
    }
}

/// Words as a sentence: "The turn's token limit of 1M."
fn sentence(s: &str) -> String {
    let s = s.trim().trim_end_matches('.');
    let mut cs = s.chars();
    match cs.next() {
        Some(c) => format!("{}{}.", c.to_uppercase(), cs.as_str()),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn fixture() -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/ui/agents.json");
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
    }

    fn counts(v: &Value) -> AgentCounts {
        serde_json::from_value(v.clone()).unwrap()
    }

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

    fn tone_name(t: ChipTone) -> &'static str {
        match t {
            ChipTone::Live => "live",
            ChipTone::Waiting => "waiting",
            ChipTone::Done => "done",
            ChipTone::Failed => "failed",
            ChipTone::Stopped => "stopped",
        }
    }

    fn sheet_chip_name(c: SheetChip) -> &'static str {
        match c {
            SheetChip::Live => "live",
            SheetChip::Queued => "queued",
            SheetChip::NeedsApproval => "needs_approval",
            SheetChip::Done => "done",
            SheetChip::Failed => "failed",
            SheetChip::Stopped => "stopped",
        }
    }

    fn fact_name(f: Fact) -> &'static str {
        match f {
            Fact::Turn => "turn",
            Fact::Model => "model",
            Fact::Time => "time",
            Fact::Steps => "steps",
            Fact::Tokens => "tokens",
            Fact::Reason => "reason",
        }
    }

    /// A case of `sheets`, as `sheet`, `sheet_notice` and `sheet_ended` say it.
    fn sheet_words(case: &Value, now: u64) -> Value {
        let n: AgentNode = serde_json::from_value(case["node"].clone()).unwrap();
        let h = sheet(&n, case["model"].as_str(), now);
        let notice = sheet_notice(&n, case["missing"].as_bool().unwrap_or(false))
            .map(|s| json!({"glyph": s.glyph.map(glyph_name), "title": s.title, "line": s.line}));
        json!({"glyph": glyph_name(h.glyph), "title": h.title,
               "chip": sheet_chip_name(h.chip), "chip_label": h.chip.label(),
               "facts": h.facts.iter().map(|(f, t)| json!([fact_name(*f), t])).collect::<Vec<_>>(),
               "line": h.line(false), "narrow": h.line(true), "foot": h.foot, "value": h.value,
               "notice": notice, "ended": sheet_ended(n.status)})
    }

    fn kind_name(k: RowKind) -> &'static str {
        match k {
            RowKind::Turn => "turn",
            RowKind::Agent => "agent",
            RowKind::Step => "step",
            RowKind::Earlier => "earlier",
            RowKind::Section => "section",
            RowKind::Process => "process",
        }
    }

    /// The tree a case of `trees` describes, and what the user opened.
    fn case_tree(case: &Value) -> (AgentTree, Open) {
        let mut t = AgentTree::default();
        for n in case["nodes"].as_array().unwrap() {
            t.put(serde_json::from_value(n.clone()).unwrap());
        }
        for (call, steps) in case["steps"].as_object().unwrap() {
            for s in steps.as_array().unwrap() {
                t.step(call, serde_json::from_value(s.clone()).unwrap());
            }
        }
        let mut open = Open::default();
        for (key, v) in case["open"].as_object().unwrap() {
            open.set(key.clone(), v.as_bool().unwrap());
        }
        (t, open)
    }

    /// The seam's own check of the contract: every case reads as the types it names.
    #[test]
    fn agents_json_reads() {
        let v = fixture();
        assert!(v["now_ms"].as_u64().is_some());
        for case in v["chip"].as_array().unwrap() {
            counts(&case["counts"]);
        }
        for case in v["status"].as_array().unwrap() {
            counts(&case["counts"]);
        }
        for case in v["nodes"].as_array().unwrap() {
            let n: AgentNode = serde_json::from_value(case["node"].clone()).unwrap();
            assert_eq!(case["words"]["title"], json!(n.title));
        }
        for case in v["trees"].as_array().unwrap() {
            let (t, _) = case_tree(case);
            assert!(!t.is_empty());
        }
        for case in v["sheets"].as_array().unwrap() {
            let n: AgentNode = serde_json::from_value(case["node"].clone()).unwrap();
            assert_eq!(case["words"]["title"], json!(n.title));
        }
    }

    /// `tests/fixtures/ui/agents.json`: the chip, the status line, every row of 4.3's node
    /// table, two trees and the sub-agent sheet's states (ui-spec.md 6.18).
    #[test]
    fn agents_json() {
        let v = fixture();
        let now = v["now_ms"].as_u64().unwrap();
        let mut wrong = Vec::new();
        for case in v["chip"].as_array().unwrap() {
            let got = chip(&counts(&case["counts"]), case["busy"].as_bool().unwrap()).map(|c| {
                json!({"tone": tone_name(c.tone), "label": c.label, "compact": c.compact,
                       "value": c.value})
            });
            let got = got.unwrap_or(Value::Null);
            if got != case["chip"] {
                wrong.push(format!("chip {}: got {got}", case["name"]));
            }
        }
        for case in v["status"].as_array().unwrap() {
            let got = status_words(&counts(&case["counts"]), case["step"].as_str()).map_or(
                Value::Null,
                |(text, detail)| json!({"text": text, "detail": detail}),
            );
            if got != case["words"] {
                wrong.push(format!("status {}: got {got}", case["name"]));
            }
        }
        for case in v["nodes"].as_array().unwrap() {
            let n: AgentNode = serde_json::from_value(case["node"].clone()).unwrap();
            let w = node_words(&n, now);
            let got = json!({"glyph": glyph_name(w.glyph), "title": w.title, "doing": w.doing,
                             "time": w.time, "row_details": w.row_details, "value": w.value});
            if got != case["words"] {
                wrong.push(format!("node {}: got {got}", case["name"]));
            }
        }
        for case in v["trees"].as_array().unwrap() {
            let (t, open) = case_tree(case);
            let got: Vec<Value> = tree(&t, &open, now)
                .into_iter()
                .map(|r| {
                    json!({"key": r.key, "kind": kind_name(r.kind), "depth": r.depth,
                           "glyph": r.glyph.map(glyph_name), "title": r.title, "doing": r.doing,
                           "meta": r.meta, "open": r.open, "last": r.last, "rails": r.rails,
                           "call": r.call, "step": r.step, "name": r.name})
                })
                .collect();
            if Value::Array(got.clone()) != case["rows"] {
                wrong.push(format!("tree {}: got {}", case["name"], Value::Array(got)));
            }
        }
        for case in v["sheets"].as_array().unwrap() {
            let got = sheet_words(case, now);
            if got != case["words"] {
                wrong.push(format!("sheet {}: got {got}", case["name"]));
            }
        }
        assert!(
            wrong.is_empty(),
            "agents.json differs:\n{}",
            wrong.join("\n")
        );
    }

    fn step(id: &str, state: AgentStepState) -> AgentStep {
        AgentStep {
            id: id.into(),
            title: "read src/lexer.rs".into(),
            label: None,
            state,
            detail: None,
            at_ms: 1,
            elapsed_ms: None,
        }
    }

    #[test]
    fn the_tree_puts_nodes_and_steps_by_their_ids() {
        let mut t = AgentTree::default();
        assert!(t.is_empty());
        t.put(AgentNode::queued(
            "toolu_01",
            6,
            "Find where tokens are made",
        ));
        t.put(AgentNode::queued("toolu_02", 6, "Check the lexer tests"));
        t.put(AgentNode {
            status: AgentStatus::Running,
            ..AgentNode::queued("toolu_01", 6, "Find where tokens are made")
        });
        t.put(AgentNode::queued("toolu_09", 4, "Earlier"));
        assert_eq!(t.len(), 3);
        assert_eq!(t.get("toolu_01").unwrap().node.status, AgentStatus::Running);
        assert_eq!(t.of_turn(6).count(), 2);
        let c = t.counts(6);
        assert_eq!((c.working, c.queued), (1, 1));
        assert_eq!(t.last_turn(), Some(6));

        t.step("toolu_01", step("c1", AgentStepState::Running));
        t.step("toolu_01", step("c1", AgentStepState::Done));
        t.step("toolu_01", step("c2", AgentStepState::Running));
        t.step("toolu_77", step("c1", AgentStepState::Running));
        let e = t.get("toolu_01").unwrap();
        assert_eq!(e.steps.len(), 2);
        assert_eq!(e.steps[0].state, AgentStepState::Done);
        assert_eq!(e.trace, Trace::Live);

        assert_eq!(
            t.get("toolu_09").unwrap().trace,
            Trace::Live,
            "queued is live"
        );
        t.loaded("toolu_09", None);
        assert_eq!(t.get("toolu_09").unwrap().trace, Trace::Missing);
        t.loaded(
            "toolu_09",
            Some(AgentTrace {
                steps: vec![step("x", AgentStepState::Done)],
                earlier: 0,
            }),
        );
        assert_eq!(t.get("toolu_09").unwrap().trace, Trace::Loaded);

        t.get_mut("toolu_02").unwrap().cell = Some(14);
        t.get_mut("toolu_01").unwrap().cell = Some(12);
        t.truncate(13);
        assert!(t.get("toolu_02").is_none() && t.get("toolu_01").is_some());

        let mut open = Open::default();
        assert!(open.is_open("turn/6", true));
        open.set("turn/6", false);
        assert_eq!(open.get("turn/6"), Some(false));
    }
}
