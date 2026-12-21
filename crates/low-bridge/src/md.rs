//! `low_view::markdown` blocks to [`crate::wire::Block`]s (package R1): style flags to
//! span bits, code blocks as one text with `\n` line breaks cut into spans of one syntax
//! class each (`low_view::highlight`), table rows as cells.
//!
//! The host parses markdown with `low_view` (the same parser as the terminal interface)
//! and sends the result; the app never parses markdown itself.

use crate::wire::{self, Block, BlockKind, Span, Tok};
use low_view::highlight::{self, Class};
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
                spans: code_spans(lang, &code.join("\n")),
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

/// Code as spans of one syntax class each, plain ones without `c` (protocol 9.4). Unknown
/// languages and blocks past `highlight::MAX_LINES` lines are one plain span. Every block is
/// classed, an open fence included: the app colours a block once it is complete and not in
/// low-memory mode (ui-spec 5.22), and the cache keeps a streaming reply's finished blocks
/// from being lexed again.
fn code_spans(lang: &str, code: &str) -> Vec<Span> {
    let tokens = highlight::cached(lang, code);
    if tokens.is_empty() {
        return vec![Span {
            t: code.to_string(),
            ..Default::default()
        }];
    }
    tokens
        .iter()
        .map(|t| Span {
            t: code[t.start..t.end].to_string(),
            c: tok(t.class),
            ..Default::default()
        })
        .collect()
}

/// The wire's name for a syntax class; plain has none.
fn tok(class: Class) -> Option<Tok> {
    Some(match class {
        Class::Plain => return None,
        Class::Keyword => Tok::Keyword,
        Class::String => Tok::String,
        Class::Number => Tok::Number,
        Class::Type => Tok::Type,
        Class::Func => Tok::Func,
        Class::Comment => Tok::Comment,
        Class::Punct => Tok::Punct,
    })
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
    let reference = s.reference.as_ref();
    Span {
        t: s.text.clone(),
        s: style_bits(s.style) | reference.map_or(0, |_| wire::style::REF),
        // Syntax classes are for code blocks only.
        c: None,
        href: reference.map(md::Ref::href).or_else(|| s.href.clone()),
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
    fn code_is_classed_spans_with_line_breaks_and_rules_have_no_spans() {
        let v = parse("### Code\n\n```rust\nfn a() {}\n\nfn b() {}\n```\n\n> quoted\n\n---\n");
        assert_eq!(
            v,
            json!([
                {"kind": "h", "level": 3, "spans": [{"t": "Code"}]},
                {"kind": "code", "lang": "rust", "spans": [
                    {"t": "fn", "c": "keyword"}, {"t": " "}, {"t": "a", "c": "func"},
                    {"t": "()", "c": "punct"}, {"t": " "}, {"t": "{}", "c": "punct"},
                    {"t": "\n\n"}, {"t": "fn", "c": "keyword"}, {"t": " "}, {"t": "b", "c": "func"},
                    {"t": "()", "c": "punct"}, {"t": " "}, {"t": "{}", "c": "punct"}
                ]},
                {"kind": "quote", "spans": [{"t": "quoted"}]},
                {"kind": "rule", "spans": []}
            ])
        );
        // An unknown language is one plain span.
        assert_eq!(
            parse("```klingon\nfn a() {}\n```"),
            json!([{"kind": "code", "lang": "klingon", "spans": [{"t": "fn a() {}"}]}])
        );
        // An open fence while streaming is still code, without a language when none is given.
        assert_eq!(
            parse("```\nlet x"),
            json!([{"kind": "code", "lang": "", "spans": [{"t": "let x"}]}])
        );
    }

    #[test]
    fn references_in_prose_are_ref_spans_with_a_low_link() {
        assert_eq!(
            parse("In 2025 the north grew to 19 (#1.1)."),
            json!([{"kind": "p", "spans": [
                {"t": "In 2025 the north grew to 19 ("},
                {"t": "#1.1", "s": 32, "href": "low:#1.1"},
                {"t": ")."}
            ]}])
        );
        assert_eq!(
            parse("**See src/lexer.rs:40-52** or `src/a.rs:1`."),
            json!([{"kind": "p", "spans": [
                {"t": "See ", "s": 1},
                {"t": "src/lexer.rs:40-52", "s": 33, "href": "low:file:src/lexer.rs:40-52"},
                {"t": " or "}, {"t": "src/a.rs:1", "s": 4}, {"t": "."}
            ]}])
        );
        // A link keeps its own target.
        assert_eq!(
            parse("[#1.1](https://x.y)"),
            json!([{"kind": "p", "spans": [{"t": "#1.1", "s": 8, "href": "https://x.y"}]}])
        );
    }

    /// A link to a local file reaches the app as the file reference a chip carries, its
    /// path percent-encoded, its words as written.
    #[test]
    fn links_to_files_carry_a_file_reference() {
        assert_eq!(
            parse("Saved [the clip](<out dir/my clip.mp4>) and [notes](notes%231.md#L3)."),
            json!([{"kind": "p", "spans": [
                {"t": "Saved "},
                {"t": "the clip", "s": 8, "href": "low:file:out%20dir/my%20clip.mp4"},
                {"t": " and "},
                {"t": "notes", "s": 8, "href": "low:file:notes%231.md:3"},
                {"t": "."}
            ]}])
        );
        assert_eq!(
            parse("[f](file:///tmp/a%20b.txt) [w](https://x.y/a%20b)"),
            json!([{"kind": "p", "spans": [
                {"t": "f", "s": 8, "href": "low:file:/tmp/a%20b.txt"},
                {"t": " "},
                {"t": "w", "s": 8, "href": "https://x.y/a%20b"}
            ]}])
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

    #[test]
    fn the_shared_highlight_vectors_reach_the_wire() {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("../../../tests/fixtures/ui/highlight.json"))
                .unwrap();
        for case in v["cases"].as_array().unwrap() {
            let lang = case["lang"].as_str().unwrap();
            let code = case["code"].as_str().unwrap();
            let spans = code
                .split('\n')
                .map(|l| md::Span {
                    reference: None,
                    text: l.to_string(),
                    style: md::SpanStyle::default(),
                    href: None,
                })
                .collect();
            let parsed = MdBlock {
                kind: md::BlockKind::Code { lang: lang.into() },
                spans,
                cells: Vec::new(),
            };
            let want: Vec<serde_json::Value> = case["tokens"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| match t[1].as_str().unwrap() {
                    "plain" => json!({"t": t[0]}),
                    class => json!({"t": t[0], "c": class}),
                })
                .collect();
            let got = to_exact_value(&block(&parsed));
            assert_eq!(got["spans"], json!(want), "{lang}: {code:?}");
        }
    }
}
