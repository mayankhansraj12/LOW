//! Markdown -> frontend-agnostic styled blocks (rendered by both the TUI and the GUI).

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpanStyle {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: bool,
    pub strike: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub style: SpanStyle,
    /// Where a link goes, on link text: a URL as written (reference links resolved), with
    /// `mailto:` before an email address written as `<name@host>`; a local file (a path or
    /// a `file:` URL) as its `low:file:` href ([`file_href`]), like a reference chip's.
    pub href: Option<String>,
    /// A reference in prose (plan-frontier 3.5): `path:line` or `#6.3`, drawn as a chip.
    /// Found by [`detect_refs`]; never inside code spans or links.
    pub reference: Option<Ref>,
}

/// What a reference in prose names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RefKind {
    /// A turn or a tool call of the session: `#6`, `#6.3`.
    Handle,
    /// A file, or a line of it: `src/lexer.rs:40`.
    Path,
}

/// A reference in prose: its kind and what it names as written (`#6.3`,
/// `src/lexer.rs:40`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Ref {
    pub kind: RefKind,
    pub target: String,
}

impl Ref {
    /// The link the wire carries for it: `low:#6.3`, `low:file:src/lexer.rs:40` (see
    /// [`file_href`]).
    pub fn href(&self) -> String {
        match self.kind {
            RefKind::Handle => format!("low:{}", self.target),
            RefKind::Path => {
                let (path, lines) = split_lines(&self.target);
                file_href(path, lines)
            }
        }
    }
}

/// Lines of a file: the first, and the last of a range.
pub type Lines = (u32, Option<u32>);

/// A local file a link names, read back from its `low:file:` href by [`file_of_href`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileLink {
    /// As the model wrote it, decoded: relative (to the session's folder), absolute or
    /// starting with `~/`.
    pub path: String,
    pub lines: Option<Lines>,
}

/// The href of a local file: `low:file:`, the path percent-encoded (every byte but ASCII
/// letters, digits, `-`, `.`, `_`, `~` and `/` as `%XX`, UTF-8), then `:12` or `:12-20`
/// when it names lines. A `:` in the path is encoded, so a trailing `:digits` is always the
/// line. The result is a valid URL string.
pub fn file_href(path: &str, lines: Option<Lines>) -> String {
    let mut s = String::from("low:file:");
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    match lines {
        Some((a, Some(b))) => s.push_str(&format!(":{a}-{b}")),
        Some((a, None)) => s.push_str(&format!(":{a}")),
        None => {}
    }
    s
}

/// The file a `low:file:` href names ([`file_href`]'s form), decoded; `None` for any
/// other href.
pub fn file_of_href(href: &str) -> Option<FileLink> {
    let rest = href.strip_prefix("low:file:")?;
    let (path, lines) = split_lines(rest);
    let path = percent_decode(path);
    (!path.is_empty()).then_some(FileLink { path, lines })
}

/// `src/a.rs:12-20` as `src/a.rs` and its lines; a text without `:line` as it is.
pub fn split_lines(target: &str) -> (&str, Option<Lines>) {
    let Some((path, tail)) = target.rsplit_once(':') else {
        return (target, None);
    };
    let num = |s: &str| {
        (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<u32>().ok())
            .flatten()
            .filter(|n| *n > 0)
    };
    let lines = match tail.split_once('-') {
        Some((a, b)) => num(a).zip(num(b)).map(|(a, b)| (a, Some(b))),
        None => num(tail).map(|a| (a, None)),
    };
    match lines {
        Some(l) if !path.is_empty() => (path, Some(l)),
        _ => (target, None),
    }
}

/// `%XX` sequences as the bytes they stand for, once; a `%` not followed by two hex digits
/// stays. Bytes that are not UTF-8 become U+FFFD.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let (Some(h), Some(l)) = (
                b.get(i + 1).copied().and_then(hex),
                b.get(i + 2).copied().and_then(hex),
            )
        {
            out.push(h << 4 | l);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The URL scheme `dest` starts with (`https`, `mailto`, `file`), lowercase: a letter, then
/// letters, digits, `+`, `-` or `.`, then `:`. A single letter is a Windows drive (`C:\x`),
/// not a scheme.
fn scheme(dest: &str) -> Option<String> {
    let (s, tail) = dest.split_once(':')?;
    // `main.rs:40`: a file and a line.
    if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
        return None;
    }
    let mut chars = s.chars();
    let ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        && s.len() > 1;
    ok.then(|| s.to_ascii_lowercase())
}

