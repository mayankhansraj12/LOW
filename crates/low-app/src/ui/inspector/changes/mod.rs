//! The Review tab (ui-spec.md 6.1.5, 6.9, 5.23; plan-frontier 5.2): what this session did to
//! files, each measured from its content before the session first touched it, and the place
//! to keep or revert it hunk by hunk and to comment on its lines.
//!
//! ```text
//! | 2 of 5 hunks kept · 1 comment           [Keep all] [Revert all…] |  40, a progress line
//! | ~ src/lexer.rs   +18 −4                [Keep file] [Revert…]    |  file header 36, sticky
//! |   @@ impl Lexer {        lines 40–47     [Keep  A] [Revert  X]  |  hunk bar 28
//! |   41  41      pub fn peek(&mut self) -> Option<&Token> {        |  lines 18
//! |   43     (+)      let tok = self.next()?;                        |  (+): comment (C)
//! |      +- use peek_token here ---------------------------- [x] -+ |  a comment
//! |   @@ impl Lexer · next_token         kept (check)   [Kept  A]   |  a kept hunk folds
//! | + tests/lexer_peek.rs   +24             [Keep file] [Delete…]    |
//! | [Send 1 comment to LOW  Mod+Enter]           N P hunks · O open  |  foot 40
//! ```
//!
//! - One scroll of file sections and hunks, windowed: a section far from the view is room
//!   only, and its diff (`Op::FileDiff`) is asked for when it nears the view, one at a time.
//!   Diffs are kept per file as they come (the session state holds only the last one), and
//!   asked for again when their file changes; the old one stays meanwhile.
//! - Everything visible acts: the path opens the file at the line, the counts filter to
//!   added or removed lines, the summary goes to the next hunk not kept, a hunk bar keeps or
//!   reverts its hunk (`Op::RevertHunks` with the `rev` its diff was made from), a row
//!   selects lines, the gutter's (+) comments on them. Kept marks and comment drafts are the
//!   model's (`low_view::app::review`), sent as `UiAction::Review`.
//! - Keys, with the focus in the tab: N and P the next and previous hunk, Shift with them the
//!   file, A keep, Shift+A keep the file, X revert, C comment, O open, Mod+Enter send the
//!   comments, Esc leaves review mode.

use super::{InspectorAction, InspectorInput, empty, files_word, revert, text};
use crate::ui::a11y::names;
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::motion::{self, Motion};
use crate::ui::theme::{self, Fit, Look, Type, look};
use crate::ui::widgets::diff::{self, HunkLines, LineClasses, Pick};
use crate::ui::widgets::{
    Button, Dialog, DialogOutcome, IconButton, Keys, Menu, MenuEntry, MenuItem, Popover, TextField,
    focus_ring, painter, scroll, tooltip,
};
use egui::text::LayoutJob;
use egui::{
    Align, Context, Id, Key, Layout, Modifiers, Rect, Response, Role, Sense, Stroke, Ui, UiBuilder,
    WidgetInfo, pos2, vec2,
};
use low_types::{FileChangeSummary, Op, SessionId};
use low_view::app::UiAction;
use low_view::app::review::{self, Hunk, HunkId, ReviewAction, ReviewComment, SessionReview, Side};
use low_view::format::{DiffKind, DiffLine};
use low_view::motion::{Curve, Settle, Spring};
use low_view::{AppState, CellKind, ShownDiff};
use std::collections::{BTreeMap, BTreeSet};

/// The summary bar is 40 high, a file header 36, a hunk bar 28, the foot 40.
const SUMMARY_H: f32 = 40.0;
const HEADER_H: f32 = 36.0;
const BAR_H: f32 = 28.0;
const FOOT_H: f32 = 40.0;
/// The room of a section whose diff is on its way, or could not be loaded.
const LOADING_H: f32 = 78.0;
const FAILED_H: f32 = 76.0;
/// The sentence a binary or too large file shows instead of lines.
const NOTICE_H: f32 = 32.0;
/// The rail of the hunk the keys act on.
const RAIL_W: f32 = 3.0;
/// A comment's field: three lines; the editor is the field and its buttons.
const EDITOR_ROWS: usize = 3;
/// How long the tab waits for a diff before it says it could not load it: as long as the
/// host's `session.diff` waits for the same answer (`low-bridge/src/changes.rs`).
const DIFF_WAIT_S: f64 = 8.0;
/// Placeholder lines show once a diff has taken this long (ui-spec.md 5.16).
const SKELETON_AFTER_S: f64 = 0.15;
/// The words of a row whose revert waits for the turn to end (6.9).
const QUEUED: &str = "revert queued";
const REVERTING: &str = "reverting\u{2026}";

/// One state of a changed file as the engine counts it. A tool's next edit of the file
/// changes it (`edits` counts them), so a diff made of an earlier state is asked for again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileVersion {
    pub created: bool,
    pub added: u32,
    pub removed: u32,
    pub edits: u32,
}

impl FileVersion {
    pub fn of(file: &FileChangeSummary) -> FileVersion {
        FileVersion {
            created: file.created,
            added: file.added,
            removed: file.removed,
            edits: file.edits,
        }
    }
}

/// A diff line, owned.
#[derive(Clone, Debug)]
struct Line {
    kind: DiffKind,
    old: Option<u32>,
    new: Option<u32>,
    text: String,
}

impl Line {
    fn view(&self) -> DiffLine<'_> {
        DiffLine {
            kind: self.kind,
            old: self.old,
            new: self.new,
            text: &self.text,
        }
    }

    fn is_code(&self) -> bool {
        matches!(
            self.kind,
            DiffKind::Context | DiffKind::Added | DiffKind::Removed
        )
    }
}

/// What a file's diff shows.
#[derive(Clone, Debug)]
enum Body {
    Lines,
    Binary,
    TooLarge(u64),
}

/// A file's diff as it came, read once.
#[derive(Clone, Debug)]
struct FileDiff {
    /// The state of the file when it came.
    version: FileVersion,
    rev: String,
    body: Body,
    lines: Vec<Line>,
    hunks: Vec<Hunk>,
    /// The syntax classes of each hunk's lines, when the language is known.
    classes: Vec<Option<Vec<LineClasses>>>,
}

impl FileDiff {
    fn read(path: &str, d: &ShownDiff, version: FileVersion) -> FileDiff {
        let mut f = FileDiff {
            version,
            rev: d.rev.clone(),
            body: Body::Lines,
            lines: Vec::new(),
            hunks: Vec::new(),
            classes: Vec::new(),
        };
        match diff::shown(&d.unified, true) {
            diff::Shown::Binary => f.body = Body::Binary,
            diff::Shown::TooLarge(n) => f.body = Body::TooLarge(n),
            diff::Shown::Lines { lines, .. } => {
                f.lines = lines
                    .iter()
                    .map(|l| Line {
                        kind: l.kind,
                        old: l.old,
                        new: l.new,
                        text: l.text.to_string(),
                    })
                    .collect();
                f.hunks = review::hunks(&d.unified);
                f.classes = f
                    .hunks
                    .iter()
                    .map(|h| {
                        let lines = &lines[h.lines.clone()];
                        diff::classes_of(path, lines)
                    })
                    .collect();
            }
        }
        f
    }

    fn hunk(&self, key: &str) -> Option<&Hunk> {
        self.hunks.iter().find(|h| h.key == key)
    }
}

/// A diff asked for.
#[derive(Debug)]
struct Asked {
    path: String,
    version: FileVersion,
    /// When, on egui's clock.
    at: f64,
    /// The transcript's length then: a notice after it may say why no diff comes.
    cells: usize,
}

/// A revert of a file sent.
#[derive(Debug)]
struct Reverting {
    path: String,
    /// The transcript's length then: a notice after it may say it could not be done.
    cells: usize,
    /// Sent by "Revert all": confirmed together, by one toast (ui-spec.md 12.5).
    all: bool,
}

/// A revert of a hunk sent.
#[derive(Debug)]
struct HunkRevert {
    path: String,
    key: String,
    /// The transcript's length then: the engine's notice comes after it.
    cells: usize,
}

/// Lines selected: a hunk's, by their place in its file's diff lines.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Selection {
    path: String,
    key: String,
    anchor: usize,
    end: usize,
}

impl Selection {
    fn range(&self) -> (usize, usize) {
        (self.anchor.min(self.end), self.anchor.max(self.end))
    }
}

/// The comment being written: under the last of its lines.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Editing {
    path: String,
    /// The diff line it is drawn under.
    under: usize,
    comment: ReviewComment,
    /// It opened this frame: the field takes the focus.
    fresh: bool,
}

/// Where to go on the next frame.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Reveal {
    path: String,
    /// A hunk; `None`: the file's header.
    key: Option<String>,
}

/// What the Review tab keeps between frames.
#[derive(Debug, Default)]
pub struct ChangesUi {
    /// The diffs, by path, as they came.
    diffs: BTreeMap<String, FileDiff>,
    /// The diff on its way: one at a time.
    asked: Option<Asked>,
    /// Files whose diff could not be loaded, at the state it was asked for.
    failed: BTreeMap<String, FileVersion>,
    /// The session's last diff, as seen: a different one is new.
    seen: Option<ShownDiff>,
    seen_generation: u64,
    /// Reverts of files sent whose file is still listed. During a turn they wait for it to
    /// end, and the header reads "revert queued".
    reverting: Vec<Reverting>,
    /// Reverts of hunks sent, and those that wait for their file's next diff (another hunk
    /// of it is being reverted, so the `rev` they would name is about to change).
    hunk_reverts: Vec<HunkRevert>,
    hunk_queue: Vec<HunkId>,
    /// The "Revert all…" dialog is open.
    all_open: bool,
    /// The files "Revert all" reverted so far, while some of its reverts are under way.
    all_done: Vec<String>,
    /// The file the revert popover was opened for.
    prompt: Option<String>,
    /// The hunk the keys act on.
    pub current: Option<HunkId>,
    selection: Option<Selection>,
    editing: Option<Editing>,
    /// Kept hunks shown anyway (a click on a folded one).
    peek: BTreeSet<HunkId>,
    /// The counts' filters, by path: added lines only, removed lines only.
    filters: BTreeMap<String, (bool, bool)>,
    /// Each section's height when last drawn, by path.
    heights: BTreeMap<String, f32>,
    reveal: Option<Reveal>,
    /// Files to keep whole once their diff comes ("Keep file" before it did).
    keep_on_load: BTreeSet<String>,
    /// The tab's widgets drawn last frame: the keys act while one of them has the focus.
    ids: Vec<Id>,
    this_frame: Vec<Id>,
}

/// What the tab draws from, this frame.
struct Ctx<'a> {
    state: &'a AppState,
    session: &'a SessionId,
    review: Option<&'a SessionReview>,
    out: &'a mut Vec<InspectorAction>,
    /// Review mode at [`SIDE_BY_SIDE_FROM`] and wider: hunks show old and new side by side.
    side_by_side: bool,
}

/// Review mode shows hunks side by side from this width (plan-frontier 5.2).
pub const SIDE_BY_SIDE_FROM: f32 = 900.0;

