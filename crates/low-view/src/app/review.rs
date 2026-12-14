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
use crate::tokens::Tokens;
use low_types::SessionId;
use serde::{Deserialize, Serialize};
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

// ---------------------------------------------------------------------------------------
// The design pass (plan-design-pass section 1, ui-spec.md 6.1.5): the words, classes and
// labels both apps draw the panel from. `tests/fixtures/ui/review-message.json`
// (`summaries_short`, `fractions`, `index_rows`, `widths`, `code_cols`) and
// `review-labels.json` pin them; `LowModels/Inspector/ReviewWords.swift` and
// `ReviewLayout.swift` are the ports.

/// The summary bar's words (6.1.5): "2 of 6 kept", "0 of 6 kept", "All 6 kept" ("1 of 1
/// kept" for one); before
/// any hunk is counted (`hunks` is `None`, or 0 with files listed), the files: "4 files",
/// "1 file"; "" with neither. The drafted comments are the send bar's, not these.
pub fn summary_short(kept: usize, hunks: Option<usize>, files: usize) -> String {
    match hunks {
        Some(n) if n > 1 && kept >= n => format!("All {n} kept"),
        Some(n) if n > 0 => format!("{} of {n} kept", kept.min(n)),
        _ if files > 0 => format!("{files} {}", plural(files, "file", "files")),
        _ => String::new(),
    }
}

/// The short count of the narrowest summary bar and of a file header: "2/6".
pub fn fraction(kept: usize, hunks: usize) -> String {
    format!("{}/{hunks}", kept.min(hunks))
}

/// The Review tab's width classes (6.1.5): what each band shows comes from these, so both
/// apps change at the same widths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReviewWidth {
    /// 300–339: icons only in the tab bar, "2/6" in the summary, no folders.
    Xs,
    /// 340–419, the default 360.
    S,
    /// 420–559: "Keep all", the weight bar, hunk labels on hover.
    M,
    /// From 560: two number columns.
    L,
}

impl ReviewWidth {
    pub fn of(width: f32) -> Self {
        let l = &Tokens::get().layout;
        if width < l.inspector_icon_tabs_below {
            Self::Xs
        } else if width < l.review_keep_all_from {
            Self::S
        } else if width < l.diff_one_number_below {
            Self::M
        } else {
            Self::L
        }
    }

    /// The review track's widest (`review_track_w`, 72 at xs, `_wide` from m).
    pub fn track_max(self) -> f32 {
        let l = &Tokens::get().layout;
        match self {
            Self::Xs => 72.0,
            Self::S => l.review_track_w,
            Self::M | Self::L => l.review_track_w_wide,
        }
    }

    /// Two line-number columns (old and new) rather than one.
    pub fn two_numbers(self) -> bool {
        self == Self::L
    }

    /// The summary bar's words: the full ones, else [`fraction`].
    pub fn words(self) -> bool {
        self != Self::Xs
    }

    /// Index rows and file headers show the folder and the kind word.
    pub fn folders(self) -> bool {
        self != Self::Xs
    }

    /// "Keep all" before the view menu, the index's weight bar, and the hunk buttons'
    /// labels on hover.
    pub fn wide(self) -> bool {
        self >= Self::M
    }
}

/// Shared indentation is trimmed below this width (`review_trim_below`), when the trim
/// pref is on.
pub fn trims_at(width: f32) -> bool {
    width < Tokens::get().layout.review_trim_below
}

/// The file header shows "Keep file" and "Revert…" from this width.
pub fn file_actions_at(width: f32) -> bool {
    width >= Tokens::get().layout.review_file_actions_from
}

/// Review mode's file rail shows in an area this wide (`review_rail_from`).
pub fn rail_at(area_width: f32) -> bool {
    area_width >= Tokens::get().layout.review_rail_from
}

/// Review mode's diff pane is side by side at this width under `Split::Auto`.
pub fn split_at(pane_width: f32, split: Split) -> bool {
    match split {
        Split::Auto => pane_width >= Tokens::get().layout.review_split_from,
        Split::Unified => false,
        Split::Split => true,
    }
}