/// `L12`, `L12-L20` or `L12-20` (a fragment naming lines, as code hosts write them).
fn fragment_lines(f: &str) -> Option<Lines> {
    let n = |s: &str| s.parse::<u32>().ok().filter(|n| *n > 0);
    let f = f.strip_prefix('L')?;
    match f.split_once('-') {
        Some((a, b)) => Some((n(a)?, Some(n(b.strip_prefix('L').unwrap_or(b))?))),
        None => Some((n(f)?, None)),
    }
}

/// The local file a link's destination names, decoded, with its lines: a relative or
/// absolute path, `~/…`, a Windows path, or a `file:` URL on this machine. `None` for a URL
/// with another scheme (`https:`, `mailto:`, `low:`), a `file:` URL of another host, an
/// in-page anchor (`#section`), `//host/…` and `www.…`.
///
/// The destination is read as a URL: `?` starts a query and `#` a fragment (both dropped,
/// except `#L12` / `#L12-L20`, which name lines), and `%XX` is decoded once. A trailing
/// `:12` or `:12-20` names lines too.
pub fn local_file(dest: &str) -> Option<FileLink> {
    let dest = dest.trim();
    if dest.is_empty() || dest.starts_with('#') || dest.starts_with("//") {
        return None;
    }
    let path = match scheme(dest).as_deref() {
        Some("file") => {
            let rest = &dest["file:".len()..];
            match rest.strip_prefix("//") {
                Some(r) => {
                    let (host, path) = r.split_at(r.find('/').unwrap_or(r.len()));
                    if !(host.is_empty() || host.eq_ignore_ascii_case("localhost")) {
                        return None;
                    }
                    path
                }
                None => rest,
            }
        }
        Some(_) => return None,
        None if dest
            .get(..4)
            .is_some_and(|p| p.eq_ignore_ascii_case("www.")) =>
        {
            return None;
        }
        None => dest,
    };
    let (path, fragment) = match path.split_once('#') {
        Some((p, f)) => (p, Some(f)),
        None => (path, None),
    };
    let path = path.split_once('?').map_or(path, |(p, _)| p);
    let (path, mut lines) = split_lines(path);
    if let Some(l) = fragment.and_then(fragment_lines) {
        lines = Some(l);
    }
    let mut path = percent_decode(path);
    // `file:///C:/x`: the drive's path, without the slash before it.
    let b = path.as_bytes();
    if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
        path.remove(0);
    }
    (!path.is_empty()).then_some(FileLink { path, lines })
}

/// Split the references out of a block's prose spans into spans of their own, with
/// [`Span::reference`] set and the style of the text they were in (F5-06). Code spans,
/// link text and spans already marked are left as they are. [`parse`] runs it on every
/// block but code.
///
/// What counts as a reference:
/// - a tool call's handle, `#6.3`, also with lines (`#6.3:120-140`), and an attached
///   file's, `#6.f1`, also with pages or lines (`#6.f1:p3-5`, `#6.f1:120-140`). A bare
///   `#6` does not: in prose it is far more often an issue or a list number;
/// - a file and a line, `src/lexer.rs:40` or `lexer.rs:40-52`: a path of letters,
///   digits, `_`, `-`, `.` and `/` with a letter in it, and either a `/` or an extension
///   that is not a web domain's (`example.com:443` is not one), then a line or a range.
///   Never part of a URL or of a longer word, and not when a column follows
///   (`main.rs:10:5`).
pub fn detect_refs(spans: &mut Vec<Span>) {
    let open =
        |s: &Span| !s.style.code && !s.style.link && s.href.is_none() && s.reference.is_none();
    if !spans
        .iter()
        .any(|s| open(s) && next_ref(&s.text, 0).is_some())
    {
        return;
    }
    let mut out = Vec::with_capacity(spans.len() + 2);
    for s in spans.drain(..) {
        if !open(&s) {
            out.push(s);
            continue;
        }
        let mut at = 0;
        while let Some((start, end, kind)) = next_ref(&s.text, at) {
            if start > at {
                out.push(Span {
                    text: s.text[at..start].to_string(),
                    ..s.clone()
                });
            }
            out.push(Span {
                text: s.text[start..end].to_string(),
                reference: Some(Ref {
                    kind,
                    target: s.text[start..end].to_string(),
                }),
                ..s.clone()
            });
            at = end;
        }
        if at < s.text.len() {
            out.push(Span {
                text: s.text[at..].to_string(),
                ..s
            });
        }
    }
    *spans = out;
}