impl Ctx<'_> {
    fn kept(&self, path: &str, key: &str) -> bool {
        self.review.is_some_and(|r| r.is_kept(path, key))
    }

    fn act(&mut self, a: ReviewAction) {
        self.out.push(InspectorAction::Ui(UiAction::Review(a)));
    }

    fn hunk_id(path: &str, key: &str) -> HunkId {
        (path.to_string(), key.to_string())
    }
}

impl ChangesUi {
    /// A revert of this file was sent and waits (during a turn) or is under way.
    pub fn is_reverting(&self, path: &str) -> bool {
        self.reverting.iter().any(|r| r.path == path)
    }

    /// A revert of this hunk was sent or waits to be.
    pub fn is_reverting_hunk(&self, path: &str, key: &str) -> bool {
        self.hunk_reverts
            .iter()
            .any(|r| r.path == path && r.key == key)
            || self.hunk_queue.iter().any(|(p, k)| p == path && k == key)
    }

    /// The diff shown for a file: its `rev` and its hunks' keys.
    pub fn shown_diff(&self, path: &str) -> Option<(&str, Vec<&str>)> {
        self.diffs.get(path).map(|d| {
            (
                d.rev.as_str(),
                d.hunks.iter().map(|h| h.key.as_str()).collect(),
            )
        })
    }

    /// Follow the session: keep the diffs that came, drop what left, confirm the reverts
    /// that are done with a toast. A revert the engine could not do says so in the
    /// transcript, and is forgotten here.
    pub(super) fn follow(&mut self, state: &AppState, out: &mut Vec<InspectorAction>) {
        let row = |p: &str| state.changes.iter().find(|c| c.path == p);
        // A diff that came: looked for only when the session's state changed.
        if state.generation != self.seen_generation && state.diff != self.seen {
            if let Some(d) = &state.diff
                && let Some(f) = row(&d.path)
            {
                let fresh = FileDiff::read(&d.path, d, FileVersion::of(f));
                let keys: Vec<String> = fresh.hunks.iter().map(|h| h.key.clone()).collect();
                if self.asked.as_ref().is_some_and(|a| a.path == d.path) {
                    self.asked = None;
                }
                self.failed.remove(&d.path);
                // Kept marks of hunks no longer there go.
                out.push(InspectorAction::Ui(UiAction::Review(ReviewAction::Hunks {
                    session: state.session.id.clone(),
                    path: d.path.clone(),
                    keys: keys.clone(),
                })));
                if self.keep_on_load.remove(&d.path) && !keys.is_empty() {
                    out.push(InspectorAction::Ui(UiAction::Review(ReviewAction::Keep {
                        session: state.session.id.clone(),
                        hunks: keys.iter().map(|k| (d.path.clone(), k.clone())).collect(),
                    })));
                }
                self.diffs.insert(d.path.clone(), fresh);
            }
            self.seen = state.diff.clone();
        }
        self.seen_generation = state.generation;
        self.diffs.retain(|p, _| row(p).is_some());
        self.failed.retain(|p, _| row(p).is_some());
        self.heights.retain(|p, _| row(p).is_some());
        self.filters.retain(|p, _| row(p).is_some());
        self.keep_on_load.retain(|p| row(p).is_some());
        self.peek.retain(|(p, _)| row(p).is_some());
        if self.asked.as_ref().is_some_and(|a| row(&a.path).is_none()) {
            self.asked = None;
        }
        if self.selection.as_ref().is_some_and(|s| {
            !self
                .diffs
                .get(&s.path)
                .is_some_and(|d| d.hunk(&s.key).is_some())
        }) {
            self.selection = None;
        }
        if self
            .editing
            .as_ref()
            .is_some_and(|e| row(&e.path).is_none())
        {
            self.editing = None;
        }
        // File reverts.
        let all_before = self.reverting.iter().any(|r| r.all);
        let mut all_done = std::mem::take(&mut self.all_done);
        self.reverting.retain(|r| {
            if row(&r.path).is_none() {
                if r.all {
                    all_done.push(r.path.clone());
                } else {
                    out.push(InspectorAction::Toast(format!("Reverted {}", r.path)));
                }
                return false;
            }
            !revert_failed(state, r)
        });
        // "Revert all": one toast once none of its reverts is under way.
        if all_before && !self.reverting.iter().any(|r| r.all) {
            match all_done.as_slice() {
                [] => {}
                [one] => out.push(InspectorAction::Toast(format!("Reverted {one}"))),
                many => out.push(InspectorAction::Toast(format!(
                    "Reverted {} files",
                    many.len()
                ))),
            }
            all_done.clear();
        }
        self.all_done = all_done;
        // Hunk reverts: the engine's notice says how each went; a file that left is done.
        self.hunk_reverts.retain(|r| {
            if row(&r.path).is_none() {
                return false;
            }
            match hunk_reverted(state, r) {
                Some(said) => {
                    out.push(InspectorAction::Toast(said));
                    false
                }
                None => true,
            }
        });
        self.hunk_queue.retain(|(p, _)| row(p).is_some());
        // Queued hunk reverts go once their file has no revert under way and its diff is
        // the one after it.
        let free: Vec<String> = self
            .hunk_queue
            .iter()
            .map(|(p, _)| p.clone())
            .filter(|p| !self.hunk_reverts.iter().any(|r| r.path == *p))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        for path in free {
            let Some(d) = self.diffs.get(&path) else {
                continue;
            };
            let keys: Vec<String> = self
                .hunk_queue
                .iter()
                .filter(|(p, _)| *p == path)
                .map(|(_, k)| k.clone())
                .collect();
            self.hunk_queue.retain(|(p, _)| *p != path);
            let hunks: Vec<u32> = d
                .hunks
                .iter()
                .filter(|h| keys.contains(&h.key))
                .map(|h| h.index)
                .collect();
            if hunks.is_empty() {
                continue;
            }
            out.push(InspectorAction::Op(Op::RevertHunks {
                path: path.clone(),
                rev: d.rev.clone(),
                hunks,
            }));
            for key in keys {
                self.hunk_reverts.push(HunkRevert {
                    path: path.clone(),
                    key,
                    cells: state.cells.len(),
                });
            }
        }
    }

    /// The pane was away (closed, or another route shown): its popover and dialog are gone.
    pub(super) fn came_back(&mut self, ctx: &Context) {
        if self.all_open {
            self.all_open = false;
            Dialog::reset(ctx, revert::ALL_DIALOG);
        }
    }

    fn revert_as(
        &mut self,
        state: &AppState,
        path: &str,
        all: bool,
        out: &mut Vec<InspectorAction>,
    ) {
        if self.is_reverting(path) {
            return;
        }
        out.push(InspectorAction::Op(Op::RevertFile {
            path: path.to_string(),
        }));
        self.reverting.push(Reverting {
            path: path.to_string(),
            cells: state.cells.len(),
            all,
        });
    }

    /// Revert one hunk: at once with the `rev` its diff was made from, or, while another
    /// hunk of the file is being reverted, once the file's next diff comes.
    fn revert_hunk(
        &mut self,
        state: &AppState,
        path: &str,
        key: &str,
        out: &mut Vec<InspectorAction>,
    ) {
        if self.is_reverting_hunk(path, key) || self.is_reverting(path) {
            return;
        }
        if self.hunk_reverts.iter().any(|r| r.path == path) {
            self.hunk_queue.push((path.to_string(), key.to_string()));
            return;
        }
        let Some(d) = self.diffs.get(path) else {
            return;
        };
        let Some(h) = d.hunk(key) else {
            return;
        };
        out.push(InspectorAction::Op(Op::RevertHunks {
            path: path.to_string(),
            rev: d.rev.clone(),
            hunks: vec![h.index],
        }));
        self.hunk_reverts.push(HunkRevert {
            path: path.to_string(),
            key: key.to_string(),
            cells: state.cells.len(),
        });
    }

    /// Ask for a file's diff.
    fn ask(
        &mut self,
        now: f64,
        state: &AppState,
        file: &FileChangeSummary,
        out: &mut Vec<InspectorAction>,
    ) {
        out.push(InspectorAction::Op(Op::FileDiff {
            path: file.path.clone(),
        }));
        self.failed.remove(&file.path);
        self.asked = Some(Asked {
            path: file.path.clone(),
            version: FileVersion::of(file),
            at: now,
            cells: state.cells.len(),
        });
    }

    /// The file's diff is wanted: no diff of its state is here or on its way.
    fn wants(&self, file: &FileChangeSummary) -> bool {
        let v = FileVersion::of(file);
        !self.diffs.get(&file.path).is_some_and(|d| d.version == v)
            && !self.failed.get(&file.path).is_some_and(|f| *f == v)
            && !self
                .asked
                .as_ref()
                .is_some_and(|a| a.path == file.path && a.version == v)
    }

    /// Give up on the diff on its way when the engine says it cannot show it, or does not
    /// answer in time; until then, wake when it is due.
    fn wait(&mut self, ctx: &Context, now: f64, state: &AppState) {
        let Some(a) = &self.asked else {
            return;
        };
        if diff_failed(state, a) || now - a.at >= DIFF_WAIT_S {
            self.failed.insert(a.path.clone(), a.version);
            self.asked = None;
        } else {
            ctx.request_repaint_after_secs((a.at + DIFF_WAIT_S - now).max(0.0) as f32);
        }
    }

    /// Every hunk shown, in the tab's order: files in the list's order, hunks in theirs.
    fn order(&self, state: &AppState) -> Vec<HunkId> {
        state
            .changes
            .iter()
            .filter_map(|f| self.diffs.get(&f.path).map(|d| (f, d)))
            .flat_map(|(f, d)| d.hunks.iter().map(|h| (f.path.clone(), h.key.clone())))
            .collect()
    }

    fn remember(&mut self, id: Id) {
        self.this_frame.push(id);
    }

    fn go(&mut self, to: HunkId) {
        self.reveal = Some(Reveal {
            path: to.0.clone(),
            key: Some(to.1.clone()),
        });
        self.current = Some(to);
    }
}

/// The engine said, after the diff was asked for, that it cannot show it: the file's saved
/// copy cannot be read, or the session no longer has changes to it (as `session.diff`
/// tells these apart in the host).
fn diff_failed(state: &AppState, asked: &Asked) -> bool {
    let unreadable = format!("cannot show the changes to {}: ", asked.path);
    let gone = format!("{} has no changes from this session", asked.path);
    notices_after(state, asked.cells).any(|t| t.starts_with(&unreadable) || t == gone)
}

/// The engine said, after a revert was sent, that it could not do it.
fn revert_failed(state: &AppState, r: &Reverting) -> bool {
    let failed = format!("cannot revert {}: ", r.path);
    let nothing = format!("{} has no changes from this session to revert", r.path);
    notices_after(state, r.cells).any(|t| t.starts_with(&failed) || t == nothing)
}

/// What the engine said of a hunk revert, as a toast: "Reverted lines 40–47 of
/// src/lexer.rs", or why nothing was reverted (`review.jsonl`'s words). `None` while it
/// has not said.
fn hunk_reverted(state: &AppState, r: &HunkRevert) -> Option<String> {
    let of = format!(" of {}", r.path);
    notices_after(state, r.cells)
        .find(|t| {
            (t.starts_with("reverted ") && t.ends_with(&of))
                || (t.contains(&r.path)
                    && (t.ends_with("nothing was reverted") || t.ends_with("not supported yet")))
        })
        .map(capitalised)
}

