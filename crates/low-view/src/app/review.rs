//! The Review tab's own state (plan-frontier 5.2, ui-spec.md 6.1.5 and 6.9): which hunks
//! the user kept, the line comments not yet sent, review mode, and the words both apps
//! show. The changes themselves are on disk and the engine's (`Op::RevertHunks`,
//! `Op::RevertFile`); this is only what the user noted about them.
//!
//! The comment message is fixed by `tests/fixtures/ui/review-message.json`, which the Mac
//! app's port must also match, as are the hunk keys and the summary words.
//!
//! Seam S3: the formatter, the hunk key, the words and the reducer are here; the EGUI-I lane
//! owns this file from now on and draws the tab from it.

use super::action::Effect;
use super::model::AppModel;
use low_types::SessionId;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// The first line of the message "Send n comments to LOW" sends.
pub const MESSAGE_HEAD: &str = "Review comments:";

/// A quoted line is cut to this many characters, with "…".
pub const QUOTE_CHARS: usize = 80;

/// Which side of the diff a comment's lines are on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    /// The file as it is now: added and context lines, by their new numbers.
    #[default]
    New,
    /// Lines the session removed, by their old numbers: "(removed)" in the message.
    Old,
}

/// A line comment, kept as a draft until the user sends them all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewComment {
    /// As the Review tab shows it: relative to the session's folder, or absolute.
    pub path: String,
    /// The first line it is on, numbered on its `side`.
    pub line: u32,
    /// The last line, when it is on more than one ("C" with lines selected).
    pub end: Option<u32>,
    pub side: Side,
    /// The text of the first line, quoted in the message (trimmed, cut at [`QUOTE_CHARS`]).
    pub code: String,
    /// What the user wrote.
    pub text: String,
}

impl ReviewComment {
    /// Where it is, as the message names it: `src/lexer.rs:43`, `src/lexer.rs:40-47`,
    /// `src/lexer.rs:43 (removed)`.
    pub fn place(&self) -> String {
        let lines = match self.end {
            Some(end) if end > self.line => format!("{}-{end}", self.line),
            _ => self.line.to_string(),
        };
        let removed = if self.side == Side::Old {
            " (removed)"
        } else {
            ""
        };
        format!("{}:{lines}{removed}", self.path)
    }
}

/// The one message "Send n comments to LOW" sends, from the drafts in the order given (the
/// Review tab keeps them in file order, then by line). Empty when there are none.
///
/// ```text
/// Review comments:
/// - src/lexer.rs:43 `let tok = self.scan()?;`: use peek_token here; scan() consumes whitespace
/// ```
///
/// A quote that holds a backtick is fenced with two and padded (`` `` a`b `` ``); a line
/// with no text is not quoted; a comment of several lines continues each, indented by two
/// spaces; blank comments are left out.
pub fn message(comments: &[ReviewComment]) -> String {
    let mut out = String::new();
    for c in comments {
        let text = c.text.trim();
        if text.is_empty() {
            continue;
        }
        if out.is_empty() {
            out.push_str(MESSAGE_HEAD);
        }
        out.push_str("\n- ");
        out.push_str(&c.place());
        let code = quote(&c.code);
        if !code.is_empty() {
            out.push(' ');
            out.push_str(&code);
        }
        out.push_str(": ");
        let mut lines = text.lines().map(str::trim_end);
        out.push_str(lines.next().unwrap_or_default());
        for line in lines {
            out.push('\n');
            if !line.is_empty() {
                out.push_str("  ");
                out.push_str(line);
            }
        }
    }
    out
}

/// A line of code as the message quotes it: trimmed, cut at [`QUOTE_CHARS`] characters
/// with "…", in backticks; empty for a blank line.
pub fn quote(code: &str) -> String {
    let code = code.trim();
    if code.is_empty() {
        return String::new();
    }
    let cut: String = if code.chars().count() > QUOTE_CHARS {
        let mut s: String = code.chars().take(QUOTE_CHARS - 1).collect();
        s.truncate(s.trim_end().len());
        s.push('…');
        s
    } else {
        code.to_string()
    };
    if cut.contains('`') {
        format!("`` {cut} ``")
    } else {
        format!("`{cut}`")
    }
}

