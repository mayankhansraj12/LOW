//! Cells and their versions to [`crate::wire::CellPatch`]es (package R1): `Put` for new
//! or rebuilt cells, `Append` for thinking text and tool output, `Blocks` from the first
//! changed markdown block, `Meta` for streaming flags and tool summaries. Applying the
//! patches to the old cells must give the new cells (a property test lives here).
//!
//! The host keeps one [`Sent`] record per cell: what the client holds of it, compact
//! (hashes, not copies), so it can send the smallest patch next time. Every patch takes a
//! new version from one counter per attach, so a cell's version changes with each patch.

use crate::wire::{Block, BlockKind, Cell, CellKind, CellPatch, Span, TOOL_TEXT_TAIL};
use low_types::ToolSummary;
use std::hash::{DefaultHasher, Hash, Hasher};

/// The last `max` bytes of `text`, starting at a character boundary.
pub(crate) fn tail(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

pub(crate) fn len32(text: &str) -> u32 {
    u32::try_from(text.len()).unwrap_or(u32::MAX)
}

/// What the client holds of one cell.
#[derive(Clone, Debug)]
pub(crate) struct Sent {
    /// The `low_view` version of the cell when the client was last brought up to date.
    pub av: u64,
    /// The version the client has (the last patch's).
    pub version: u64,
    pub streaming: bool,
    pub elapsed: Option<u64>,
    /// `None` while the client does not hold the cell (older than its window and never
    /// paged in): nothing is sent for it until it is paged in whole.
    held: Option<Held>,
}

#[derive(Clone, Debug)]
struct Held {
    /// Kind, level, title, item, attachments, a search and sources: anything that only a
    /// `Put` can change.
    head: u64,
    text_len: u32,
    /// The host's full text (tool output before the tail is cut).
    text_hash: u64,
    blocks: Vec<u64>,
    summary: Option<ToolSummary>,
    /// A tool cell's line count.
    lines: Option<u32>,
}

impl Held {
    fn of(cell: &Cell, full: &str) -> Self {
        Self {
            head: head_hash(cell),
            text_len: cell.text_len,
            text_hash: hash_str(full),
            blocks: cell.blocks.iter().map(hash_block).collect(),
            summary: cell.summary.clone(),
            lines: cell.lines,
        }
    }
}

impl Sent {
    /// The client got `cell` whole (attach, a page, a put). `full` is the host's text of
    /// the cell: the markdown source for assistant cells, all of the output for tools.
    pub fn held(av: u64, cell: &Cell, full: &str) -> Self {
        Self {
            av,
            version: cell.version,
            streaming: cell.streaming,
            elapsed: cell.elapsed_ms,
            held: Some(Held::of(cell, full)),
        }
    }

    /// A cell the client does not hold.
    pub fn unheld(av: u64, version: u64, streaming: bool, elapsed: Option<u64>) -> Self {
        Self {
            av,
            version,
            streaming,
            elapsed,
            held: None,
        }
    }

    /// Whether the cell may differ from what the client has (cheap: no text is read).
    pub fn stale(&self, av: u64, streaming: bool, elapsed: Option<u64>) -> bool {
        self.av != av || self.streaming != streaming || self.elapsed != elapsed
    }

    /// Append the patches that turn the client's copy into `cell` to `out`, each with a
    /// version from `next`, and set `cell.version` to the last of them (or keep the
    /// client's when nothing visible changed). For a cell the client does not hold, nothing
    /// is sent.
    pub fn sync(
        &mut self,
        av: u64,
        cell: &mut Cell,
        full: &str,
        next: &mut impl FnMut() -> u64,
        out: &mut Vec<CellPatch>,
    ) {
        self.av = av;
        let Some(held) = self.held.as_mut() else {
            cell.version = self.version;
            self.streaming = cell.streaming;
            self.elapsed = cell.elapsed_ms;
            return;
        };
        let start = out.len();
        // A summary, an elapsed time or a line count cannot be taken away by `meta`.
        let cleared = (held.summary.is_some() && cell.summary.is_none())
            || (self.elapsed.is_some() && cell.elapsed_ms.is_none())
            || (held.lines.is_some() && cell.lines.is_none());
        if held.head != head_hash(cell) || cleared {
            return self.put(av, cell, full, next, out);
        }
        let mut streaming_sent = false;
        if cell.kind == CellKind::Assistant {
            let hashes: Vec<u64> = cell.blocks.iter().map(hash_block).collect();
            let same = held
                .blocks
                .iter()
                .zip(&hashes)
                .take_while(|(a, b)| a == b)
                .count();
            if same < held.blocks.len().max(hashes.len()) || held.text_len != cell.text_len {
                cell.version = next();
                out.push(CellPatch::Blocks {
                    index: cell.index,
                    version: cell.version,
                    from: same as u32,
                    blocks: cell.blocks[same..].to_vec(),
                    text_len: cell.text_len,
                    streaming: cell.streaming,
                });
                streaming_sent = true;
                held.blocks = hashes;
                held.text_len = cell.text_len;
                held.text_hash = hash_str(full);
            }
        } else {
            let old = held.text_len as usize;
            let unchanged = cell.text_len == held.text_len && hash_str(full) == held.text_hash;
            if !unchanged {
                let appended = full.len() > old
                    && full.is_char_boundary(old)
                    && hash_str(&full[..old]) == held.text_hash;
                // Tool cells keep only a tail: a long append is cheaper as the cell itself.
                let too_long = cell.kind == CellKind::Tool && full.len() - old > TOOL_TEXT_TAIL;
                if !appended || too_long {
                    out.truncate(start);
                    return self.put(av, cell, full, next, out);
                }
                cell.version = next();
                out.push(CellPatch::Append {
                    index: cell.index,
                    version: cell.version,
                    text: full[old..].to_string(),
                });
                held.text_len = cell.text_len;
                held.text_hash = hash_str(full);
            }
        }
        let summary = (held.summary != cell.summary)
            .then(|| cell.summary.clone())
            .flatten();
        let elapsed = (self.elapsed != cell.elapsed_ms)
            .then_some(cell.elapsed_ms)
            .flatten();
        let lines = (held.lines != cell.lines).then_some(cell.lines).flatten();
        let streaming = !streaming_sent && self.streaming != cell.streaming;
        if streaming || summary.is_some() || elapsed.is_some() || lines.is_some() {
            cell.version = next();
            out.push(CellPatch::Meta {
                index: cell.index,
                version: cell.version,
                streaming: cell.streaming,
                summary,
                elapsed_ms: elapsed,
                lines,
            });
            held.summary = cell.summary.clone();
            held.lines = cell.lines;
        }
        if out.len() == start {
            // Nothing the client sees changed (e.g. output past the host's cap).
            cell.version = self.version;
        }
        self.version = cell.version;
        self.streaming = cell.streaming;
        self.elapsed = cell.elapsed_ms;
    }

    /// Send the cell whole.
    pub fn put(
        &mut self,
        av: u64,
        cell: &mut Cell,
        full: &str,
        next: &mut impl FnMut() -> u64,
        out: &mut Vec<CellPatch>,
    ) {
        cell.version = next();
        *self = Sent::held(av, cell, full);
        out.push(CellPatch::Put { cell: cell.clone() });
    }
}

pub(crate) fn hash_str(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    h.write(s.as_bytes());
    h.finish()
}

fn head_hash(cell: &Cell) -> u64 {
    let mut h = DefaultHasher::new();
    cell.kind.hash(&mut h);
    let level: u8 = match cell.level {
        None => 0,
        Some(low_types::Level::Info) => 1,
        Some(low_types::Level::Warn) => 2,
        Some(low_types::Level::Error) => 3,
    };
    h.write_u8(level);
    cell.title.hash(&mut h);
    // A label (`bash`'s description) comes with the call; one that changes puts the cell.
    cell.label.hash(&mut h);
    // So does the background command a `bash` call started.
    cell.process.hash(&mut h);
    cell.item.hash(&mut h);
    // A search and an answer's sources come whole, with the answer.
    cell.search.hash(&mut h);
    cell.sources.hash(&mut h);
    for a in &cell.attachments {
        a.path.hash(&mut h);
        a.range.hash(&mut h);
        a.lines.hash(&mut h);
    }
    // Files come with the message; a card's thumbnail or state changes put the cell.
    if !cell.files.is_empty() {
        serde_json::to_string(&cell.files)
            .unwrap_or_default()
            .hash(&mut h);
    }
    h.finish()
}

pub(crate) fn hash_block(b: &Block) -> u64 {
    let mut h = DefaultHasher::new();
    match &b.kind {
        BlockKind::Paragraph => h.write_u8(0),
        BlockKind::Heading { level } => {
            h.write_u8(1);
            h.write_u8(*level);
        }
        BlockKind::Code { lang } => {
            h.write_u8(2);
            lang.hash(&mut h);
        }
        BlockKind::Item { depth, marker } => {
            h.write_u8(3);
            h.write_u8(*depth);
            marker.hash(&mut h);
        }
        BlockKind::Quote => h.write_u8(4),
        BlockKind::Rule => h.write_u8(5),
        BlockKind::Row { header, cells } => {
            h.write_u8(6);
            header.hash(&mut h);
            h.write_usize(cells.len());
            for c in cells {
                hash_spans(c, &mut h);
            }
        }
    }
    hash_spans(&b.spans, &mut h);
    h.finish()
}

fn hash_spans(spans: &[Span], h: &mut DefaultHasher) {
    h.write_usize(spans.len());
    for s in spans {
        s.t.hash(h);
        h.write_u8(s.s);
        s.c.hash(h);
        s.href.hash(h);
    }
}

/// The client side of the protocol, for tests: apply one update to a window of cells as
/// `docs/bridge-protocol.md` section 9 says. `total` is the client's count of cells.
#[cfg(test)]
pub(crate) fn apply(cells: &mut Vec<Cell>, total: &mut u32, u: &crate::wire::SessionUpdate) {
    if let Some(n) = u.truncate {
        cells.retain(|c| c.index < n);
        *total = (*total).min(n);
    }
    for p in &u.cells {
        match p {
            CellPatch::Put { cell } => {
                if cell.index == *total {
                    cells.push(cell.clone());
                    *total += 1;
                } else if let Some(c) = cells.iter_mut().find(|c| c.index == cell.index) {
                    *c = cell.clone();
                }
            }
            CellPatch::Append {
                index,
                version,
                text,
            } => {
                if let Some(c) = cells.iter_mut().find(|c| c.index == *index) {
                    c.text.push_str(text);
                    c.text_len += len32(text);
                    if c.kind == CellKind::Tool {
                        c.text = tail(&c.text, TOOL_TEXT_TAIL).to_string();
                    }
                    c.version = *version;
                }
            }
            CellPatch::Blocks {
                index,
                version,
                from,
                blocks,
                text_len,
                streaming,
            } => {
                if let Some(c) = cells.iter_mut().find(|c| c.index == *index) {
                    c.blocks.truncate(*from as usize);
                    c.blocks.extend(blocks.iter().cloned());
                    c.text_len = *text_len;
                    c.streaming = *streaming;
                    c.version = *version;
                }
            }
            CellPatch::Meta {
                index,
                version,
                streaming,
                summary,
                elapsed_ms,
                lines,
            } => {
                if let Some(c) = cells.iter_mut().find(|c| c.index == *index) {
                    c.streaming = *streaming;
                    if summary.is_some() {
                        c.summary = summary.clone();
                    }
                    if elapsed_ms.is_some() {
                        c.elapsed_ms = *elapsed_ms;
                    }
                    if lines.is_some() {
                        c.lines = *lines;
                    }
                    c.version = *version;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(index: u32, kind: CellKind, text: &str) -> Cell {
        Cell {
            outside_sandbox: false,
            search: None,
            sources: Box::default(),
            files: Box::default(),
            handle: None,
            images: 0,
            steered: false,
            index,
            version: 0,
            kind,
            level: None,
            title: String::new(),
            text: text.to_string(),
            text_len: len32(text),
            blocks: Vec::new(),
            streaming: true,
            item: None,
            summary: None,
            elapsed_ms: None,
            attachments: Vec::new(),
            lines: None,
            label: None,
            process: None,
            call: None,
        }
    }

    #[test]
    fn tails_end_at_character_boundaries() {
        assert_eq!(tail("abc", 2), "bc");
        assert_eq!(tail("abc", 5), "abc");
        // `é` is two bytes: a cut inside it moves forward to the next character.
        assert_eq!(tail("éé", 3), "é");
        assert_eq!(tail("aé", 1), "");
    }

    #[test]
    fn growing_text_is_appended_and_a_finished_tool_gets_meta() {
        let mut v = 0;
        let mut next = || {
            v += 1;
            v
        };
        let mut c = cell(0, CellKind::Tool, "");
        let mut out = Vec::new();
        let mut sent = Sent::unheld(1, 0, true, None);
        sent.put(1, &mut c, "", &mut next, &mut out);
        let mut client = vec![c.clone()];
        let mut total = 1;

        let mut c = cell(0, CellKind::Tool, "line 1\n");
        c.streaming = false;
        c.summary = Some(ToolSummary {
            ok: true,
            title: "bash ls".into(),
            ..Default::default()
        });
        let mut out = Vec::new();
        sent.sync(2, &mut c, "line 1\n", &mut next, &mut out);
        assert!(
            matches!(&out[0], CellPatch::Append { text, version: 2, .. } if text == "line 1\n")
        );
        assert!(matches!(
            &out[1],
            CellPatch::Meta {
                version: 3,
                streaming: false,
                summary: Some(_),
                ..
            }
        ));
        let u = crate::wire::SessionUpdate {
            processes: None,
            agent_steps: None,
            agents: None,
            id: low_types::SessionId("s".into()),
            seq: 1,
            truncate: None,
            cells: out,
            status: None,
            pending: None,
            todos: None,
            changes: None,
            pins: None,
            queued: None,
            rewind_preview: None,
        };
        apply(&mut client, &mut total, &u);
        assert_eq!(client, vec![c.clone()]);

        // A version bump with nothing visible: no patch, the version stays.
        let mut same = c.clone();
        let mut out = Vec::new();
        sent.sync(3, &mut same, "line 1\n", &mut next, &mut out);
        assert!(out.is_empty());
        assert_eq!(same.version, 3);
    }

    #[test]
    fn replaced_text_and_long_tool_output_are_put() {
        let mut v = 0;
        let mut next = || {
            v += 1;
            v
        };
        let mut c = cell(0, CellKind::Thinking, "abc");
        let mut out = Vec::new();
        let mut sent = Sent::unheld(1, 0, true, None);
        sent.put(1, &mut c, "abc", &mut next, &mut out);
        let mut c = cell(0, CellKind::Thinking, "xbcd");
        let mut out = Vec::new();
        sent.sync(2, &mut c, "xbcd", &mut next, &mut out);
        assert!(matches!(&out[..], [CellPatch::Put { .. }]));

        let mut t = cell(1, CellKind::Tool, "");
        let mut sent = Sent::unheld(1, 0, true, None);
        sent.put(1, &mut t, "", &mut next, &mut Vec::new());
        let long = "x".repeat(TOOL_TEXT_TAIL + 1);
        let mut t = cell(1, CellKind::Tool, tail(&long, TOOL_TEXT_TAIL));
        t.text_len = len32(&long);
        let mut out = Vec::new();
        sent.sync(2, &mut t, &long, &mut next, &mut out);
        assert!(matches!(&out[..], [CellPatch::Put { cell }] if cell.text.len() == TOOL_TEXT_TAIL));
    }

    #[test]
    fn markdown_patches_start_at_the_first_changed_block() {
        let para = |t: &str| Block {
            kind: BlockKind::Paragraph,
            spans: vec![Span {
                t: t.into(),
                ..Default::default()
            }],
        };
        let mut v = 0;
        let mut next = || {
            v += 1;
            v
        };
        let mut c = cell(0, CellKind::Assistant, "");
        c.blocks = vec![para("one"), para("tw")];
        c.text_len = 8;
        let mut sent = Sent::unheld(1, 0, true, None);
        sent.put(1, &mut c, "one\n\ntw", &mut next, &mut Vec::new());
        let mut c2 = c.clone();
        c2.blocks = vec![para("one"), para("two"), para("three")];
        c2.text_len = 16;
        c2.streaming = false;
        let mut out = Vec::new();
        sent.sync(2, &mut c2, "one\n\ntwo\n\nthree", &mut next, &mut out);
        match &out[..] {
            [
                CellPatch::Blocks {
                    from: 1,
                    blocks,
                    streaming: false,
                    ..
                },
            ] => assert_eq!(blocks.len(), 2),
            other => panic!("{other:?}"),
        }
    }
}

/// The property: whatever the engine sends, the client's cells after applying every update
/// equal the host's cells, field for field (versions included). Random event sequences
/// drive a real [`crate::session_view::SessionView`], with a window and paging.
#[cfg(test)]
mod property {
    use super::*;
    use crate::session_view::SessionView;
    use crate::wire::SessionUpdate;
    use fastrand::Rng;
    use low_types::{
        ApprovalRequest, AskRequest, BlockKind as StreamBlock, ContentBlock, ContextMeter,
        EpochReason, Event, FileChangeSummary, ItemId, Level, Message, ModelRef, Origin,
        PermissionMode, PreviewKind, ProviderKind, ReadProgressInfo, RequestId, ResultPart, Role,
        SessionId, SessionInfo, SessionStats, Snapshot, StopReason, Todo, TodoStatus, TokenCount,
        ToolCall, ToolKind, TranscriptItem, TurnStats,
    };

    const FRAGMENTS: &[&str] = &[
        "Hello ",
        "**bold** ",
        "_it_ ",
        "`code` ",
        "\n\n",
        "\n",
        "# Title\n",
        "- item\n",
        "  - nested\n",
        "1. one\n",
        "```rust\n",
        "```\n",
        "fn main() {}\n",
        "| a | b |\n|---|---|\n| 1 | **2** |\n",
        "> quote\n",
        "---\n",
        "é",
        "漢字",
        "🙂 ",
        "[link](https://example.com) ",
        "~~gone~~ ",
        "- [ ] task\n",
    ];

    fn text(rng: &mut Rng) -> String {
        (0..rng.usize(1..4))
            .map(|_| FRAGMENTS[rng.usize(..FRAGMENTS.len())])
            .collect()
    }

    fn output(rng: &mut Rng) -> String {
        let unit = ["line\n", "é漢\n", "ok "][rng.usize(..3)];
        let n = if rng.u8(..10) == 0 {
            rng.usize(800..2500)
        } else {
            rng.usize(1..30)
        };
        unit.repeat(n)
    }

    fn item(id: u64, origin: Origin, message: Message) -> TranscriptItem {
        TranscriptItem {
            id: ItemId(id),
            epoch: 0,
            turn: 1,
            origin,
            message,
            tokens: TokenCount::default(),
            shown: Default::default(),
        }
    }

    fn assistant(blocks: Vec<ContentBlock>) -> Message {
        Message::new(Role::Assistant, blocks)
    }

    /// A saved session to start from: a few turns with reasoning and a tool call.
    fn snapshot(rng: &mut Rng) -> Snapshot {
        let mut items = Vec::new();
        for t in 0..rng.u64(0..5) {
            let id = t * 10;
            items.push(item(id + 1, Origin::User, Message::user_text(text(rng))));
            let call = format!("old{t}");
            items.push(item(
                id + 2,
                Origin::Assistant,
                assistant(vec![
                    ContentBlock::Thinking {
                        text: text(rng),
                        signature: None,
                        origin: ProviderKind::Mock,
                    },
                    ContentBlock::Text { text: text(rng) },
                    ContentBlock::ToolUse {
                        id: call.clone(),
                        name: "bash".into(),
                        input: serde_json::json!({"command": "ls"}),
                        raw: None,
                    },
                ]),
            ));
            items.push(item(
                id + 3,
                Origin::ToolResults,
                Message::new(
                    Role::User,
                    vec![ContentBlock::ToolResult {
                        tool_use_id: call,
                        content: vec![ResultPart::text(output(rng))],
                        is_error: rng.bool(),
                    }],
                ),
            ));
        }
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
            model: ModelRef::new("mock", "m"),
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

    struct Gen {
        rng: Rng,
        next_item: u64,
        users: Vec<ItemId>,
        calls: Vec<String>,
        requests: Vec<RequestId>,
        next_request: u64,
    }

    impl Gen {
        fn call(&mut self) -> String {
            let i = self.rng.usize(..self.calls.len().max(1));
            self.calls.get(i).cloned().unwrap_or_else(|| "none".into())
        }

        fn event(&mut self) -> Event {
            match self.rng.u8(..30) {
                0..=1 => {
                    self.next_item += 1;
                    let id = ItemId(self.next_item);
                    self.users.push(id);
                    Event::ItemCommitted(item(
                        id.0,
                        Origin::User,
                        Message::user_text(text(&mut self.rng)),
                    ))
                }
                2 => Event::TurnStarted { turn: 1 },
                3 => Event::ReadProgress(ReadProgressInfo {
                    processed: self.rng.u32(..100),
                    total: 100,
                    cached: 0,
                    tok_per_s: 10.0,
                }),
                4 => Event::BlockStart {
                    index: 0,
                    kind: StreamBlock::Thinking,
                    note: false,
                },
                5 => Event::BlockStart {
                    index: 1,
                    kind: StreamBlock::Text,
                    note: false,
                },
                6..=8 => Event::TextDelta {
                    index: 1,
                    text: text(&mut self.rng),
                },
                9..=10 => Event::ThinkingDelta {
                    index: 0,
                    text: text(&mut self.rng),
                },
                11 => {
                    self.next_item += 1;
                    let mut blocks = if self.rng.bool() {
                        vec![ContentBlock::Text {
                            text: text(&mut self.rng),
                        }]
                    } else {
                        Vec::new()
                    };
                    // Sometimes a web search before the text, and pages it cited.
                    let searched = self.rng.u8(..3) == 0;
                    if searched {
                        let id = format!("srvtoolu_{}", self.next_item);
                        let call = serde_json::json!({"type": "server_tool_use", "id": id,
                            "name": "web_search", "input": {"query": text(&mut self.rng)}});
                        let result = serde_json::json!({"type": "web_search_tool_result",
                            "tool_use_id": id, "content": [{"type": "web_search_result",
                            "url": "https://example.com/a", "title": text(&mut self.rng)}]});
                        for (at, raw) in [call, result].into_iter().enumerate() {
                            blocks.insert(
                                at,
                                ContentBlock::Opaque {
                                    origin: low_types::ProviderKind::Anthropic,
                                    raw: raw.to_string(),
                                },
                            );
                        }
                    }
                    let mut it = item(self.next_item, Origin::Assistant, assistant(blocks));
                    if searched {
                        it.shown.sources =
                            vec![low_types::WebSource::new("https://example.com/a", "A")];
                    }
                    Event::ItemCommitted(it)
                }
                12 => {
                    let c = format!("c{}", self.calls.len());
                    self.calls.push(c.clone());
                    let name = ["read", "bash", "ask"][self.rng.usize(..3)];
                    Event::ToolStarted {
                        call: c,
                        name: name.into(),
                        title: format!("{name} {}", self.rng.u8(..9)),
                        label: self.rng.bool().then(|| "Run the parser tests".into()),
                    }
                }
                13..=15 => Event::ToolOutput {
                    call: self.call(),
                    chunk: output(&mut self.rng),
                },
                16 => Event::ToolFinished {
                    call: self.call(),
                    summary: low_types::ToolSummary {
                        ok: self.rng.bool(),
                        title: "t".into(),
                        detail: self.rng.bool().then(|| "detail".into()),
                        tokens: self.rng.u32(..100),
                        elapsed_ms: self.rng.u64(..100),
                        spilled: None,
                        allowed_by_mode: self.rng.bool(),
                        by_user: self.rng.bool(),
                    },
                },
                17 => {
                    self.next_item += 1;
                    Event::ItemCommitted(item(
                        self.next_item,
                        Origin::ToolResults,
                        Message::new(
                            Role::User,
                            vec![ContentBlock::ToolResult {
                                tool_use_id: self.call(),
                                content: vec![ResultPart::text(output(&mut self.rng))],
                                is_error: self.rng.bool(),
                            }],
                        ),
                    ))
                }
                18 => {
                    self.next_request += 1;
                    let id = RequestId(self.next_request);
                    self.requests.push(id);
                    Event::ApprovalRequested(ApprovalRequest {
                        id,
                        call: ToolCall {
                            id: self.call(),
                            name: "edit".into(),
                            input: serde_json::json!({}),
                        },
                        kind: ToolKind::Edit,
                        title: "edit a.rs".into(),
                        label: None,
                        preview: Some("--- a.rs\n+++ a.rs\n@@ -1,2 +1,2 @@\n a\n-b\n+c\n".into()),
                        preview_kind: PreviewKind::Diff,
                        risk: Vec::new(),
                        suggested_rule: None,
                        scopes: Vec::new(),
                        rules: Vec::new(),
                        why: None,
                        agent: None,
                    })
                }
                19 => {
                    self.next_request += 1;
                    let id = RequestId(self.next_request);
                    self.requests.push(id);
                    Event::AskRequested(AskRequest {
                        id,
                        question: "which?".into(),
                        options: vec!["a".into(), "b".into()],
                    })
                }
                20 => Event::Todos {
                    todos: vec![Todo {
                        id: 1,
                        text: text(&mut self.rng),
                        status: TodoStatus::InProgress,
                    }],
                },
                21 => Event::ModeChanged {
                    mode: PermissionMode::Plan,
                },
                22 => Event::Notice {
                    level: [Level::Info, Level::Warn, Level::Error][self.rng.usize(..3)],
                    text: text(&mut self.rng),
                },
                23 => Event::Report {
                    title: "Stats".into(),
                    body: text(&mut self.rng),
                },
                24 => Event::EpochStarted {
                    epoch: 2,
                    reason: EpochReason::Compaction,
                },
                25 => match self.users.len() {
                    0 => Event::Rewound { to: ItemId(999) },
                    n => {
                        let i = self.rng.usize(..n);
                        let to = self.users[i];
                        self.users.truncate(i);
                        Event::Rewound { to }
                    }
                },
                26 => Event::FileChanged {
                    path: format!("f{}.rs", self.rng.u8(..3)),
                    call: self.call(),
                    created: self.rng.bool(),
                    added: self.rng.u32(..9),
                    removed: self.rng.u32(..9),
                    hunks: None,
                    deleted: false,
                    binary: false,
                },
                27 => Event::Changes {
                    files: vec![FileChangeSummary {
                        path: "g.rs".into(),
                        ..Default::default()
                    }],
                },
                28 => Event::Context(ContextMeter {
                    used: self.rng.u32(..1000),
                    ..Default::default()
                }),
                _ => Event::TurnFinished {
                    reason: StopReason::EndTurn,
                    stats: TurnStats::default(),
                },
            }
        }
    }

    /// The client: the cells it holds (a contiguous run ending at the newest) and the
    /// total count.
    struct Client {
        cells: Vec<Cell>,
        total: u32,
        seq: u64,
    }

    impl Client {
        fn apply(&mut self, u: &SessionUpdate, seen: &mut Seen) {
            seen.count(u);
            assert_eq!(u.seq, self.seq + 1, "updates are numbered one by one");
            self.seq = u.seq;
            apply(&mut self.cells, &mut self.total, u);
        }

        fn check(&self, host: &[Cell], step: usize, seed: u64) {
            assert_eq!(
                self.total as usize,
                host.len(),
                "seed {seed} step {step}: count"
            );
            for c in &self.cells {
                let h = &host[c.index as usize];
                assert_eq!(c, h, "seed {seed} step {step}: cell {}", c.index);
            }
            if let Some(first) = self.cells.first() {
                let held = host.len() - first.index as usize;
                assert_eq!(
                    self.cells.len(),
                    held,
                    "seed {seed} step {step}: contiguous"
                );
            }
        }
    }

    /// How often each kind of change happened, to show the test reaches them all.
    #[derive(Default)]
    struct Seen {
        put: usize,
        append: usize,
        blocks: usize,
        meta: usize,
        truncate: usize,
        pages: usize,
    }

    impl Seen {
        fn count(&mut self, u: &SessionUpdate) {
            self.truncate += usize::from(u.truncate.is_some());
            for p in &u.cells {
                match p {
                    CellPatch::Put { .. } => self.put += 1,
                    CellPatch::Append { .. } => self.append += 1,
                    CellPatch::Blocks { .. } => self.blocks += 1,
                    CellPatch::Meta { .. } => self.meta += 1,
                }
            }
        }
    }

    fn run(seed: u64, seen: &mut Seen) {
        let mut rng = Rng::with_seed(seed);
        let snap = snapshot(&mut rng);
        let window = rng.u32(0..8);
        let (mut view, state) = SessionView::new(&snap, window);
        let mut client = Client {
            cells: state.cells.clone(),
            total: state.total_cells,
            seq: state.seq,
        };
        client.check(&view.wire_cells(), 0, seed);
        let mut g = Gen {
            next_item: 1000,
            users: snap
                .items
                .iter()
                .filter(|i| i.origin == Origin::User)
                .map(|i| i.id)
                .collect(),
            calls: Vec::new(),
            requests: Vec::new(),
            next_request: 0,
            rng,
        };
        for step in 1..=250 {
            let e = g.event();
            view.apply(&e);
            if g.rng.u8(..12) == 0 && !g.requests.is_empty() {
                let r = g.requests.swap_remove(g.rng.usize(..g.requests.len()));
                view.answered(r, g.rng.bool().then(|| g.rng.bool()));
            }
            if g.rng.u8(..3) == 0 {
                if let Some(u) = view.update() {
                    client.apply(&u, seen);
                }
                client.check(&view.wire_cells(), step, seed);
            }
            if g.rng.u8(..15) == 0 {
                // "Show earlier": page in cells before the first one held, sometimes
                // while changes (a rewind, say) are still waiting to be sent.
                if g.rng.bool()
                    && let Some(u) = view.update()
                {
                    client.apply(&u, seen);
                }
                if let Some(before) = client.cells.first().map(|c| c.index).filter(|i| *i > 0) {
                    let page = view.cells(before, g.rng.u32(1..6));
                    seen.pages += usize::from(!page.is_empty());
                    assert!(page.windows(2).all(|w| w[0].index + 1 == w[1].index));
                    let mut cells = page;
                    cells.append(&mut client.cells);
                    client.cells = cells;
                    if let Some(u) = view.update() {
                        client.apply(&u, seen);
                    }
                    client.check(&view.wire_cells(), step, seed);
                }
            }
        }
        if let Some(u) = view.update() {
            client.apply(&u, seen);
        }
        client.check(&view.wire_cells(), usize::MAX, seed);
        assert!(view.update().is_none(), "nothing left to send");
    }

    #[test]
    fn applying_the_patches_gives_the_hosts_cells() {
        let mut seen = Seen::default();
        for seed in 0..400 {
            run(seed, &mut seen);
        }
        for (what, n) in [
            ("put", seen.put),
            ("append", seen.append),
            ("blocks", seen.blocks),
            ("meta", seen.meta),
            ("truncate", seen.truncate),
            ("page", seen.pages),
        ] {
            assert!(n > 50, "only {n} of {what}");
        }
    }
}
