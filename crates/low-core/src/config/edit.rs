//! Small edits to `config.toml` that keep the user's comments and layout: new sections are
//! appended as text, and the result must parse before it replaces the file.

use super::{ConfigError, Paths, parse};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Added {
    /// Registered under this id (the requested one, or with a `-2`, `-3`... suffix).
    New(String),
    /// A model with this path was already configured under this id.
    Existing(String),
}

fn quote(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

/// The `[[local.models]]` block for a model file.
pub fn local_model_block(id: &str, path: &Path, source: Option<&str>) -> String {
    let mut b = format!(
        "[[local.models]]\nid = {}\npath = {}\n",
        quote(id),
        quote(&path.to_string_lossy())
    );
    if let Some(s) = source {
        b.push_str(&format!("source = {}\n", quote(s)));
    }
    b
}

fn io_err(path: &Path, source: std::io::Error) -> ConfigError {
    ConfigError::Io {
        path: path.display().to_string(),
        source,
    }
}

/// The real file behind `config.toml`, so a symlink into a dotfiles repo stays a symlink.
fn real_target(file: &Path) -> PathBuf {
    low_types::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf())
}

fn write_atomic(file: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = file.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, text)?;
    if let Ok(meta) = std::fs::metadata(file) {
        let _ = std::fs::set_permissions(&tmp, meta.permissions());
    }
    std::fs::rename(&tmp, file)
}

/// Add a local model to the user config, unless one with the same path exists.
pub fn add_local_model(
    paths: &Paths,
    id: &str,
    model_path: &Path,
    source: Option<&str>,
) -> Result<Added, ConfigError> {
    let file = real_target(&paths.config_file());
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(io_err(&file, e)),
    };
    let cfg = parse(&text, &file)?;
    if let Some(m) = cfg.local.models.iter().find(|m| m.path == model_path) {
        return Ok(Added::Existing(m.id.clone()));
    }
    let mut unique = id.to_string();
    let mut n = 2;
    while cfg.local_model(&unique).is_some() {
        unique = format!("{id}-{n}");
        n += 1;
    }
    let mut new_text = text.clone();
    if new_text.is_empty() {
        new_text.push_str("# LOW configuration. See docs/config.md for every setting.\n");
    } else if !new_text.ends_with('\n') {
        new_text.push('\n');
    }
    new_text.push('\n');
    new_text.push_str(&local_model_block(&unique, model_path, source));
    let check = parse(&new_text, &file)?;
    if check.local_model(&unique).map(|m| m.path.as_path()) != Some(model_path) {
        return Err(ConfigError::Parse {
            path: file.display().to_string(),
            message: "the new [[local.models]] entry did not apply; add it by hand".into(),
        });
    }
    write_atomic(&file, &new_text).map_err(|e| io_err(&file, e))?;
    Ok(Added::New(unique))
}

fn read_or_empty(file: &Path) -> Result<String, ConfigError> {
    match std::fs::read_to_string(file) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(io_err(file, e)),
    }
}

fn is_header(line: &str) -> bool {
    line.trim_start().starts_with('[')
}

/// `[a.b]` -> `a.b`; array-of-tables headers never match a plain table name.
fn header_name(line: &str) -> Option<String> {
    let t = line.trim();
    let t = t.split('#').next().unwrap_or(t).trim();
    if t.starts_with("[[") {
        return None;
    }
    t.strip_prefix('[')?
        .strip_suffix(']')
        .map(|s| s.split('.').map(str::trim).collect::<Vec<_>>().join("."))
}

fn key_of(line: &str) -> Option<&str> {
    let t = line.trim_start();
    if t.starts_with('#') || t.starts_with('[') {
        return None;
    }
    t.split_once('=').map(|(k, _)| k.trim().trim_matches('"'))
}

/// The offset just past the string that opens at `b[i]`. `None` for a string that does
/// not end on its line, and for multi-line strings, which these edits do not follow.
fn skip_string(b: &[u8], i: usize) -> Option<usize> {
    let q = b[i];
    if b.get(i + 1) == Some(&q) && b.get(i + 2) == Some(&q) {
        return None;
    }
    let mut j = i + 1;
    while j < b.len() {
        match b[j] {
            b'\\' if q == b'"' => j += 2,
            b'\n' => return None,
            c if c == q => return Some(j + 1),
            _ => j += 1,
        }
    }
    None
}

/// The trailing ` # comment` of a `key = value` line (with the space before it), so a
/// new value can keep it.
fn trailing_comment(line: &str) -> &str {
    let b = line.as_bytes();
    let Some(mut i) = line.find('=').map(|i| i + 1) else {
        return "";
    };
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => match skip_string(b, i) {
                Some(end) => i = end,
                None => return "",
            },
            b'#' => return &line[line[..i].trim_end().len()..],
            _ => i += 1,
        }
    }
    ""
}

/// The lines `start..end` of `[table]` (after its header), or of the top level.
fn section(lines: &[String], table: Option<&str>) -> Option<(usize, usize)> {
    match table {
        None => Some((
            0,
            lines
                .iter()
                .position(|l| is_header(l))
                .unwrap_or(lines.len()),
        )),
        Some(t) => lines
            .iter()
            .position(|l| header_name(l).as_deref() == Some(t))
            .map(|h| {
                let end = lines[h + 1..]
                    .iter()
                    .position(|l| is_header(l))
                    .map_or(lines.len(), |p| h + 1 + p);
                (h + 1, end)
            }),
    }
}

/// A key as TOML writes it: bare when it can be, quoted otherwise (`"app.palette"`).
fn toml_key(key: &str) -> String {
    let bare = !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if bare { key.to_string() } else { quote(key) }
}