fn notices_after(state: &AppState, from: usize) -> impl Iterator<Item = &str> {
    state
        .cells
        .get(from..)
        .unwrap_or_default()
        .iter()
        .filter(|c| matches!(c.kind, CellKind::Notice(_)))
        .map(|c| c.text.as_str())
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// The reference "Comment to the agent" puts into the composer: the new file's lines of a
/// hunk, `@src/lexer.rs:40-49` for `@@ -40,8 +40,10 @@`, or just `@src/lexer.rs` without
/// one (as the macOS app writes it).
pub fn reference(path: &str, hunk: Option<&str>) -> String {
    let range = hunk.and_then(|h| {
        let ranges = h.strip_prefix("@@ -")?.split_once(" @@")?.0;
        let new = ranges.split_once(" +")?.1;
        let (start, count) = match new.split_once(',') {
            Some((s, n)) => (s.parse::<u32>().ok()?, n.parse::<u32>().ok()?),
            None => (new.parse::<u32>().ok()?, 1),
        };
        Some((start, count.max(1)))
    });
    match range {
        Some((start, 1)) => format!("@{path}:{start}"),
        Some((start, n)) => format!("@{path}:{start}-{}", start + n - 1),
        None => format!("@{path}"),
    }
}

/// A hunk header as the bar shows it: "@@ impl Lexer {", or its ranges without a context.
fn bar_title(h: &Hunk) -> String {
    if h.context.is_empty() {
        format!(
            "@@ \u{2212}{},{} +{},{}",
            h.old_start, h.old_lines, h.new_start, h.new_lines
        )
    } else {
        format!("@@ {}", h.context)
    }
}

/// The lines of a hunk the filters leave, by their place in the file's diff lines.
fn shown_lines(d: &FileDiff, h: &Hunk, filter: (bool, bool)) -> Vec<usize> {
    h.lines
        .clone()
        .filter(|&i| {
            let k = d.lines[i].kind;
            match filter {
                (false, false) => true,
                (add, del) => (add && k == DiffKind::Added) || (del && k == DiffKind::Removed),
            }
        })
        .collect()
}

/// The comment for lines `a..=b` of a file's diff: on the new side unless every line is a
/// removed one, quoting the first.
fn comment_for(path: &str, d: &FileDiff, a: usize, b: usize) -> Option<ReviewComment> {
    let lines: Vec<&Line> = (a..=b)
        .filter_map(|i| d.lines.get(i))
        .filter(|l| l.is_code())
        .collect();
    let first = lines.first()?;
    let old = lines.iter().all(|l| l.kind == DiffKind::Removed);
    let number = |l: &Line| if old { l.old } else { l.new };
    let numbered: Vec<u32> = lines.iter().filter_map(|l| number(l)).collect();
    let line = *numbered.first()?;
    let end = numbered.last().copied().filter(|e| *e > line);
    let code = lines
        .iter()
        .find(|l| number(l) == Some(line))
        .map_or(first.text.as_str(), |l| l.text.as_str());
    Some(ReviewComment {
        path: path.to_string(),
        line,
        end,
        side: if old { Side::Old } else { Side::New },
        code: code.to_string(),
        text: String::new(),
    })
}

/// The diff line a comment is drawn under: the last of its lines; `None` when they are no
/// longer in the diff.
fn under(d: &FileDiff, c: &ReviewComment) -> Option<usize> {
    let last = c.end.unwrap_or(c.line);
    d.lines.iter().rposition(|l| match c.side {
        Side::New => l.new == Some(last),
        Side::Old => l.kind == DiffKind::Removed && l.old == Some(last),
    })
}

/// The Review tab.
pub(super) fn show(
    ui: &mut Ui,
    input: &InspectorInput<'_>,
    st: &mut ChangesUi,
    out: &mut Vec<InspectorAction>,
) {
    let state = input.state;
    let files = &state.changes;
    st.ids = std::mem::take(&mut st.this_frame);
    if files.is_empty() {
        st.diffs.clear();
        st.asked = None;
        st.current = None;
        st.selection = None;
        st.editing = None;
        empty(
            ui,
            Icon::Diff,
            "No changes yet",
            "Files this session edits appear here.",
        );
        return;
    }
    let now = ui.input(|i| i.time);
    st.wait(ui.ctx(), now, state);
    let mut cx = Ctx {
        state,
        session: &state.session.id,
        review: input.review,
        out,
        side_by_side: input.review_mode && ui.available_width() >= SIDE_BY_SIDE_FROM,
    };
    // The hunk the keys act on is one that is shown.
    let order = st.order(state);
    if st.current.as_ref().is_some_and(|c| !order.contains(c)) {
        st.current = None;
    }
    keys(ui, st, &mut cx, &order, input.review_mode);
    ui.spacing_mut().item_spacing.y = 0.0;
    summary(ui, st, &mut cx, &order);
    let foot_h = FOOT_H;
    let h = (ui.available_height() - foot_h).max(0.0);
    let (_, area) = ui.allocate_space(vec2(ui.available_width(), h));
    let mut body = ui.new_child(
        UiBuilder::new()
            .max_rect(area)
            .layout(Layout::top_down(Align::Min)),
    );
    body.set_clip_rect(area.intersect(ui.clip_rect()));
    if body.is_rect_visible(area) {
        body.painter()
            .rect_filled(area, 0.0, look(&body).colors().background);
    }
    scroll::show(&mut body, scroll::vertical("inspector-review"), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let view = ui.clip_rect();
        for f in files {
            ui.push_id(f.path.as_str(), |ui| section(ui, st, &mut cx, f, view, now));
        }
        ui.add_space(look(ui).tokens().space.sp24);
    });
    foot(ui, st, &mut cx);
}

// ---------------------------------------------------------------------------------------
// Keys

/// The keys of 6.1.5, while the focus is in the tab (on one of its controls or lines) and
/// not in a text field.
fn keys(ui: &mut Ui, st: &mut ChangesUi, cx: &mut Ctx<'_>, order: &[HunkId], mode: bool) {
    let ctx = ui.ctx().clone();
    let focused = ctx.memory(|m| m.focused());
    let typing = ctx.text_edit_focused();
    let within = focused.is_some_and(|f| st.ids.contains(&f));
    if !within || typing {
        return;
    }
    let (n, p, sn, sp, a, sa, x, c, o, send, esc) = ui.input_mut(|i| {
        (
            i.consume_key(Modifiers::NONE, Key::N),
            i.consume_key(Modifiers::NONE, Key::P),
            i.consume_key(Modifiers::SHIFT, Key::N),
            i.consume_key(Modifiers::SHIFT, Key::P),
            i.consume_key(Modifiers::NONE, Key::A),
            i.consume_key(Modifiers::SHIFT, Key::A),
            i.consume_key(Modifiers::NONE, Key::X),
            i.consume_key(Modifiers::NONE, Key::C),
            i.consume_key(Modifiers::NONE, Key::O),
            i.consume_key(Modifiers::COMMAND, Key::Enter),
            mode && i.consume_key(Modifiers::NONE, Key::Escape),
        )
    });
    let at = st
        .current
        .as_ref()
        .and_then(|c| order.iter().position(|h| h == c));
    if n || p {
        let to = match (at, n) {
            (None, true) => order.first(),
            (None, false) => order.last(),
            (Some(k), true) => order.get(k + 1),
            (Some(k), false) => k.checked_sub(1).and_then(|k| order.get(k)),
        };
        if let Some(to) = to.cloned() {
            st.selection = None;
            st.go(to);
        }
    }
    if sn || sp {
        let files: Vec<&str> = cx.state.changes.iter().map(|f| f.path.as_str()).collect();
        let here = st
            .current
            .as_ref()
            .and_then(|c| files.iter().position(|p| *p == c.0));
        let to = match (here, sn) {
            (None, true) => files.first(),
            (None, false) => files.last(),
            (Some(k), true) => files.get(k + 1),
            (Some(k), false) => k.checked_sub(1).and_then(|k| files.get(k)),
        };
        if let Some(path) = to {
            match order.iter().find(|h| h.0 == *path) {
                Some(first) => st.go(first.clone()),
                None => {
                    st.reveal = Some(Reveal {
                        path: path.to_string(),
                        key: None,
                    })
                }
            }
        }
    }
    if a && let Some(cur) = st.current.clone() {
        if cx.kept(&cur.0, &cur.1) {
            cx.act(ReviewAction::Unkeep {
                session: cx.session.clone(),
                hunk: cur,
            });
        } else {
            cx.act(ReviewAction::Keep {
                session: cx.session.clone(),
                hunks: vec![cur.clone()],
            });
            // On to the next hunk not kept.
            if let Some(next) = next_unkept(order, cx, Some(&cur)) {
                st.go(next);
            }
        }
    }
    if sa && let Some(cur) = st.current.clone() {
        keep_file(st, cx, &cur.0);
    }
    if x && let Some(cur) = st.current.clone() {
        st.revert_hunk(cx.state, &cur.0, &cur.1, cx.out);
    }
    if c {
        comment_on_selection(st, cx.review);
    }
    if o {
        let (path, line) = match (&st.selection, &st.current) {
            (Some(s), _) => (s.path.clone(), selection_line(st, s)),
            (None, Some(cur)) => (
                cur.0.clone(),
                st.diffs
                    .get(&cur.0)
                    .and_then(|d| d.hunk(&cur.1))
                    .map(|h| h.line()),
            ),
            (None, None) => match cx.state.changes.first() {
                Some(f) => (f.path.clone(), None),
                None => return,
            },
        };
        cx.act(ReviewAction::Open {
            session: cx.session.clone(),
            path,
            line,
        });
    }
    if send {
        cx.act(ReviewAction::Send {
            session: cx.session.clone(),
        });
    }
    if esc {
        cx.act(ReviewAction::Mode(false));
    }
}

/// The first line selected, by its number in the file as it is now (or before, for removed
/// lines).
fn selection_line(st: &ChangesUi, s: &Selection) -> Option<u32> {
    let d = st.diffs.get(&s.path)?;
    let (a, b) = s.range();
    (a..=b)
        .filter_map(|i| d.lines.get(i))
        .find_map(|l| l.new.or(l.old))
}

/// The next hunk not kept after `from` (wrapping round), else none.
fn next_unkept(order: &[HunkId], cx: &Ctx<'_>, from: Option<&HunkId>) -> Option<HunkId> {
    let start = from
        .and_then(|f| order.iter().position(|h| h == f))
        .map_or(0, |k| k + 1);
    (0..order.len())
        .map(|i| &order[(start + i) % order.len()])
        .find(|h| Some(*h) != from && !cx.kept(&h.0, &h.1))
        .cloned()
}

/// "Keep file" and Shift+A: every hunk of the file, or, when they are all kept already,
/// none. A file whose diff has not come is kept when it does.
fn keep_file(st: &mut ChangesUi, cx: &mut Ctx<'_>, path: &str) {
    let Some(d) = st.diffs.get(path) else {
        st.keep_on_load.insert(path.to_string());
        return;
    };
    let ids: Vec<HunkId> = d.hunks.iter().map(|h| Ctx::hunk_id(path, &h.key)).collect();
    if !ids.is_empty() && ids.iter().all(|(p, k)| cx.kept(p, k)) {
        for hunk in ids {
            cx.act(ReviewAction::Unkeep {
                session: cx.session.clone(),
                hunk,
            });
        }
    } else if !ids.is_empty() {
        cx.act(ReviewAction::Keep {
            session: cx.session.clone(),
            hunks: ids,
        });
    }
}