/// A hunk's key for its kept mark: FNV-1a (64 bits) over its body, each line with its
/// prefix (`+`, `-` or a space) and a `\n`, the `@@` header left out, so reverting another
/// hunk (which moves the numbers in the headers) keeps it, and a change to its text clears
/// it. Written as 16 lowercase hex digits.
pub fn hunk_key<'a>(body: impl IntoIterator<Item = &'a str>) -> String {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut h = OFFSET;
    for line in body {
        for b in line.bytes().chain(std::iter::once(b'\n')) {
            h ^= u64::from(b);
            h = h.wrapping_mul(PRIME);
        }
    }
    format!("{h:016x}")
}

/// The tab's summary line: "2 of 5 hunks kept · 1 comment", "No hunks kept", "All 5 hunks
/// kept", "1 hunk kept"; only the comments when there are no hunks.
pub fn summary(kept: usize, hunks: usize, comments: usize) -> String {
    let hunks_part = match (kept, hunks) {
        (_, 0) => String::new(),
        (0, _) => "No hunks kept".to_string(),
        (_, 1) if kept >= 1 => "1 hunk kept".to_string(),
        (k, n) if k >= n => format!("All {n} hunks kept"),
        (k, n) => format!("{k} of {n} {} kept", plural(n, "hunk", "hunks")),
    };
    let comments_part = match comments {
        0 => String::new(),
        n => format!("{n} {}", plural(n, "comment", "comments")),
    };
    match (hunks_part.is_empty(), comments_part.is_empty()) {
        (true, _) => comments_part,
        (false, true) => hunks_part,
        (false, false) => format!("{hunks_part} · {comments_part}"),
    }
}

/// The send button's words: "Send 1 comment to LOW", "Send 3 comments to LOW". Its
/// accessible name stays "Send comments to LOW" (ui-spec.md 8.3).
pub fn send_label(comments: usize) -> String {
    format!(
        "Send {comments} {} to LOW",
        plural(comments, "comment", "comments")
    )
}

fn plural(n: usize, one: &'static str, many: &'static str) -> &'static str {
    if n == 1 { one } else { many }
}

/// One hunk of a file's diff, as the Review tab shows, keeps and reverts it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    /// Its 0-based position among the diff's `@@` hunks: what `Op::RevertHunks` names.
    pub index: u32,
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    /// What follows the second `@@`, trimmed: the enclosing item ("impl Lexer {"), often
    /// empty.
    pub context: String,
    /// Its body in [`crate::format::diff_lines`] of the same diff: the lines after its
    /// header, up to the next one.
    pub lines: Range<usize>,
    /// [`hunk_key`] of its body.
    pub key: String,
    pub added: u32,
    pub removed: u32,
}

impl Hunk {
    /// The line "Hunk at line {n}" names: its first line in the file as it is now, or in
    /// the file before when nothing is left of it.
    pub fn line(&self) -> u32 {
        if self.new_start > 0 {
            self.new_start
        } else {
            self.old_start
        }
    }

    /// The lines it spans in the file as it is now, as the notices say them: "lines
    /// 40–47", "line 3"; a hunk that only removes names the lines it took away.
    pub fn span(&self) -> String {
        let (start, n) = if self.new_lines > 0 {
            (self.new_start, self.new_lines)
        } else {
            (self.old_start, self.old_lines)
        };
        match n {
            0 | 1 => format!("line {start}"),
            n => format!("lines {start}\u{2013}{}", start + n - 1),
        }
    }
}

/// `-a[,b] +c[,d] @@ context` of a hunk header: starts, counts and the context.
fn header(line: &str) -> Option<([u32; 4], &str)> {
    let rest = line.strip_prefix("@@ -")?;
    let (ranges, context) = rest.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let range = |r: &str| -> Option<(u32, u32)> {
        match r.split_once(',') {
            Some((start, n)) => Some((start.parse().ok()?, n.parse().ok()?)),
            None => Some((r.parse().ok()?, 1)),
        }
    };
    let (a, b) = range(old)?;
    let (c, d) = range(new)?;
    Some(([a, b, c, d], context.trim()))
}