/// The first reference in `text` at or after byte `from`: where it starts and ends, and
/// what it is.
fn next_ref(text: &str, from: usize) -> Option<(usize, usize, RefKind)> {
    let bytes = text.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        let prev = text[..i].chars().next_back();
        let found = match bytes[i] {
            b'#' if !prev.is_some_and(|c| c.is_alphanumeric() || "_#&/".contains(c)) => {
                handle_at(text, i).map(|end| (end, RefKind::Handle))
            }
            b if path_byte(b)
                && !prev.is_some_and(|c| c.is_ascii() && (path_byte(c as u8) || c == ':')) =>
            {
                path_at(text, i).map(|end| (end, RefKind::Path))
            }
            _ => None,
        };
        if let Some((end, kind)) = found {
            return Some((i, end, kind));
        }
        i += text[i..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

fn path_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'/')
}

/// The digits at `i`: where they end, if there are any and they do not start with `0`.
fn number_at(bytes: &[u8], i: usize) -> Option<usize> {
    let end = i + bytes[i.min(bytes.len())..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    (end > i && bytes[i] != b'0').then_some(end)
}

/// `:120` or `:120-140` at `i`, when it is there: where it ends.
fn lines_at(bytes: &[u8], i: usize) -> Option<usize> {
    range_at(bytes, i, false)
}

/// `:120-140`, or with `pages` `:p3-5`, at `i`, when it is there: where it ends.
fn range_at(bytes: &[u8], i: usize, pages: bool) -> Option<usize> {
    if bytes.get(i) != Some(&b':') {
        return None;
    }
    let first = i + 1 + usize::from(pages);
    if pages && bytes.get(i + 1) != Some(&b'p') {
        return None;
    }
    let end = number_at(bytes, first)?;
    if bytes.get(end) == Some(&b'-')
        && let Some(to) = number_at(bytes, end + 1)
    {
        return Some(to);
    }
    Some(end)
}

/// A reference ends at the end of the text or before a character that cannot continue a
/// word, a number or a path: a sentence's full stop is fine, `.5` is not.
fn ends_here(bytes: &[u8], end: usize) -> bool {
    match bytes.get(end) {
        None => true,
        Some(b) if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'/' | b'#') => false,
        Some(b'.' | b':' | b'-') => !bytes.get(end + 1).is_some_and(u8::is_ascii_alphanumeric),
        Some(_) => true,
    }
}

/// `#6.3`, `#6.3:120-140`, `#6.f1`, `#6.f1:p3-5` or `#6.f1:120-140` at `i` (a `#`):
/// where it ends.
fn handle_at(text: &str, i: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let turn = number_at(bytes, i + 1)?;
    if bytes.get(turn) != Some(&b'.') {
        return None;
    }
    let file = bytes.get(turn + 1) == Some(&b'f');
    let call = number_at(bytes, turn + 1 + usize::from(file))?;
    let range = match file {
        true => range_at(bytes, call, true).or_else(|| lines_at(bytes, call)),
        false => lines_at(bytes, call),
    };
    let end = range.unwrap_or(call);
    let end = if ends_here(bytes, end) {
        end
    } else if end != call && ends_here(bytes, call) {
        call
    } else {
        return None;
    };
    text[i..end].parse::<low_types::Handle>().ok().map(|_| end)
}

/// Domains that look like a file's extension: `example.com:443` is no file and line.
const DOMAINS: &[&str] = &[
    "ai", "app", "au", "ca", "cn", "co", "com", "de", "dev", "edu", "eu", "fr", "gov", "info",
    "io", "jp", "me", "net", "nl", "org", "ru", "tv", "uk", "us", "xyz",
];

/// `src/lexer.rs:40` or `lexer.rs:40-52` at `i`: where it ends.
fn path_at(text: &str, i: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let stop = i + bytes[i..].iter().take_while(|b| path_byte(**b)).count();
    let path = &text[i..stop];
    if path.starts_with('-')
        || path.ends_with(['.', '/'])
        || !path.bytes().any(|b| b.is_ascii_alphabetic())
    {
        return None;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.').map(|(_, e)| e);
    let ext_ok = ext.is_some_and(|e| {
        (1..=10).contains(&e.len())
            && e.bytes().all(|b| b.is_ascii_alphanumeric())
            && e.as_bytes()[0].is_ascii_alphabetic()
    });
    let file = if path.contains('/') {
        ext.is_none() || ext_ok
    } else {
        ext_ok && !DOMAINS.contains(&ext.unwrap_or("").to_ascii_lowercase().as_str())
    };
    if !file {
        return None;
    }
    let end = lines_at(bytes, stop)?;
    // `main.rs:10:5`: a column after the line is a compiler's, not a citation.
    if bytes.get(end) == Some(&b':') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) {
        return None;
    }
    ends_here(bytes, end).then_some(end)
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
    /// The block's text. A table row has its cells joined with ` │ `, for renderers that
    /// draw a row as one line.
    pub spans: Vec<Span>,
    /// Table rows: the spans of each cell, one list per column (empty for an empty cell).
    /// Empty for other blocks.
    pub cells: Vec<Vec<Span>>,
}