/// C: a comment on the lines selected, or on the current hunk's first changed line.
fn comment_on_selection(st: &mut ChangesUi, review: Option<&SessionReview>) {
    let target = match (&st.selection, &st.current) {
        (Some(s), _) => {
            let (a, b) = s.range();
            Some((s.path.clone(), a, b))
        }
        (None, Some((path, key))) => st.diffs.get(path).and_then(|d| {
            let h = d.hunk(key)?;
            let i = h
                .lines
                .clone()
                .find(|&i| matches!(d.lines[i].kind, DiffKind::Added | DiffKind::Removed))
                .unwrap_or(h.lines.start);
            Some((path.clone(), i, i))
        }),
        (None, None) => None,
    };
    if let Some((path, a, b)) = target {
        open_editor(st, review, &path, a, b);
    }
}

/// Open the comment field under lines `a..=b` of a file; on lines that have a draft, with
/// its words.
fn open_editor(st: &mut ChangesUi, review: Option<&SessionReview>, path: &str, a: usize, b: usize) {
    let Some(d) = st.diffs.get(path) else {
        return;
    };
    let Some(mut comment) = comment_for(path, d, a, b) else {
        return;
    };
    if let Some(draft) = review.and_then(|r| {
        r.drafts_of(path)
            .find(|c| c.line == comment.line && c.side == comment.side)
    }) {
        comment.text = draft.text.clone();
        comment.end = draft.end.or(comment.end);
    }
    let under = under(d, &comment).unwrap_or(b);
    st.editing = Some(Editing {
        path: path.to_string(),
        under,
        comment,
        fresh: true,
    });
}

// ---------------------------------------------------------------------------------------
// The summary bar

/// "2 of 5 hunks kept · 1 comment", a button that goes to the next hunk not kept; then
/// "Keep all" and "Revert all…". A line under the bar fills as hunks are kept.
fn summary(ui: &mut Ui, st: &mut ChangesUi, cx: &mut Ctx<'_>, order: &[HunkId]) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    let (_, rect) = ui.allocate_space(vec2(w, SUMMARY_H));
    let kept = order.iter().filter(|(p, k)| cx.kept(p, k)).count();
    let comments = cx.review.map_or(0, |r| r.drafts.len());
    let said = review::summary(kept, order.len(), comments);
    let n = cx.state.changes.len();
    let (added, removed) = cx
        .state
        .changes
        .iter()
        .fold((0u32, 0u32), |(a, r), f| (a + f.added, r + f.removed));
    let inner = Rect::from_min_max(
        pos2(rect.left() + t.space.sp8, rect.top()),
        pos2(rect.right() - t.space.sp8, rect.bottom()),
    );
    let keep = Button::new("Keep all").small().ghost().icon(Icon::Check);
    let undo = Button::new("Revert all\u{2026}").small().ghost();
    let buttons_w = keep.width(ui) + t.space.sp4 + undo.width(ui);
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = t.space.sp4;
    // The kept count: a button to the next hunk not kept.
    let words = if said.is_empty() {
        format!("{} changed", files_word(n))
    } else {
        said.clone()
    };
    let room = (inner.width() - buttons_w - t.space.sp8).max(0.0);
    let next = link(
        &mut row,
        &words,
        Some(Icon::ArrowDown),
        room * 0.62,
        names::NEXT_HUNK,
        &said_or(&said, &words),
    );
    st.remember(next.id);
    tooltip::show(&next, "Go to the next hunk not kept", None);
    if next.clicked()
        && let Some(to) = next_unkept(order, cx, st.current.as_ref())
    {
        st.selection = None;
        st.go(to);
    }
    // The totals, quiet, when there is room.
    let mut job = LayoutJob::default();
    job.append(
        &format!("+{added}"),
        0.0,
        look.format(Type::CodeSmall, c.diff_add_quiet),
    );
    job.append(
        &format!("\u{2212}{removed}"),
        t.space.sp6,
        look.format(Type::CodeSmall, c.diff_del_quiet),
    );
    let g = ctx.fonts_mut(|f| f.layout_job(job));
    let used = row.min_rect().width();
    if used + t.space.sp8 + g.size().x + t.space.sp8 <= inner.width() - buttons_w {
        row.add_space(t.space.sp4);
        let (r, resp) = row.allocate_exact_size(g.size(), Sense::hover());
        row.painter().galley(r.min, g, c.text);
        let totals = format!("+{added} \u{2212}{removed}");
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &totals));
    }
    row.add_space((inner.width() - row.min_rect().width() - buttons_w).max(0.0));
    let all_kept = !order.is_empty() && kept == order.len();
    let resp = row.add(if all_kept {
        Button::new("All kept").small().ghost().icon(Icon::Check)
    } else {
        keep
    });
    row.ctx()
        .accesskit_node_builder(resp.id, |n| n.set_label(names::KEEP_ALL));
    st.remember(resp.id);
    if resp.clicked() {
        if all_kept {
            for hunk in order.iter().cloned() {
                cx.act(ReviewAction::Unkeep {
                    session: cx.session.clone(),
                    hunk,
                });
            }
        } else {
            if !order.is_empty() {
                cx.act(ReviewAction::Keep {
                    session: cx.session.clone(),
                    hunks: order.to_vec(),
                });
            }
            for f in &cx.state.changes {
                if !st.diffs.contains_key(&f.path) {
                    st.keep_on_load.insert(f.path.clone());
                }
            }
        }
    }
    let resp = row.add(undo);
    // The name of 8.3, without the ellipsis the label ends in.
    row.ctx()
        .accesskit_node_builder(resp.id, |n| n.set_label(names::REVERT_ALL));
    st.remember(resp.id);
    if resp.clicked() {
        st.all_open = true;
    }
    // The progress line: the share of hunks kept, gliding on `smooth`.
    let share = if order.is_empty() {
        0.0
    } else {
        kept as f32 / order.len() as f32
    };
    let x = Motion::spring(
        &ctx,
        Id::unique("low-review-kept-share"),
        share,
        Spring::smooth(),
        Settle::UNIT,
    );
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let y = rect.bottom() - t.stroke.hairline / 2.0;
        p.hline(
            rect.x_range(),
            y,
            Stroke::new(t.stroke.hairline, c.border_subtle),
        );
        if x > 0.001 {
            let bar = Rect::from_min_max(
                pos2(rect.left(), rect.bottom() - 2.0),
                pos2(rect.left() + rect.width() * x, rect.bottom()),
            );
            p.rect_filled(bar, 0.0, motion::mix(c.accent, c.success, x));
        }
    }
}

fn said_or(said: &str, words: &str) -> String {
    if said.is_empty() {
        words.to_string()
    } else {
        said.to_string()
    }
}

/// A quiet text button: `small` at weight 500, `text_muted` at rest, `text` and the hover
/// layer under the pointer, an icon after it; named `name` with `value`.
fn link(
    ui: &mut Ui,
    words: &str,
    icon: Option<Icon>,
    max_w: f32,
    name: &str,
    value: &str,
) -> Response {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let icon_w = icon.map_or(0.0, |_| t.size.fixed.icon_sm + t.space.sp4);
    let pad = t.space.sp6;
    let g = look.layout(
        ui.ctx(),
        words,
        Type::SmallStrong,
        c.text,
        Fit::Truncate((max_w - icon_w - 2.0 * pad).max(0.0)),
    );
    let size = vec2(g.size().x + icon_w + 2.0 * pad, 24.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let press = Motion::press(
        ui.ctx(),
        resp.id,
        resp.hovered(),
        resp.is_pointer_button_down_on(),
    );
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        let r = press.rect(rect);
        if press.hover > 0.0 {
            p.rect_filled(
                r,
                theme::corner(t.radius.sm),
                c.hover.gamma_multiply(press.hover),
            );
        }
        if press.press > 0.0 {
            p.rect_filled(
                r,
                theme::corner(t.radius.sm),
                c.pressed.gamma_multiply(press.press),
            );
        }
        let ink = motion::mix(c.text_muted, c.text_strong, press.hover);
        let y = r.center().y;
        p.galley(pos2(r.left() + pad, y - g.size().y / 2.0), g.clone(), ink);
        if let Some(i) = icon {
            let s = t.size.fixed.icon_sm;
            icons::paint(
                &p,
                i,
                pos2(r.left() + pad + g.size().x + t.space.sp4 + s / 2.0, y),
                s,
                ink,
            );
        }
        if resp.has_focus() && theme::focus_visible(ui.ctx()) {
            focus_ring(&p, rect, t.radius.sm, &look);
        }
    }
    let (name, value) = (name.to_string(), value.to_string());
    resp.widget_info(|| WidgetInfo {
        label: Some(name.clone()),
        current_text_value: Some(value.clone()),
        ..WidgetInfo::new(Role::Button)
    });
    if g.elided {
        tooltip::show(&resp, words, None);
    }
    resp
}

// ---------------------------------------------------------------------------------------
// File sections

/// One file: its header, which sticks to the top while its hunks scroll, then its hunks.
/// Far from the view it is only room of its last height.
fn section(
    ui: &mut Ui,
    st: &mut ChangesUi,
    cx: &mut Ctx<'_>,
    f: &FileChangeSummary,
    view: Rect,
    now: f64,
) {
    let w = ui.available_width();
    let top = ui.cursor().top();
    let last_h = st.heights.get(&f.path).copied().unwrap_or_else(|| {
        HEADER_H
            + if st.diffs.contains_key(&f.path) {
                0.0
            } else {
                LOADING_H
            }
    });
    let margin = view.height();
    let near = top < view.bottom() + margin && top + last_h > view.top() - margin;
    let target = st.reveal.as_ref().is_some_and(|r| r.path == f.path);
    // Its diff, when it nears the view, or is wanted whole.
    if (near || target || st.keep_on_load.contains(&f.path)) && st.asked.is_none() && st.wants(f) {
        st.ask(now, cx.state, f, cx.out);
    }
    if !near && !target {
        ui.allocate_space(vec2(w, last_h));
        return;
    }
    let d = st.diffs.get(&f.path);
    let hunks = d.map_or(0, |d| d.hunks.len());
    let kept = d.map_or(0, |d| {
        d.hunks.iter().filter(|h| cx.kept(&f.path, &h.key)).count()
    });
    let value = review::file_value(f.created, f.added, f.removed, kept, hunks);
    let path = f.path.clone();
    let resp = ui.scope_builder(
        UiBuilder::new()
            .accessibility_role(Role::Group)
            .accessibility_label(path.clone()),
        |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let (_, slot) = ui.allocate_space(vec2(w, HEADER_H));
            // Sticky: down to the view's top, but not past the section's end.
            let end = slot.top() + last_h;
            let y = view
                .top()
                .max(slot.top())
                .min(end - HEADER_H)
                .max(slot.top());
            let at = Rect::from_min_size(pos2(slot.left(), y), slot.size());
            let stuck = y > slot.top() + 0.5;
            header(ui, st, cx, f, at, stuck, hunks, kept);
            if st
                .reveal
                .as_ref()
                .is_some_and(|r| r.path == f.path && r.key.is_none())
            {
                ui.scroll_to_rect(slot, Some(Align::TOP));
                st.reveal = None;
            }
            // The hunks are clipped under the header that sticks above them.
            let mut clip = ui.clip_rect();
            clip.min.y = clip.min.y.max(at.bottom());
            ui.scope(|ui| {
                ui.set_clip_rect(clip);
                body(ui, st, cx, f, now);
            });
        },
    );
    let h = resp.response.rect.height().max(HEADER_H);
    if (h - last_h).abs() > 0.5 {
        st.heights.insert(f.path.clone(), h);
    }
    let id = ui
        .ctx()
        .accesskit_node_builder(resp.response.id, |n| n.set_value(value));
    let _ = id;
}