/// The code column's advance at 12 pt: columns are counted with it, so both apps break a
/// line at the same column. It is Hack's own (egui); the Mac draws SF Mono, whose advance
/// differs by version (7.42 at 12 pt on macOS 26), at this advance with tracking, as the
/// lead decided at the D1 close (a 2.7 % squeeze, not seen at 12 pt).
pub const CODE_ADVANCE: f32 = 7.22;
/// The marker column ("+", "−", or the comment button).
pub const MARKER_W: f32 = 12.0;
/// Space kept at the code column's right edge.
pub const CODE_PAD_RIGHT: f32 = 8.0;

/// A line-number column for numbers of `digits` digits: `max(28, digits × ch + 10)`,
/// rounded up to a whole point (32 for files of up to 999 lines).
pub fn number_col_w(digits: u32) -> f32 {
    (digits.max(1) as f32 * CODE_ADVANCE + 10.0)
        .ceil()
        .max(28.0)
}

/// The code columns a diff `width` wide holds, with `numbers` line-number columns of
/// `digits` digits: 42 at 360 with one column of 3 digits.
pub fn code_cols(width: f32, digits: u32, numbers: u8) -> u16 {
    let code = width - f32::from(numbers) * number_col_w(digits) - MARKER_W - CODE_PAD_RIGHT;
    (code / CODE_ADVANCE)
        .floor()
        .clamp(1.0, f32::from(u16::MAX)) as u16
}

/// The digits of the largest line number a diff shows.
pub fn digits(largest: u32) -> u32 {
    largest.max(1).ilog10() + 1
}

/// What a changed file is, for its kind word, its body and its revert (6.1.5, "New,
/// deleted, renamed and binary files").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FileKind {
    #[default]
    Modified,
    /// The session made it: plain numbered lines, "Delete…".
    Created,
    /// The session removed it: folded to "86 lines deleted", "Restore…".
    Deleted,
    /// Not sent by the engine yet (renames are a created and a deleted file).
    Renamed,
    /// "Binary file changed".
    Binary,
}

impl FileKind {
    /// From the engine's summary. A deleted file is `Deleted` even when it was binary; a
    /// new binary file is `Binary`.
    pub fn of(f: &low_types::FileChangeSummary) -> Self {
        if f.deleted {
            Self::Deleted
        } else if f.binary {
            Self::Binary
        } else if f.created {
            Self::Created
        } else {
            Self::Modified
        }
    }

    /// The kind word of an index row and a file header; "" for a modified file.
    pub fn word(self) -> &'static str {
        match self {
            Self::Modified => "",
            Self::Created => "new",
            Self::Deleted => "deleted",
            Self::Renamed => "renamed",
            Self::Binary => "binary",
        }
    }

    /// The first word of the file's value for assistive technology.
    pub fn spoken(self) -> &'static str {
        match self {
            Self::Modified => "changed",
            Self::Created => "created",
            Self::Deleted => "deleted",
            Self::Renamed => "renamed",
            Self::Binary => "binary, changed",
        }
    }
}

/// The file menu's revert, by what reverting does: "Revert this file…", "Delete this
/// file…" (the session made it), "Restore this file…" (the session removed it).
pub fn revert_label(f: &low_types::FileChangeSummary) -> &'static str {
    if f.deleted {
        "Restore this file…"
    } else if f.created {
        "Delete this file…"
    } else {
        "Revert this file…"
    }
}

// ---------------------------------------------------------------------------------------
// What commands changed (plan-windows-shell 2.4): the rows' quiet tag, the line of a file
// too large to keep, and the rewind dialog's lines. `review-labels.json` (`commands`,
// `rewind_notes`) pins them for the Mac's port in `ReviewWords.swift`.

/// A tag for files only commands changed, more than one: not in `words.rs` yet.
pub const BY_N_COMMANDS: &str = "by {n} commands";

