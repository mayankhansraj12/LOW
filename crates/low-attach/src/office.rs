//! Office files as text (plan 3.4): spreadsheets through `calamine` (xlsx, xlsm, xls,
//! ods), Word documents and slides through `zip` and `quick-xml`. Runs only in the reader
//! child, behind the caps of plan 9: at most 10,000 ZIP entries, 64 MB an entry, 256 MB in
//! all and 100 to 1; XML at most 256 deep, with no DTD.

use crate::forms::{IndexPart, IndexUnit, TextIndex};
use crate::pdf::write_text;
use crate::text;
use crate::worker::{Done, Failed, Refused};
use calamine::{Data, Reader};
use low_types::{FileFacts, FileKind};
use quick_xml::events::{BytesRef, Event};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Path;

pub const MAX_ENTRIES: usize = 10_000;
pub const MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_RATIO: u64 = 100;
pub const MAX_XML_DEPTH: usize = 256;
/// The ratio cap applies to entries at least this big: small XML parts compress well.
const RATIO_FROM: u64 = 1024 * 1024;

fn damaged<T>(_: T) -> Refused {
    Failed::Damaged.into()
}

fn too_large() -> Refused {
    Failed::TooLarge.into()
}

pub(crate) fn read(
    src: &Path,
    out: &Path,
    kind: FileKind,
    max_rows: u32,
    max_cols: u32,
) -> Result<Done, Refused> {
    let bytes = std::fs::read(src).map_err(damaged)?;
    std::fs::create_dir_all(out).map_err(damaged)?;
    let (body, index, facts) = match kind {
        FileKind::Doc => docx(&bytes)?,
        FileKind::Slides => pptx(&bytes)?,
        FileKind::Sheet => sheets(&bytes, max_rows, max_cols)?,
        _ => return Err(Failed::Unsupported.into()),
    };
    let mut done = Done {
        facts,
        ..Done::default()
    };
    write_text(out, &body, &index, &mut done)?;
    Ok(done)
}

// ---------------------------------------------------------------------------------------
// The ZIP and XML guards

type Zip<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

/// The archive, after its central directory passed the caps.
fn open_zip(bytes: &[u8]) -> Result<Zip<'_>, Refused> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(damaged)?;
    if zip.len() > MAX_ENTRIES {
        return Err(too_large());
    }
    let mut total = 0u64;
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i).map_err(damaged)?;
        let (size, packed) = (f.size(), f.compressed_size());
        if size > MAX_ENTRY_BYTES {
            return Err(too_large());
        }
        if size >= RATIO_FROM && size / packed.max(1) > MAX_RATIO {
            return Err(too_large());
        }
        total = total.saturating_add(size);
        if total > MAX_TOTAL_BYTES {
            return Err(too_large());
        }
    }
    Ok(zip)
}

/// An entry's bytes, read no further than its declared size and the entry cap: a size
/// that lies is caught here.
fn entry(zip: &mut Zip<'_>, name: &str) -> Result<Option<Vec<u8>>, Refused> {
    let f = match zip.by_name(name) {
        Ok(f) => f,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(_) => return Err(Failed::Damaged.into()),
    };
    let limit = f.size().min(MAX_ENTRY_BYTES);
    let mut data = Vec::with_capacity(usize::try_from(limit).unwrap_or(0).min(1 << 24));
    f.take(limit + 1).read_to_end(&mut data).map_err(damaged)?;
    if data.len() as u64 > limit {
        return Err(too_large());
    }
    Ok(Some(data))
}