/// The file header: the outlined kind mark, the path (a button that opens the file at the
/// line), the counts (toggles that filter the lines), "Keep file" and "Revert…" ("Delete…"
/// for a file the session created), on `surface`; its context menu (7.5).
#[allow(clippy::too_many_arguments)]
fn header(
    ui: &mut Ui,
    st: &mut ChangesUi,
    cx: &mut Ctx<'_>,
    f: &FileChangeSummary,
    rect: Rect,
    stuck: bool,
    hunks: usize,
    kept: usize,
) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    // The header's own surface: a click target for its context menu.
    let back = ui.interact(rect, ui.scope_id().with("header"), Sense::CLICK);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, 0.0, c.surface);
        let line = Stroke::new(t.stroke.hairline, c.border_subtle);
        p.hline(
            rect.x_range(),
            rect.bottom() - t.stroke.hairline / 2.0,
            line,
        );
        if stuck {
            // A shadow line under a header that sticks.
            let s = Rect::from_min_size(rect.left_bottom(), vec2(rect.width(), 3.0));
            p.rect_filled(s, 0.0, c.shadow.gamma_multiply(0.35));
        }
    }
    let all_kept = hunks > 0 && kept == hunks;
    let queued = st.is_reverting(&f.path);
    let filter = st.filters.get(&f.path).copied().unwrap_or_default();
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(t.space.sp8, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = t.space.sp4;
    // The right side first in width, drawn after in reading order.
    let keep = if all_kept {
        Button::new("Kept").small().ghost().icon(Icon::Check)
    } else {
        Button::new("Keep file").small().ghost()
    };
    let (undo_label, undo_name) = if f.created {
        ("Delete\u{2026}", names::DELETE_FILE)
    } else {
        ("Revert\u{2026}", names::REVERT_FILE)
    };
    let undo = Button::new(undo_label).small().ghost().icon(Icon::Undo);
    let right_w = keep.width(&row) + t.space.sp4 + undo.width(&row);
    let mark_w = t.size.fixed.icon_sm;
    let counts_w = 2.0 * 44.0;
    let room = (rect.width() - 2.0 * t.space.sp8 - right_w - mark_w - counts_w - 4.0 * t.space.sp4)
        .max(40.0);
    // The kind mark, and a check when every hunk is kept.
    let (mr, _) = row.allocate_exact_size(vec2(mark_w, mark_w), Sense::hover());
    if row.is_rect_visible(mr) {
        let p = row.painter();
        if all_kept {
            let pop = Motion::tween_from(
                &ctx,
                row.scope_id().with("kept-pop"),
                Some(t.motion.pop_scale),
                1.0,
                t.motion.base_ms,
                Curve::enter(),
            );
            icons::paint(
                p,
                Glyph::Check,
                mr.center(),
                t.size.fixed.status_glyph * pop,
                c.success,
            );
        } else {
            mark(p, &look, mr, f.created);
        }
    }
    // The path: opens the file at the line.
    let line = st
        .selection
        .as_ref()
        .filter(|s| s.path == f.path)
        .and_then(|s| selection_line(st, s))
        .or_else(|| {
            st.current
                .as_ref()
                .filter(|c| c.0 == f.path)
                .and_then(|c| st.diffs.get(&f.path)?.hunk(&c.1).map(|h| h.line()))
        })
        .or_else(|| st.diffs.get(&f.path)?.hunks.first().map(|h| h.line()));
    let open = path_button(&mut row, &f.path, room, all_kept, line);
    st.remember(open.id);
    if open.clicked() {
        cx.act(ReviewAction::Open {
            session: cx.session.clone(),
            path: f.path.clone(),
            line,
        });
    }
    // The counts: filters.
    let mut toggled = None;
    if f.added > 0 {
        let r = count_toggle(&mut row, true, f.added, filter.0);
        st.remember(r.id);
        if r.clicked() {
            toggled = Some((!filter.0, false));
        }
    }
    if f.removed > 0 {
        let r = count_toggle(&mut row, false, f.removed, filter.1);
        st.remember(r.id);
        if r.clicked() {
            toggled = Some((false, !filter.1));
        }
    }
    if let Some(t) = toggled {
        st.filters.insert(f.path.clone(), t);
    }
    if queued {
        let g = look.layout(&ctx, QUEUED, Type::Small, c.text_muted, Fit::Extend);
        row.add_space(t.space.sp4);
        let (r, resp) = row.allocate_exact_size(g.size(), Sense::hover());
        row.painter().galley(r.min, g, c.text_muted);
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, QUEUED));
    }
    // The buttons at the right, with an id of their own: what comes before them changes.
    let mut row = row.new_child(
        UiBuilder::new()
            .scope_id(ui.scope_id().with("file-buttons"))
            .max_rect(Rect::from_min_max(
                pos2(rect.right() - t.space.sp8 - right_w - 1.0, rect.top()),
                pos2(rect.right() - t.space.sp8, rect.bottom()),
            ))
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = t.space.sp4;
    let k = row.add(keep);
    row.ctx()
        .accesskit_node_builder(k.id, |n| n.set_label(names::KEEP_FILE));
    st.remember(k.id);
    if k.clicked() {
        keep_file(st, cx, &f.path);
    }
    let undo_id = row.scope_id().with("revert-file");
    let u = row.add(if queued { undo.disabled(QUEUED) } else { undo });
    row.ctx()
        .accesskit_node_builder(u.id, |n| n.set_label(undo_name));
    st.remember(u.id);
    if u.clicked() {
        st.prompt = Some(f.path.clone());
        Popover::open(&ctx, undo_id);
    }
    // The popover asks first (6.9).
    if Popover::is_open(&ctx, undo_id) {
        let anchor = ui.interact(u.rect, undo_id, Sense::hover());
        let answer = Popover::new(&anchor, undo_name)
            .show(ui, |ui| revert::prompt(ui, f, cx.state.busy))
            .flatten();
        if let Some(yes) = answer {
            if yes {
                st.revert_as(cx.state, &f.path, false, cx.out);
            }
            st.prompt = None;
            Popover::close(&ctx, undo_id);
        }
    }
    // The context menu (7.5): Open the file · Copy path · Keep file · Revert this file…
    let revert_item = MenuItem::new(if f.created {
        "Delete this file\u{2026}"
    } else {
        "Revert this file\u{2026}"
    });
    let revert_item = if queued {
        revert_item.disabled(QUEUED)
    } else {
        revert_item
    };
    let entries = [
        MenuEntry::item("Open the file"),
        MenuEntry::item("Copy path"),
        MenuEntry::item("Comment to the agent"),
        MenuEntry::item("Keep file"),
        MenuEntry::Separator,
        revert_item.destructive().into(),
    ];
    match Menu::new(&entries).context(ui, &back) {
        Some(0) => cx.act(ReviewAction::Open {
            session: cx.session.clone(),
            path: f.path.clone(),
            line,
        }),
        Some(1) => cx.out.push(InspectorAction::Copy(f.path.clone())),
        Some(2) => cx
            .out
            .push(InspectorAction::Mention(reference(&f.path, None))),
        Some(3) => keep_file(st, cx, &f.path),
        Some(5) => {
            st.prompt = Some(f.path.clone());
            Popover::open(&ctx, undo_id);
        }
        _ => {}
    }
}

/// The outlined 14 pt kind mark (5.13): `~` changed, `+` created, in `text_muted`.
fn mark(p: &egui::Painter, look: &Look, r: Rect, created: bool) {
    let t = look.tokens();
    let c = look.colors();
    p.rect_stroke(
        r,
        theme::corner(t.radius.xs),
        Stroke::new(t.stroke.hairline, c.text_muted),
        egui::StrokeKind::Inside,
    );
    let mut f = look.format(Type::Micro, c.text_muted);
    f.font_id = egui::FontId::monospace(f.font_id.size);
    let letter = if created { "+" } else { "~" };
    let g = p
        .ctx()
        .fonts_mut(|fonts| fonts.layout_job(LayoutJob::single_section(letter.into(), f)));
    p.galley(r.center() - g.size() / 2.0, g, c.text_muted);
}

/// The path in `code_small` at weight 500, cut in the middle: a button, "Open {path}",
/// underlined under the pointer.
fn path_button(ui: &mut Ui, path: &str, room: f32, quiet: bool, line: Option<u32>) -> Response {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let shown = look.elide_path(&ctx, path, Type::CodeSmall, room);
    let mut f = super::weighted(Type::CodeSmall, 500, c.text, ui);
    f.color = c.text;
    let g = theme::layout_format(&ctx, shown.clone(), f, Fit::Extend);
    let pad = t.space.sp4;
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 2.0 * pad, 24.0), Sense::click());
    let press = Motion::press(
        &ctx,
        resp.id,
        resp.hovered(),
        resp.is_pointer_button_down_on(),
    );
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        let rest = if quiet { c.text_muted } else { c.text };
        let ink = motion::mix(rest, c.accent, press.hover);
        if press.press > 0.0 {
            p.rect_filled(
                rect,
                theme::corner(t.radius.sm),
                c.pressed.gamma_multiply(press.press),
            );
        }
        let at = pos2(rect.left() + pad, rect.center().y - g.size().y / 2.0);
        p.galley_with_override_text_color(at, g.clone(), ink);
        if press.hover > 0.0 {
            let y = at.y + g.size().y;
            p.hline(
                at.x..=at.x + g.size().x,
                y,
                Stroke::new(t.stroke.hairline, ink.gamma_multiply(press.hover)),
            );
        }
        if resp.has_focus() && theme::focus_visible(&ctx) {
            focus_ring(&p, rect, t.radius.sm, &look);
        }
    }
    let name = names::fill(names::OPEN_PATH, &[("path", path)]);
    let value = line.map(|l| format!("line {l}"));
    resp.widget_info(|| WidgetInfo {
        label: Some(name.clone()),
        current_text_value: value.clone(),
        ..WidgetInfo::new(Role::Button)
    });
    let tip = match line {
        Some(l) => format!("Open {path} at line {l}"),
        None => format!("Open {path}"),
    };
    tooltip::show(&resp, &tip, Some(&Keys::words(&["O"])));
    resp
}