impl MdBlock {
    fn new(kind: BlockKind) -> Self {
        Self {
            kind,
            spans: Vec::new(),
            cells: Vec::new(),
        }
    }
}

#[derive(Default)]
struct Builder {
    blocks: Vec<MdBlock>,
    cur: Option<MdBlock>,
    style: SpanStyle,
    /// The target of the link being read.
    href: Option<String>,
    lists: Vec<Option<u64>>,
    quote: u32,
    code_lang: Option<String>,
    code_buf: String,
    table_header: bool,
    cell_count: usize,
    /// Text goes into the current row's last cell too.
    in_cell: bool,
}

/// Add text to a run of spans, extending the last one when it looks the same.
fn push_span(spans: &mut Vec<Span>, t: &str, style: SpanStyle, href: &Option<String>) {
    match spans.last_mut() {
        Some(last) if last.style == style && last.href == *href => last.text.push_str(t),
        _ => spans.push(Span {
            reference: None,
            text: t.to_string(),
            style,
            href: href.clone(),
        }),
    }
}

/// A link's target as a client can open it: a URL as written (`mailto:` before an email
/// address), a local file as its `low:file:` href ([`local_file`], [`file_href`]), which
/// every client opens as it opens a reference chip.
fn link_target(kind: LinkType, dest: &str) -> String {
    if kind == LinkType::Email {
        if dest.starts_with("mailto:") {
            return dest.to_string();
        }
        return format!("mailto:{dest}");
    }
    match local_file(dest) {
        Some(f) => file_href(&f.path, f.lines),
        None => dest.to_string(),
    }
}

impl Builder {
    fn start(&mut self, kind: BlockKind) {
        self.flush();
        self.cur = Some(MdBlock::new(kind));
    }

    fn flush(&mut self) {
        if let Some(mut b) = self.cur.take()
            && (!b.spans.is_empty() || !b.cells.is_empty() || matches!(b.kind, BlockKind::Rule))
        {
            detect_refs(&mut b.spans);
            for cell in &mut b.cells {
                detect_refs(cell);
            }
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
            self.cur = Some(MdBlock::new(kind));
        }
        let style = self.style;
        let b = self.cur.as_mut().unwrap();
        push_span(&mut b.spans, t, style, &self.href);
        if self.in_cell
            && let Some(cell) = b.cells.last_mut()
        {
            push_span(cell, t, style, &self.href);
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
                Tag::Link {
                    link_type,
                    dest_url,
                    ..
                } => {
                    b.style.link = true;
                    b.href = Some(link_target(link_type, &dest_url));
                }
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
                    if let Some(row) = b.cur.as_mut() {
                        row.cells.push(Vec::new());
                    }
                    b.in_cell = true;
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
                    b.blocks.push(code_block(lang, &code));
                }
                TagEnd::List(_) => {
                    b.flush();
                    b.lists.pop();
                }
                TagEnd::Emphasis => b.style.italic = false,
                TagEnd::Strong => b.style.bold = false,
                TagEnd::Strikethrough => b.style.strike = false,
                TagEnd::Link => {
                    b.style.link = false;
                    b.href = None;
                }
                TagEnd::TableCell => b.in_cell = false,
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
                b.blocks.push(MdBlock::new(BlockKind::Rule));
            }
            Event::TaskListMarker(done) => b.text(if done { "[x] " } else { "[ ] " }),
            Event::Html(h) | Event::InlineHtml(h) => b.text(&h),
            _ => {}
        }
    }
    // An unterminated code fence while streaming still renders as code.
    if let Some(lang) = b.code_lang.take() {
        let block = code_block(lang, &b.code_buf);
        b.flush();
        b.blocks.push(block);
    }
    b.flush();
    b.blocks
}

/// A code block with one span per line.
fn code_block(lang: String, code: &str) -> MdBlock {
    let style = SpanStyle {
        code: true,
        ..Default::default()
    };
    MdBlock {
        kind: BlockKind::Code { lang },
        spans: code
            .trim_end_matches('\n')
            .split('\n')
            .map(|l| Span {
                reference: None,
                text: l.to_string(),
                style,
                href: None,
            })
            .collect(),
        cells: Vec::new(),
    }
}

/// Where [`parse_tail`] left a growing text: the blocks before `bytes` will not change as
/// text is appended, so only what follows is parsed again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tail {
    /// The text before this is parsed for good...
    bytes: usize,
    /// ...into this many blocks.
    blocks: usize,
    /// A link reference definition was seen (it can change any earlier link): parse the
    /// whole text each time.
    whole: bool,
}