/// `text` with `key = value` set at the top level (`table = None`) or in `[table]`. A
/// line that already sets it keeps its indentation and its trailing comment.
fn with_value(text: &str, table: Option<&str>, key: &str, value: &toml::Value) -> String {
    let line = format!("{} = {value}", toml_key(key));
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let Some((start, end)) = section(&lines, table) else {
        // A new table at the end of the file.
        let mut out = text.to_string();
        if !out.is_empty() {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push('\n');
        }
        out.push_str(&format!("[{}]\n{line}\n", table.unwrap_or_default()));
        return out;
    };
    if let Some(i) = (start..end).find(|&i| key_of(&lines[i]) == Some(key)) {
        let old = &lines[i];
        let indent = &old[..old.len() - old.trim_start().len()];
        lines[i] = format!("{indent}{line}{}", trailing_comment(old));
    } else {
        let mut at = end;
        while at > start && lines[at - 1].trim().is_empty() {
            at -= 1;
        }
        let before_header = at < lines.len() && is_header(&lines[at]);
        lines.insert(at, line);
        if before_header {
            lines.insert(at + 1, String::new());
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Set `key = value` at the top level of config.toml (`table = None`) or in `[table]`,
/// keeping everything else as it is. The file must parse afterwards, or nothing changes.
pub fn set_value(
    paths: &Paths,
    table: Option<&str>,
    key: &str,
    value: toml::Value,
) -> Result<(), ConfigError> {
    let file = paths.config_file();
    let check_file = real_target(&file);
    set_value_in(
        &file,
        table,
        key,
        value,
        "# LOW configuration. See docs/config.md for every setting.\n",
        |text| parse(text, &check_file).map(drop),
    )
}

/// [`set_value`] in any TOML settings file (a project's `.low/settings.local.toml`): a
/// missing file, and its folder, are made, the file starting with `new_file`; `check`
/// (the file's schema) must accept the result, or nothing is written.
pub fn set_value_in(
    file: &Path,
    table: Option<&str>,
    key: &str,
    value: toml::Value,
    new_file: &str,
    check: impl FnOnce(&str) -> Result<(), ConfigError>,
) -> Result<(), ConfigError> {
    let file = real_target(file);
    let text = read_or_empty(&file)?;
    let mut new_text = with_value(&text, table, key, &value);
    if text.is_empty() {
        new_text = format!("{new_file}{new_text}");
    }
    let bad = |message: String| ConfigError::Parse {
        path: file.display().to_string(),
        message,
    };
    let doc: toml::Table = toml::from_str(&new_text).map_err(|e| bad(e.to_string()))?;
    let mut t = &doc;
    for part in table.into_iter().flat_map(|t| t.split('.')) {
        t = t
            .get(part)
            .and_then(toml::Value::as_table)
            .ok_or_else(|| bad(format!("could not set {key}; edit the file by hand")))?;
    }
    if t.get(key) != Some(&value) {
        return Err(bad(format!("could not set {key}; edit the file by hand")));
    }
    check(&new_text)?;
    write_atomic(&file, &new_text).map_err(|e| io_err(&file, e))
}

/// [`set_value`] with a string.
pub fn set_string(
    paths: &Paths,
    table: Option<&str>,
    key: &str,
    value: &str,
) -> Result<(), ConfigError> {
    set_value(paths, table, key, toml::Value::String(value.to_string()))
}

/// `[a.b]` and `[[a.b]]` -> `a.b`.
fn any_header_name(line: &str) -> Option<String> {
    let t = line.trim();
    let t = t.split('#').next().unwrap_or(t).trim();
    let inner = t
        .strip_prefix("[[")
        .and_then(|s| s.strip_suffix("]]"))
        .or_else(|| t.strip_prefix('[').and_then(|s| s.strip_suffix(']')))?;
    Some(
        inner
            .split('.')
            .map(|s| s.trim().trim_matches('"'))
            .collect::<Vec<_>>()
            .join("."),
    )
}

/// The lines `first..=last` that `key = value` takes in the lines `start..end`, the value
/// running on when it is an array or a multi-line string. `Err` when it does not end.
fn key_span(
    text: &str,
    lines: &[String],
    (start, end): (usize, usize),
    key: &str,
) -> Result<Option<(usize, usize)>, ()> {
    let Some(i) = (start..end).find(|&i| key_of(&lines[i]) == Some(key)) else {
        return Ok(None);
    };
    let line_start: usize = text.split_inclusive('\n').take(i).map(str::len).sum();
    let b = text.as_bytes();
    let mut at = line_start + lines[i].find('=').ok_or(())? + 1;
    while b.get(at).is_some_and(|c| *c == b' ' || *c == b'\t') {
        at += 1;
    }
    let close = match b.get(at) {
        Some(b'[') => array_end(b, at).ok_or(())?.0,
        Some(&q @ (b'"' | b'\'')) if b.get(at + 1) == Some(&q) && b.get(at + 2) == Some(&q) => {
            let delim = &text[at..at + 3];
            at + 3 + text[at + 3..].find(delim).ok_or(())?
        }
        _ => at,
    };
    Ok(Some((i, text[..close].matches('\n').count())))
}

/// The lines joined again, two blank lines where something was taken out made one, and
/// none left at the end.
fn join_lines(mut lines: Vec<String>) -> String {
    let mut i = 1;
    while i < lines.len() {
        if lines[i].trim().is_empty() && lines[i - 1].trim().is_empty() {
            lines.remove(i);
        } else {
            i += 1;
        }
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    if lines.is_empty() {
        return String::new();
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// `text` without `key` (and its value, over as many lines as it takes) at the top level
/// (`table = None`) or in `[table]`. The key may have dots of its own: `[keys]`'s
/// `"app.palette"`. Every other line stays, comments included; a missing key changes
/// nothing. `Err` when its value cannot be followed to its end.
pub fn unset_in(text: &str, table: Option<&str>, key: &str) -> Result<String, String> {
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    let Some(span) = section(&lines, table) else {
        return Ok(text.to_string());
    };
    match key_span(text, &lines, span, key) {
        Err(()) => Err(format!("could not take out {key}; edit the file by hand")),
        Ok(None) => Ok(text.to_string()),
        Ok(Some((first, last))) => {
            let mut lines = lines;
            lines.drain(first..=last);
            Ok(join_lines(lines))
        }
    }
}

/// `text` without the table `name` (`providers.work-proxy`): its header and keys, and the
/// tables under it. Comments and blank lines just before the next table are that table's,
/// and stay.
fn unset_table(text: &str, name: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let under = format!("{name}.");
    let mut changed = false;
    while let Some(h) = lines
        .iter()
        .position(|l| any_header_name(l).is_some_and(|n| n == name || n.starts_with(&under)))
    {
        let mut end = lines[h + 1..]
            .iter()
            .position(|l| is_header(l))
            .map_or(lines.len(), |p| h + 1 + p);
        while end > h + 1 && {
            let t = lines[end - 1].trim();
            t.is_empty() || t.starts_with('#')
        } {
            end -= 1;
        }
        lines.drain(h..end);
        changed = true;
    }
    if changed {
        join_lines(lines)
    } else {
        text.to_string()
    }
}

/// `text` without the dotted `key`: a key of a table (`default_effort`, `local.port`), or
/// a whole table and the tables under it (`providers.work-proxy`). Comments and layout
/// are kept; a key that is not there changes nothing. `Err` when a value cannot be
/// followed to its end.
pub fn unset(text: &str, key: &str) -> Result<String, String> {
    let (table, last) = match key.rsplit_once('.') {
        Some((t, k)) => (Some(t), k),
        None => (None, key),
    };
    let out = unset_in(text, table, last)?;
    if out != text {
        return Ok(out);
    }
    Ok(unset_table(text, key))
}

/// Edit config.toml with `edit` so that `path` (tables, then a key) is gone and nothing
/// else changed. The result must parse and match the schema; otherwise nothing is
/// written. A path that is not in the file is no error, and nothing is written.
fn write_unset(
    paths: &Paths,
    path: &[&str],
    edit: impl FnOnce(&str) -> Result<String, String>,
) -> Result<(), ConfigError> {
    let file = real_target(&paths.config_file());
    let check_file = file.clone();
    write_unset_in(&file, path, edit, |text| parse(text, &check_file).map(drop))
}

/// [`write_unset`] in any TOML settings file, checked by `check`.
fn write_unset_in(
    file: &Path,
    path: &[&str],
    edit: impl FnOnce(&str) -> Result<String, String>,
    check: impl FnOnce(&str) -> Result<(), ConfigError>,
) -> Result<(), ConfigError> {
    let file = real_target(file);
    let text = read_or_empty(&file)?;
    let bad = |message: String| ConfigError::Parse {
        path: file.display().to_string(),
        message,
    };
    let mut expected: toml::Table = toml::from_str(&text).map_err(|e| bad(e.to_string()))?;
    let Some((last, tables)) = path.split_last() else {
        return Ok(());
    };
    let mut t = &mut expected;
    for part in tables {
        match t.get_mut(*part).and_then(toml::Value::as_table_mut) {
            Some(next) => t = next,
            None => return Ok(()),
        }
    }
    if t.remove(*last).is_none() {
        return Ok(());
    }
    let key = path.join(".");
    let cannot = || bad(format!("could not take out {key}; edit the file by hand"));
    let new_text = edit(&text).map_err(bad)?;
    let new_doc: toml::Table = toml::from_str(&new_text).map_err(|e| bad(e.to_string()))?;
    if pruned(new_doc) != pruned(expected) {
        return Err(cannot());
    }
    check(&new_text)?;
    write_atomic(&file, &new_text).map_err(|e| io_err(&file, e))
}

/// `doc` without its empty tables, which read as nothing set: `[providers]` with no table
/// left under it is the same as none.
fn pruned(doc: toml::Table) -> toml::Table {
    doc.into_iter()
        .filter_map(|(k, v)| match v {
            toml::Value::Table(t) => {
                let t = pruned(t);
                (!t.is_empty()).then_some((k, toml::Value::Table(t)))
            }
            v => Some((k, v)),
        })
        .collect()
}

/// Take the dotted `key` out of config.toml, or a whole table ([`unset`]), keeping
/// comments and layout. A key that is not there is no error.
pub fn unset_key(paths: &Paths, key: &str) -> Result<(), ConfigError> {
    let parts: Vec<&str> = key.split('.').collect();
    write_unset(paths, &parts, |t| unset(t, key))
}

/// [`unset_key`] in any TOML settings file (a project's `.low/settings.local.toml`),
/// checked by `check`. A file or key that is not there is no error.
pub fn unset_key_in(
    file: &Path,
    key: &str,
    check: impl FnOnce(&str) -> Result<(), ConfigError>,
) -> Result<(), ConfigError> {
    let parts: Vec<&str> = key.split('.').collect();
    write_unset_in(file, &parts, |t| unset(t, key), check)
}

/// The line (from 1) where `key` is set in the TOML `text`: a dotted key of a table
/// (`context.warn_pct`), or a table's own header (`mcp.servers.files`), or the header of
/// the nth entry, from 0, of an array of tables (`hooks.pre_tool_use[1]`, the second
/// `[[hooks.pre_tool_use]]`; without a number, the first), or, for a key not set, the
/// header of its table. `None` when neither is in the text.
pub fn line_in(text: &str, key: &str) -> Option<u32> {
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    let at = |i: usize| u32::try_from(i + 1).ok();
    // The headers of an array of tables: `[[hooks.pre_tool_use]]`.
    let entries = |name: &str| -> Vec<usize> {
        let name: Vec<&str> = name.split('.').collect();
        (0..lines.len())
            .filter(|&i| {
                let t = lines[i].trim();
                let t = t.split('#').next().unwrap_or(t).trim();
                t.strip_prefix("[[")
                    .and_then(|t| t.strip_suffix("]]"))
                    .is_some_and(|t| t.split('.').map(str::trim).eq(name.iter().copied()))
            })
            .collect()
    };
    if let Some((name, n)) = key
        .strip_suffix(']')
        .and_then(|k| k.rsplit_once('['))
        .and_then(|(name, n)| Some((name, n.trim().parse::<usize>().ok()?)))
    {
        return entries(name).get(n).copied().and_then(at);
    }
    // A table's header (`[mcp.servers.files]`), or an array of tables' first.
    if let Some(i) = lines
        .iter()
        .position(|l| header_name(l).as_deref() == Some(key))
        .or_else(|| entries(key).first().copied())
    {
        return at(i);
    }
    let (table, last) = match key.rsplit_once('.') {
        Some((t, k)) => (Some(t), k),
        None => (None, key),
    };
    let (start, end) = section(&lines, table)?;
    if let Some(i) = (start..end).find(|&i| key_of(&lines[i]) == Some(last)) {
        return at(i);
    }
    // The table's header, when the key is not set in it.
    table.and_then(|_| start.checked_sub(1)).and_then(at)
}

/// Take `key` of `[table]` out of config.toml, a key that may have dots of its own
/// (`[keys]`'s `"app.palette"`), keeping comments and layout.
pub fn unset_in_table(paths: &Paths, table: &str, key: &str) -> Result<(), ConfigError> {
    let mut parts: Vec<&str> = table.split('.').collect();
    parts.push(key);
    write_unset(paths, &parts, |t| unset_in(t, Some(table), key))
}

/// The array whose `[` is at `b[open]`: the offset of its `]`, and where its last item (or
/// a comma after it) ends, with whether that is a comma (`None` for an empty array).
fn array_end(b: &[u8], open: usize) -> Option<(usize, Option<(usize, bool)>)> {
    let mut depth = 0usize;
    let mut last = None;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => {
                i = skip_string(b, i)?;
                last = Some((i, false));
                continue;
            }
            b'#' => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some((i, last));
                }
                last = Some((i + 1, false));
            }
            b',' if depth == 1 => last = Some((i + 1, true)),
            c if c.is_ascii_whitespace() => {}
            _ => last = Some((i + 1, false)),
        }
        i += 1;
    }
    None
}

/// `text` with `item` added at the end of the array `key` in `[table]` (or the key, or the
/// table, added when there is none), keeping comments and layout: a one-line array stays on
/// one line, and a multi-line one gets a line of its own. `None` when `key` holds anything
/// but an array that ends.
fn with_list_item(text: &str, table: &str, key: &str, item: &toml::Value) -> Option<String> {
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    let at = section(&lines, Some(table))
        .and_then(|(start, end)| (start..end).find(|&i| key_of(&lines[i]) == Some(key)));
    let Some(line) = at else {
        let list = toml::Value::Array(vec![item.clone()]);
        return Some(with_value(text, Some(table), key, &list));
    };
    let line_start: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
    let b = text.as_bytes();
    let mut open = line_start + lines[line].find('=')? + 1;
    while b.get(open).is_some_and(|c| *c == b' ' || *c == b'\t') {
        open += 1;
    }
    if b.get(open) != Some(&b'[') {
        return None;
    }
    let (close, last) = array_end(b, open)?;
    let after = |(end, comma): (usize, bool)| -> (usize, String) {
        (end, format!("{}{item}", if comma { " " } else { ", " }))
    };
    let close_line = text[..close].rfind('\n').map_or(0, |i| i + 1);
    let mut inserts: Vec<(usize, String)> = Vec::new();
    if close_line <= open || !text[close_line..close].trim().is_empty() {
        // `]` follows the items on its line.
        inserts.push(match last {
            Some(l) => after(l),
            None => (close, item.to_string()),
        });
    } else {
        // `]` on a line of its own: the item goes on a new line above it, indented like the
        // last item.
        let indent_of = |at: usize| {
            let s = text[..at].rfind('\n').map_or(0, |i| i + 1);
            let l = &text[s..];
            (s, &l[..l.len() - l.trim_start().len()])
        };
        let indent = match last {
            Some((end, _)) if indent_of(end).0 > open => indent_of(end).1.to_string(),
            _ => format!("{}  ", indent_of(close).1),
        };
        inserts.push((close_line, format!("{indent}{item},\n")));
        if let Some((end, false)) = last {
            inserts.push((end, ",".into()));
        }
    }
    let mut out = text.to_string();
    for (at, s) in inserts {
        out.insert_str(at, &s);
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    Some(out)
}

/// `doc` with the value at the dotted `table` path and `key` replaced by `value`.
fn with_entry(mut doc: toml::Table, table: &str, key: &str, value: toml::Value) -> toml::Table {
    let mut t = &mut doc;
    for part in table.split('.') {
        let next = t
            .entry(part)
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if !next.is_table() {
            *next = toml::Value::Table(toml::Table::new());
        }
        t = next.as_table_mut().expect("a table");
    }
    t.insert(key.to_string(), value);
    doc
}

fn entry<'a>(doc: &'a toml::Table, table: &str, key: &str) -> Option<&'a toml::Value> {
    let mut t = doc;
    for part in table.split('.') {
        t = t.get(part)?.as_table()?;
    }
    t.get(key)
}

/// Add `item` to the list of strings `key` in `[table]` of the TOML file `file`, keeping
/// the file's comments and layout. A missing file is created, starting with `new_file`.
/// `Ok(false)` when the item is already listed. The file must parse before and after, the
/// edit must change nothing but that list, and `check` (the file's schema) must accept the
/// result; otherwise nothing is written.
pub fn add_to_list(
    file: &Path,
    table: &str,
    key: &str,
    item: &str,
    new_file: &str,
    check: impl FnOnce(&str) -> Result<(), ConfigError>,
) -> Result<bool, ConfigError> {
    let file = real_target(file);
    let text = read_or_empty(&file)?;
    let bad = |message: String| ConfigError::Parse {
        path: file.display().to_string(),
        message,
    };
    let doc: toml::Table = toml::from_str(&text).map_err(|e| bad(e.to_string()))?;
    let mut list = match entry(&doc, table, key) {
        None => Vec::new(),
        Some(toml::Value::Array(a)) => a.clone(),
        Some(_) => return Err(bad(format!("`{key}` in [{table}] is not a list"))),
    };
    let item = toml::Value::String(item.to_string());
    if list.contains(&item) {
        return Ok(false);
    }
    let start = if text.trim().is_empty() {
        new_file.to_string()
    } else {
        text.clone()
    };
    let cannot = || {
        bad(format!(
            "could not add to `{key}` in [{table}]; edit the file by hand"
        ))
    };
    let new_text = with_list_item(&start, table, key, &item).ok_or_else(cannot)?;
    let new_doc: toml::Table = toml::from_str(&new_text).map_err(|e| bad(e.to_string()))?;
    list.push(item);
    if new_doc != with_entry(doc, table, key, toml::Value::Array(list)) {
        return Err(cannot());
    }
    check(&new_text)?;
    write_atomic(&file, &new_text).map_err(|e| io_err(&file, e))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(tag: &str) -> Paths {
        let home = std::env::temp_dir().join(format!("low-edit-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None)
    }

    #[test]
    fn appends_models_and_keeps_comments() {
        let p = paths("append");
        std::fs::create_dir_all(&p.config).unwrap();
        let original = "# my settings\ndefault_model = \"local/a\" # keep me\n\n[local]\ngpu_headroom_mib = 2048\n";
        std::fs::write(p.config_file(), original).unwrap();

        let a = Path::new("/models/a.gguf");
        assert_eq!(
            add_local_model(&p, "a", a, Some("https://huggingface.co/o/r")).unwrap(),
            Added::New("a".into())
        );
        // Same file again: nothing changes.
        assert_eq!(
            add_local_model(&p, "a", a, None).unwrap(),
            Added::Existing("a".into())
        );
        // Same id, different file: a suffix keeps ids unique.
        assert_eq!(
            add_local_model(&p, "a", Path::new("/models/other/a.gguf"), None).unwrap(),
            Added::New("a-2".into())
        );
        let text = std::fs::read_to_string(p.config_file()).unwrap();
        assert!(text.starts_with(original), "{text}");
        let cfg = super::super::load_user(&p).unwrap();
        assert_eq!(cfg.local.gpu_headroom_mib, 2048);
        assert_eq!(cfg.local.models.len(), 2);
        assert_eq!(
            cfg.local_model("a").unwrap().source.as_deref(),
            Some("https://huggingface.co/o/r")
        );
        let _ = std::fs::remove_dir_all(p.config.parent().unwrap());
    }

    #[test]
    fn creates_the_file_and_refuses_to_break_it() {
        let p = paths("create");
        assert!(matches!(
            add_local_model(&p, "m", Path::new("/m.gguf"), None).unwrap(),
            Added::New(_)
        ));
        assert!(
            super::super::load_user(&p)
                .unwrap()
                .local_model("m")
                .is_some()
        );

        // An inline `models = []` cannot take an appended [[local.models]].
        std::fs::write(p.config_file(), "[local]\nmodels = []\n").unwrap();
        assert!(add_local_model(&p, "m", Path::new("/m.gguf"), None).is_err());
        assert_eq!(
            std::fs::read_to_string(p.config_file()).unwrap(),
            "[local]\nmodels = []\n"
        );
        let _ = std::fs::remove_dir_all(p.config.parent().unwrap());
    }

    #[test]
    fn sets_values_in_place() {
        let s = |v: &str| toml::Value::String(v.into());
        // Top level: inserted after leading comments, before the first table.
        let t = "# hello\n\n[local]\ngpu_headroom_mib = 2048\n";
        let out = with_value(t, None, "default_model", &s("local/a"));
        assert_eq!(
            out,
            "# hello\ndefault_model = \"local/a\"\n\n[local]\ngpu_headroom_mib = 2048\n"
        );
        // Replaced, not duplicated.
        let out2 = with_value(&out, None, "default_model", &s("anthropic/x"));
        assert_eq!(out2.matches("default_model").count(), 1);
        assert!(out2.contains("default_model = \"anthropic/x\""));
        // Inside an existing table, and a new table at the end.
        let out3 = with_value(
            &out2,
            Some("local"),
            "server_binary",
            &s("/bin/llama-server"),
        );
        assert!(
            out3.contains(
                "[local]\ngpu_headroom_mib = 2048\nserver_binary = \"/bin/llama-server\"\n"
            )
        );
        let out4 = with_value(
            &out3,
            Some("providers.lab"),
            "type",
            &s("openai-compatible"),
        );
        assert!(
            out4.ends_with("\n[providers.lab]\ntype = \"openai-compatible\"\n"),
            "{out4}"
        );
        // A [[local.models]] entry is not the [local] table.
        let t = "[[local.models]]\nid = \"m\"\npath = \"/m.gguf\"\n";
        let out5 = with_value(t, Some("local"), "port", &toml::Value::Integer(8090));
        assert!(out5.ends_with("\n[local]\nport = 8090\n"), "{out5}");
    }

    #[test]
    fn set_value_writes_and_validates() {
        let p = paths("set");
        set_value(
            &p,
            None,
            "default_model",
            toml::Value::String("local/m".into()),
        )
        .unwrap();
        set_value(
            &p,
            Some("ui"),
            "frontend",
            toml::Value::String("gui".into()),
        )
        .unwrap();
        let cfg = super::super::load_user(&p).unwrap();
        assert_eq!(cfg.default_model.as_deref(), Some("local/m"));
        assert_eq!(cfg.ui.frontend, super::super::Frontend::Gui);
        // A value the schema rejects leaves the file alone.
        let before = std::fs::read_to_string(p.config_file()).unwrap();
        assert!(
            set_value(
                &p,
                Some("ui"),
                "frontend",
                toml::Value::String("hologram".into())
            )
            .is_err()
        );
        assert_eq!(std::fs::read_to_string(p.config_file()).unwrap(), before);
        let _ = std::fs::remove_dir_all(p.config.parent().unwrap());
    }

    #[test]
    fn a_changed_value_keeps_its_comment_and_indent() {
        let s = |v: &str| toml::Value::String(v.into());
        let t = "[app]\n  density = \"comfortable\"   # roomy # really\nwrap_code = true\n";
        assert_eq!(
            with_value(t, Some("app"), "density", &s("compact")),
            "[app]\n  density = \"compact\"   # roomy # really\nwrap_code = true\n"
        );
        // A `#` inside a string is not a comment.
        let t = "[ui]\ntheme = \"#1 theme\" # mine\n";
        assert_eq!(
            with_value(t, Some("ui"), "theme", &s("low-light")),
            "[ui]\ntheme = \"low-light\" # mine\n"
        );
        let t = "[ui]\ntheme = 'it''s # here'\n";
        assert_eq!(
            with_value(t, Some("ui"), "theme", &s("x")),
            "[ui]\ntheme = \"x\"\n"
        );
    }

    #[test]
    fn every_app_and_ui_key_is_set_in_place() {
        use super::super::{
            Config, DefaultView, Density, LowMemory, NotifyConfig, OnStart, SendKey, TextScale,
            ToolSteps,
        };
        let p = paths("app-keys");
        std::fs::create_dir_all(&p.config).unwrap();
        let original = "# my settings\ndefault_model = \"local/a\" # keep me\n\n[app]\n# how it looks\ndensity = \"comfortable\" # the default\n";
        std::fs::write(p.config_file(), original).unwrap();
        let s = |v: &str| toml::Value::String(v.into());
        let b = toml::Value::Boolean;
        let cases = [
            (None, "default_effort", s("high")),
            (Some("ui"), "follow_system", b(true)),
            (Some("ui"), "theme_light", s("paper")),
            (Some("ui"), "theme_dark", s("ink")),
            (Some("app"), "default_view", s("terminal")),
            (Some("app"), "on_start", s("new")),
            (Some("app"), "send_key", s("mod_enter")),
            (Some("app"), "density", s("compact")),
            (Some("app"), "text_scale", toml::Value::Integer(110)),
            (Some("app"), "wide_transcript", b(true)),
            (Some("app"), "tool_steps", s("each")),
            (Some("app"), "wrap_code", b(true)),
            (Some("app"), "reduce_motion", b(true)),
            (Some("app"), "low_memory", s("off")),
            (Some("app.notify"), "finished", b(false)),
            (Some("app.notify"), "needs_user", b(false)),
            (Some("app.notify"), "failed", b(false)),
            (Some("app.notify"), "downloads", b(false)),
            (Some("app.notify"), "background_only", b(false)),
            (Some("app.notify"), "sound", b(true)),
        ];
        // Twice: the second time every key is replaced where it is.
        for _ in 0..2 {
            for (table, key, value) in &cases {
                set_value(&p, *table, key, value.clone()).unwrap();
            }
        }
        let text = std::fs::read_to_string(p.config_file()).unwrap();
        for kept in [
            "# my settings\n",
            "# keep me\n",
            "# how it looks\n",
            "# the default\n",
        ] {
            assert!(text.contains(kept), "{kept}: {text}");
        }
        for (_, key, _) in &cases {
            let set = text.lines().filter(|l| l.starts_with(&format!("{key} = ")));
            assert_eq!(set.count(), 1, "{key}: {text}");
        }
        let cfg = super::super::load_user(&p).unwrap();
        let mut want = Config {
            default_model: Some("local/a".into()),
            default_effort: Some(low_types::ReasoningLevel::High),
            ..Config::default()
        };
        want.ui.follow_system = true;
        want.ui.theme_light = "paper".into();
        want.ui.theme_dark = "ink".into();
        let a = &mut want.app;
        a.default_view = DefaultView::Terminal;
        a.on_start = OnStart::New;
        a.send_key = SendKey::ModEnter;
        a.density = Density::Compact;
        a.text_scale = TextScale::new(110).unwrap();
        a.wide_transcript = true;
        a.tool_steps = ToolSteps::Each;
        a.wrap_code = true;
        a.reduce_motion = true;
        a.low_memory = LowMemory::Off;
        a.notify = NotifyConfig {
            finished: false,
            needs_user: false,
            failed: false,
            downloads: false,
            background_only: false,
            sound: true,
        };
        assert_eq!(cfg, want);

        // Values outside the choices leave the file as it was.
        for (table, key, value) in [
            (Some("app"), "text_scale", toml::Value::Integer(105)),
            (Some("app"), "density", s("dense")),
            (Some("app.notify"), "sound", s("loud")),
            (None, "default_effort", s("extreme")),
        ] {
            assert!(set_value(&p, table, key, value).is_err(), "{key}");
        }
        assert_eq!(std::fs::read_to_string(p.config_file()).unwrap(), text);
        let _ = std::fs::remove_dir_all(p.config.parent().unwrap());
    }

    #[test]
    fn list_items_are_added_where_the_list_is() {
        let item = toml::Value::String("edit(*)".into());
        let add = |t: &str| with_list_item(t, "permissions", "allow", &item).unwrap();
        // One line stays one line, with its comment.
        assert_eq!(
            add("[permissions]\nallow = [\"a\"] # mine\n"),
            "[permissions]\nallow = [\"a\", \"edit(*)\"] # mine\n"
        );
        assert_eq!(
            add("[permissions]\nallow = []\n"),
            "[permissions]\nallow = [\"edit(*)\"]\n"
        );
        assert_eq!(
            add("[permissions]\nallow = [\"a\",]\n"),
            "[permissions]\nallow = [\"a\", \"edit(*)\"]\n"
        );
        // Several lines: a line of its own, indented like the others, with the comma the
        // last item lacked; comments with `]`, `,` and `#` in them are left alone.
        assert_eq!(
            add(
                "[permissions]\nallow = [\n    \"bash(cargo test*)\", # tests [all], fine\n    \"fetch(domain:docs.rs)\" # docs\n]\ndeny = []\n"
            ),
            "[permissions]\nallow = [\n    \"bash(cargo test*)\", # tests [all], fine\n    \"fetch(domain:docs.rs)\", # docs\n    \"edit(*)\",\n]\ndeny = []\n"
        );
        assert_eq!(
            add("[permissions]\nallow = [\n  \"a\",\n]\n"),
            "[permissions]\nallow = [\n  \"a\",\n  \"edit(*)\",\n]\n"
        );
        assert_eq!(
            add("[permissions]\nallow = [\n  # nothing yet\n]\n"),
            "[permissions]\nallow = [\n  # nothing yet\n  \"edit(*)\",\n]\n"
        );
        assert_eq!(
            add("[permissions]\nallow = [\n  \"a\",\n  \"b\" ]\n"),
            "[permissions]\nallow = [\n  \"a\",\n  \"b\", \"edit(*)\" ]\n"
        );
        // Strings holding brackets and quotes.
        assert_eq!(
            add("[permissions]\nallow = ['x]#', \"y\\\"]\"]\n"),
            "[permissions]\nallow = ['x]#', \"y\\\"]\", \"edit(*)\"]\n"
        );
        // No list, no table.
        assert_eq!(
            add("[permissions]\ndeny = [\"x\"]\n"),
            "[permissions]\ndeny = [\"x\"]\nallow = [\"edit(*)\"]\n"
        );
        assert_eq!(
            add("# rules\n"),
            "# rules\n\n[permissions]\nallow = [\"edit(*)\"]\n"
        );
        // Not a list.
        assert!(
            with_list_item(
                "[permissions]\nallow = \"x\"\n",
                "permissions",
                "allow",
                &item
            )
            .is_none()
        );
        assert!(
            with_list_item("[permissions]\nallow = [\n", "permissions", "allow", &item).is_none()
        );
    }

    #[test]
    fn add_to_list_writes_once_and_refuses_what_it_cannot_follow() {
        let p = paths("list");
        let file = p.config.join("rules.toml");
        let ok = |_: &str| Ok(());
        assert!(add_to_list(&file, "permissions", "allow", "edit(*)", "# new\n", ok).unwrap());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "# new\n\n[permissions]\nallow = [\"edit(*)\"]\n"
        );
        assert!(!add_to_list(&file, "permissions", "allow", "edit(*)", "", ok).unwrap());
        assert!(add_to_list(&file, "permissions", "allow", "bash(ls*)", "", ok).unwrap());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "# new\n\n[permissions]\nallow = [\"edit(*)\", \"bash(ls*)\"]\n"
        );
        // A refusing schema, a value that is not a list, a file that does not parse: no write.
        let before = std::fs::read_to_string(&file).unwrap();
        let no = |_: &str| {
            Err(ConfigError::Parse {
                path: String::new(),
                message: "no".into(),
            })
        };
        assert!(add_to_list(&file, "permissions", "allow", "x", "", no).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        for bad in [
            "[permissions]\nallow = \"x\"\n",
            "[permissions\nallow = [\n",
        ] {
            std::fs::write(&file, bad).unwrap();
            assert!(
                add_to_list(&file, "permissions", "allow", "x", "", ok).is_err(),
                "{bad}"
            );
            assert_eq!(std::fs::read_to_string(&file).unwrap(), bad);
        }
        let _ = std::fs::remove_dir_all(p.config.parent().unwrap());
    }

    /// A config.toml as people write them: comments above and beside keys, a list over
    /// several lines, a custom server with its headers, and a `[keys]` table.
    const COMMENTED: &str = "# My LOW settings.\n\
default_model = \"local/a\" # the usual one\n\
default_effort = \"high\" # think hard\n\
\n\
[local]\n\
# A fixed port for my firewall.\n\
port = 8080\n\
gpu_headroom_mib = 2048 # leave some\n\
\n\
[permissions]\n\
allow = [\n\
  \"read\", # always\n\
  \"bash(cargo test*)\",\n\
]\n\
deny = [\"bash(rm -rf*)\"]\n\
\n\
# The office proxy.\n\
[providers.work-proxy]\n\
type = \"openai-compatible\"\n\
base_url = \"http://proxy:8080/v1\"\n\
\n\
[providers.work-proxy.headers]\n\
x-team = \"core\"\n\
\n\
# My own server, kept.\n\
[providers.lab]\n\
type = \"openai-compatible\"\n\
base_url = \"http://lab:1234/v1\"\n\
\n\
[keys]\n\
# Palette on one chord.\n\
\"app.palette\" = \"cmd+shift+p\"\n\
\"turn.stop\" = [] # never\n";

    #[test]
    fn unset_takes_out_a_key_or_a_table_and_keeps_every_comment() {
        let out = unset(COMMENTED, "default_effort").unwrap();
        assert_eq!(
            out,
            COMMENTED.replace("default_effort = \"high\" # think hard\n", "")
        );
        let out = unset(COMMENTED, "local.port").unwrap();
        assert_eq!(out, COMMENTED.replace("port = 8080\n", ""));
        assert!(out.contains("# A fixed port for my firewall.\ngpu_headroom_mib"));
        // A list over several lines goes whole; its neighbours stay.
        let out = unset(COMMENTED, "permissions.allow").unwrap();
        assert!(
            out.contains("[permissions]\ndeny = [\"bash(rm -rf*)\"]\n"),
            "{out}"
        );
        assert!(!out.contains("cargo test"));
        // A whole table, with the tables under it; the next table's comment stays.
        let out = unset(COMMENTED, "providers.work-proxy").unwrap();
        assert!(
            !out.contains("work-proxy") && !out.contains("x-team"),
            "{out}"
        );
        assert!(out.contains("# The office proxy.\n\n# My own server, kept.\n[providers.lab]\n"));
        assert!(out.contains("base_url = \"http://lab:1234/v1\"\n"));
        // A key with dots of its own, in `[keys]`.
        let out = unset_in(COMMENTED, Some("keys"), "app.palette").unwrap();
        assert!(out.ends_with("[keys]\n# Palette on one chord.\n\"turn.stop\" = [] # never\n"));
        let out = unset_in(COMMENTED, Some("keys"), "turn.stop").unwrap();
        assert!(
            out.ends_with("\"app.palette\" = \"cmd+shift+p\"\n"),
            "{out}"
        );
        // Not there: nothing changes.
        for key in ["context.warn_pct", "providers.nothing", "ui"] {
            assert_eq!(unset(COMMENTED, key).unwrap(), COMMENTED, "{key}");
        }
        // Every result still reads.
        for key in [
            "default_effort",
            "local.port",
            "permissions.allow",
            "providers.work-proxy",
        ] {
            let out = unset(COMMENTED, key).unwrap();
            assert!(toml::from_str::<toml::Table>(&out).is_ok(), "{key}:\n{out}");
        }
        // A value that does not end is not guessed at.
        assert!(unset("[permissions]\nallow = [\n\"read\",\n", "permissions.allow").is_err());
    }

    #[test]
    fn unset_writes_the_file_only_when_exactly_that_key_went() {
        let p = paths("unset");
        std::fs::create_dir_all(&p.config).unwrap();
        std::fs::write(p.config_file(), COMMENTED).unwrap();
        let read = || std::fs::read_to_string(p.config_file()).unwrap();
        unset_key(&p, "default_effort").unwrap();
        unset_key(&p, "providers.work-proxy").unwrap();
        unset_in_table(&p, "keys", "app.palette").unwrap();
        let text = read();
        assert!(text.starts_with(
            "# My LOW settings.\ndefault_model = \"local/a\" # the usual one\n\n[local]\n"
        ));
        let cfg = super::super::load_user(&p).unwrap();
        assert_eq!(cfg.default_effort, None);
        assert!(!cfg.providers.contains_key("work-proxy"));
        assert!(cfg.providers.contains_key("lab"));
        assert!(!cfg.keys.contains_key("app.palette"));
        assert!(cfg.keys["turn.stop"].chords().is_empty());
        // Not there: no error, and the file is as it was.
        unset_key(&p, "default_effort").unwrap();
        unset_key(&p, "providers.nothing").unwrap();
        assert_eq!(read(), text);
        // A key set another way than these edits follow is refused, and nothing changes.
        std::fs::write(p.config_file(), "local.port = 8080\n").unwrap();
        assert!(unset_key(&p, "local.port").is_err());
        assert_eq!(read(), "local.port = 8080\n");
        let _ = std::fs::remove_dir_all(p.config.parent().unwrap());
    }

    #[test]
    fn keys_with_dots_are_written_quoted() {
        let s = |v: &str| toml::Value::String(v.into());
        let out = with_value("", Some("keys"), "app.palette", &s("cmd+shift+p"));
        assert_eq!(out, "[keys]\n\"app.palette\" = \"cmd+shift+p\"\n");
        let out = with_value(&out, Some("keys"), "app.palette", &s("cmd+j"));
        assert_eq!(out, "[keys]\n\"app.palette\" = \"cmd+j\"\n");
        let doc: toml::Table = toml::from_str(&out).unwrap();
        assert_eq!(doc["keys"]["app.palette"].as_str(), Some("cmd+j"));
    }
}