/// A count that filters the file's lines to the added (`+18`) or removed (`−4`) ones: quiet
/// at rest, in full under the pointer and while it filters, on the `selected` layer then.
fn count_toggle(ui: &mut Ui, added: bool, n: u32, on: bool) -> Response {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let (words, full, quiet, name) = if added {
        (
            format!("+{n}"),
            c.diff_add,
            c.diff_add_quiet,
            names::ADDED_LINES,
        )
    } else {
        (
            format!("\u{2212}{n}"),
            c.diff_del,
            c.diff_del_quiet,
            names::REMOVED_LINES,
        )
    };
    let g = look.layout_numbers(&ctx, words.clone(), Type::CodeSmall, full, Fit::Extend);
    let pad = t.space.sp6;
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 2.0 * pad, 20.0), Sense::click());
    let press = Motion::press(
        &ctx,
        resp.id,
        resp.hovered(),
        resp.is_pointer_button_down_on(),
    );
    let lit = Motion::fade(&ctx, resp.id.with("on"), on, t.motion.fast_ms);
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        let r = press.rect(rect);
        let radius = theme::corner(r.height() / 2.0);
        if lit > 0.0 {
            p.rect_filled(r, radius, c.selected.gamma_multiply(lit));
            p.rect_stroke(
                r,
                radius,
                Stroke::new(t.stroke.hairline, full.gamma_multiply(lit)),
                egui::StrokeKind::Inside,
            );
        }
        if press.hover > 0.0 {
            p.rect_filled(r, radius, c.hover.gamma_multiply(press.hover));
        }
        let ink = motion::mix(quiet, full, press.hover.max(lit));
        p.galley_with_override_text_color(r.center() - g.size() / 2.0, g, ink);
        if resp.has_focus() && theme::focus_visible(&ctx) {
            focus_ring(&p, rect, rect.height() / 2.0, &look);
        }
    }
    let label = name.to_string();
    let value = n.to_string();
    resp.widget_info(|| WidgetInfo {
        label: Some(label.clone()),
        current_text_value: Some(value.clone()),
        selected: Some(on),
        ..WidgetInfo::new(Role::Button)
    });
    ctx.accesskit_node_builder(resp.id, |node| {
        node.set_toggled(if on {
            egui::accesskit::Toggled::True
        } else {
            egui::accesskit::Toggled::False
        })
    });
    let tip = match (added, on) {
        (true, false) => "Show only the added lines",
        (false, false) => "Show only the removed lines",
        _ => "Show every line",
    };
    tooltip::show(&resp, tip, None);
    resp
}

/// What is under the header: the hunks, skeleton lines while the diff is on its way, or
/// "Could not load the diff." with "Try again".
fn body(ui: &mut Ui, st: &mut ChangesUi, cx: &mut Ctx<'_>, f: &FileChangeSummary, now: f64) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let Some(d) = st.diffs.get(&f.path) else {
        let failed = st.failed.contains_key(&f.path);
        if failed {
            let (_, rect) = ui.allocate_space(vec2(w, FAILED_H));
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect.shrink(t.space.sp12))
                    .layout(Layout::top_down(Align::Center)),
            );
            child.spacing_mut().item_spacing.y = t.space.sp8;
            text(
                &mut child,
                "Could not load the diff.",
                Type::Ui,
                c.text_muted,
                Fit::Truncate(w),
            );
            let again = child.add(Button::new("Try again").small());
            st.remember(again.id);
            if again.clicked() {
                st.ask(now, cx.state, f, cx.out);
            }
        } else {
            // Quiet placeholder lines, once it has taken 150 ms (5.16); still, so a diff
            // that is slow to come draws no frames meanwhile.
            let (_, rect) = ui.allocate_space(vec2(w, LOADING_H));
            let since = st
                .asked
                .as_ref()
                .filter(|a| a.path == f.path)
                .map_or(now, |a| a.at);
            let delay = SKELETON_AFTER_S;
            if now - since < delay {
                ui.ctx()
                    .request_repaint_after_secs((since + delay - now).max(0.0) as f32);
            } else if ui.is_rect_visible(rect) {
                let inner = rect.shrink(t.space.sp12);
                let p = ui.painter();
                for (i, frac) in [0.72_f32, 0.9, 0.48].iter().enumerate() {
                    let y = inner.top() + i as f32 * 20.0;
                    let bar = Rect::from_min_size(
                        pos2(inner.left(), y + 4.0),
                        vec2(inner.width() * frac, 10.0),
                    );
                    p.rect_filled(bar, theme::corner(t.radius.xs), c.hover);
                }
            }
        }
        return;
    };
    match d.body {
        Body::Binary | Body::TooLarge(_) => {
            let words = match d.body {
                Body::TooLarge(n) => format!("Too large to show ({})", low_view::format::bytes(n)),
                _ => "Binary file changed".to_string(),
            };
            let (_, rect) = ui.allocate_space(vec2(w, NOTICE_H));
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect.shrink2(vec2(t.space.sp12, 0.0)))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            text(
                &mut child,
                &words,
                Type::Small,
                c.text_muted,
                Fit::Truncate(w),
            );
            return;
        }
        Body::Lines => {}
    }
    let n = d.hunks.len();
    for k in 0..n {
        let key = st.diffs[&f.path].hunks[k].key.clone();
        ui.push_id(("hunk", k, key.as_str()), |ui| hunk(ui, st, cx, f, k));
    }
    // Comments whose lines are no longer in the diff: at the end of the file.
    let orphans: Vec<ReviewComment> = cx
        .review
        .map(|r| {
            r.drafts_of(&f.path)
                .filter(|c| st.diffs.get(&f.path).is_none_or(|d| under(d, c).is_none()))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    for (i, comment) in orphans.iter().enumerate() {
        let h = saved_height(ui, comment, w);
        let (_, rect) = ui.allocate_space(vec2(w, h));
        ui.push_id(("orphan", i), |ui| saved(ui, st, cx, comment, rect));
    }
}

/// One hunk: its bar, then its lines with the comments under them; folded to the bar once
/// kept, unless shown anyway.
fn hunk(ui: &mut Ui, st: &mut ChangesUi, cx: &mut Ctx<'_>, f: &FileChangeSummary, k: usize) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    let path = f.path.as_str();
    let d = &st.diffs[path];
    let h = d.hunks[k].clone();
    let id = Ctx::hunk_id(path, &h.key);
    let kept = cx.kept(path, &h.key);
    let peeking = st.peek.contains(&id);
    let folded = kept && !peeking;
    let current = st.current.as_ref() == Some(&id);
    let reverting = st.is_reverting_hunk(path, &h.key);
    let filter = st.filters.get(path).copied().unwrap_or_default();
    let shown = shown_lines(d, &h, filter);
    // What goes under the lines: saved comments, and the field being written.
    let mut gaps: Vec<(usize, f32, Gap)> = Vec::new();
    if let Some(r) = cx.review {
        for comment in r.drafts_of(path) {
            if st
                .editing
                .as_ref()
                .is_some_and(|e| e.path == path && same_place(&e.comment, comment))
            {
                continue;
            }
            if let Some(u) = under(d, comment)
                && let Some(row) = shown.iter().position(|&i| i == u)
            {
                gaps.push((
                    row,
                    saved_height(ui, comment, w),
                    Gap::Saved(comment.clone()),
                ));
            }
        }
    }
    if let Some(e) = &st.editing
        && e.path == path
        && let Some(row) = shown.iter().position(|&i| i == e.under)
    {
        gaps.push((row, editor_height(&look), Gap::Editor));
    }
    gaps.sort_by_key(|g| g.0);
    let body_h = {
        let rows: Vec<DiffLine<'_>> = shown.iter().map(|&i| d.lines[i].view()).collect();
        HunkLines::height_of(
            &rows,
            &gaps.iter().map(|g| (g.0, g.1)).collect::<Vec<_>>(),
            cx.side_by_side,
            &look,
        )
    };
    // The lines fold on `base_ms` when the hunk is kept, and open when shown again.
    let open = Motion::tween(
        &ctx,
        ui.scope_id().with("open"),
        if folded { 0.0 } else { 1.0 },
        t.motion.base_ms,
        Curve::enter(),
    );
    let group_rect = Rect::from_min_size(ui.cursor().min, vec2(w, BAR_H + body_h * open));
    let hot = current || ui.rect_contains_pointer(group_rect);
    let name = names::fill(names::HUNK, &[("n", &h.line().to_string())]);
    let value = if reverting {
        if cx.state.busy { QUEUED } else { REVERTING }.to_string()
    } else if kept {
        "kept".to_string()
    } else {
        String::new()
    };
    let group = ui.scope_builder(
        UiBuilder::new()
            .accessibility_role(Role::Group)
            .accessibility_label(name.clone()),
        |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let bar_resp = bar(ui, st, cx, f, &h, kept, folded, hot, reverting);
            if st
                .reveal
                .as_ref()
                .is_some_and(|r| r.path == path && r.key.as_deref() == Some(h.key.as_str()))
            {
                // Below the sticky header.
                let target = bar_resp.translate(vec2(0.0, -HEADER_H)).union(bar_resp);
                ui.scroll_to_rect(target, Some(Align::TOP));
                st.reveal = None;
            }
            if open <= 0.0 {
                return;
            }
            let h_now = body_h * open;
            let (_, slot) = ui.allocate_space(vec2(w, h_now));
            let mut lines_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(Rect::from_min_size(slot.min, vec2(w, body_h)))
                    .layout(Layout::top_down(Align::Min)),
            );
            lines_ui.set_clip_rect(slot.intersect(ui.clip_rect()));
            if reverting || open < 1.0 {
                lines_ui.multiply_opacity(if reverting { 0.45 } else { open });
            }
            lines(&mut lines_ui, st, cx, f, &h, &shown, &gaps);
        },
    );
    let rect = group.response.rect;
    ctx.accesskit_node_builder(group.response.id, |n| {
        if !value.is_empty() {
            n.set_value(value);
        }
    });
    // The rail of the hunk the keys act on.
    let rail = Motion::fade(&ctx, ui.scope_id().with("rail"), current, t.motion.fast_ms);
    if rail > 0.0 && ui.is_rect_visible(rect) {
        let r = Rect::from_min_size(rect.min, vec2(RAIL_W, rect.height()));
        ui.painter()
            .rect_filled(r, 0.0, c.accent.gamma_multiply(rail));
    }
}

/// What a gap under a line holds.
enum Gap {
    Saved(ReviewComment),
    Editor,
}

fn same_place(a: &ReviewComment, b: &ReviewComment) -> bool {
    a.path == b.path && a.line == b.line && a.side == b.side
}