/// [`parse`] for a text that only grows (an answer while it streams): `blocks` and `tail`
/// hold what this made of the text before, and become what [`parse`] makes of `text`,
/// parsing again only from the last point after which nothing before can change (plan
/// 4.1). A text that did not grow from the one before is parsed whole.
pub fn parse_tail(text: &str, blocks: &mut Vec<MdBlock>, tail: &mut Tail) {
    if tail.bytes > text.len() || !text.is_char_boundary(tail.bytes) || tail.blocks > blocks.len() {
        *tail = Tail::default();
    }
    if tail.whole {
        *blocks = parse(text);
        return;
    }
    // A definition anywhere after the cut can change a link before it.
    if text[tail.bytes..].lines().any(is_reference_definition) {
        tail.whole = true;
        *blocks = parse(text);
        return;
    }
    let split = stable_end(text, tail.bytes);
    if split > tail.bytes {
        let fresh = &text[tail.bytes..split];
        blocks.truncate(tail.blocks);
        blocks.extend(parse(fresh));
        tail.blocks = blocks.len();
        tail.bytes = split;
    }
    blocks.truncate(tail.blocks);
    blocks.extend(parse(&text[split..]));
}

/// `[label]: destination`, which defines a link for the whole text.
fn is_reference_definition(line: &str) -> bool {
    let t = line.trim_start();
    line.len() - t.len() <= 3 && t.starts_with('[') && t.contains("]:")
}

/// The last offset at or after `from` where the text can be cut in two and parsed in two
/// halves exactly as it parses whole: the start of a complete line after a blank one,
/// outside a code fence, that cannot continue anything before it (not indented, not a
/// list item, quote, table row, HTML or a definition). `from` is such a point already.
fn stable_end(text: &str, from: usize) -> usize {
    let mut best = from;
    let mut fence: Option<(char, usize)> = None;
    let mut blank_before = true;
    let mut at = from;
    for line in text[from..].split_inclusive('\n') {
        let start = at;
        at += line.len();
        let complete = line.ends_with('\n');
        let body = line.trim_end_matches(['\n', '\r']);
        let trimmed = body.trim_start();
        let indent = body.len() - trimmed.len();
        // A fence opens or closes: three or more backticks or tildes, indented at most 3.
        let run = |c: char| trimmed.chars().take_while(|x| *x == c).count();
        let marker = if indent <= 3 {
            ['`', '~']
                .into_iter()
                .find(|c| run(*c) >= 3)
                .map(|c| (c, run(c)))
        } else {
            None
        };
        match (fence, marker) {
            (None, Some(m)) => {
                if blank_before && complete && start > from && indent == 0 {
                    best = start;
                }
                fence = Some(m);
                blank_before = false;
                continue;
            }
            (Some((c, n)), Some((c2, n2)))
                if c == c2 && n2 >= n && trimmed.trim_end().chars().all(|x| x == c) =>
            {
                fence = None;
                blank_before = false;
                continue;
            }
            (Some(_), _) => continue,
            (None, None) => {}
        }
        if trimmed.is_empty() {
            blank_before = true;
            continue;
        }
        if blank_before && complete && start > from && indent == 0 && starts_fresh(trimmed) {
            best = start;
        }
        blank_before = false;
    }
    best
}

/// A line that, after a blank line, starts a block of its own whatever came before.
fn starts_fresh(line: &str) -> bool {
    let first = line.chars().next().unwrap_or(' ');
    if matches!(first, '-' | '*' | '+' | '_' | '>' | '|' | '<' | '[' | '=') {
        return false;
    }
    // An ordered list item: digits, then `.` or `)`.
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    !(digits > 0 && matches!(line[digits..].chars().next(), Some('.' | ')')))
}

#[cfg(test)]
mod tests {
    /// Streaming a text in small pieces, the tail parse always equals the whole parse.
    #[test]
    fn the_tail_parse_equals_the_whole_parse() {
        let samples = [
            "# Title\n\nA paragraph with **bold** and `code`.\n\nAnother one\nwith a soft break.\n\n",
            "- one\n- two\n\n- three, loose\n\nAfter the list.\n\n1. first\n2. second\n\n3. third\n\nEnd.\n",
            "Text\n\n```rust\nfn main() {\n\n    let x = 1;\n}\n```\n\nAfter the code.\n\n~~~\nraw\n~~~\n\nDone.\n",
            "> quoted\n\n> again\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nAfter the table.\n\nSetext\n===\n\nPara\n\n---\n\nLast.\n",
            "See [the docs][d].\n\nMore text.\n\n[d]: https://example.com\n\nTail.\n",
            "- item\n\n  continued in the item\n\n    indented code?\n\nOut.\n\n2026 was a year.\n\n7) seven\n\nend\n",
            "    indented code\n\nnot code\n\n<div>\nhtml\n\n</div>\n\nafter\n",
        ];
        for sample in samples {
            for step in [1, 2, 3, 7, 16] {
                let mut blocks = Vec::new();
                let mut tail = Tail::default();
                let chars: Vec<char> = sample.chars().collect();
                let mut text = String::new();
                for piece in chars.chunks(step) {
                    text.extend(piece);
                    parse_tail(&text, &mut blocks, &mut tail);
                    assert_eq!(blocks, parse(&text), "step {step}, text {text:?}");
                }
            }
        }
    }

