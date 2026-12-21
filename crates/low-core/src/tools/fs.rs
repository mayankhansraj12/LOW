//! `read`, `write` and `glob`.

use super::{
    Profile, Tool, ToolCx, ToolError, ToolOutput, display, parse_input, resolve, str_field,
};
use async_trait::async_trait;
use low_types::{PreviewKind, ToolKind, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const MAX_LINE_CHARS: usize = 500;
const MAX_READ_BYTES: u64 = 20 * 1024 * 1024;

fn is_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8000).any(|&b| b == 0)
}

/// The kind of image `head` (a file's first bytes) starts, by its signature: the image
/// types every route that reads images takes.
pub fn image_kind(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("PNG")
    } else if head.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("JPEG")
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some("GIF")
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some("WebP")
    } else {
        None
    }
}

/// The first bytes of `path`, enough for [`image_kind`].
fn head_of(path: &Path) -> Vec<u8> {
    use std::io::Read as _;
    let mut head = vec![0u8; 16];
    let n = std::fs::File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .unwrap_or(0);
    head.truncate(n);
    head
}

fn truncate_line(line: &str) -> String {
    if line.chars().count() <= MAX_LINE_CHARS {
        return line.to_string();
    }
    let kept: String = line.chars().take(MAX_LINE_CHARS).collect();
    format!("{kept}… [+{} chars]", line.chars().count() - MAX_LINE_CHARS)
}

pub struct Read;

#[derive(Deserialize)]
struct ReadIn {
    path: String,
    #[serde(default)]
    offset: Option<usize>,
    #[serde(default)]
    limit: Option<usize>,
}

#[async_trait]
impl Tool for Read {
    fn name(&self) -> &'static str {
        "read"
    }
    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }
    fn spec(&self, profile: Profile) -> ToolSpec {
        let description = match profile {
            Profile::Lean => {
                "Read a text file with line numbers. For big files pass offset and limit (1-based lines). \
                 An image file is shown as the image."
            }
            Profile::Full => {
                "Read a text file, returned with line numbers. Large files are returned in windows: \
                 pass `offset` (1-based first line) and `limit` (number of lines) to page through them. \
                 Read only the part you need; re-reading an unchanged range returns a short note instead of the text. \
                 An image file (PNG, JPEG, GIF, WebP) is returned as the image, so you can look at it, \
                 where the model reads images."
            }
        };
        ToolSpec {
            name: "read".into(),
            description: description.into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "File path, relative to the working directory"},
                    "offset": {"type": "integer", "description": "First line to read (1-based)"},
                    "limit": {"type": "integer", "description": "Number of lines to read"}
                },
                "required": ["path"]
            }),
        }
    }
    fn paths(&self, input: &Value, cwd: &Path) -> Vec<PathBuf> {
        vec![resolve(cwd, str_field(input, "path"))]
    }
    async fn run(&self, input: Value, cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        let a: ReadIn = parse_input(
            &input,
            r#"{"path": "src/main.rs", "offset": 1, "limit": 150}"#,
        )?;
        let path = cx.resolve(&a.path);
        let shown = display(&path, &cx.cwd);
        let md = std::fs::metadata(&path).map_err(|_| {
            ToolError::Invalid(format!("no such file: {shown} (use glob to find files)"))
        })?;
        if md.is_dir() {
            let mut names: Vec<String> = std::fs::read_dir(&path)?
                .flatten()
                .map(|e| {
                    let n = e.file_name().to_string_lossy().into_owned();
                    if e.path().is_dir() {
                        format!("{n}/")
                    } else {
                        n
                    }
                })
                .collect();
            names.sort();
            let total = names.len();
            names.truncate(cx.list_limit * 2);
            let mut text = format!(
                "{shown} is a directory ({total} entries):\n{}",
                names.join("\n")
            );
            if total > names.len() {
                text.push_str(&format!(
                    "\n… {} more (use glob to filter)",
                    total - names.len()
                ));
            }
            return Ok(ToolOutput::ok(text).with_detail(format!("{total} entries")));
        }
        // An image: the engine sends it as the image where the model reads images.
        if let Some(kind) = image_kind(&head_of(&path)) {
            cx.mark_read(&path);
            return Ok(ToolOutput {
                image: Some(path.clone()),
                ..ToolOutput::ok(format!("{shown} is a {kind} image ({} bytes).", md.len()))
                    .with_detail("image")
            });
        }
        if md.len() > MAX_READ_BYTES {
            return Err(ToolError::Invalid(format!(
                "{shown} is {} MB; too large to read (use grep to search it)",
                md.len() / 1_000_000
            )));
        }
        let bytes = std::fs::read(&path)?;
        if is_binary(&bytes) {
            return Ok(ToolOutput::ok(format!(
                "{shown} is a binary file ({} bytes); not shown.",
                bytes.len()
            )));
        }
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        let total = lines.len();
        cx.mark_read(&path);
        if total == 0 {
            return Ok(ToolOutput::ok(format!("{shown} is empty.")).with_detail("empty"));
        }
        let start = a.offset.unwrap_or(1).max(1);
        if start > total {
            return Err(ToolError::Invalid(format!(
                "{shown} has only {total} lines"
            )));
        }
        let limit = a.limit.unwrap_or(cx.read_lines).clamp(1, 2000);
        let end = (start + limit - 1).min(total);

        // Re-reading an unchanged range: a stub instead of the same text again.
        let stamp = super::FileStamp::of(&path);
        let key = (path.clone(), start, end);
        {
            let mut st = cx.state.lock().unwrap();
            if let (Some((seen, call)), Some(now)) = (st.reads.get(&key), &stamp)
                && seen == now
            {
                return Ok(ToolOutput::ok(format!(
                    "Lines {start}-{end} of {shown} are unchanged since your earlier read ({call}); not repeated."
                ))
                .with_detail("unchanged")
                .with_lines(start, end, total));
            }
            if let Some(s) = stamp.clone() {
                st.reads.insert(key, (s, cx.call_id.clone()));
            }
        }

        let mut out = String::with_capacity((end - start + 1) * 40);
        for (i, line) in lines[start - 1..end].iter().enumerate() {
            out.push_str(&format!("{:>6}\t{}\n", start + i, truncate_line(line)));
        }
        if end < total {
            out.push_str(&format!(
                "… {} more lines (showing {start}-{end} of {total}). Continue with offset={}.",
                total - end,
                end + 1
            ));
        } else if start > 1 {
            out.push_str(&format!("(lines {start}-{end} of {total})"));
        }
        Ok(ToolOutput::ok(out)
            .with_detail(format!("{} of {total} lines", end - start + 1))
            .with_lines(start, end, total))
    }
}