/// The hunks of a unified diff, in order. Each key is [`hunk_key`] of its body as
/// [`crate::format::diff_lines`] reads it: every context, added and removed line with its
/// prefix (` `, `+`, `-`; an empty context line is a lone space), "\ No newline at end of
/// file" left out.
pub fn hunks(unified: &str) -> Vec<Hunk> {
    use crate::format::{DiffKind, diff_lines};
    let lines = diff_lines(unified);
    let mut out: Vec<Hunk> = Vec::new();
    let mut body: Vec<String> = Vec::new();
    let finish = |out: &mut Vec<Hunk>, body: &mut Vec<String>, end: usize| {
        if let Some(h) = out.last_mut() {
            h.lines.end = end;
            h.key = hunk_key(body.iter().map(String::as_str));
        }
        body.clear();
    };
    for (i, l) in lines.iter().enumerate() {
        match l.kind {
            DiffKind::Hunk => {
                finish(&mut out, &mut body, i);
                let ([a, b, c, d], context) = header(l.text).unwrap_or(([0; 4], ""));
                out.push(Hunk {
                    index: out.len() as u32,
                    old_start: a,
                    old_lines: b,
                    new_start: c,
                    new_lines: d,
                    context: context.to_string(),
                    lines: i + 1..i + 1,
                    key: String::new(),
                    added: 0,
                    removed: 0,
                });
            }
            DiffKind::NoNewline => {}
            kind => {
                let prefix = match kind {
                    DiffKind::Added => '+',
                    DiffKind::Removed => '-',
                    _ => ' ',
                };
                if let Some(h) = out.last_mut() {
                    match kind {
                        DiffKind::Added => h.added += 1,
                        DiffKind::Removed => h.removed += 1,
                        _ => {}
                    }
                }
                body.push(format!("{prefix}{}", l.text));
            }
        }
    }
    finish(&mut out, &mut body, lines.len());
    out
}

/// A file section's value for assistive technology (ui-spec.md 8.3): "changed, 18 added,
/// 4 removed, 2 of 3 hunks kept"; "created, …" for a file the session made. The hunks are
/// left out until its diff is known.
pub fn file_value(created: bool, added: u32, removed: u32, kept: usize, hunks: usize) -> String {
    let kind = if created { "created" } else { "changed" };
    let mut s = format!("{kind}, {added} added, {removed} removed");
    if hunks > 0 {
        s.push_str(&format!(
            ", {kept} of {hunks} {} kept",
            plural(hunks, "hunk", "hunks")
        ));
    }
    s
}

/// A hunk, as kept marks name it: its file and [`hunk_key`].
pub type HunkId = (String, String);

/// One session's notes on its changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionReview {
    /// Hunks the user kept (A, "Keep file", "Keep all"): folded to one line.
    pub kept: BTreeSet<HunkId>,
    /// Comments not sent yet, in file order then by line.
    pub drafts: Vec<ReviewComment>,
}

/// The Review tab's state, per session ([`AppModel::review`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewState {
    pub sessions: BTreeMap<SessionId, SessionReview>,
    /// Review mode: the tab takes the chat area's width; Esc returns (not kept).
    pub mode: bool,
}

impl SessionReview {
    pub fn is_kept(&self, path: &str, key: &str) -> bool {
        self.kept.contains(&(path.to_string(), key.to_string()))
    }

    /// The drafts on a file, in line order.
    pub fn drafts_of<'a>(&'a self, path: &'a str) -> impl Iterator<Item = &'a ReviewComment> {
        self.drafts.iter().filter(move |c| c.path == path)
    }
}

impl ReviewState {
    pub fn of(&self, id: &SessionId) -> Option<&SessionReview> {
        self.sessions.get(id)
    }

    pub fn is_kept(&self, id: &SessionId, path: &str, key: &str) -> bool {
        self.of(id)
            .is_some_and(|r| r.kept.contains(&(path.to_string(), key.to_string())))
    }
}

