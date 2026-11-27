//! `grep`: regex search over the workspace, respecting .gitignore.

use super::fs::walker;
use super::{
    Profile, Tool, ToolCx, ToolError, ToolOutput, display, parse_input, resolve, str_field,
};
use async_trait::async_trait;
use low_types::{ToolKind, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

pub struct Grep;

#[derive(Deserialize)]
struct GrepIn {
    pattern: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    glob: Option<String>,
    /// files (default), content or count
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    context: Option<usize>,
    #[serde(default)]
    ignore_case: Option<bool>,
    #[serde(default)]
    limit: Option<usize>,
}

#[async_trait]
impl Tool for Grep {
    fn name(&self) -> &'static str {
        "grep"
    }
    fn kind(&self) -> ToolKind {
        ToolKind::ReadOnly
    }
    fn spec(&self, profile: Profile) -> ToolSpec {
        let description = match profile {
            Profile::Lean => {
                "Search file contents with a regex. mode: files (default, lists matching files), content (matching lines), count."
            }
            Profile::Full => {
                "Search file contents with a regular expression (Rust regex syntax). `mode` is `files` \
                 (default: matching files with match counts), `content` (matching lines as path:line: text, with \
                 optional `context` lines) or `count`. Filter files with `glob` (e.g. `*.rs`). Respects .gitignore."
            }
        };
        ToolSpec {
            name: "grep".into(),
            description: description.into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "pattern": {"type": "string", "description": "Regular expression"},
                    "path": {"type": "string", "description": "File or directory to search"},
                    "glob": {"type": "string", "description": "Only search files matching this glob"},
                    "mode": {"type": "string", "enum": ["files", "content", "count"]},
                    "context": {"type": "integer", "description": "Lines of context in content mode"},
                    "ignore_case": {"type": "boolean"},
                    "limit": {"type": "integer", "description": "Maximum results"}
                },
                "required": ["pattern"]
            }),
        }
    }
    fn title(&self, input: &Value) -> String {
        format!("grep {}", str_field(input, "pattern"))
    }
    fn paths(&self, input: &Value, cwd: &Path) -> Vec<PathBuf> {
        vec![resolve(
            cwd,
            input.get("path").and_then(Value::as_str).unwrap_or("."),
        )]
    }
    async fn run(&self, input: Value, cx: &ToolCx) -> Result<ToolOutput, ToolError> {
        let a: GrepIn = parse_input(&input, r#"{"pattern": "fn main", "glob": "*.rs"}"#)?;
        let re = regex::RegexBuilder::new(&a.pattern)
            .case_insensitive(a.ignore_case.unwrap_or(false))
            .size_limit(10 * 1024 * 1024)
            .build()
            .map_err(|e| ToolError::Invalid(format!("bad regex: {e}")))?;
        let mode = a.mode.as_deref().unwrap_or("files");
        if !matches!(mode, "files" | "content" | "count") {
            return Err(ToolError::Invalid(
                "mode must be files, content or count".into(),
            ));
        }
        let limit = a.limit.unwrap_or(cx.list_limit).clamp(1, 1000);
        let ctx_lines = a.context.unwrap_or(0).min(10);
        let base = cx.resolve(a.path.as_deref().unwrap_or("."));
        let filter = match &a.glob {
            Some(g) => {
                let pat = if g.contains('/') {
                    g.clone()
                } else {
                    format!("**/{g}")
                };
                Some(
                    globset::GlobBuilder::new(&pat)
                        .literal_separator(true)
                        .build()
                        .map_err(|e| ToolError::Invalid(format!("bad glob: {e}")))?
                        .compile_matcher(),
                )
            }
            None => None,
        };

        let files: Vec<PathBuf> = if base.is_file() {
            vec![base.clone()]
        } else {
            walker(&base)
                .flatten()
                .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
                .map(|e| e.into_path())
                .filter(|p| {
                    filter
                        .as_ref()
                        .is_none_or(|m| m.is_match(p.strip_prefix(&base).unwrap_or(p)))
                })
                .collect()
        };

        let mut out: Vec<String> = Vec::new();
        let mut files_hit = 0usize;
        let mut matches_total = 0usize;
        let mut truncated = false;
        for path in files {
            if cx.cancel.is_cancelled() {
                return Err(ToolError::Cancelled);
            }
            if std::fs::metadata(&path)
                .map(|m| m.len() > MAX_FILE_BYTES)
                .unwrap_or(true)
            {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            if bytes.iter().take(8000).any(|&b| b == 0) {
                continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            let lines: Vec<&str> = text.lines().collect();
            let hits: Vec<usize> = lines
                .iter()
                .enumerate()
                .filter(|(_, l)| re.is_match(l))
                .map(|(i, _)| i)
                .collect();
            if hits.is_empty() {
                continue;
            }
            files_hit += 1;
            matches_total += hits.len();
            let shown = display(&path, &cx.cwd);
            match mode {
                "files" | "count" => {
                    if out.len() < limit {
                        out.push(if mode == "count" {
                            format!("{shown}: {}", hits.len())
                        } else {
                            format!(
                                "{shown} ({} match{})",
                                hits.len(),
                                if hits.len() == 1 { "" } else { "es" }
                            )
                        });
                    } else {
                        truncated = true;
                    }
                }
                _ => {
                    let mut last_printed: Option<usize> = None;
                    for &h in &hits {
                        if out.len() >= limit {
                            truncated = true;
                            break;
                        }
                        let from = h.saturating_sub(ctx_lines);
                        let to = (h + ctx_lines).min(lines.len() - 1);
                        if let Some(lp) = last_printed
                            && from > lp + 1
                            && ctx_lines > 0
                        {
                            out.push("--".into());
                        }
                        for (i, line) in lines.iter().enumerate().take(to + 1).skip(from) {
                            if last_printed.is_some_and(|lp| i <= lp) {
                                continue;
                            }
                            let sep = if i == h || re.is_match(line) {
                                ':'
                            } else {
                                '-'
                            };
                            let mut l: String = line.chars().take(300).collect();
                            if line.chars().count() > 300 {
                                l.push('…');
                            }
                            out.push(format!("{shown}{sep}{}{sep} {l}", i + 1));
                            last_printed = Some(i);
                        }
                    }
                }
            }
        }
        if files_hit == 0 {
            return Ok(
                ToolOutput::ok(format!("No matches for /{}/.", a.pattern)).with_detail("0 matches")
            );
        }
        let mut text = out.join("\n");
        if truncated {
            text.push_str(&format!(
                "\n… {matches_total} matches in {files_hit} files; showing the first {limit}. Narrow with path or glob."
            ));
        }
        Ok(ToolOutput::ok(text)
            .with_detail(format!("{matches_total} matches in {files_hit} files")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testutil::{cx, tempdir};

    #[tokio::test]
    async fn files_content_and_count_modes() {
        let d = tempdir("grep");
        std::fs::write(d.join("a.rs"), "fn main() {}\nlet x = 1;\nfn helper() {}\n").unwrap();
        std::fs::write(d.join("b.txt"), "no functions here\n").unwrap();
        let c = cx(&d);
        let files = Grep.run(json!({"pattern": "fn \\w+"}), &c).await.unwrap();
        assert_eq!(files.text, "a.rs (2 matches)");
        let content = Grep
            .run(
                json!({"pattern": "helper", "mode": "content", "context": 1}),
                &c,
            )
            .await
            .unwrap();
        assert!(content.text.contains("a.rs-2- let x = 1;"));
        assert!(content.text.contains("a.rs:3: fn helper() {}"));
        let none = Grep.run(json!({"pattern": "zzz"}), &c).await.unwrap();
        assert!(none.text.starts_with("No matches"));
        let only_txt = Grep
            .run(
                json!({"pattern": "fun", "glob": "*.txt", "mode": "count"}),
                &c,
            )
            .await
            .unwrap();
        assert_eq!(only_txt.text, "b.txt: 1");
    }
}