pub struct Write;

#[derive(Deserialize)]
struct WriteIn {
    path: String,
    content: String,
}

fn line_delta(old: &str, new: &str) -> (usize, usize) {
    let diff = similar::TextDiff::from_lines(old, new);
    let mut add = 0;
    let mut del = 0;
    for change in diff.iter_all_changes() {
        match change.tag() {
            similar::ChangeTag::Insert => add += 1,
            similar::ChangeTag::Delete => del += 1,
            similar::ChangeTag::Equal => {}
        }
    }
    (add, del)
}

/// A unified diff capped at `max_lines` lines.
pub(crate) fn unified_diff(old: &str, new: &str, name: &str, max_lines: usize) -> String {
    let diff = similar::TextDiff::from_lines(old, new);
    let text = diff
        .unified_diff()
        .context_radius(2)
        .header(name, name)
        .to_string();
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() <= max_lines {
        return text;
    }
    let mut out = lines[..max_lines].join("\n");
    out.push_str(&format!(
        "\n… diff truncated ({} more lines)",
        lines.len() - max_lines
    ));
    out
}

#[async_trait]
impl Tool for Write {
    fn name(&self) -> &'static str {
        "write"
    }
    fn kind(&self) -> ToolKind {
        ToolKind::Edit
    }
    fn spec(&self, profile: Profile) -> ToolSpec {
        let description = match profile {
            Profile::Lean => {
                "Create a file or replace its whole content. Read existing files first. Prefer edit for small changes."
            }
            Profile::Full => {
                "Create a new file or overwrite an existing one with `content`. An existing file must have been \
                 read first and be unchanged since. For changes to part of a file, use `edit` instead."
            }
        };
        ToolSpec {
            name: "write".into(),
            description: description.into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "File path"},
                    "content": {"type": "string", "description": "Full new file content"}
                },
                "required": ["path", "content"]
            }),
        }
    }
    fn paths(&self, input: &Value, cwd: &Path) -> Vec<PathBuf> {
        vec![resolve(cwd, str_field(input, "path"))]
    }
    fn preview(&self, input: &Value, cx: &ToolCx) -> Option<(PreviewKind, String)> {
        let path = cx.resolve(str_field(input, "path"));
        let new = str_field(input, "content");
        match std::fs::read_to_string(&path) {
            Ok(old) => Some((
                PreviewKind::Diff,
                unified_diff(&old, new, &display(&path, &cx.cwd), 60),
            )),
            Err(_) => {
                let head: Vec<&str> = new.lines().take(40).collect();
                Some((
                    PreviewKind::Text,
                    format!(
                        "new file, {} lines\n{}",
                        new.lines().count(),
                        head.join("\n")
                    ),
                ))
            }
        }
    }
    async fn run(&self, input: Value, cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        let a: WriteIn = parse_input(&input, r#"{"path": "notes.md", "content": "..."}"#)?;
        let path = cx.resolve(&a.path);
        let shown = display(&path, &cx.cwd);
        cx.require_fresh_read(&path)?;
        let old = std::fs::read_to_string(&path).ok();
        cx.snapshot(&path)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, &a.content)?;
        cx.mark_read(&path);
        let n = a.content.lines().count();
        Ok(match old {
            Some(old) => {
                let (add, del) = line_delta(&old, &a.content);
                ToolOutput::ok(format!("Updated {shown} (+{add} −{del} lines, {n} total)."))
                    .with_detail(format!("+{add} −{del}"))
            }
            None => ToolOutput::ok(format!("Created {shown} ({n} lines)."))
                .with_detail(format!("{n} lines")),
        })
    }
}