/// The hunk bar: the fold chevron, the header ("@@ impl Lexer {"), the lines it spans, and
/// "Keep" (A) and "Revert" (X), quiet until the pointer or the focus is on the hunk. A
/// click on the bar folds a kept hunk again, or shows it.
#[allow(clippy::too_many_arguments)]
fn bar(
    ui: &mut Ui,
    st: &mut ChangesUi,
    cx: &mut Ctx<'_>,
    f: &FileChangeSummary,
    h: &Hunk,
    kept: bool,
    folded: bool,
    hot: bool,
    reverting: bool,
) -> Rect {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    let path = f.path.as_str();
    let id = Ctx::hunk_id(path, &h.key);
    let (_, rect) = ui.allocate_space(vec2(w, BAR_H));
    let back = ui.interact(rect, ui.scope_id().with("bar"), Sense::CLICK);
    let lit = Motion::fade(&ctx, ui.scope_id().with("bar-lit"), hot, t.motion.micro_ms);
    let hover = Motion::fade(
        &ctx,
        ui.scope_id().with("bar-hover"),
        back.hovered(),
        t.motion.micro_ms,
    );
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, 0.0, c.hover);
        if hover > 0.0 {
            p.rect_filled(rect, 0.0, c.hover.gamma_multiply(hover));
        }
        if back.is_pointer_button_down_on() {
            p.rect_filled(rect, 0.0, c.pressed);
        }
    }
    if back.clicked() {
        if kept {
            if folded {
                st.peek.insert(id.clone());
            } else {
                st.peek.remove(&id);
            }
        }
        st.current = Some(id.clone());
        st.selection = None;
    }
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(t.space.sp8, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = t.space.sp4;
    let keep = if kept {
        Button::new("Kept").small().ghost().icon(Icon::Check)
    } else {
        Button::new("Keep")
            .small()
            .ghost()
            .keycap(Keys::words(&["A"]))
    };
    let revert = Button::new("Revert")
        .small()
        .ghost()
        .keycap(Keys::words(&["X"]));
    let right_w = keep.width(&row) + t.space.sp4 + revert.width(&row);
    // The chevron: open or folded.
    let chevron = if folded {
        Icon::ChevronRight
    } else {
        Icon::ChevronDown
    };
    let s = t.size.fixed.icon_sm;
    let (cr, _) = row.allocate_exact_size(vec2(s, s), Sense::hover());
    let muted = motion::mix(c.text_muted, c.text, hover);
    icons::paint(row.painter(), chevron, cr.center(), s, muted);
    let span = h.span();
    let g_span = look.layout_numbers(&ctx, span.clone(), Type::Small, c.text_muted, Fit::Extend);
    let room =
        (rect.width() - 2.0 * t.space.sp8 - s - right_w - g_span.size().x - 4.0 * t.space.sp4)
            .max(0.0);
    let title = bar_title(h);
    let ink = if folded { c.text_muted } else { c.text };
    let g = look.layout(
        &ctx,
        title.as_str(),
        Type::CodeSmall,
        ink,
        Fit::Truncate(room),
    );
    let (tr, _) = row.allocate_exact_size(g.size(), Sense::hover());
    row.painter().galley(tr.min, g, ink);
    row.add_space(t.space.sp4);
    let (sr, _) = row.allocate_exact_size(g_span.size(), Sense::hover());
    row.painter().galley(sr.min, g_span, c.text_muted);
    if folded {
        row.add_space(t.space.sp6);
        let g = look.layout(&ctx, "kept", Type::Small, c.success_quiet, Fit::Extend);
        let (kr, _) = row.allocate_exact_size(g.size(), Sense::hover());
        row.painter().galley(kr.min, g, c.success_quiet);
    }
    if reverting {
        row.add_space(t.space.sp6);
        let words = if cx.state.busy { QUEUED } else { REVERTING };
        let g = look.layout(&ctx, words, Type::Small, c.text_muted, Fit::Extend);
        let (kr, _) = row.allocate_exact_size(g.size(), Sense::hover());
        row.painter().galley(kr.min, g, c.text_muted);
    }
    let used = row.min_rect().width();
    row.add_space((rect.width() - 2.0 * t.space.sp8 - used - right_w).max(0.0));
    // The buttons: quiet until the hunk is under the pointer or current.
    // An id of their own: what comes before them changes with the hunk's state.
    let mut buttons = row.new_child(
        UiBuilder::new()
            .scope_id(ui.scope_id().with("hunk-buttons"))
            .max_rect(Rect::from_min_max(
                pos2(row.cursor().left(), rect.top()),
                pos2(rect.right() - t.space.sp8, rect.bottom()),
            ))
            .layout(Layout::left_to_right(Align::Center)),
    );
    buttons.spacing_mut().item_spacing.x = t.space.sp4;
    if lit < 1.0 {
        buttons.multiply_opacity(0.55 + 0.45 * lit);
    }
    // Not disabled while the hunk is being reverted: the focus may be on it, and the keys
    // act while it is; a click then does nothing.
    let k = buttons.add(keep);
    ctx.accesskit_node_builder(k.id, |n| n.set_label(names::KEEP_HUNK));
    st.remember(k.id);
    // The focus follows the hunk chosen (a click on its bar, N and P), so the keys go on
    // acting on it.
    let chosen = st
        .reveal
        .as_ref()
        .is_some_and(|r| r.path == path && r.key.as_deref() == Some(h.key.as_str()));
    if back.clicked() || chosen {
        k.request_focus();
    }
    if k.clicked() && !reverting {
        st.current = Some(id.clone());
        if kept {
            st.peek.remove(&id);
            cx.act(ReviewAction::Unkeep {
                session: cx.session.clone(),
                hunk: id.clone(),
            });
        } else {
            cx.act(ReviewAction::Keep {
                session: cx.session.clone(),
                hunks: vec![id.clone()],
            });
        }
    }
    let r = buttons.add(if reverting {
        revert.disabled(if cx.state.busy { QUEUED } else { REVERTING })
    } else {
        revert
    });
    ctx.accesskit_node_builder(r.id, |n| n.set_label(names::REVERT_HUNK));
    st.remember(r.id);
    if r.clicked() {
        st.current = Some(id.clone());
        st.revert_hunk(cx.state, path, &h.key, cx.out);
    }
    // The diff's context menu (7.5): Copy · Comment on this hunk.
    let entries = [
        MenuEntry::item("Copy"),
        MenuEntry::item("Comment on this hunk"),
        MenuEntry::item("Comment to the agent"),
    ];
    match Menu::new(&entries).context(ui, &back) {
        Some(0) => {
            let d = &st.diffs[path];
            cx.out
                .push(InspectorAction::Copy(code_of(d, h.lines.clone())));
        }
        Some(1) => {
            st.current = Some(id.clone());
            st.selection = None;
            comment_on_selection(st, cx.review);
        }
        Some(2) => {
            let header = format!(
                "@@ -{},{} +{},{} @@",
                h.old_start, h.old_lines, h.new_start, h.new_lines
            );
            cx.out
                .push(InspectorAction::Mention(reference(path, Some(&header))));
        }
        _ => {}
    }
    rect
}

/// The code of diff lines, without numbers or markers (what Copy copies).
fn code_of(d: &FileDiff, range: std::ops::Range<usize>) -> String {
    range
        .filter_map(|i| d.lines.get(i))
        .filter(|l| l.is_code())
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A hunk's lines, the comments under them, and what the pointer does to them.
#[allow(clippy::too_many_arguments)]
fn lines(
    ui: &mut Ui,
    st: &mut ChangesUi,
    cx: &mut Ctx<'_>,
    f: &FileChangeSummary,
    h: &Hunk,
    shown: &[usize],
    gaps: &[(usize, f32, Gap)],
) {
    let path = f.path.as_str();
    let look = look(ui);
    let may_color = !(look.low_memory && !look.tokens().low_memory.highlight);
    let gap_sizes: Vec<(usize, f32)> = gaps.iter().map(|g| (g.0, g.1)).collect();
    let id = ui.scope_id().with("lines");
    let out = {
        let d = &st.diffs[path];
        let rows: Vec<DiffLine<'_>> = shown.iter().map(|&i| d.lines[i].view()).collect();
        let classes: Option<Vec<LineClasses>> = d
            .classes
            .get(h.index as usize)
            .and_then(|c| c.as_ref())
            .filter(|_| may_color)
            .map(|all| {
                shown
                    .iter()
                    .map(|&i| all.get(i - h.lines.start).cloned().unwrap_or_default())
                    .collect()
            });
        let selected = st
            .selection
            .as_ref()
            .filter(|s| s.path == path && s.key == h.key)
            .map(|s| {
                let (a, b) = s.range();
                let first = shown.iter().position(|&i| i >= a).unwrap_or(0);
                let last = shown.iter().rposition(|&i| i <= b).unwrap_or(first);
                (first, last)
            });
        HunkLines::new(&rows, path, id)
            .gaps(&gap_sizes)
            .selected(selected)
            .classes(classes.as_deref())
            .commentable(!st.is_reverting_hunk(path, &h.key))
            .inset(RAIL_W)
            .side_by_side(cx.side_by_side)
            .show(ui)
    };
    st.remember(out.response.id);
    let hid = Ctx::hunk_id(path, &h.key);
    if let Some(pick) = out.pick {
        st.current = Some(hid.clone());
        match pick {
            Pick::Start(k) => {
                st.selection = Some(Selection {
                    path: path.to_string(),
                    key: h.key.clone(),
                    anchor: shown[k],
                    end: shown[k],
                });
            }
            Pick::Extend(k) => {
                let anchor = st
                    .selection
                    .as_ref()
                    .filter(|s| s.path == path && s.key == h.key)
                    .map_or(shown[k], |s| s.anchor);
                st.selection = Some(Selection {
                    path: path.to_string(),
                    key: h.key.clone(),
                    anchor,
                    end: shown[k],
                });
            }
        }
    }
    if let Some(k) = out.comment {
        st.current = Some(hid.clone());
        let (a, b) = match &st.selection {
            Some(s)
                if s.path == path && s.key == h.key && {
                    let (a, b) = s.range();
                    (a..=b).contains(&shown[k])
                } =>
            {
                s.range()
            }
            _ => (shown[k], shown[k]),
        };
        open_editor(st, cx.review, path, a, b);
    }
    // Copy: the lines selected, with the focus in them.
    if out.response.has_focus() {
        let copy = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)));
        if copy && let Some(s) = st.selection.as_ref().filter(|s| s.path == path) {
            let (a, b) = s.range();
            let d = &st.diffs[path];
            ui.ctx().copy_text(code_of(d, a..b + 1));
        }
    }
    // The comments under the lines.
    for ((_, _, gap), rect) in gaps.iter().zip(out.gaps) {
        match gap {
            Gap::Saved(comment) => {
                ui.push_id(("saved", comment.line, comment.side), |ui| {
                    saved(ui, st, cx, comment, rect)
                });
            }
            Gap::Editor => editor(ui, st, cx, rect),
        }
    }
}

/// Where a comment's card starts: under the code, past the numbers.
fn card_rect(rect: Rect, look: &Look) -> Rect {
    let t = look.tokens();
    let left = rect.left() + RAIL_W + 2.0 * 32.0 + 16.0 - t.space.sp4;
    Rect::from_min_max(
        pos2(left.min(rect.right() - 120.0), rect.top() + t.space.sp4),
        pos2(rect.right() - t.space.sp8, rect.bottom() - t.space.sp4),
    )
}

fn saved_height(ui: &Ui, comment: &ReviewComment, w: f32) -> f32 {
    let look = look(ui);
    let t = look.tokens();
    let card = card_rect(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, 100.0)), &look);
    let text_w = (card.width() - 2.0 * t.space.sp8 - 24.0 - t.space.sp4).max(40.0);
    let g = look.layout(
        ui.ctx(),
        comment.text.trim(),
        Type::Ui,
        look.colors().text,
        Fit::Wrap(text_w),
    );
    let label = look.line(Type::Small);
    t.space.sp4 * 2.0
        + t.space.sp8 * 2.0
        + label
        + t.space.sp2
        + g.size().y.max(look.line(Type::Ui))
}

fn editor_height(look: &Look) -> f32 {
    let t = look.tokens();
    let field = EDITOR_ROWS as f32 * look.line(Type::Ui) + 2.0 * t.space.sp8;
    t.space.sp4 * 2.0 + t.space.sp8 * 2.0 + field + t.space.sp8 + 24.0
}