    /// Only the tail is parsed again: the cut moves forward as blocks complete.
    #[test]
    fn the_cut_moves_forward() {
        let mut blocks = Vec::new();
        let mut tail = Tail::default();
        let mut text = String::new();
        for i in 0..50 {
            text.push_str(&format!("Paragraph {i} of the answer.\n\n"));
            parse_tail(&text, &mut blocks, &mut tail);
        }
        assert_eq!(blocks.len(), 50);
        assert!(tail.blocks >= 48, "{tail:?}");
        assert!(text.len() - tail.bytes < 60, "{tail:?}");
        // A text that did not grow from the last is parsed whole.
        parse_tail("Something else.", &mut blocks, &mut tail);
        assert_eq!(blocks, parse("Something else."));
    }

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

    fn texts(spans: &[Span]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn links_keep_their_target() {
        let md = "See [the docs](https://docs.rs/parsekit) and [**this** one][r], <https://a.example/x>, <dev@example.org>.\n\n[r]: https://b.example/y\n";
        let spans = &parse(md)[0].spans;
        let links: Vec<(&str, Option<&str>)> = spans
            .iter()
            .filter(|s| s.style.link)
            .map(|s| (s.text.as_str(), s.href.as_deref()))
            .collect();
        assert_eq!(
            links,
            vec![
                ("the docs", Some("https://docs.rs/parsekit")),
                ("this", Some("https://b.example/y")),
                (" one", Some("https://b.example/y")),
                ("https://a.example/x", Some("https://a.example/x")),
                ("dev@example.org", Some("mailto:dev@example.org")),
            ]
        );
        assert!(spans[0].href.is_none() && spans[0].text == "See ");
        // Two links side by side stay two spans; text after a link has no target.
        let spans = &parse("[a](https://x.example)[b](https://y.example) c")[0].spans;
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[1].href.as_deref(), Some("https://y.example"));
        assert_eq!(spans[2].href, None);
        assert!(!spans[2].style.link);
    }

    /// The target of the one link in `md`.
    fn href_of(md: &str) -> String {
        parse(md)
            .iter()
            .flat_map(|b| b.spans.iter())
            .find_map(|s| s.href.clone())
            .unwrap_or_else(|| panic!("no link in {md:?}"))
    }

