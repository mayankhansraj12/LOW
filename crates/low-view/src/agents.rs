//! The sub-agents of a session (the plan for parallel sub-agents, 3 and 4): the tree the
//! engine's [`low_types::Event::Agent`] and [`low_types::Event::AgentStep`] build, and the
//! words every interface draws from it: the header's chip ([`chip`]), the status line
//! ([`status_words`]), a sub-agent's row ([`node_words`]), the Agents tab's rows
//! ([`tree`]) and its detail ([`detail`]).
//!
//! `tests/fixtures/ui/agents.json` is the contract between this module and the Mac's port
//! (`AgentsWordsTests.swift`).
//!
//! A row's key says what it is: `turn/6` a turn, `agent/<call>` a sub-agent (the parent's
//! `task` call), `step/<call>/<step id>` one of its steps, `earlier/<call>` the row that
//! shows its earlier steps. [`Open`] and the frontends' selection keep these keys.
//!
//! Seam (PA-S): the tree keeps its nodes and steps; the words are PA-VIEW's and give
//! nothing until that lane lands.

use crate::state::AppState;
use low_types::{AgentCounts, AgentNode, AgentStatus, AgentStep, AgentTrace, RequestId};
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

/// The chip for the running turn's sub-agents; `None` when no turn runs or it has none.
///
/// Seam: `None` until PA-VIEW.
pub fn chip(counts: &AgentCounts, busy: bool) -> Option<Chip> {
    let _ = (counts, busy);
    None
}

/// The status line's words while the turn's sub-agents are live (4.5): the text in
/// `text` and what follows it in `text_muted`, without the separator before it or the
/// time after it ("3 sub-agents working", "1 waiting for you"). `step` is the newest
/// step of the one working, when one is. `None` when none works, retries or waits.
///
/// Seam: `None` until PA-VIEW.
pub fn status_words(counts: &AgentCounts, step: Option<&str>) -> Option<(String, String)> {
    let _ = (counts, step);
    None
}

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

/// A sub-agent's words at `now_ms` (Unix ms).
///
/// Seam: its title and glyph only, until PA-VIEW.
pub fn node_words(node: &AgentNode, now_ms: u64) -> NodeWords {
    let _ = now_ms;
    let glyph = match node.status {
        AgentStatus::Queued => Glyph::Queued,
        AgentStatus::Running => Glyph::Running,
        AgentStatus::Waiting => Glyph::Waiting,
        AgentStatus::Done => Glyph::Done,
        AgentStatus::Failed => Glyph::Failed,
        AgentStatus::Stopped => Glyph::Stopped,
    };
    NodeWords {
        glyph,
        title: node.title.clone(),
        doing: String::new(),
        time: String::new(),
        row_details: String::new(),
        value: String::new(),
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
///
/// Seam: no rows until PA-VIEW.
pub fn tree(tree: &AgentTree, open: &Open, now_ms: u64) -> Vec<TreeRow> {
    let _ = (tree, open, now_ms);
    Vec::new()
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

/// The detail of the row `key` at `now_ms`; `None` when there is no such row.
///
/// Seam: `None` until PA-VIEW.
pub fn detail(state: &AppState, key: &str, now_ms: u64) -> Option<Detail> {
    let _ = (state, key, now_ms);
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::AgentStepState;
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

    fn kind_name(k: RowKind) -> &'static str {
        match k {
            RowKind::Turn => "turn",
            RowKind::Agent => "agent",
            RowKind::Step => "step",
            RowKind::Earlier => "earlier",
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
    }

    /// `tests/fixtures/ui/agents.json`: the chip, the status line, every row of 4.3's node
    /// table and two trees. PA-VIEW makes it pass and drops the `ignore`.
    #[test]
    #[ignore = "PA-VIEW"]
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