/// What the user did in the Review tab that the model keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewAction {
    /// A, "Keep" on a hunk bar, "Keep file", "Keep all": these hunks are kept.
    Keep {
        session: SessionId,
        hunks: Vec<HunkId>,
    },
    /// A kept hunk's mark taken off (A again on it).
    Unkeep { session: SessionId, hunk: HunkId },
    /// The shown file's hunks are now these keys: marks of its other hunks are dropped (its
    /// text changed, or they were reverted).
    Hunks {
        session: SessionId,
        path: String,
        keys: Vec<String>,
    },
    /// "Save" on a comment: added, or put in place of the one on the same place.
    Comment {
        session: SessionId,
        comment: ReviewComment,
    },
    /// The comment's close button: dropped.
    DropComment {
        session: SessionId,
        path: String,
        line: u32,
        side: Side,
    },
    /// "Send n comments to LOW" (Mod+Enter): one message, queued during a turn.
    Send { session: SessionId },
    /// The path, O: open the file at the line (`[app] editor`, else the system's default).
    Open {
        session: SessionId,
        path: String,
        line: Option<u32>,
    },
    /// The tab bar's review mode button, and Esc.
    Mode(bool),
}

/// Work for the frontend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewEffect {
    /// Send `text` to the session as the user's message (`Op::UserMessage`; the engine
    /// queues it during a turn).
    Send { session: SessionId, text: String },
    /// Open a file of the session's folder at a line: `[app] editor` with `{path}` and
    /// `{line}` filled in, else the system's default application.
    Open {
        session: SessionId,
        path: String,
        line: Option<u32>,
    },
}