    /// A link to a local file goes to its `low:file:` href, decoded once and encoded in the
    /// one form every client reads; a URL stays as it is.
    #[test]
    fn links_to_files_become_file_references() {
        let cases: &[(&str, &str)] = &[
            // Relative, with the path written in every way markdown allows.
            ("[clip](out/clip.mp4)", "low:file:out/clip.mp4"),
            ("[clip](<out/my clip.mp4>)", "low:file:out/my%20clip.mp4"),
            ("[clip](out/my%20clip.mp4)", "low:file:out/my%20clip.mp4"),
            ("[a](./a/b.txt)", "low:file:./a/b.txt"),
            ("[x](../x)", "low:file:../x"),
            ("[r](README)", "low:file:README"),
            // Absolute, home, Windows.
            (
                "[v](</Volumes/Media/My Movies/v.mov>)",
                "low:file:/Volumes/Media/My%20Movies/v.mov",
            ),
            ("[n](~/notes/todo.md)", "low:file:~/notes/todo.md"),
            (
                r"[w](<C:\Work\a b.txt>)",
                "low:file:C%3A%5CWork%5Ca%20b.txt",
            ),
            ("[w](C:/Work/a.txt)", "low:file:C%3A/Work/a.txt"),
            // `file:` URLs, of this machine only.
            (
                "[f](file:///tmp/my%20clip.mp4)",
                "low:file:/tmp/my%20clip.mp4",
            ),
            ("[f](file://localhost/tmp/a.txt)", "low:file:/tmp/a.txt"),
            ("[f](FILE:///C:/Work/a.txt)", "low:file:C%3A/Work/a.txt"),
            ("[f](file:/tmp/a.txt)", "low:file:/tmp/a.txt"),
            // Lines: `#L12`, `#L12-L20`, `:12`, `:12-20`.
            ("[l](src/a.rs#L12)", "low:file:src/a.rs:12"),
            ("[l](src/a.rs#L12-L20)", "low:file:src/a.rs:12-20"),
            ("[l](src/a.rs:12)", "low:file:src/a.rs:12"),
            ("[l](main.rs:12-20)", "low:file:main.rs:12-20"),
            ("[l](file:///p/a.rs#L3)", "low:file:/p/a.rs:3"),
            // Another fragment or a query is no part of the file.
            ("[d](docs/guide.md#install)", "low:file:docs/guide.md"),
            ("[d](out/a.html?v=2)", "low:file:out/a.html"),
            // A name with `#`, `%`, `?`, `:`, parentheses and letters beyond ASCII.
            (
                "[n](<out/take%20%231%3F (final) 100%25 é.mp4>)",
                "low:file:out/take%20%231%3F%20%28final%29%20100%25%20%C3%A9.mp4",
            ),
            ("[n](out/a%3Ab.txt)", "low:file:out/a%3Ab.txt"),
            ("[n](out/100%.txt)", "low:file:out/100%25.txt"),
            // URLs.
            (
                "[w](https://example.com/a%20b)",
                "https://example.com/a%20b",
            ),
            ("[w](http://localhost:8080/x)", "http://localhost:8080/x"),
            ("[m](mailto:a@b.example)", "mailto:a@b.example"),
            ("<dev@example.org>", "mailto:dev@example.org"),
            ("[s](ssh://host/x)", "ssh://host/x"),
            ("[s](vscode://file/x)", "vscode://file/x"),
            ("[h](low:#6.3)", "low:#6.3"),
            ("[h](low:file:src/a.rs:4)", "low:file:src/a.rs:4"),
            (
                "[u](file://server/share/a.txt)",
                "file://server/share/a.txt",
            ),
            ("[w](www.example.com)", "www.example.com"),
            ("[w](//cdn.example/x.js)", "//cdn.example/x.js"),
            // An in-page anchor.
            ("[s](#usage)", "#usage"),
        ];
        for (md, want) in cases {
            assert_eq!(href_of(md), *want, "{md}");
        }
        // The words of the link are as written.
        let spans = &parse("Saved [the clip](<out/my clip.mp4>).")[0].spans;
        assert_eq!(texts(spans), "Saved the clip.");
        assert_eq!(spans[1].text, "the clip");
        assert!(spans[1].style.link && spans[1].reference.is_none());
    }

    /// The href reads back as the path and lines it was made of, whatever the name holds.
    #[test]
    fn file_hrefs_read_back() {
        let names = [
            "out/clip.mp4",
            "out dir/my clip.mp4",
            "/abs/a#b?c%d:e (f) [g].txt",
            "~/Movies/été 2026.mov",
            r"C:\Work\a b.txt",
            "notes:12",
            "%41",
        ];
        for path in names {
            for lines in [None, Some((12, None)), Some((12, Some(20)))] {
                let href = file_href(path, lines);
                assert!(
                    href.bytes().all(|b| b.is_ascii_graphic()),
                    "a URL string: {href}"
                );
                let back = file_of_href(&href).unwrap();
                assert_eq!(back.path, path, "{href}");
                assert_eq!(back.lines, lines, "{href}");
            }
        }
        // A chip's href is as it was: its paths need no escapes.
        let r = Ref {
            kind: RefKind::Path,
            target: "src/lexer.rs:40-52".into(),
        };
        assert_eq!(r.href(), "low:file:src/lexer.rs:40-52");
        assert_eq!(
            file_of_href("low:file:src/lexer.rs:40"),
            Some(FileLink {
                path: "src/lexer.rs".into(),
                lines: Some((40, None))
            })
        );
        assert_eq!(file_of_href("low:#6.3"), None);
        assert_eq!(file_of_href("https://x.example"), None);
        assert_eq!(file_of_href("low:file:"), None);
    }

    /// The references in `text`, as (text, kind) pairs, in order.
    fn refs(text: &str) -> Vec<(String, RefKind)> {
        parse(text)
            .iter()
            .flat_map(|b| b.spans.iter().chain(b.cells.iter().flatten()))
            .filter_map(|s| s.reference.as_ref().map(|r| (r.target.clone(), r.kind)))
            .collect()
    }