/// Walks an XML part's events, refusing a DTD and nesting deeper than
/// [`MAX_XML_DEPTH`]. `f` sees each event with the depth it is at.
fn walk(xml: &[u8], mut f: impl FnMut(&Event<'_>, usize)) -> Result<(), Refused> {
    let text = String::from_utf8_lossy(xml);
    let mut reader = quick_xml::Reader::from_str(&text);
    let mut depth = 0usize;
    loop {
        let ev = reader.read_event().map_err(damaged)?;
        match &ev {
            Event::Eof => return Ok(()),
            Event::DocType(_) => return Err(Failed::Damaged.into()),
            Event::Start(_) => {
                depth += 1;
                if depth > MAX_XML_DEPTH {
                    return Err(Failed::Damaged.into());
                }
            }
            _ => {}
        }
        f(&ev, depth);
        if let Event::End(_) = ev {
            depth = depth.saturating_sub(1);
        }
    }
}

/// An entity reference as text: the five XML entities and character references.
fn entity(r: &BytesRef<'_>) -> Option<char> {
    if r.is_char_ref() {
        return r.resolve_char_ref().ok().flatten();
    }
    match r.as_ref() {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => None,
    }
}

fn local<'a>(name: &'a quick_xml::name::QName<'_>) -> &'a [u8] {
    let raw: &str = name.as_ref();
    let raw = raw.as_bytes();
    match raw.iter().rposition(|b| *b == b':') {
        Some(i) => &raw[i + 1..],
        None => raw,
    }
}

fn attr(e: &quick_xml::events::BytesStart<'_>, want: &[u8]) -> Option<String> {
    e.attributes().flatten().find_map(|a| {
        let key: &str = a.key.as_ref();
        (key.as_bytes() == want || local(&a.key) == want && !want.contains(&b':'))
            .then(|| {
                a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    .map(|v| v.into_owned())
                    .ok()
            })
            .flatten()
    })
}

// ---------------------------------------------------------------------------------------
// Word

/// `word/document.xml` as text: headings as `#`, list items as `-`, table rows with a bar
/// between cells, then the footnotes. Tracked deletions, comments and pictures are left
/// out.
fn docx(bytes: &[u8]) -> Result<(String, TextIndex, FileFacts), Refused> {
    let mut zip = open_zip(bytes)?;
    let doc = entry(&mut zip, "word/document.xml")?.ok_or(Refused::from(Failed::Damaged))?;
    let mut body = word_text(&doc)?;
    if let Some(notes) = entry(&mut zip, "word/footnotes.xml")? {
        let notes = footnotes(&notes)?;
        if !notes.is_empty() {
            body.push_str("\nFootnotes:\n");
            body.push_str(&notes);
        }
    }
    let lines = text::count_lines(&body);
    let index = TextIndex {
        by: "docx-text/1".into(),
        unit: None,
        parts: Vec::new(),
        lines,
        bytes: body.len() as u64,
    };
    let facts = FileFacts {
        lines: Some(lines),
        text_bytes: Some(body.len() as u64),
        ..FileFacts::default()
    };
    Ok((body, index, facts))
}

#[derive(Default)]
struct Para {
    text: String,
    heading: Option<usize>,
    list: bool,
}

#[derive(Default)]
struct Word {
    out: String,
    para: Option<Para>,
    /// Inside a tracked deletion, or a fallback copy of a text box.
    skip: usize,
    in_text: bool,
    in_ppr: bool,
    /// Open tables: their current row's cells, and the cell being filled.
    tables: Vec<(Vec<String>, Option<String>)>,
}

impl Word {
    fn push(&mut self, s: &str) {
        if self.skip > 0 {
            return;
        }
        if let Some(p) = self.para.as_mut() {
            p.text.push_str(s);
        }
    }

    fn end_para(&mut self) {
        let Some(p) = self.para.take() else { return };
        let text = p.text.trim().to_string();
        if let Some((_, Some(cell))) = self.tables.last_mut() {
            if !text.is_empty() {
                if !cell.is_empty() {
                    cell.push(' ');
                }
                cell.push_str(&text);
            }
            return;
        }
        if text.is_empty() {
            return;
        }
        match (p.heading, p.list) {
            (Some(level), _) => {
                if !self.out.is_empty() {
                    self.out.push('\n');
                }
                self.out.push_str(&"#".repeat(level.clamp(1, 6)));
                self.out.push(' ');
            }
            (None, true) => self.out.push_str("- "),
            _ => {}
        }
        self.out.push_str(&text);
        self.out.push('\n');
    }
}

fn heading_level(style: &str) -> Option<usize> {
    let s = style.to_ascii_lowercase();
    if s == "title" {
        return Some(1);
    }
    if s == "subtitle" {
        return Some(2);
    }
    let digits = s
        .strip_prefix("heading")?
        .trim_start_matches([' ', '-', '_']);
    digits.parse().ok()
}

fn word_text(xml: &[u8]) -> Result<String, Refused> {
    let mut w = Word::default();
    walk(xml, |ev, _| match ev {
        Event::Start(e) | Event::Empty(e) => {
            let empty = matches!(ev, Event::Empty(_));
            match local(&e.name()) {
                b"p" if !empty => w.para = Some(Para::default()),
                b"pPr" if !empty => w.in_ppr = true,
                b"pStyle" if w.in_ppr => {
                    if let (Some(p), Some(v)) = (w.para.as_mut(), attr(e, b"val")) {
                        p.heading = heading_level(&v);
                    }
                }
                b"numPr" if w.in_ppr => {
                    if let Some(p) = w.para.as_mut() {
                        p.list = true;
                    }
                }
                b"t" if !empty => w.in_text = true,
                b"tab" if !w.in_ppr => w.push("\t"),
                b"br" | b"cr" => w.push("\n"),
                b"del" | b"moveFrom" | b"Fallback" if !empty => w.skip += 1,
                b"tbl" if !empty => w.tables.push((Vec::new(), None)),
                b"tr" if !empty => {
                    if let Some(t) = w.tables.last_mut() {
                        t.0.clear();
                    }
                }
                b"tc" if !empty => {
                    if let Some(t) = w.tables.last_mut() {
                        t.1 = Some(String::new());
                    }
                }
                _ => {}
            }
        }
        Event::End(e) => match local(&e.name()) {
            b"p" => w.end_para(),
            b"pPr" => w.in_ppr = false,
            b"t" => w.in_text = false,
            b"del" | b"moveFrom" | b"Fallback" => w.skip = w.skip.saturating_sub(1),
            b"tc" => {
                if let Some((row, cell)) = w.tables.last_mut()
                    && let Some(c) = cell.take()
                {
                    row.push(c.replace('|', "\\|"));
                }
            }
            b"tr" => {
                if let Some((row, _)) = w.tables.last_mut() {
                    let line = row.join(" | ");
                    row.clear();
                    if w.tables.len() > 1 {
                        // A table in a cell: its rows join the outer cell.
                        let n = w.tables.len();
                        if let Some(cell) = w.tables[n - 2].1.as_mut() {
                            if !cell.is_empty() {
                                cell.push(' ');
                            }
                            cell.push_str(&line);
                        }
                    } else if !line.trim_matches([' ', '|']).is_empty() {
                        w.out.push_str(&line);
                        w.out.push('\n');
                    }
                }
            }
            b"tbl" => {
                w.tables.pop();
            }
            _ => {}
        },
        Event::Text(t) if w.in_text => w.push(&t.xml10_content()),
        Event::GeneralRef(r) if w.in_text => {
            if let Some(c) = entity(r) {
                w.push(c.encode_utf8(&mut [0; 4]));
            }
        }
        _ => {}
    })?;
    Ok(w.out)
}

/// The footnotes, `[1] text` a line; the separators Word keeps there are left out.
fn footnotes(xml: &[u8]) -> Result<String, Refused> {
    let mut out = String::new();
    let mut current: Option<(String, String)> = None;
    let mut in_text = false;
    walk(xml, |ev, _| match ev {
        Event::Start(e) if local(&e.name()) == b"footnote" => {
            let kind = attr(e, b"type");
            current = match kind.as_deref() {
                Some("separator" | "continuationSeparator" | "continuationNotice") => None,
                _ => Some((attr(e, b"id").unwrap_or_default(), String::new())),
            };
        }
        Event::Start(e) if local(&e.name()) == b"t" => in_text = true,
        Event::Start(e) | Event::Empty(e) if local(&e.name()) == b"p" => {
            if let Some((_, t)) = current.as_mut()
                && !t.is_empty()
            {
                t.push(' ');
            }
        }
        Event::End(e) if local(&e.name()) == b"t" => in_text = false,
        Event::End(e) if local(&e.name()) == b"footnote" => {
            if let Some((id, t)) = current.take() {
                let t = t.trim();
                if !t.is_empty() {
                    out.push_str(&format!("[{id}] {t}\n"));
                }
            }
        }
        Event::Text(t) if in_text => {
            if let Some((_, s)) = current.as_mut() {
                s.push_str(&t.xml10_content());
            }
        }
        Event::GeneralRef(r) if in_text => {
            if let (Some((_, s)), Some(c)) = (current.as_mut(), entity(r)) {
                s.push(c);
            }
        }
        _ => {}
    })?;
    Ok(out)
}

// ---------------------------------------------------------------------------------------
// Slides

/// Each slide in presentation order, `--- slide N ---`, its text, then `Notes:` and its
/// notes.
fn pptx(bytes: &[u8]) -> Result<(String, TextIndex, FileFacts), Refused> {
    let mut zip = open_zip(bytes)?;
    let pres = entry(&mut zip, "ppt/presentation.xml")?.ok_or(Refused::from(Failed::Damaged))?;
    let mut ids = Vec::new();
    walk(&pres, |ev, _| {
        if let Event::Start(e) | Event::Empty(e) = ev
            && local(&e.name()) == b"sldId"
            && let Some(id) = attr(e, b"r:id")
        {
            ids.push(id);
        }
    })?;
    let rels = match entry(&mut zip, "ppt/_rels/presentation.xml.rels")? {
        Some(r) => relationships(&r)?,
        None => HashMap::new(),
    };
    let mut body = String::new();
    let mut parts = Vec::new();
    let mut n = 0u32;
    for id in ids {
        let Some((target, _)) = rels.get(&id) else {
            continue;
        };
        let path = resolve("ppt", target);
        let Some(slide) = entry(&mut zip, &path)? else {
            continue;
        };
        n += 1;
        parts.push(IndexPart {
            start: body.len() as u64,
            line: text::count_lines(&body) + 1,
            name: None,
            rows: None,
        });
        body.push_str(&format!("--- slide {n} ---\n"));
        let text = drawing_text(&slide)?;
        if !text.is_empty() {
            body.push_str(&text);
            body.push('\n');
        }
        // Its notes, through the slide's own relationships.
        let (dir, file) = path.rsplit_once('/').unwrap_or(("", &path));
        let notes_rels = entry(&mut zip, &format!("{dir}/_rels/{file}.rels"))?;
        let notes_target = match notes_rels {
            Some(r) => relationships(&r)?
                .into_values()
                .find(|(_, kind)| kind.ends_with("/notesSlide"))
                .map(|(t, _)| resolve(dir, &t)),
            None => None,
        };
        if let Some(notes_path) = notes_target
            && let Some(notes) = entry(&mut zip, &notes_path)?
        {
            let notes = drawing_text(&notes)?;
            if !notes.is_empty() {
                body.push_str("Notes: ");
                body.push_str(&notes);
                body.push('\n');
            }
        }
    }
    let lines = text::count_lines(&body);
    let index = TextIndex {
        by: "pptx-text/1".into(),
        unit: Some(IndexUnit::Slide),
        parts,
        lines,
        bytes: body.len() as u64,
    };
    let facts = FileFacts {
        pages: Some(n),
        lines: Some(lines),
        text_bytes: Some(body.len() as u64),
        ..FileFacts::default()
    };
    Ok((body, index, facts))
}

/// `Id` to (`Target`, `Type`).
fn relationships(xml: &[u8]) -> Result<HashMap<String, (String, String)>, Refused> {
    let mut map = HashMap::new();
    walk(xml, |ev, _| {
        if let Event::Start(e) | Event::Empty(e) = ev
            && local(&e.name()) == b"Relationship"
            && let (Some(id), Some(target)) = (attr(e, b"Id"), attr(e, b"Target"))
        {
            map.insert(id, (target, attr(e, b"Type").unwrap_or_default()));
        }
    })?;
    Ok(map)
}

/// A relationship's target as a path in the archive: relative to `dir`, or absolute.
fn resolve(dir: &str, target: &str) -> String {
    if let Some(abs) = target.strip_prefix('/') {
        return abs.to_string();
    }
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for seg in target.split('/') {
        match seg {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// The text of a DrawingML part (a slide, a notes page): a line a paragraph. Fields (the
/// slide number, the date) are left out.
fn drawing_text(xml: &[u8]) -> Result<String, Refused> {
    let mut out = String::new();
    let mut para = String::new();
    let mut in_text = false;
    let mut field = 0usize;
    walk(xml, |ev, _| match ev {
        Event::Start(e) => match local(&e.name()) {
            b"t" => in_text = true,
            b"fld" => field += 1,
            b"p" => para.clear(),
            _ => {}
        },
        Event::Empty(e) if local(&e.name()) == b"br" => para.push('\n'),
        Event::End(e) => match local(&e.name()) {
            b"t" => in_text = false,
            b"fld" => field = field.saturating_sub(1),
            b"p" => {
                let t = para.trim();
                if !t.is_empty() {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(t);
                }
                para.clear();
            }
            _ => {}
        },
        Event::Text(t) if in_text && field == 0 => para.push_str(&t.xml10_content()),
        Event::GeneralRef(r) if in_text && field == 0 => {
            if let Some(c) = entity(r) {
                para.push(c);
            }
        }
        _ => {}
    })?;
    Ok(out)
}

// ---------------------------------------------------------------------------------------
// Spreadsheets

/// Each sheet's used range as CSV (RFC 4180), at most `max_rows` rows and `max_cols`
/// columns, under `--- sheet "Q3" (1,204 rows, 8 columns) ---`. Dates as ISO text,
/// formulas as their cached values; the true counts are kept.
fn sheets(
    bytes: &[u8],
    max_rows: u32,
    max_cols: u32,
) -> Result<(String, TextIndex, FileFacts), Refused> {
    if bytes.starts_with(b"PK") {
        // The caps, and every XML part's depth, before calamine reads it.
        let mut zip = open_zip(bytes)?;
        let names: Vec<String> = zip
            .file_names()
            .filter_map(Result::ok)
            .filter(|n| n.ends_with(".xml") || n.ends_with(".rels"))
            .map(|n| n.into_owned())
            .collect();
        for name in names {
            if let Some(xml) = entry(&mut zip, &name)? {
                walk(&xml, |_, _| {})?;
            }
        }
    }
    let mut book = calamine::open_workbook_auto_from_rs(Cursor::new(bytes)).map_err(damaged)?;
    let names = book.sheet_names();
    let mut body = String::new();
    let mut parts = Vec::new();
    let mut longest = 0u32;
    for name in &names {
        let Ok(range) = book.worksheet_range(name) else {
            continue;
        };
        let (rows, cols) = range.get_size();
        let (rows, cols) = (
            u32::try_from(rows).unwrap_or(u32::MAX),
            u32::try_from(cols).unwrap_or(u32::MAX),
        );
        longest = longest.max(rows);
        parts.push(IndexPart {
            start: body.len() as u64,
            line: text::count_lines(&body) + 1,
            name: Some(name.clone()),
            rows: Some(rows),
        });
        body.push_str(&format!(
            "--- sheet \"{}\" ({} {}, {} {}) ---\n",
            name.replace('"', "'"),
            low_view::format::count(rows),
            if rows == 1 { "row" } else { "rows" },
            low_view::format::count(cols),
            if cols == 1 { "column" } else { "columns" },
        ));
        for row in range.rows().take(max_rows as usize) {
            let cells: Vec<String> = row.iter().take(max_cols as usize).map(cell).collect();
            body.push_str(&cells.join(","));
            body.push('\n');
        }
    }
    if parts.is_empty() {
        return Err(Failed::Damaged.into());
    }
    let lines = text::count_lines(&body);
    let sheets = u32::try_from(parts.len()).unwrap_or(u32::MAX);
    let index = TextIndex {
        by: "sheet-csv/1".into(),
        unit: Some(IndexUnit::Sheet),
        parts,
        lines,
        bytes: body.len() as u64,
    };
    let facts = FileFacts {
        sheets: Some(sheets),
        rows: Some(longest),
        lines: Some(lines),
        text_bytes: Some(body.len() as u64),
        ..FileFacts::default()
    };
    Ok((body, index, facts))
}

/// One cell as CSV: quoted when it holds a comma, a quote or a line end.
fn cell(d: &Data) -> String {
    let s = match d {
        Data::Empty => return String::new(),
        Data::Int(i) => i.to_string(),
        Data::Float(f) => number(*f),
        Data::String(s) | Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
        Data::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
        Data::DateTime(dt) => {
            let is_1904 = format!("{dt:?}").contains("is_1904: true");
            if dt.is_duration() {
                duration(dt.as_f64())
            } else {
                excel_date(dt.as_f64(), is_1904)
            }
        }
        Data::Error(e) => e.to_string(),
    };
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

fn number(f: f64) -> String {
    if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 {
        format!("{}", f as i64)
    } else {
        format!("{f}")
    }
}

/// An Excel serial date as ISO text: `2026-11-30`, or `2026-11-30T09:15:00` with a time.
pub(crate) fn excel_date(serial: f64, is_1904: bool) -> String {
    if !serial.is_finite() || serial < 0.0 || serial > 3_000_000.0 {
        return number(serial);
    }
    let days = serial.floor() as i64;
    let secs = ((serial - serial.floor()) * 86_400.0).round() as i64;
    let (mut days, secs) = if secs >= 86_400 {
        (days + 1, secs - 86_400)
    } else {
        (days, secs)
    };
    // Days from 1970-01-01 to the system's day zero: 1899-12-30, or 1904-01-01.
    days += if is_1904 { -24_107 } else { -25_569 };
    let (y, m, d) = civil(days);
    if secs == 0 {
        format!("{y:04}-{m:02}-{d:02}")
    } else {
        format!(
            "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}",
            secs / 3600,
            secs / 60 % 60,
            secs % 60
        )
    }
}

fn duration(days: f64) -> String {
    let secs = (days * 86_400.0).round() as i64;
    format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

/// The civil date of a day count from 1970-01-01 (Howard Hinnant's algorithm).
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excel_dates_are_iso_text() {
        assert_eq!(excel_date(46_356.0, false), "2026-11-30");
        assert_eq!(
            excel_date(46_356.385_416_666_7, false),
            "2026-11-30T09:15:00"
        );
        assert_eq!(excel_date(1.0, true), "1904-01-02");
        assert_eq!(duration(1.5), "36:00:00");
    }

    #[test]
    fn cells_are_quoted_as_rfc_4180_says() {
        assert_eq!(cell(&Data::String("a,b".into())), "\"a,b\"");
        assert_eq!(
            cell(&Data::String("say \"hi\"".into())),
            "\"say \"\"hi\"\"\""
        );
        assert_eq!(cell(&Data::Float(3.0)), "3");
        assert_eq!(cell(&Data::Float(2.5)), "2.5");
        assert_eq!(cell(&Data::Bool(true)), "TRUE");
    }

    #[test]
    fn paths_resolve_as_relationships_say() {
        assert_eq!(resolve("ppt", "slides/slide1.xml"), "ppt/slides/slide1.xml");
        assert_eq!(
            resolve("ppt/slides", "../notesSlides/notesSlide1.xml"),
            "ppt/notesSlides/notesSlide1.xml"
        );
        assert_eq!(
            resolve("ppt", "/ppt/slides/slide2.xml"),
            "ppt/slides/slide2.xml"
        );
    }

    #[test]
    fn deep_xml_and_doctypes_are_refused() {
        let deep = format!("{}{}", "<a>".repeat(300), "</a>".repeat(300));
        assert!(walk(deep.as_bytes(), |_, _| {}).is_err());
        let ok = format!("{}{}", "<a>".repeat(200), "</a>".repeat(200));
        assert!(walk(ok.as_bytes(), |_, _| {}).is_ok());
        let dtd = r#"<?xml version="1.0"?><!DOCTYPE x [<!ENTITY a "aaaa">]><x>&a;</x>"#;
        assert!(walk(dtd.as_bytes(), |_, _| {}).is_err());
    }
}