pub struct Glob;

#[derive(Deserialize)]
struct GlobIn {
    pattern: String,
    #[serde(default)]
    path: Option<String>,
}

pub(crate) fn walker(base: &Path) -> ignore::Walk {
    ignore::WalkBuilder::new(base)
        .hidden(true)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .parents(true)
        .follow_links(false)
        .build()
}

#[async_trait]
impl Tool for Glob {
    fn name(&self) -> &'static str {
        "glob"
    }
    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }
    fn spec(&self, profile: Profile) -> ToolSpec {
        let description = match profile {
            Profile::Lean => {
                "Find files by name pattern, e.g. **/*.rs or src/*.ts. Newest first. Respects .gitignore."
            }
            Profile::Full => {
                "Find files whose path matches a glob pattern (e.g. `**/*.rs`, `src/**/test_*.py`). A pattern \
                 without `/` matches file names at any depth. Results are sorted by modification time, newest \
                 first, and respect .gitignore."
            }
        };
        ToolSpec {
            name: "glob".into(),
            description: description.into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "pattern": {"type": "string", "description": "Glob pattern"},
                    "path": {"type": "string", "description": "Directory to search (default: working directory)"}
                },
                "required": ["pattern"]
            }),
        }
    }
    fn paths(&self, input: &Value, cwd: &Path) -> Vec<PathBuf> {
        vec![resolve(
            cwd,
            input.get("path").and_then(Value::as_str).unwrap_or("."),
        )]
    }
    async fn run(&self, input: Value, cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        let a: GlobIn = parse_input(&input, r#"{"pattern": "**/*.rs"}"#)?;
        let base = cx.resolve(a.path.as_deref().unwrap_or("."));
        let pattern = if a.pattern.contains('/') {
            a.pattern.clone()
        } else {
            format!("**/{}", a.pattern)
        };
        let matcher = globset::GlobBuilder::new(&pattern)
            .literal_separator(true)
            .build()
            .map_err(|e| ToolError::Invalid(format!("bad glob `{}`: {e}", a.pattern)))?
            .compile_matcher();
        let mut found: Vec<(SystemTime, PathBuf)> = Vec::new();
        for entry in walker(&base).flatten() {
            if cx.cancel.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            if !entry.file_type().is_some_and(|t| t.is_file()) {
                continue;
            }
            let p = entry.path();
            let rel = p.strip_prefix(&base).unwrap_or(p);
            if matcher.is_match(rel) {
                let mtime = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                found.push((mtime, p.to_path_buf()));
            }
        }
        let total = found.len();
        if total == 0 {
            return Ok(
                ToolOutput::ok(format!("No files match {}.", a.pattern)).with_detail("0 files")
            );
        }
        found.sort_by(|x, y| y.0.cmp(&x.0).then_with(|| x.1.cmp(&y.1)));
        found.truncate(cx.list_limit * 2);
        let mut out: Vec<String> = found.iter().map(|(_, p)| display(p, &cx.cwd)).collect();
        if total > found.len() {
            out.push(format!(
                "… {total} matches in total; showing the {} most recently modified.",
                found.len()
            ));
        }
        Ok(ToolOutput::ok(out.join("\n")).with_detail(format!("{total} files")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testutil::{cx, tempdir};

    #[tokio::test]
    async fn read_windows_numbers_and_dedups() {
        let d = tempdir("read");
        let body: String = (1..=300).map(|i| format!("line {i}\n")).collect();
        std::fs::write(d.join("a.txt"), body).unwrap();
        let c = cx(&d);
        let out = Read
            .run(json!({"path": "a.txt", "limit": 10}), &c)
            .await
            .unwrap();
        assert!(out.text.starts_with("     1\tline 1\n"));
        assert!(out.text.contains("Continue with offset=11"));
        let again = Read
            .run(json!({"path": "a.txt", "limit": 10}), &c)
            .await
            .unwrap();
        assert!(again.text.contains("unchanged since your earlier read"));
        let tail = Read
            .run(json!({"path": "a.txt", "offset": 295}), &c)
            .await
            .unwrap();
        assert!(tail.text.contains("   300\tline 300"));
    }

    #[tokio::test]
    async fn read_hands_an_image_file_to_the_engine_and_says_what_it_is() {
        assert_eq!(image_kind(b"\x89PNG\r\n\x1a\n\0\0"), Some("PNG"));
        assert_eq!(image_kind(&[0xff, 0xd8, 0xff, 0xe0]), Some("JPEG"));
        assert_eq!(image_kind(b"GIF89a.."), Some("GIF"));
        assert_eq!(image_kind(b"RIFF\0\0\0\0WEBPVP8 "), Some("WebP"));
        assert_eq!(image_kind(b"RIFF\0\0\0\0WAVEfmt "), None);
        assert_eq!(image_kind(b"plain text"), None);

        let d = tempdir("image");
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&[0u8; 56]);
        std::fs::write(d.join("shot.png"), &png).unwrap();
        let c = cx(&d);
        let out = Read.run(json!({"path": "shot.png"}), &c).await.unwrap();
        assert_eq!(out.text, "shot.png is a PNG image (64 bytes).");
        assert_eq!(out.image, Some(d.join("shot.png")));
        assert_eq!(out.detail.as_deref(), Some("image"));
        // Any other binary file is still only named.
        std::fs::write(d.join("blob.bin"), [0u8, 1, 2, 3]).unwrap();
        let out = Read.run(json!({"path": "blob.bin"}), &c).await.unwrap();
        assert!(out.text.contains("is a binary file (4 bytes); not shown."));
        assert_eq!(out.image, None);
    }

    #[tokio::test]
    async fn write_requires_a_fresh_read_of_existing_files() {
        let d = tempdir("write");
        std::fs::write(d.join("x.rs"), "old\n").unwrap();
        let c = cx(&d);
        let err = Write
            .run(json!({"path": "x.rs", "content": "new\n"}), &c)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("read x.rs before"));
        Read.run(json!({"path": "x.rs"}), &c).await.unwrap();
        let ok = Write
            .run(json!({"path": "x.rs", "content": "new\nmore\n"}), &c)
            .await
            .unwrap();
        assert!(ok.text.contains("Updated x.rs (+2 −1"));
        assert_eq!(c.state.lock().unwrap().changes.len(), 1);
        let created = Write
            .run(json!({"path": "dir/new.txt", "content": "hi\n"}), &c)
            .await
            .unwrap();
        assert!(created.text.contains("Created dir/new.txt"));
    }

    #[tokio::test]
    async fn glob_finds_files_and_respects_gitignore() {
        let d = tempdir("glob");
        std::fs::create_dir_all(d.join("src/deep")).unwrap();
        std::fs::create_dir_all(d.join("target")).unwrap();
        std::fs::write(d.join(".gitignore"), "target/\n").unwrap();
        std::fs::write(d.join("src/a.rs"), "").unwrap();
        std::fs::write(d.join("src/deep/b.rs"), "").unwrap();
        std::fs::write(d.join("target/c.rs"), "").unwrap();
        // `ignore` only honours .gitignore inside a git repo unless told otherwise.
        std::fs::create_dir_all(d.join(".git")).unwrap();
        let out = Glob.run(json!({"pattern": "*.rs"}), &cx(&d)).await.unwrap();
        assert!(out.text.contains("src/a.rs"));
        assert!(out.text.contains("src/deep/b.rs"));
        assert!(!out.text.contains("target/c.rs"));
    }
}
