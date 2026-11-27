//! Markdown -> frontend-agnostic styled blocks (rendered by both the TUI and the GUI).

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpanStyle {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: bool,
    pub strike: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub style: SpanStyle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    Heading(u8),
    /// Fenced or indented code; `spans` holds one span per line.
    Code {
        lang: String,
    },
    Item {
        depth: u8,
        marker: String,
    },
    Quote,
    Rule,
    TableRow {
        header: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MdBlock {
    pub kind: BlockKind,
    pub spans: Vec<Span>,
}

#[derive(Default)]
struct Builder {
    blocks: Vec<MdBlock>,
    cur: Option<MdBlock>,
    style: SpanStyle,
    lists: Vec<Option<u64>>,
    quote: u32,
    code_lang: Option<String>,
    code_buf: String,
    table_header: bool,
    cell_count: usize,
}

impl Builder {
    fn start(&mut self, kind: BlockKind) {
        self.flush();
        self.cur = Some(MdBlock {
            kind,
            spans: Vec::new(),
        });
    }

    fn flush(&mut self) {
        if let Some(b) = self.cur.take()
            && (!b.spans.is_empty() || matches!(b.kind, BlockKind::Rule))
        {
            self.blocks.push(b);
        }
    }

    fn text(&mut self, t: &str) {
        if self.cur.is_none() {
            let kind = if self.quote > 0 {
                BlockKind::Quote
            } else {
                BlockKind::Paragraph
            };
            self.cur = Some(MdBlock {
                kind,
                spans: Vec::new(),
            });
        }
        let style = self.style;
        let b = self.cur.as_mut().unwrap();
        match b.spans.last_mut() {
            Some(last) if last.style == style => last.text.push_str(t),
            _ => b.spans.push(Span {
                text: t.to_string(),
                style,
            }),
        }
    }
}

pub fn parse(md: &str) -> Vec<MdBlock> {
    let mut b = Builder::default();
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for ev in Parser::new_ext(md, opts) {
        match ev {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {
                    // Paragraphs inside list items continue the item.
                    let in_item = matches!(
                        b.cur.as_ref().map(|c| &c.kind),
                        Some(BlockKind::Item { .. })
                    );
                    if !in_item {
                        b.start(if b.quote > 0 {
                            BlockKind::Quote
                        } else {
                            BlockKind::Paragraph
                        });
                    }
                }
                Tag::Heading { level, .. } => {
                    let n = match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    };
                    b.start(BlockKind::Heading(n));
                }
                Tag::BlockQuote(_) => {
                    b.flush();
                    b.quote += 1;
                }
                Tag::CodeBlock(kind) => {
                    b.flush();
                    b.code_lang = Some(match kind {
                        CodeBlockKind::Fenced(l) => {
                            l.split_whitespace().next().unwrap_or("").to_string()
                        }
                        CodeBlockKind::Indented => String::new(),
                    });
                    b.code_buf.clear();
                }
                Tag::List(start) => {
                    b.flush();
                    b.lists.push(start);
                }
                Tag::Item => {
                    let depth = b.lists.len().saturating_sub(1) as u8;
                    let marker = match b.lists.last_mut() {
                        Some(Some(n)) => {
                            let m = format!("{n}.");
                            *n += 1;
                            m
                        }
                        _ => "•".to_string(),
                    };
                    b.start(BlockKind::Item { depth, marker });
                }
                Tag::Emphasis => b.style.italic = true,
                Tag::Strong => b.style.bold = true,
                Tag::Strikethrough => b.style.strike = true,
                Tag::Link { .. } => b.style.link = true,
                Tag::Table(_) => b.flush(),
                Tag::TableHead => {
                    b.table_header = true;
                    b.cell_count = 0;
                    b.start(BlockKind::TableRow { header: true });
                }
                Tag::TableRow => {
                    b.cell_count = 0;
                    b.start(BlockKind::TableRow { header: false });
                }
                Tag::TableCell => {
                    if b.cell_count > 0 {
                        let s = b.style;
                        b.style = SpanStyle::default();
                        b.text(" │ ");
                        b.style = s;
                    }
                    b.cell_count += 1;
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph => {
                    let in_item = matches!(
                        b.cur.as_ref().map(|c| &c.kind),
                        Some(BlockKind::Item { .. })
                    );
                    if !in_item {
                        b.flush();
                    }
                }
                TagEnd::Heading(_) | TagEnd::Item | TagEnd::TableRow => b.flush(),
                TagEnd::TableHead => {
                    b.flush();
                    b.table_header = false;
                }
                TagEnd::BlockQuote(_) => {
                    b.flush();
                    b.quote = b.quote.saturating_sub(1);
                }
                TagEnd::CodeBlock => {
                    let lang = b.code_lang.take().unwrap_or_default();
                    let code = std::mem::take(&mut b.code_buf);
                    let code_style = SpanStyle {
                        code: true,
                        ..Default::default()
                    };
                    let spans = code
                        .trim_end_matches('\n')
                        .split('\n')
                        .map(|l| Span {
                            text: l.to_string(),
                            style: code_style,
                        })
                        .collect();
                    b.blocks.push(MdBlock {
                        kind: BlockKind::Code { lang },
                        spans,
                    });
                }
                TagEnd::List(_) => {
                    b.flush();
                    b.lists.pop();
                }
                TagEnd::Emphasis => b.style.italic = false,
                TagEnd::Strong => b.style.bold = false,
                TagEnd::Strikethrough => b.style.strike = false,
                TagEnd::Link => b.style.link = false,
                TagEnd::Table => b.flush(),
                _ => {}
            },
            Event::Text(t) => {
                if b.code_lang.is_some() {
                    b.code_buf.push_str(&t);
                } else {
                    b.text(&t);
                }
            }
            Event::Code(t) => {
                let prev = b.style;
                b.style.code = true;
                b.text(&t);
                b.style = prev;
            }
            Event::SoftBreak => b.text(" "),
            Event::HardBreak => b.text("\n"),
            Event::Rule => {
                b.flush();
                b.blocks.push(MdBlock {
                    kind: BlockKind::Rule,
                    spans: Vec::new(),
                });
            }
            Event::TaskListMarker(done) => b.text(if done { "[x] " } else { "[ ] " }),
            Event::Html(h) | Event::InlineHtml(h) => b.text(&h),
            _ => {}
        }
    }
    // An unterminated code fence while streaming still renders as code.
    if let Some(lang) = b.code_lang.take() {
        let code_style = SpanStyle {
            code: true,
            ..Default::default()
        };
        let spans = b
            .code_buf
            .trim_end_matches('\n')
            .split('\n')
            .map(|l| Span {
                text: l.to_string(),
                style: code_style,
            })
            .collect();
        b.flush();
        b.blocks.push(MdBlock {
            kind: BlockKind::Code { lang },
            spans,
        });
    }
    b.flush();
    b.blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_markdown() {
        let md = "# Title\n\nSome **bold** and `code`.\n\n- one\n- two\n\n1. first\n2. second\n\n```rust\nfn main() {}\n```\n\n> quoted\n\n---\n";
        let blocks = parse(md);
        assert_eq!(blocks[0].kind, BlockKind::Heading(1));
        assert!(
            blocks[1]
                .spans
                .iter()
                .any(|s| s.style.bold && s.text == "bold")
        );
        assert!(
            blocks[1]
                .spans
                .iter()
                .any(|s| s.style.code && s.text == "code")
        );
        assert_eq!(
            blocks[2].kind,
            BlockKind::Item {
                depth: 0,
                marker: "•".into()
            }
        );
        assert_eq!(
            blocks[5].kind,
            BlockKind::Item {
                depth: 0,
                marker: "2.".into()
            }
        );
        assert_eq!(
            blocks[6].kind,
            BlockKind::Code {
                lang: "rust".into()
            }
        );
        assert_eq!(blocks[6].spans[0].text, "fn main() {}");
        assert_eq!(blocks[7].kind, BlockKind::Quote);
        assert_eq!(blocks[8].kind, BlockKind::Rule);
    }

    #[test]
    fn unterminated_fence_renders_as_code_while_streaming() {
        let blocks = parse("Here:\n```py\nprint(1)\n");
        assert_eq!(
            blocks.last().unwrap().kind,
            BlockKind::Code { lang: "py".into() }
        );
    }

    #[test]
    fn tables_become_rows() {
        let blocks = parse("| a | b |\n|---|---|\n| 1 | 2 |\n");
        assert_eq!(blocks[0].kind, BlockKind::TableRow { header: true });
        let row: String = blocks[1].spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(row, "1 │ 2");
    }
}
