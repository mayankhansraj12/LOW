//! Cells and their versions to [`crate::wire::CellPatch`]es (package R1): `Put` for new
//! or rebuilt cells, `Append` for thinking text and tool output, `Blocks` from the first
//! changed markdown block, `Meta` for streaming flags and tool summaries. Applying the
//! patches to the old cells must give the new cells (a property test lives here).
//!
//! The host keeps one [`Sent`] record per cell: what the client holds of it, compact
//! (hashes, not copies), so it can send the smallest patch next time. Every patch takes a
//! new version from one counter per attach, so a cell's version changes with each patch.

#![allow(dead_code)]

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
    /// Kind, level, title and item: anything that only a `Put` can change.
    head: u64,
    text_len: u32,
    /// The host's full text (tool output before the tail is cut).
    text_hash: u64,
    blocks: Vec<u64>,
    summary: Option<ToolSummary>,
}

impl Held {
    fn of(cell: &Cell, full: &str) -> Self {
        Self {
            head: head_hash(cell),
            text_len: cell.text_len,
            text_hash: hash_str(full),
            blocks: cell.blocks.iter().map(hash_block).collect(),
            summary: cell.summary.clone(),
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
        // A summary or an elapsed time cannot be taken away by `meta`.
        let cleared = (held.summary.is_some() && cell.summary.is_none())
            || (self.elapsed.is_some() && cell.elapsed_ms.is_none());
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
        let streaming = !streaming_sent && self.streaming != cell.streaming;
        if streaming || summary.is_some() || elapsed.is_some() {
            cell.version = next();
            out.push(CellPatch::Meta {
                index: cell.index,
                version: cell.version,
                streaming: cell.streaming,
                summary,
                elapsed_ms: elapsed,
            });
            held.summary = cell.summary.clone();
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
    cell.item.hash(&mut h);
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
            } => {
                if let Some(c) = cells.iter_mut().find(|c| c.index == *index) {
                    c.streaming = *streaming;
                    if summary.is_some() {
                        c.summary = summary.clone();
                    }
                    if elapsed_ms.is_some() {
                        c.elapsed_ms = *elapsed_ms;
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
            id: low_types::SessionId("s".into()),
            seq: 1,
            truncate: None,
            cells: out,
            status: None,
            pending: None,
            todos: None,
            changes: None,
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