/// A changed file's quiet tag for what commands did to it, from its summary's `edits`
/// (every tool call, commands among them) and `commands`: "by a command" when only one
/// command changed it, "by 3 commands" when only commands did, "2 edits · 1 command" when
/// edits did too; `None` when no command did.
pub fn command_tag(edits: u32, commands: u32) -> Option<String> {
    use crate::words::{self, fill};
    let count = |n: u32, one: &str, many: &str| match n {
        1 => one.to_string(),
        n => fill(many, &[("n", &n.to_string())]),
    };
    let others = edits.saturating_sub(commands);
    match (commands, others) {
        (0, _) => None,
        (1, 0) => Some(words::BY_A_COMMAND.to_string()),
        (n, 0) => Some(fill(BY_N_COMMANDS, &[("n", &n.to_string())])),
        (n, e) => Some(format!(
            "{} \u{b7} {}",
            count(e, words::EDITS_ONE, words::EDITS_N),
            count(n, words::COMMANDS_ONE, words::COMMANDS_N)
        )),
    }
}

/// The words after a row's name: its kind word, then its [`command_tag`], joined by " · "
/// ("new · by a command"); "" for a modified file no command changed.
pub fn kind_words(kind: FileKind, f: &low_types::FileChangeSummary) -> String {
    let tag = command_tag(f.edits, f.commands);
    match (kind.word(), tag) {
        (w, None) => w.to_string(),
        ("", Some(t)) => t,
        (w, Some(t)) => format!("{w} \u{b7} {t}"),
    }
}

/// A row's value for assistive technology with its command tag after it: "changed, 0
/// added, 0 removed, by a command".
pub fn tagged_value(value: String, f: &low_types::FileChangeSummary) -> String {
    match command_tag(f.edits, f.commands) {
        Some(t) => format!("{value}, {}", t.replace(" \u{b7} ", ", ")),
        None => value,
    }
}

/// What Review shows instead of the lines of a file a command changed while it was too
/// large to keep (`unkept`, its size then): "Changed by a command; too large to keep (14
/// MB), so it cannot be reverted." `None` for a file whose content was kept.
pub fn unkept_line(unkept: Option<u64>) -> Option<String> {
    unkept.map(|size| {
        crate::words::fill(
            crate::words::TOO_LARGE_TO_KEEP,
            &[("size", &crate::attach::size(size))],
        )
    })
}

/// Whether Review offers to revert the file: not when what it held was too large to keep.
pub fn can_revert(f: &low_types::FileChangeSummary) -> bool {
    f.unkept.is_none()
}

/// The files "Revert all…" reverts: those [`can_revert`] allows, in the list's order.
pub fn revertable(
    files: &[low_types::FileChangeSummary],
) -> impl Iterator<Item = &low_types::FileChangeSummary> {
    files.iter().filter(|f| can_revert(f))
}

/// Whether a rewind preview's note is about the background commands it stops, which it
/// does whatever it puts back ("Stops 1 background command started after this message.").
pub fn stops_note(note: &str) -> bool {
    use crate::words::{REWIND_STOPS_MANY, REWIND_STOPS_ONE};
    if note == REWIND_STOPS_ONE {
        return true;
    }
    let (head, tail) = REWIND_STOPS_MANY
        .split_once("{n}")
        .unwrap_or((REWIND_STOPS_MANY, ""));
    note.len() > head.len() + tail.len()
        && note.starts_with(head)
        && note.ends_with(tail)
        && note[head.len()..note.len() - tail.len()]
            .chars()
            .all(|c| c.is_ascii_digit())
}

/// The rewind dialog's lines from the preview's `notes`, for the choice made: with the
/// files (`files`) every note; without them only what the rewind does anyway, stopping
/// the background commands started after the message.
pub fn rewind_notes(notes: &[String], files: bool) -> Vec<&str> {
    notes
        .iter()
        .map(String::as_str)
        .filter(|n| files || stops_note(n))
        .collect()
}

/// An index row's two parts (6.1.5): the file's name, then its folder with a trailing
/// `/` ("" at the top). `src/lexer.rs` → (`lexer.rs`, `src/`). Truncation eats the folder
/// first, from its head.
pub fn index_row(path: &str) -> (&str, &str) {
    let trimmed = path.trim_end_matches('/');
    match trimmed.rfind('/') {
        Some(i) => (&trimmed[i + 1..], &trimmed[..=i]),
        None => (trimmed, ""),
    }
}

