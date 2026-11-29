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
    match a {
        ReviewAction::Keep { session, hunks } => {
            r.sessions.entry(session).or_default().kept.extend(hunks);
        }
        ReviewAction::Unkeep { session, hunk } => {
            if let Some(s) = r.sessions.get_mut(&session) {
                s.kept.remove(&hunk);
            }
        }
        ReviewAction::Hunks {
            session,
            path,
            keys,
        } => {
            if let Some(s) = r.sessions.get_mut(&session) {
                s.kept.retain(|(p, k)| *p != path || keys.contains(k));
            }
        }
        ReviewAction::Comment { session, comment } => {
            let drafts = &mut r.sessions.entry(session).or_default().drafts;
            let same = |c: &ReviewComment| {
                c.path == comment.path && c.line == comment.line && c.side == comment.side
            };
            match drafts.iter().position(same) {
                Some(i) => drafts[i] = comment,
                None => drafts.push(comment),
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
}