pub(crate) fn reduce(m: &mut AppModel, a: ReviewAction) -> Vec<Effect> {
    let r = &mut m.review;
    // Kept marks live in `app.toml` (`SavedState::kept`): a change saves it.
    let saved = || vec![Effect::SaveState];
    match a {
        ReviewAction::Keep { session, hunks } => {
            let kept = &mut r.sessions.entry(session).or_default().kept;
            let n = kept.len();
            kept.extend(hunks);
            if kept.len() != n {
                return saved();
            }
        }
        ReviewAction::Unkeep { session, hunk } => {
            if let Some(s) = r.sessions.get_mut(&session)
                && s.kept.remove(&hunk)
            {
                return saved();
            }
        }
        ReviewAction::Hunks {
            session,
            path,
            keys,
        } => {
            if let Some(s) = r.sessions.get_mut(&session) {
                let n = s.kept.len();
                s.kept.retain(|(p, k)| *p != path || keys.contains(k));
                if s.kept.len() != n {
                    return saved();
                }
            }
        }
        ReviewAction::Comment { session, comment } => {
            let drafts = &mut r.sessions.entry(session).or_default().drafts;
            let same = |c: &ReviewComment| {
                c.path == comment.path && c.line == comment.line && c.side == comment.side
            };
            match drafts.iter().position(same) {
                Some(i) => drafts[i] = comment,
                // Files in the order they were first commented on, lines in order.
                None => {
                    let at = match drafts.iter().rposition(|c| c.path == comment.path) {
                        Some(last) => drafts[..=last]
                            .iter()
                            .rposition(|c| {
                                c.path == comment.path
                                    && (c.line, c.side) < (comment.line, comment.side)
                            })
                            .map_or_else(
                                || {
                                    drafts
                                        .iter()
                                        .position(|c| c.path == comment.path)
                                        .unwrap_or(last + 1)
                                },
                                |i| i + 1,
                            ),
                        None => drafts.len(),
                    };
                    drafts.insert(at, comment);
                }
            }
        }
        ReviewAction::DropComment {
            session,
            path,
            line,
            side,
        } => {
            if let Some(s) = r.sessions.get_mut(&session) {
                s.drafts
                    .retain(|c| !(c.path == path && c.line == line && c.side == side));
            }
        }
        ReviewAction::Send { session } => {
            let Some(s) = r.sessions.get_mut(&session) else {
                return Vec::new();
            };
            let text = message(&s.drafts);
            s.drafts.clear();
            if !text.is_empty() {
                return vec![Effect::Review(ReviewEffect::Send { session, text })];
            }
        }
        ReviewAction::Open {
            session,
            path,
            line,
        } => {
            return vec![Effect::Review(ReviewEffect::Open {
                session,
                path,
                line,
            })];
        }
        ReviewAction::Mode(on) => r.mode = on,
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fixture() -> Value {
        serde_json::from_str(include_str!(
            "../../../../tests/fixtures/ui/review-message.json"
        ))
        .unwrap()
    }

    fn comment(v: &Value) -> ReviewComment {
        ReviewComment {
            path: v["path"].as_str().unwrap().into(),
            line: v["line"].as_u64().unwrap() as u32,
            end: v["end"].as_u64().map(|n| n as u32),
            side: match v["side"].as_str() {
                Some("old") => Side::Old,
                _ => Side::New,
            },
            code: v["code"].as_str().unwrap_or_default().into(),
            text: v["text"].as_str().unwrap().into(),
        }
    }

    #[test]
    fn the_message_is_the_fixture_s() {
        for case in fixture()["messages"].as_array().unwrap() {
            let comments: Vec<ReviewComment> = case["comments"]
                .as_array()
                .unwrap()
                .iter()
                .map(comment)
                .collect();
            assert_eq!(
                message(&comments),
                case["message"].as_str().unwrap(),
                "{}",
                case["name"]
            );
        }
    }

    #[test]
    fn hunk_keys_and_words_are_the_fixture_s() {
        let doc = fixture();
        for case in doc["hunk_keys"].as_array().unwrap() {
            let body: Vec<&str> = case["body"]
                .as_array()
                .unwrap()
                .iter()
                .map(|l| l.as_str().unwrap())
                .collect();
            assert_eq!(hunk_key(body), case["key"].as_str().unwrap());
        }
        for case in doc["summaries"].as_array().unwrap() {
            let n = |k: &str| case[k].as_u64().unwrap() as usize;
            assert_eq!(
                summary(n("kept"), n("hunks"), n("comments")),
                case["text"].as_str().unwrap()
            );
        }
        for case in doc["send_labels"].as_array().unwrap() {
            let n = case["comments"].as_u64().unwrap() as usize;
            assert_eq!(send_label(n), case["text"].as_str().unwrap());
        }
    }

    #[test]
    fn drafts_are_kept_per_place_and_sent_once() {
        let mut m = AppModel::new(true);
        let s = SessionId("s1".into());
        let c = |line: u32, text: &str| ReviewComment {
            path: "src/lexer.rs".into(),
            line,
            code: "let tok = self.scan()?;".into(),
            text: text.into(),
            ..Default::default()
        };
        for (line, text) in [(43, "first"), (43, "use peek_token here"), (50, "and here")] {
            reduce(
                &mut m,
                ReviewAction::Comment {
                    session: s.clone(),
                    comment: c(line, text),
                },
            );
        }
        assert_eq!(m.review.of(&s).unwrap().drafts.len(), 2);
        let fx = reduce(&mut m, ReviewAction::Send { session: s.clone() });
        let [Effect::Review(ReviewEffect::Send { text, .. })] = fx.as_slice() else {
            panic!("{fx:?}")
        };
        assert!(text.starts_with("Review comments:\n- src/lexer.rs:43 `let tok"));
        assert!(m.review.of(&s).unwrap().drafts.is_empty());
        assert!(reduce(&mut m, ReviewAction::Send { session: s }).is_empty());
    }

    #[test]
    fn hunks_are_read_from_a_diff_with_the_fixture_s_keys() {
        let doc = fixture();
        let cases = doc["hunk_keys"].as_array().unwrap();
        let body = |i: usize| -> Vec<String> {
            cases[i]["body"]
                .as_array()
                .unwrap()
                .iter()
                .map(|l| l.as_str().unwrap().to_string())
                .collect()
        };
        let unified = format!(
            "--- a/src/lexer.rs\n+++ b/src/lexer.rs\n@@ -40,5 +40,5 @@ impl Lexer {{\n{}\n\
             @@ -60,0 +61,3 @@\n{}\n\\ No newline at end of file\n",
            body(0).join("\n"),
            body(1).join("\n")
        );
        let h = hunks(&unified);
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].key, cases[0]["key"].as_str().unwrap());
        assert_eq!(h[1].key, cases[1]["key"].as_str().unwrap());
        assert_eq!(
            (h[0].index, h[0].line(), h[0].context.as_str()),
            (0, 40, "impl Lexer {")
        );
        assert_eq!((h[0].added, h[0].removed), (1, 1));
        assert_eq!((h[1].index, h[1].line(), h[1].added), (1, 61, 3));
        assert_eq!(h[0].span(), "lines 40\u{2013}44");
        assert_eq!(h[1].span(), "lines 61\u{2013}63");
        // The bodies are the diff view's lines after each header.
        let lines = crate::format::diff_lines(&unified);
        assert_eq!(h[0].lines, 1..7);
        assert_eq!(h[1].lines, 8..12);
        assert_eq!(lines[h[1].lines.start].text, "if self.at_comment() {");
        assert!(hunks("").is_empty());
        let one = hunks("--- a/a.rs\n+++ b/a.rs\n@@ -3 +3 @@\n-a\n+b\n");
        assert_eq!(
            (one.len(), one[0].line(), one[0].span()),
            (1, 3, "line 3".into())
        );
        assert_eq!(
            file_value(false, 18, 4, 0, 1),
            "changed, 18 added, 4 removed, 0 of 1 hunk kept"
        );
        assert_eq!(
            file_value(true, 24, 0, 0, 0),
            "created, 24 added, 0 removed"
        );
    }

    #[test]
    fn drafts_stay_in_file_then_line_order() {
        let mut m = AppModel::new(true);
        let s = SessionId("s1".into());
        let c = |path: &str, line: u32| ReviewComment {
            path: path.into(),
            line,
            text: format!("{path}:{line}"),
            ..Default::default()
        };
        for (p, l) in [
            ("b.rs", 9),
            ("a.rs", 5),
            ("b.rs", 2),
            ("a.rs", 7),
            ("b.rs", 4),
        ] {
            reduce(
                &mut m,
                ReviewAction::Comment {
                    session: s.clone(),
                    comment: c(p, l),
                },
            );
        }
        let order: Vec<String> = m
            .review
            .of(&s)
            .unwrap()
            .drafts
            .iter()
            .map(|d| d.text.clone())
            .collect();
        assert_eq!(order, ["b.rs:2", "b.rs:4", "b.rs:9", "a.rs:5", "a.rs:7"]);
        assert_eq!(m.review.of(&s).unwrap().drafts_of("a.rs").count(), 2);
    }

    #[test]
    fn kept_marks_follow_the_hunks_text() {
        let mut m = AppModel::new(true);
        let s = SessionId("s1".into());
        let id = |k: &str| ("src/a.rs".to_string(), k.to_string());
        reduce(
            &mut m,
            ReviewAction::Keep {
                session: s.clone(),
                hunks: vec![id("k1"), id("k2")],
            },
        );
        assert!(m.review.is_kept(&s, "src/a.rs", "k2"));
        reduce(
            &mut m,
            ReviewAction::Hunks {
                session: s.clone(),
                path: "src/a.rs".into(),
                keys: vec!["k1".into(), "k3".into()],
            },
        );
        assert!(m.review.is_kept(&s, "src/a.rs", "k1"));
        assert!(!m.review.is_kept(&s, "src/a.rs", "k2"));
    }

    /// Kept marks of the open sessions go to `app.toml` and come back after a restart;
    /// a change saves the state, a repeat does not.
    #[test]
    fn kept_marks_survive_a_restart() {
        use crate::app::{AppAction, OpenRef, SavedState, UiAction};
        let s = SessionId("s1".into());
        let mut saved = SavedState::default();
        saved.open.push(OpenRef {
            project: low_types::ProjectId("p1".into()),
            id: s.clone(),
        });
        let mut m = AppModel::new(true);
        m.start(&saved);
        let keep = |m: &mut AppModel| {
            crate::app::reduce(
                m,
                AppAction::Ui(UiAction::Review(ReviewAction::Keep {
                    session: s.clone(),
                    hunks: vec![("src/a.rs".into(), "k1".into())],
                })),
            )
        };
        assert_eq!(keep(&mut m), vec![Effect::SaveState]);
        assert!(keep(&mut m).is_empty(), "nothing new to save");
        let text = m.saved().to_toml();
        let mut again = AppModel::new(true);
        again.start(&SavedState::parse(&text));
        assert!(again.review.is_kept(&s, "src/a.rs", "k1"), "{text}");
        let fx = crate::app::reduce(
            &mut again,
            AppAction::Ui(UiAction::Review(ReviewAction::Hunks {
                session: s.clone(),
                path: "src/a.rs".into(),
                keys: vec!["k2".into()],
            })),
        );
        assert_eq!(fx, vec![Effect::SaveState], "the hunk changed: not kept");
        assert!(again.saved().kept.is_empty());
    }
}