/// An index row's value for assistive technology: "changed, 21 added, 6 removed, 1 of 3
/// hunks kept, 1 comment".
pub fn index_value(
    kind: FileKind,
    added: u32,
    removed: u32,
    kept: usize,
    hunks: Option<usize>,
    comments: usize,
) -> String {
    let mut s = format!("{}, {added} added, {removed} removed", kind.spoken());
    if let Some(n) = hunks.filter(|n| *n > 0) {
        s.push_str(&format!(
            ", {kept} of {n} {} kept",
            plural(n, "hunk", "hunks")
        ));
    }
    if comments > 0 {
        s.push_str(&format!(
            ", {comments} {}",
            plural(comments, "comment", "comments")
        ));
    }
    s
}

/// A hunk's header label (6.1.5, `review-labels.json`): the header's section (what follows
/// the second `@@`) as an item's short name, then the function the change is in when that
/// is another, joined by " · " ("impl Lexer · next"); else "line 40". `body` is the hunk's
/// lines with their `+`, `-` or space, as [`hunk_key`] takes them; `line` is
/// [`Hunk::line`].
///
/// An item's short name: a function is its name (`next`); `impl` keeps its type
/// (`impl Lexer`, `impl Display for Token`); a type, a class, a module or a trait is its
/// keyword and name (`struct Lexer`). Visibility and other modifiers are left out. A
/// section that names no item is shown without its trailing `{` and white space. The
/// function the change is in is the last item a line names up to the first changed line,
/// that line included.
pub fn hunk_label<'a>(context: &str, body: impl IntoIterator<Item = &'a str>, line: u32) -> String {
    let section = {
        let c = context.trim();
        item(c).unwrap_or_else(|| c.trim_end_matches('{').trim_end().to_string())
    };
    let mut inner = None;
    for l in body {
        let mut chars = l.chars();
        let mark = chars.next();
        if let Some(name) =
            item(chars.as_str().trim()).filter(|_| matches!(mark, Some(' ' | '+' | '-')))
        {
            inner = Some(name);
        }
        if matches!(mark, Some('+' | '-')) {
            break;
        }
    }
    match (section.is_empty(), inner) {
        (true, None) => format!("line {line}"),
        (true, Some(f)) => f,
        (false, Some(f)) if f != section => format!("{section} · {f}"),
        (false, _) => section,
    }
}

