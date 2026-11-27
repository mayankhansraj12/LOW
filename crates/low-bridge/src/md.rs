//! `low_view::markdown` blocks to [`crate::wire::Block`]s (package R1): style flags to
//! span bits, code blocks as one text with `\n` line breaks, table rows as cells.
//!
//! The host parses markdown with `low_view` (the same parser as the terminal interface)
//! and sends the result; the app never parses markdown itself.

#![cfg_attr(not(test), allow(dead_code))]

use crate::wire::{self, Block, BlockKind, Span};
use low_view::markdown::{self as md, MdBlock};

/// The wire form of parsed markdown.
pub(crate) fn blocks(parsed: &[MdBlock]) -> Vec<Block> {
    parsed.iter().map(block).collect()
}

pub(crate) fn block(b: &MdBlock) -> Block {
    match &b.kind {
        md::BlockKind::Paragraph => inline(BlockKind::Paragraph, &b.spans),
        md::BlockKind::Heading(level) => inline(BlockKind::Heading { level: *level }, &b.spans),
        md::BlockKind::Quote => inline(BlockKind::Quote, &b.spans),
        md::BlockKind::Item { depth, marker } => inline(
            BlockKind::Item {
                depth: *depth,
                marker: marker.clone(),
            },
            &b.spans,
        ),
        md::BlockKind::Code { lang } => {
            // `low_view` keeps one span per line; the wire carries the code as one text.
            let code: Vec<&str> = b.spans.iter().map(|s| s.text.as_str()).collect();
            Block {
                kind: BlockKind::Code { lang: lang.clone() },
                spans: vec![Span {
                    t: code.join("\n"),
                    ..Default::default()
                }],
            }
        }
        md::BlockKind::Rule => Block {
            kind: BlockKind::Rule,
            spans: Vec::new(),
        },
        // `spans` joins the cells for one-line renderers; the wire keeps them apart.
        md::BlockKind::TableRow { header, .. } => Block {
            kind: BlockKind::Row {
                header: *header,
                cells: b
                    .cells
                    .iter()
                    .map(|cell| cell.iter().map(span).collect())
                    .collect(),
            },
            spans: Vec::new(),
        },
    }
}

fn inline(kind: BlockKind, spans: &[md::Span]) -> Block {
    Block {
        kind,
        spans: spans.iter().map(span).collect(),
    }
}

/// Style flags to [`wire::style`] bits.
pub(crate) fn style_bits(s: md::SpanStyle) -> u8 {
    let mut bits = 0;
    if s.bold {
        bits |= wire::style::BOLD;
    }
    if s.italic {
        bits |= wire::style::ITALIC;
    }
    if s.code {
        bits |= wire::style::CODE;
    }
    if s.link {
        bits |= wire::style::LINK;
    }
    if s.strike {
        bits |= wire::style::STRIKE;
    }
    bits
}

fn span(s: &md::Span) -> Span {
    Span {
        t: s.text.clone(),
        s: style_bits(s.style),
        // Syntax classes come with highlighting, which the host does not do yet.
        c: None,
        href: s.href.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::to_exact_value;
    use serde_json::json;

    fn parse(text: &str) -> serde_json::Value {
        to_exact_value(&blocks(&md::parse(text)))
    }

    #[test]
    fn paragraphs_lists_and_styles_become_spans_with_bits() {
        let v = parse(
            "`parsekit` is a **small** _parser_ ~~lib~~ [docs](https://x.y).\n\n- one\n  - two\n1. first\n",
        );
        assert_eq!(
            v,
            json!([
                {"kind": "p", "spans": [
                    {"t": "parsekit", "s": 4}, {"t": " is a "}, {"t": "small", "s": 1},
                    {"t": " "}, {"t": "parser", "s": 2}, {"t": " "}, {"t": "lib", "s": 16},
                    {"t": " "}, {"t": "docs", "s": 8, "href": "https://x.y"}, {"t": "."}
                ]},
                {"kind": "item", "depth": 0, "marker": "•", "spans": [{"t": "one"}]},
                {"kind": "item", "depth": 1, "marker": "•", "spans": [{"t": "two"}]},
                {"kind": "item", "depth": 0, "marker": "1.", "spans": [{"t": "first"}]}
            ])
        );
    }

    #[test]
    fn code_is_one_span_with_line_breaks_and_rules_have_no_spans() {
        let v = parse("### Code\n\n```rust\nfn a() {}\n\nfn b() {}\n```\n\n> quoted\n\n---\n");
        assert_eq!(
            v,
            json!([
                {"kind": "h", "level": 3, "spans": [{"t": "Code"}]},
                {"kind": "code", "lang": "rust", "spans": [{"t": "fn a() {}\n\nfn b() {}"}]},
                {"kind": "quote", "spans": [{"t": "quoted"}]},
                {"kind": "rule", "spans": []}
            ])
        );
        // An open fence while streaming is still code, without a language when none is given.
        assert_eq!(
            parse("```\nlet x"),
            json!([{"kind": "code", "lang": "", "spans": [{"t": "let x"}]}])
        );
    }

    #[test]
    fn table_rows_carry_their_cells() {
        let v = parse("| input | time |\n|---|---|\n| 1 MB | **2.30 ms** |\n|  | x |\n");
        assert_eq!(
            v,
            json!([
                {"kind": "row", "header": true, "cells": [[{"t": "input"}], [{"t": "time"}]], "spans": []},
                {"kind": "row", "header": false, "cells": [[{"t": "1 MB"}], [{"t": "2.30 ms", "s": 1}]], "spans": []},
                {"kind": "row", "header": false, "cells": [[], [{"t": "x"}]], "spans": []}
            ])
        );
    }
}