/// A saved comment under its line: a raised card with its place and words; a click edits
/// it, its close button drops it.
fn saved(ui: &mut Ui, st: &mut ChangesUi, cx: &mut Ctx<'_>, comment: &ReviewComment, rect: Rect) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let card = card_rect(rect, &look);
    let resp = ui.interact(card, ui.scope_id().with("card"), Sense::click());
    let press = Motion::press(
        &ctx,
        resp.id,
        resp.hovered(),
        resp.is_pointer_button_down_on(),
    );
    if ui.is_rect_visible(card) {
        let p = painter(ui);
        let radius = theme::corner(t.radius.md);
        p.rect_filled(card, radius, c.raised);
        if press.hover > 0.0 {
            p.rect_filled(card, radius, c.hover.gamma_multiply(press.hover));
        }
        p.rect_stroke(
            card,
            radius,
            Stroke::new(
                t.stroke.hairline,
                motion::mix(c.border, c.accent, press.hover),
            ),
            egui::StrokeKind::Inside,
        );
        let rail = Rect::from_min_size(card.min, vec2(2.0, card.height()));
        p.rect_filled(rail, theme::corner(1.0), c.accent);
        let place = format!("Comment on {}", comment.place());
        let label = look.layout(
            &ctx,
            place.as_str(),
            Type::Small,
            c.text_muted,
            Fit::Truncate(card.width() - 2.0 * t.space.sp8 - 28.0),
        );
        let x = card.left() + t.space.sp8 + 2.0;
        let y = card.top() + t.space.sp8;
        let label_h = label.size().y;
        p.galley(pos2(x, y), label, c.text_muted);
        let text_w = (card.width() - 2.0 * t.space.sp8 - 24.0 - t.space.sp4).max(40.0);
        let g = look.layout(
            &ctx,
            comment.text.trim(),
            Type::Ui,
            c.text,
            Fit::Wrap(text_w),
        );
        p.galley(pos2(x, y + label_h + t.space.sp2), g, c.text);
    }
    let words = comment.text.clone();
    resp.widget_info(|| WidgetInfo {
        label: Some(names::COMMENT.to_string()),
        current_text_value: Some(words.clone()),
        ..WidgetInfo::new(Role::Button)
    });
    tooltip::show(&resp, "Edit the comment", None);
    st.remember(resp.id);
    // Its close button, at the top right.
    let x = Rect::from_min_size(
        pos2(card.right() - 24.0 - t.space.sp4, card.top() + t.space.sp4),
        vec2(24.0, 24.0),
    );
    let mut slot = ui.new_child(UiBuilder::new().max_rect(x));
    let close = slot.add(IconButton::new(Icon::Close, names::DISCARD_COMMENT).small());
    st.remember(close.id);
    if close.clicked() {
        cx.act(ReviewAction::DropComment {
            session: cx.session.clone(),
            path: comment.path.clone(),
            line: comment.line,
            side: comment.side,
        });
    } else if resp.clicked()
        && let Some(d) = st.diffs.get(&comment.path)
    {
        let u = under(d, comment).unwrap_or(0);
        st.editing = Some(Editing {
            path: comment.path.clone(),
            under: u,
            comment: comment.clone(),
            fresh: true,
        });
    }
}

/// The comment field under its lines: "Comment on line 43…", "Discard" and "Save"
/// (Mod+Enter); Esc in an empty field closes it.
fn editor(ui: &mut Ui, st: &mut ChangesUi, cx: &mut Ctx<'_>, rect: Rect) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let Some(mut e) = st.editing.take() else {
        return;
    };
    let card = card_rect(rect, &look);
    if ui.is_rect_visible(card) {
        let p = ui.painter();
        let radius = theme::corner(t.radius.md);
        p.rect_filled(card, radius, c.raised);
        p.rect_stroke(
            card,
            radius,
            Stroke::new(t.stroke.hairline, c.border_strong),
            egui::StrokeKind::Inside,
        );
    }
    let edit_id = ui
        .scope_id()
        .with(("comment-field", &e.path, e.comment.line));
    let focused = ctx.memory(|m| m.has_focus(edit_id));
    let (save_key, esc) = if focused {
        ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND, Key::Enter),
                e.comment.text.trim().is_empty() && i.consume_key(Modifiers::NONE, Key::Escape),
            )
        })
    } else {
        (false, false)
    };
    let mut inner = ui.new_child(
        UiBuilder::new()
            .max_rect(card.shrink(t.space.sp8))
            .layout(Layout::top_down(Align::Min)),
    );
    inner.spacing_mut().item_spacing.y = t.space.sp8;
    let hint = format!("Comment on {}\u{2026}", e.comment.place());
    let field = inner.add(
        TextField::new(&mut e.comment.text, names::COMMENT)
            .multiline(EDITOR_ROWS)
            .placeholder(hint)
            .id(edit_id),
    );
    if e.fresh {
        field.request_focus();
        e.fresh = false;
    }
    let mut save = save_key;
    let mut discard = esc;
    inner.allocate_ui_with_layout(
        vec2(inner.available_width(), 24.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = t.space.sp8;
            let s = ui.add(
                Button::new("Save")
                    .small()
                    .primary()
                    .keycap(Keys::of(egui::KeyboardShortcut::new(
                        Modifiers::COMMAND,
                        Key::Enter,
                    )))
                    .enabled(!e.comment.text.trim().is_empty()),
            );
            ctx.accesskit_node_builder(s.id, |n| n.set_label(names::SAVE_COMMENT));
            save |= s.clicked();
            let d = ui.add(Button::new("Discard").small().ghost());
            ctx.accesskit_node_builder(d.id, |n| n.set_label(names::DISCARD_COMMENT));
            discard |= d.clicked();
            st.this_frame.extend([s.id, d.id]);
        },
    );
    st.remember(field.id);
    if save && !e.comment.text.trim().is_empty() {
        cx.act(ReviewAction::Comment {
            session: cx.session.clone(),
            comment: e.comment.clone(),
        });
        st.selection = None;
        return;
    }
    if discard {
        // A saved comment opened for editing goes back as it was; a new one goes.
        return;
    }
    st.editing = Some(e);
}

// ---------------------------------------------------------------------------------------
// The foot

/// "Send n comments to LOW" (Mod+Enter) when there are drafts; the keys at the right.
fn foot(ui: &mut Ui, st: &mut ChangesUi, cx: &mut Ctx<'_>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let (_, rect) = ui.allocate_space(vec2(w, FOOT_H));
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, 0.0, c.surface);
        ui.painter().hline(
            rect.x_range(),
            rect.top() + t.stroke.hairline / 2.0,
            Stroke::new(t.stroke.hairline, c.border_subtle),
        );
    }
    let inner = rect.shrink2(vec2(t.space.sp12, 0.0));
    let drafts = cx.review.map_or(0, |r| r.drafts.len());
    let hint = "N P hunks \u{b7} A keep \u{b7} X revert \u{b7} C comment \u{b7} O open";
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = t.space.sp8;
    if drafts > 0 {
        let label = review::send_label(drafts);
        let b = row.add(
            Button::new(label)
                .small()
                .primary()
                .icon(Icon::Chat)
                .keycap(Keys::of(egui::KeyboardShortcut::new(
                    Modifiers::COMMAND,
                    Key::Enter,
                ))),
        );
        let said = review::summary(0, 0, drafts);
        row.ctx().accesskit_node_builder(b.id, |n| {
            n.set_label(names::SEND_COMMENTS);
            n.set_value(said);
        });
        st.remember(b.id);
        if b.clicked() {
            cx.act(ReviewAction::Send {
                session: cx.session.clone(),
            });
        }
    }
    let room = (inner.right() - row.cursor().left()).max(0.0);
    let g = look.layout(
        &row.ctx().clone(),
        hint,
        Type::Small,
        c.text_muted,
        Fit::Truncate(room),
    );
    if !g.elided || drafts == 0 {
        let at = pos2(
            inner.right() - g.size().x,
            inner.center().y - g.size().y / 2.0,
        );
        if at.x >= row.cursor().left() {
            ui.painter().galley(at, g, c.text_muted);
        }
    }
}

/// The "Revert all…" dialog while it is open: one `Op::RevertFile` per file, in the list's
/// order, once the user says yes.
pub(super) fn revert_all(
    ctx: &Context,
    state: &AppState,
    st: &mut ChangesUi,
    out: &mut Vec<InspectorAction>,
) {
    if !st.all_open {
        return;
    }
    if state.changes.is_empty() {
        st.all_open = false;
        Dialog::reset(ctx, revert::ALL_DIALOG);
        return;
    }
    match revert::all_dialog(ctx, &state.changes) {
        Some(DialogOutcome::Action(_)) => {
            st.all_open = false;
            for f in &state.changes {
                st.revert_as(state, &f.path, true, out);
            }
        }
        Some(DialogOutcome::Cancelled) => st.all_open = false,
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_names_the_new_lines_of_a_hunk() {
        assert_eq!(reference("src/lexer.rs", None), "@src/lexer.rs");
        assert_eq!(
            reference("src/lexer.rs", Some("@@ -40,8 +40,10 @@ impl Lexer {")),
            "@src/lexer.rs:40-49"
        );
        assert_eq!(
            reference("src/lexer.rs", Some("@@ -3 +3 @@")),
            "@src/lexer.rs:3"
        );
        assert_eq!(reference("a.rs", Some("not a hunk")), "@a.rs");
    }

    fn lexer() -> FileDiff {
        let d = ShownDiff {
            path: "src/lexer.rs".into(),
            unified: "--- a/src/lexer.rs\n+++ b/src/lexer.rs\n@@ -40,4 +40,4 @@ impl Lexer {\n     pub fn peek(&mut self) {\n-        let tok = self.next()?;\n+        let tok = self.scan()?;\n         self.buf.push_back(tok);\n     }\n".into(),
            rev: "r1".into(),
        };
        let v = FileVersion {
            created: false,
            added: 1,
            removed: 1,
            edits: 1,
        };
        FileDiff::read(&d.path, &d, v)
    }

    #[test]
    fn a_comment_is_on_the_new_side_unless_only_removed_lines_are_chosen() {
        let d = lexer();
        // Lines: header, context 40, removed 41, added 41, context 42, context 43.
        let removed = comment_for("src/lexer.rs", &d, 2, 2).unwrap();
        assert_eq!(
            (removed.line, removed.side, removed.code.as_str()),
            (41, Side::Old, "        let tok = self.next()?;")
        );
        assert_eq!(removed.place(), "src/lexer.rs:41 (removed)");
        let both = comment_for("src/lexer.rs", &d, 2, 4).unwrap();
        assert_eq!((both.line, both.end, both.side), (41, Some(42), Side::New));
        assert_eq!(both.code, "        let tok = self.scan()?;");
        assert_eq!(under(&d, &both), Some(4));
        assert_eq!(under(&d, &removed), Some(2));
        assert_eq!(d.hunks.len(), 1);
        assert_eq!(bar_title(&d.hunks[0]), "@@ impl Lexer {");
        assert_eq!(shown_lines(&d, &d.hunks[0], (true, false)), [3]);
        assert_eq!(shown_lines(&d, &d.hunks[0], (false, true)), [2]);
        assert_eq!(shown_lines(&d, &d.hunks[0], (false, false)).len(), 5);
    }
}