/// The short name of the item a line of code begins, if it begins one (see [`hunk_label`]).
fn item(line: &str) -> Option<String> {
    const MODIFIERS: [&str; 16] = [
        "pub",
        "export",
        "default",
        "async",
        "static",
        "unsafe",
        "const",
        "extern",
        "public",
        "private",
        "protected",
        "internal",
        "open",
        "final",
        "override",
        "abstract",
    ];
    const FUNCTIONS: [&str; 4] = ["fn", "func", "def", "function"];
    const TYPES: [&str; 10] = [
        "struct",
        "enum",
        "trait",
        "class",
        "mod",
        "interface",
        "protocol",
        "extension",
        "union",
        "module",
    ];
    let mut rest = line;
    loop {
        let word_end = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let word = &rest[..word_end];
        let mut after = &rest[word_end..];
        if MODIFIERS.contains(&word) {
            // `pub(crate)`, `extern "C"`.
            if let Some(r) = after.strip_prefix('(') {
                after = r.split_once(')').map_or("", |(_, r)| r);
            }
            let a = after.trim_start();
            after = match a.strip_prefix('"') {
                Some(r) => r.split_once('"').map_or("", |(_, r)| r),
                None => a,
            };
            rest = after.trim_start();
            if rest.is_empty() {
                return None;
            }
            continue;
        }
        let name = |s: &str| -> Option<String> {
            let s = s.trim_start();
            let end = s
                .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
                .unwrap_or(s.len());
            (end > 0).then(|| s[..end].to_string())
        };
        if FUNCTIONS.contains(&word) && after.starts_with([' ', '\t']) {
            return name(after);
        }
        if TYPES.contains(&word) && after.starts_with([' ', '\t']) {
            return name(after).map(|n| format!("{word} {n}"));
        }
        if word == "impl" && (after.starts_with([' ', '\t', '<'])) {
            let mut t = after.trim_start();
            if t.starts_with('<') {
                let mut depth = 0usize;
                let mut cut = t.len();
                for (i, c) in t.char_indices() {
                    match c {
                        '<' => depth += 1,
                        '>' => {
                            depth -= 1;
                            if depth == 0 {
                                cut = i + 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                t = t[cut..].trim_start();
            }
            let t = t.split(" where").next().unwrap_or(t);
            let t = t.trim_end_matches('{').trim();
            let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
            return (!t.is_empty()).then(|| format!("impl {t}"));
        }
        return None;
    }
}

/// A hunk's value for assistive technology: "Hunk 2 of 3, impl Lexer next, lines 58 to
/// 68, 5 added, 3 removed".
pub fn hunk_value(n: usize, of: usize, label: &str, h: &Hunk) -> String {
    let span = h.span().replace('\u{2013}', " to ");
    format!(
        "Hunk {n} of {of}, {}, {span}, {} added, {} removed",
        label.replace(" · ", " "),
        h.added,
        h.removed
    )
}

/// The Review tab's view prefs (the view menu and review mode's layout control), saved with
/// the window: `[review]` in `app.toml`, `WindowState.review` on the Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReviewPrefs {
    /// Long lines wrap with a hanging indent (W); off, they scroll sideways.
    pub wrap: bool,
    /// Shared indentation is trimmed below `review_trim_below`.
    pub trim: bool,
    /// Review mode's diff layout.
    pub split: Split,
}

impl Default for ReviewPrefs {
    fn default() -> Self {
        Self {
            wrap: true,
            trim: true,
            split: Split::Auto,
        }
    }
}

impl ReviewPrefs {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The trim, in columns, for a hunk's code lines at a width.
    pub fn trim_for<'a>(&self, width: f32, lines: impl IntoIterator<Item = &'a str>) -> u16 {
        if self.trim && trims_at(width) {
            crate::format::common_indent(lines)
        } else {
            0
        }
    }
}

/// Review mode's "Unified | Split" control: `auto` splits from `review_split_from`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Split {
    #[default]
    Auto,
    Unified,
    Split,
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
    /// The view prefs, saved in `app.toml`.
    pub prefs: ReviewPrefs,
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
    /// The view menu's "Wrap long lines" (W) and "Trim shared indentation", and review
    /// mode's "Unified | Split": saved with the window.
    Prefs(ReviewPrefs),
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

/// The toast after a review comment's close button; its "Undo" brings the comment back.
pub const COMMENT_DELETED: &str = "Comment deleted";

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
            let Some(s) = r.sessions.get_mut(&session) else {
                return Vec::new();
            };
            let Some(at) = s
                .drafts
                .iter()
                .position(|c| c.path == path && c.line == line && c.side == side)
            else {
                return Vec::new();
            };
            // A toast offers it back (the Mac's "Comment deleted · Undo").
            let comment = s.drafts.remove(at);
            let undo = super::model::ToastAction {
                label: "Undo".into(),
                then: super::action::UiAction::Review(ReviewAction::Comment { session, comment }),
            };
            m.toast_with(low_types::Level::Info, COMMENT_DELETED, Some(undo));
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
        ReviewAction::Prefs(p) => {
            if r.prefs != p {
                r.prefs = p;
                return saved();
            }
        }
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

    /// The design pass's words: `summaries_short` and `fractions` of review-message.json,
    /// and every part of review-labels.json (LOW_BLESS=1 writes the latter's outputs).
    #[test]
    fn labels_and_short_words_are_the_fixture_s() {
        use serde_json::json;
        let doc = fixture();
        for case in doc["summaries_short"].as_array().unwrap() {
            let n = |k: &str| case[k].as_u64().map(|n| n as usize);
            assert_eq!(
                summary_short(n("kept").unwrap(), n("hunks"), n("files").unwrap()),
                case["text"].as_str().unwrap(),
                "{case}"
            );
        }
        for case in doc["fractions"].as_array().unwrap() {
            let n = |k: &str| case[k].as_u64().unwrap() as usize;
            assert_eq!(
                fraction(n("kept"), n("hunks")),
                case["text"].as_str().unwrap()
            );
        }

        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/ui/review-labels.json");
        let mut doc: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let bless = std::env::var_os("LOW_BLESS").is_some();
        let mut wrong = Vec::new();
        let mut check = |case: &mut Value, key: &str, got: Value| {
            if bless {
                case[key] = got;
            } else if case[key] != got {
                wrong.push(format!("{key} of {case}: got {got}"));
            }
        };
        for case in doc["labels"].as_array_mut().unwrap() {
            let body: Vec<String> = serde_json::from_value(case["body"].clone()).unwrap();
            let got = hunk_label(
                case["context"].as_str().unwrap(),
                body.iter().map(String::as_str),
                case["line"].as_u64().unwrap() as u32,
            );
            check(case, "label", json!(got));
        }
        for case in doc["index_rows"].as_array_mut().unwrap() {
            let (name, folder) = index_row(case["path"].as_str().unwrap());
            let (name, folder) = (name.to_string(), folder.to_string());
            check(case, "name", json!(name));
            check(case, "folder", json!(folder));
        }
        for case in doc["kinds"].as_array_mut().unwrap() {
            let f = low_types::FileChangeSummary {
                created: case["created"].as_bool().unwrap(),
                deleted: case["deleted"].as_bool().unwrap(),
                binary: case["binary"].as_bool().unwrap(),
                ..Default::default()
            };
            check(case, "word", json!(FileKind::of(&f).word()));
            check(case, "revert", json!(revert_label(&f)));
        }
        for case in doc["commands"].as_array_mut().unwrap() {
            let n = |k: &str| case[k].as_u64().unwrap_or_default();
            let f = low_types::FileChangeSummary {
                created: case["created"].as_bool().unwrap_or_default(),
                deleted: case["deleted"].as_bool().unwrap_or_default(),
                binary: case["binary"].as_bool().unwrap_or_default(),
                edits: n("edits") as u32,
                commands: n("commands") as u32,
                unkept: case["unkept"].as_u64(),
                ..Default::default()
            };
            check(case, "tag", json!(command_tag(f.edits, f.commands)));
            check(case, "words", json!(kind_words(FileKind::of(&f), &f)));
            check(case, "line", json!(unkept_line(f.unkept)));
            check(case, "can_revert", json!(can_revert(&f)));
        }
        for case in doc["rewind_notes"].as_array_mut().unwrap() {
            let notes: Vec<String> = serde_json::from_value(case["notes"].clone()).unwrap();
            let files = case["files"].as_bool().unwrap();
            check(case, "shown", json!(rewind_notes(&notes, files)));
        }
        for case in doc["widths"].as_array_mut().unwrap() {
            let w = case["width"].as_f64().unwrap() as f32;
            let class = match ReviewWidth::of(w) {
                ReviewWidth::Xs => "xs",
                ReviewWidth::S => "s",
                ReviewWidth::M => "m",
                ReviewWidth::L => "l",
            };
            let c = ReviewWidth::of(w);
            check(case, "class", json!(class));
            check(case, "track_max", json!(c.track_max()));
            check(case, "trims", json!(trims_at(w)));
            check(case, "file_actions", json!(file_actions_at(w)));
            let numbers = if c.two_numbers() { 2 } else { 1 };
            check(case, "code_cols", json!(code_cols(w, 3, numbers)));
        }
        for case in doc["code_cols"].as_array_mut().unwrap() {
            let n = |k: &str| case[k].as_u64().unwrap();
            let got = code_cols(n("width") as f32, n("digits") as u32, n("numbers") as u8);
            check(case, "cols", json!(got));
        }
        for case in doc["review_mode"].as_array_mut().unwrap() {
            let w = case["width"].as_f64().unwrap() as f32;
            check(case, "rail", json!(rail_at(w)));
            check(case, "split", json!(split_at(w, Split::Auto)));
        }
        if bless {
            let text = serde_json::to_string_pretty(&doc).unwrap() + "\n";
            std::fs::write(&path, text).unwrap();
        }
        assert!(
            wrong.is_empty(),
            "review-labels.json differs (LOW_BLESS=1 cargo test -p low-view labels_and):\n{}",
            wrong.join("\n")
        );
    }

    /// The words of plan-windows-shell 2.4: the tags, the line of a file too large to
    /// keep, which has no revert, and the dialog's lines by the choice.
    #[test]
    fn what_commands_changed_reads_as_the_plan_says() {
        assert_eq!(command_tag(1, 1).as_deref(), Some("by a command"));
        assert_eq!(
            command_tag(3, 1).as_deref(),
            Some("2 edits \u{b7} 1 command")
        );
        assert_eq!(command_tag(2, 0), None);
        let big = low_types::FileChangeSummary {
            path: "data.bin".into(),
            edits: 1,
            commands: 1,
            unkept: Some(14 * 1024 * 1024),
            ..Default::default()
        };
        assert_eq!(
            unkept_line(big.unkept).as_deref(),
            Some("Changed by a command; too large to keep (14 MB), so it cannot be reverted.")
        );
        assert!(!can_revert(&big));
        let small = low_types::FileChangeSummary {
            unkept: None,
            ..big.clone()
        };
        assert_eq!(
            revertable(&[big, small])
                .map(|f| f.unkept)
                .collect::<Vec<_>>(),
            [None]
        );
        let notes = vec![
            "Also undoes what 2 commands changed (5 files).".to_string(),
            "Stops 12 background commands started after this message.".to_string(),
        ];
        assert_eq!(rewind_notes(&notes, true).len(), 2);
        assert_eq!(rewind_notes(&notes, false), [notes[1].as_str()]);
    }

    /// The plan's column table (plan-design-pass 1.7): 34, 42, 59 and 77 columns.
    #[test]
    fn code_columns_are_the_plan_s() {
        assert_eq!(code_cols(300.0, 3, 1), 34);
        assert_eq!(code_cols(360.0, 3, 1), 42);
        assert_eq!(code_cols(480.0, 3, 1), 59);
        assert_eq!(code_cols(640.0, 3, 2), 77);
        assert_eq!(number_col_w(3), 32.0);
        assert_eq!(
            (digits(9), digits(10), digits(999), digits(1000)),
            (1, 2, 3, 4)
        );
    }

    #[test]
    fn prefs_are_saved_when_they_change() {
        let mut m = AppModel::new(true);
        let off = ReviewPrefs {
            wrap: false,
            ..ReviewPrefs::default()
        };
        assert_eq!(
            reduce(&mut m, ReviewAction::Prefs(off)),
            vec![Effect::SaveState]
        );
        assert_eq!(reduce(&mut m, ReviewAction::Prefs(off)), vec![]);
        assert_eq!(m.saved().review, off);
        assert!(!split_at(2000.0, Split::Unified) && split_at(300.0, Split::Split));
    }

    #[test]
    fn a_deleted_comment_comes_back_with_the_toast_s_undo() {
        let mut m = AppModel::new(true);
        let s = SessionId("s1".into());
        let comment = ReviewComment {
            path: "src/lexer.rs".into(),
            line: 43,
            text: "use peek_token here".into(),
            ..Default::default()
        };
        reduce(
            &mut m,
            ReviewAction::Comment {
                session: s.clone(),
                comment: comment.clone(),
            },
        );
        let drop = ReviewAction::DropComment {
            session: s.clone(),
            path: comment.path.clone(),
            line: 43,
            side: comment.side,
        };
        reduce(&mut m, drop.clone());
        assert!(m.review.of(&s).unwrap().drafts.is_empty());
        let toast = m.toasts.back().expect("a toast");
        assert_eq!(toast.text, COMMENT_DELETED);
        let undo = toast.action.clone().expect("Undo");
        assert_eq!(undo.label, "Undo");
        let super::super::action::UiAction::Review(again) = undo.then else {
            panic!("{:?}", undo.then)
        };
        reduce(&mut m, again);
        assert_eq!(m.review.of(&s).unwrap().drafts, vec![comment]);
        // Nothing there: no toast.
        let n = m.toasts.len();
        reduce(&mut m, drop);
        reduce(
            &mut m,
            ReviewAction::DropComment {
                session: s.clone(),
                path: "src/lexer.rs".into(),
                line: 43,
                side: Side::default(),
            },
        );
        assert_eq!(m.toasts.len(), n + 1);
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