    #[test]
    fn handles_and_lines_in_prose_become_references() {
        let spans = &parse("In 2025 the north grew to 19 (#1.1).")[0].spans;
        assert_eq!(texts(spans), "In 2025 the north grew to 19 (#1.1).");
        assert_eq!(spans.len(), 3);
        assert_eq!(spans[1].text, "#1.1");
        let r = spans[1].reference.clone().unwrap();
        assert_eq!((r.kind, r.target.as_str()), (RefKind::Handle, "#1.1"));
        assert_eq!(r.href(), "low:#1.1");
        assert!(spans[0].reference.is_none() && spans[2].reference.is_none());

        use RefKind::{Handle as H, Path as P};
        let cases: &[(&str, &[(&str, RefKind)])] = &[
            (
                "See #6.3:120-140 and #12.10.",
                &[("#6.3:120-140", H), ("#12.10", H)],
            ),
            (
                "Lines #6.3:120 then #6.3: done",
                &[("#6.3:120", H), ("#6.3", H)],
            ),
            (
                "The bug is in src/lexer.rs:40, not lexer.rs:40-52.",
                &[("src/lexer.rs:40", P), ("lexer.rs:40-52", P)],
            ),
            (
                "Open ./crates/low-view/Cargo.toml:3 or docs/Makefile:12",
                &[
                    ("./crates/low-view/Cargo.toml:3", P),
                    ("docs/Makefile:12", P),
                ],
            ),
            ("Mentioned as @src/main.rs:9.", &[("src/main.rs:9", P)]),
            ("**src/a.rs:3** is bold", &[("src/a.rs:3", P)]),
            (
                "Page #6.f1:p3, pages #6.f2:p3-5, lines #6.f1:120-140, and #6.f3.",
                &[
                    ("#6.f1:p3", H),
                    ("#6.f2:p3-5", H),
                    ("#6.f1:120-140", H),
                    ("#6.f3", H),
                ],
            ),
            ("Then #6.f1: done", &[("#6.f1", H)]),
            // Not references.
            ("Fixes #6, #12 and PR #0.3; C#6.3 and x#1.2", &[]),
            ("#6.3.1 and #6.03 and #06.3", &[]),
            ("#6.f0 and #6.F1 and #6.f01 and #6.fx and #6.f1:p0", &[]),
            (
                "https://example.com/src/a.rs:40 and http://localhost:8080/x",
                &[],
            ),
            (
                "example.com:443, api.openai.com:443, 127.0.0.1:8080, localhost:3000",
                &[],
            ),
            (
                "at 10:30, version v1.2:3, ratio 3/4:1, note:3, main.rs:0",
                &[],
            ),
            ("main.rs:10:5 is a compiler's, src/a.rs:40x is no line", &[]),
            (
                "`src/a.rs:40` and [#1.1](https://x.y) and [src/b.rs:2](https://z)",
                &[],
            ),
        ];
        for (text, want) in cases {
            let want: Vec<(String, RefKind)> =
                want.iter().map(|(t, k)| (t.to_string(), *k)).collect();
            assert_eq!(refs(text), want, "{text}");
            // The words are unchanged, whatever was found.
            let all: String = parse(text).iter().map(|b| texts(&b.spans)).collect();
            assert!(!all.is_empty());
        }
        // Not in code blocks; in table cells and headings, yes.
        assert!(refs("```\nsrc/a.rs:40 #1.1\n```\n").is_empty());
        assert_eq!(
            refs("| where |\n|---|\n| src/a.rs:4 |\n"),
            [
                ("src/a.rs:4".to_string(), RefKind::Path),
                ("src/a.rs:4".to_string(), RefKind::Path)
            ],
            "the row's joined text and its cell"
        );
        assert_eq!(refs("## About #2.1")[0].0, "#2.1");
        // A reference keeps the style of the text it was in.
        let bold = &parse("**see #3.2 now**")[0].spans;
        assert!(bold.iter().all(|s| s.style.bold));
        assert_eq!(bold.len(), 3);
    }

    #[test]
    fn table_rows_keep_their_cells() {
        let md = "| name | link |\n|---|---|\n| `parse` | [docs](https://docs.rs) |\n| | **x** |\n";
        let blocks = parse(md);
        assert_eq!(blocks.len(), 3);
        let header = &blocks[0];
        assert_eq!(header.kind, BlockKind::TableRow { header: true });
        let cells: Vec<String> = header.cells.iter().map(|c| texts(c)).collect();
        assert_eq!(cells, ["name", "link"]);

        let row = &blocks[1];
        assert_eq!(texts(&row.spans), "parse │ docs", "the joined text stays");
        assert_eq!(row.cells.len(), 2);
        assert!(row.cells[0][0].style.code && row.cells[0][0].text == "parse");
        assert_eq!(row.cells[1][0].href.as_deref(), Some("https://docs.rs"));
        assert!(!row.cells.iter().flatten().any(|s| s.text.contains('│')));

        // An empty cell is kept, so columns line up.
        let last = &blocks[2];
        assert_eq!(last.cells.len(), 2);
        assert!(last.cells[0].is_empty());
        assert!(last.cells[1][0].style.bold);
        assert!(parse("Just text.")[0].cells.is_empty());
    }
}
