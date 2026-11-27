//! `edit`: exact string replacement with an indentation-tolerant fallback.

use super::fs::unified_diff;
use super::{
    Profile, Tool, ToolCx, ToolError, ToolOutput, display, parse_input, resolve, str_field,
};
use async_trait::async_trait;
use low_types::{PreviewKind, ToolKind, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub struct Edit;

#[derive(Deserialize)]
struct EditIn {
    path: String,
    #[serde(alias = "old_string", alias = "old_str")]
    old: String,
    #[serde(alias = "new_string", alias = "new_str")]
    new: String,
    #[serde(default)]
    replace_all: bool,
}

fn indent_of(s: &str) -> &str {
    &s[..s.len() - s.trim_start().len()]
}

/// Find `old` in `content` ignoring leading/trailing whitespace on each line.
/// Returns the byte range of the matched lines and `new` re-indented to the file's indentation.
fn fuzzy_replace(
    content: &str,
    old: &str,
    new: &str,
) -> Result<Option<(usize, usize, String)>, usize> {
    let old_lines: Vec<&str> = old.lines().collect();
    if old_lines.iter().all(|l| l.trim().is_empty()) {
        return Ok(None);
    }
    let mut starts = Vec::new();
    let mut pos = 0;
    for line in content.split_inclusive('\n') {
        starts.push((pos, line.trim_end_matches(['\n', '\r'])));
        pos += line.len();
    }
    let n = old_lines.len();
    let mut hits = Vec::new();
    for i in 0..starts.len().saturating_sub(n - 1) {
        if (0..n).all(|k| starts[i + k].1.trim() == old_lines[k].trim()) {
            hits.push(i);
        }
    }
    match hits.len() {
        0 => Ok(None),
        1 => {
            let i = hits[0];
            let begin = starts[i].0;
            let last = i + n - 1;
            let end = starts[last].0 + starts[last].1.len();
            // Re-indent: map the old block's first-line indent onto the file's.
            let first_old = old_lines
                .iter()
                .find(|l| !l.trim().is_empty())
                .copied()
                .unwrap_or("");
            let first_file = starts[i..=last]
                .iter()
                .map(|s| s.1)
                .find(|l| !l.trim().is_empty())
                .unwrap_or("");
            let (from, to) = (indent_of(first_old), indent_of(first_file));
            let renewed: Vec<String> = new
                .lines()
                .map(|l| match l.strip_prefix(from) {
                    Some(rest) if !l.trim().is_empty() => format!("{to}{rest}"),
                    _ => l.to_string(),
                })
                .collect();
            Ok(Some((begin, end, renewed.join("\n"))))
        }
        k => Err(k),
    }
}

fn apply(
    content: &str,
    a: &EditIn,
    shown: &str,
) -> Result<(String, Option<&'static str>), ToolError> {
    if a.old.is_empty() {
        return Err(ToolError::Invalid(
            "`old` must not be empty (use write to create a file)".into(),
        ));
    }
    if a.old == a.new {
        return Err(ToolError::Invalid(
            "`old` and `new` are identical; nothing to change".into(),
        ));
    }
    let count = content.matches(&a.old).count();
    match count {
        0 => match fuzzy_replace(content, &a.old, &a.new) {
            Ok(Some((b, e, renewed))) => {
                let mut out = String::with_capacity(content.len() + a.new.len());
                out.push_str(&content[..b]);
                out.push_str(&renewed);
                out.push_str(&content[e..]);
                Ok((out, Some("matched ignoring indentation")))
            }
            Ok(None) => Err(ToolError::Invalid(format!(
                "`old` was not found in {shown}. Read the file again and copy the text exactly."
            ))),
            Err(k) => Err(ToolError::Invalid(format!(
                "`old` matches {k} places in {shown} (ignoring indentation); include more surrounding lines"
            ))),
        },
        1 => Ok((content.replacen(&a.old, &a.new, 1), None)),
        k if a.replace_all => Ok((
            content.replace(&a.old, &a.new),
            if k > 1 { Some("replaced all") } else { None },
        )),
        k => Err(ToolError::Invalid(format!(
            "`old` matches {k} places in {shown}; include more surrounding lines or set replace_all"
        ))),
    }
}

#[async_trait]
impl Tool for Edit {
    fn name(&self) -> &'static str {
        "edit"
    }
    fn kind(&self) -> ToolKind {
        ToolKind::Edit
    }
    fn spec(&self, profile: Profile) -> ToolSpec {
        let description = match profile {
            Profile::Lean => {
                "Replace text in a file. `old` must match the file exactly once; include a few surrounding lines. Read the file first."
            }
            Profile::Full => {
                "Replace an exact piece of text in a file. `old` must appear exactly once (include enough \
                 surrounding lines to make it unique) unless `replace_all` is true. The file must have been read \
                 first. Returns a short diff."
            }
        };
        ToolSpec {
            name: "edit".into(),
            description: description.into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "File path"},
                    "old": {"type": "string", "description": "Exact text to replace"},
                    "new": {"type": "string", "description": "Replacement text"},
                    "replace_all": {"type": "boolean", "description": "Replace every occurrence"}
                },
                "required": ["path", "old", "new"]
            }),
        }
    }
    fn title(&self, input: &Value) -> String {
        format!("edit {}", str_field(input, "path"))
    }
    fn paths(&self, input: &Value, cwd: &Path) -> Vec<PathBuf> {
        vec![resolve(cwd, str_field(input, "path"))]
    }
    fn preview(&self, input: &Value, cx: &ToolCx) -> Option<(PreviewKind, String)> {
        let a: EditIn = serde_json::from_value(input.clone()).ok()?;
        let path = cx.resolve(&a.path);
        let shown = display(&path, &cx.cwd);
        let content = std::fs::read_to_string(&path).ok()?;
        let (new_content, _) = apply(&content, &a, &shown).ok()?;
        Some((
            PreviewKind::Diff,
            unified_diff(&content, &new_content, &shown, 60),
        ))
    }
    async fn run(&self, input: Value, cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        let a: EditIn = parse_input(
            &input,
            r#"{"path": "src/lib.rs", "old": "exact text", "new": "replacement"}"#,
        )?;
        let path = cx.resolve(&a.path);
        let shown = display(&path, &cx.cwd);
        let content = std::fs::read_to_string(&path)
            .map_err(|_| ToolError::Invalid(format!("no such file: {shown}")))?;
        cx.require_fresh_read(&path)?;
        let (new_content, note) = apply(&content, &a, &shown)?;
        cx.snapshot(&path)?;
        std::fs::write(&path, &new_content)?;
        cx.mark_read(&path);
        let diff = unified_diff(&content, &new_content, &shown, 30);
        let mut text = format!("Edited {shown}.");
        if let Some(n) = note {
            text.push_str(&format!(" ({n})"));
        }
        text.push('\n');
        text.push_str(&diff);
        let changed = diff
            .lines()
            .filter(|l| {
                (l.starts_with('+') || l.starts_with('-'))
                    && !l.starts_with("+++")
                    && !l.starts_with("---")
            })
            .count();
        Ok(ToolOutput::ok(text).with_detail(format!("{changed} lines changed")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::Read;
    use crate::tools::testutil::{cx, tempdir};

    #[tokio::test]
    async fn exact_unique_and_ambiguous_edits() {
        let d = tempdir("edit");
        std::fs::write(d.join("a.rs"), "fn a() {}\nfn b() {}\nfn b() {}\n").unwrap();
        let c = cx(&d);
        Read.run(json!({"path": "a.rs"}), &c).await.unwrap();
        let ok = Edit
            .run(
                json!({"path": "a.rs", "old": "fn a() {}", "new": "fn a() { 1 }"}),
                &c,
            )
            .await
            .unwrap();
        assert!(ok.text.starts_with("Edited a.rs."));
        let err = Edit
            .run(json!({"path": "a.rs", "old": "fn b() {}", "new": "x"}), &c)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("matches 2 places"));
        let all = Edit
            .run(json!({"path": "a.rs", "old_string": "fn b() {}", "new_string": "fn c() {}", "replace_all": true}), &c)
            .await
            .unwrap();
        assert!(all.text.contains("replaced all"));
        assert_eq!(
            std::fs::read_to_string(d.join("a.rs")).unwrap(),
            "fn a() { 1 }\nfn c() {}\nfn c() {}\n"
        );
    }

    #[tokio::test]
    async fn indentation_tolerant_fallback_reindents() {
        let d = tempdir("edit-fuzzy");
        std::fs::write(
            d.join("p.py"),
            "def f():\n        x = 1\n        return x\n",
        )
        .unwrap();
        let c = cx(&d);
        Read.run(json!({"path": "p.py"}), &c).await.unwrap();
        let ok = Edit
            .run(json!({"path": "p.py", "old": "    x = 1\n    return x", "new": "    x = 2\n    return x * 2"}), &c)
            .await
            .unwrap();
        assert!(ok.text.contains("matched ignoring indentation"));
        assert_eq!(
            std::fs::read_to_string(d.join("p.py")).unwrap(),
            "def f():\n        x = 2\n        return x * 2\n"
        );
    }

    #[tokio::test]
    async fn edit_refuses_stale_files() {
        let d = tempdir("edit-stale");
        std::fs::write(d.join("s.txt"), "one\n").unwrap();
        let c = cx(&d);
        Read.run(json!({"path": "s.txt"}), &c).await.unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(d.join("s.txt"), "one two\n").unwrap();
        let err = Edit
            .run(json!({"path": "s.txt", "old": "one", "new": "1"}), &c)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("changed since you read it"));
    }
}
