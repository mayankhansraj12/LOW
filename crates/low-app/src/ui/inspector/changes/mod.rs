//! The Review tab (ui-spec.md 6.1.5, 6.9, 5.23; plan-design-pass section 1): what this
//! session did to files, each measured from its content before the session first touched
//! it, and the place to keep or revert it hunk by hunk and to comment on its lines.
//!
//! ```text
//! | ==== == -- --   2 of 6 kept                          [...] | 40  summary: track, words, menu
//! | (   lexer.rs        src/                         +21  -6   | 28  file index (2 files or more)
//! | o   lexer_peek.rs   tests/   new          (1)    +24       |
//! | v lexer.rs  src/                        +21 -6   1/3 [...] | 32  file header, sticky
//! |     impl Lexer . peek   40-46                    kept  [v] | 24  a kept hunk folds
//! |#    impl Lexer . next   58-68   >4         +5 -3  [v] [<-] | 24  hunk header; # the cursor
//! |# 62 -     self.skip_trivia();                              | 18  rows, wrapped at the
//! |#  ~           comment that ends a                          |     shared column
//! |#       | Can skip_trivia stay out of next() entirely?      |     a saved comment: a note
//! | [Send 2 comments to LOW]                      2 drafts  v  | 44  only while there are drafts
//! ```
//!
//! - One scroll of the file index and the file sections, windowed: a section far from the
//!   view is room only, and its diff (`Op::FileDiff`) is asked for when it nears the view,
//!   one at a time. Diffs are kept per file as they come (the session state holds only the
//!   last one), and asked for again when their file changes; the old one stays meanwhile.
//!   Totals come from the engine's `hunks` count, not from what happens to be loaded.
//! - Code is drawn for the width (`low_view::format::wrap_code`, `common_indent`,
//!   `word_marks`, `low_view::app::review`), so both apps break lines at the same column.
//! - Review mode (`ReviewState::mode`) draws the tab in the chat area's place: a header band
//!   instead of the tab bar, the file rail from `review_rail_from`, and old and new side by
//!   side from `review_split_from` of the diff pane.
//! - Kept marks, comment drafts and the view prefs are the model's (`low_view::app::review`),
//!   sent as `UiAction::Review`.
//! - Keys, with the focus in the tab (ui-spec.md 7.1): N and P the next and previous hunk,
//!   Shift with them (or ] and [) the file, Down and Up the line, A keep, Shift+A keep the
//!   file, X revert, C comment, O open, W wrap, F the file list, E review mode, ? the keys,
//!   Mod+Enter send, Esc closes the field (keeping its text), clears the lines chosen, then
//!   leaves review mode.

mod bands;
mod index;
mod notes;
mod section;

use super::{InspectorAction, InspectorInput, empty, revert};
use crate::ui::icons::Icon;
use crate::ui::theme::{Fit, Type, look};
use crate::ui::widgets::diff::{self, LineClasses};
use crate::ui::widgets::{Dialog, DialogOutcome};
use egui::{Align, Context, Id, Key, Layout, Modifiers, Rect, Ui, UiBuilder, pos2, vec2};
use low_types::{FileChangeSummary, Op, SessionId};
use low_view::app::UiAction;
use low_view::app::review::{
    self, FileKind, Hunk, HunkId, ReviewAction, ReviewComment, ReviewPrefs, SessionReview, Side,
};
use low_view::format::{DiffKind, DiffLine};
use low_view::{AppState, CellKind, ShownDiff};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// How long the tab waits for a diff before it says it could not load it: as long as the
/// host's `session.diff` waits for the same answer (`low-bridge/src/changes.rs`).
const DIFF_WAIT_S: f64 = 8.0;
/// Placeholder lines show once a diff has taken this long (ui-spec.md 5.16).
const SKELETON_AFTER_S: f64 = 0.15;
/// "Changed since you opened it" shows this long, on a one-shot timer (6.1.5).
const CHANGED_S: f64 = 4.0;
/// The words of a row whose revert waits for the turn to end (6.9).
const QUEUED: &str = "revert queued";
const REVERTING: &str = "reverting\u{2026}";

/// Review mode shows hunks side by side from this width of its diff pane, under the `auto`
/// layout (`[layout] review_split_from`).
pub const SIDE_BY_SIDE_FROM: f32 = 880.0;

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
    /// Each hunk's label (`review::hunk_label`).
    labels: Vec<String>,
    /// The syntax classes of each hunk's lines, when the language is known.
    classes: Vec<Option<Vec<LineClasses>>>,
    /// The word marks of each hunk's lines.
    marks: Vec<Vec<Vec<Range<usize>>>>,
    /// The digits of the largest line number.
    digits: u32,
}

impl FileDiff {
    fn read(path: &str, d: &ShownDiff, version: FileVersion) -> FileDiff {
        let mut f = FileDiff {
            version,
            rev: d.rev.clone(),
            body: Body::Lines,
            lines: Vec::new(),
            hunks: Vec::new(),
            labels: Vec::new(),
            classes: Vec::new(),
            marks: Vec::new(),
            digits: 1,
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
                let largest = lines
                    .iter()
                    .flat_map(|l| [l.old, l.new])
                    .flatten()
                    .max()
                    .unwrap_or(1);
                f.digits = review::digits(largest);
                f.hunks = review::hunks(&d.unified);
                for h in &f.hunks {
                    let body = &lines[h.lines.clone()];
                    f.classes.push(diff::classes_of(path, body));
                    f.marks.push(diff::word_marks_of(body));
                    let prefixed: Vec<String> = body
                        .iter()
                        .filter(|l| l.kind != DiffKind::NoNewline)
                        .map(|l| {
                            let p = match l.kind {
                                DiffKind::Added => '+',
                                DiffKind::Removed => '-',
                                _ => ' ',
                            };
                            format!("{p}{}", l.text)
                        })
                        .collect();
                    f.labels.push(review::hunk_label(
                        &h.context,
                        prefixed.iter().map(String::as_str),
                        h.line(),
                    ));
                }
            }
        }
        f
    }

    fn hunk(&self, key: &str) -> Option<&Hunk> {
        self.hunks.iter().find(|h| h.key == key)
    }

    fn position(&self, key: &str) -> Option<usize> {
        self.hunks.iter().position(|h| h.key == key)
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

/// A diff that could not be loaded: at which state, and what the engine said.
#[derive(Clone, Debug)]
struct Failed {
    version: FileVersion,
    reason: Option<String>,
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

/// A file's lines shown by its menu's radios: all, only the added, only the removed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Added,
    Removed,
}

/// What the tab drew last frame, for checks: visual code rows, of which continuation rows,
/// how far the widest wrapped text ran past its code column, and each hunk's columns.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReviewStats {
    pub rows: usize,
    pub continued: usize,
    pub overflow: f32,
    /// `(path, hunk key, columns)`: 2 side by side, else 1.
    pub hunks: Vec<(String, String, u8)>,
}

/// What the Review tab keeps between frames.
#[derive(Debug, Default)]
pub struct ChangesUi {
    /// The diffs, by path, as they came.
    diffs: BTreeMap<String, FileDiff>,
    /// The diff on its way: one at a time.
    asked: Option<Asked>,
    /// Files whose diff could not be loaded, at the state it was asked for.
    failed: BTreeMap<String, Failed>,
    /// Failed rows whose "Details" are open.
    details: BTreeSet<String>,
    /// The session's last diff, as seen: a different one is new.
    seen: Option<ShownDiff>,
    seen_generation: u64,
    /// Files whose diff changed while shown, and when: "Changed since you opened it".
    changed: BTreeMap<String, f64>,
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
    /// "Fold kept hunks" is off.
    unfold_kept: bool,
    /// Sections folded by their chevron; a deleted file is folded unless in `opened`.
    closed: BTreeSet<String>,
    opened: BTreeSet<String>,
    /// New files shown whole past `review_new_file_lines`.
    whole: BTreeSet<String>,
    /// The file menus' radios, by path.
    filters: BTreeMap<String, Filter>,
    /// Each section's height when last drawn, by path.
    heights: BTreeMap<String, f32>,
    reveal: Option<Reveal>,
    /// Go to the file list on the next frame (F).
    reveal_index: bool,
    /// The index lists every file, past `review_index_files`.
    all_files: bool,
    /// Files to keep whole once their diff comes ("Keep file" before it did).
    keep_on_load: BTreeSet<String>,
    /// The view prefs as changed here, until the model's come back the same.
    prefs: Option<ReviewPrefs>,
    /// Review mode's file rail: its width when dragged, hidden by F.
    rail_w: Option<f32>,
    rail_hidden: bool,
    /// The changed files as last seen at the top of the list, `(path, edits)`: what
    /// arrives while the reader is scrolled away is counted against it (the changes pill).
    pill_base: Option<Vec<(String, u32)>>,
    /// "Show" on the changes pill: back to the top on the next frame.
    to_top: bool,
    /// "Discard all…" in the drafts popover asked once.
    discard_asked: bool,
    /// The keys' popover is open (?).
    keys_open: bool,
    /// The comment field's height when last drawn.
    editor_h: Option<f32>,
    /// The tab's widgets drawn last frame: the keys act while one of them has the focus.
    ids: Vec<Id>,
    this_frame: Vec<Id>,
    stats: ReviewStats,
}

/// What the tab draws from, this frame.
struct Ctx<'a> {
    state: &'a AppState,
    session: &'a SessionId,
    review: Option<&'a SessionReview>,
    out: &'a mut Vec<InspectorAction>,
    prefs: ReviewPrefs,
    /// Review mode is on.
    mode: bool,
    /// The width the sections are drawn at: the panel's, or review mode's diff pane's.
    width: f32,
    /// Hunks show old and new side by side.
    split: bool,
    now: f64,
}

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

    fn drafts(&self) -> usize {
        self.review.map_or(0, |r| r.drafts.len())
    }

    fn drafts_of(&self, path: &str) -> usize {
        self.review.map_or(0, |r| r.drafts_of(path).count())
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

    /// What the tab drew last frame.
    pub fn stats(&self) -> &ReviewStats {
        &self.stats
    }

    /// The view prefs in force: as changed here, else the model's.
    fn prefs_of(&mut self, model: ReviewPrefs) -> ReviewPrefs {
        if self.prefs == Some(model) {
            self.prefs = None;
        }
        self.prefs.unwrap_or(model)
    }

    /// Change the view prefs: at once here, and saved by the model.
    fn set_prefs(&mut self, cx: &mut Ctx<'_>, prefs: ReviewPrefs) {
        self.prefs = Some(prefs);
        cx.prefs = prefs;
        cx.act(ReviewAction::Prefs(prefs));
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
                // A diff that replaces another of a different text: say so for a moment.
                if let Some(old) = self.diffs.get(&d.path)
                    && old.rev != fresh.rev
                    && old.hunks.iter().map(|h| &h.key).ne(keys.iter())
                {
                    self.changed.insert(d.path.clone(), f64::NAN);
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
        self.changed.retain(|p, _| row(p).is_some());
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
        // A file too large to keep has no revert (plan-windows-shell 2.4).
        let unkept = |f: &FileChangeSummary| f.path == path && !review::can_revert(f);
        if self.is_reverting(path) || state.changes.iter().any(unkept) {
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

    /// The file's diff is wanted: no diff of its state is here or on its way, it is not a
    /// binary file or one too large to keep (which have no lines to show), and it is not
    /// folded.
    fn wants(&self, file: &FileChangeSummary) -> bool {
        let v = FileVersion::of(file);
        file_kind(self, file) != FileKind::Binary
            && file.unkept.is_none()
            && self.is_open(file)
            && !self.diffs.get(&file.path).is_some_and(|d| d.version == v)
            && !self.failed.get(&file.path).is_some_and(|f| f.version == v)
            && !self
                .asked
                .as_ref()
                .is_some_and(|a| a.path == file.path && a.version == v)
    }

    /// Whether a file's section shows its body: a deleted file is folded until opened.
    fn is_open(&self, f: &FileChangeSummary) -> bool {
        if file_kind(self, f) == FileKind::Deleted {
            self.opened.contains(&f.path)
        } else {
            !self.closed.contains(&f.path)
        }
    }

    fn set_open(&mut self, f: &FileChangeSummary, open: bool) {
        if file_kind(self, f) == FileKind::Deleted {
            if open {
                self.opened.insert(f.path.clone());
            } else {
                self.opened.remove(&f.path);
            }
        } else if open {
            self.closed.remove(&f.path);
        } else {
            self.closed.insert(f.path.clone());
        }
    }

    /// Give up on the diff on its way when the engine says it cannot show it, or does not
    /// answer in time; until then, wake when it is due.
    fn wait(&mut self, ctx: &Context, now: f64, state: &AppState) {
        let Some(a) = &self.asked else {
            return;
        };
        let reason = diff_failed(state, a);
        if reason.is_some() || now - a.at >= DIFF_WAIT_S {
            let reason = reason.or_else(|| Some("The engine did not answer in time.".into()));
            self.failed.insert(
                a.path.clone(),
                Failed {
                    version: a.version,
                    reason,
                },
            );
            self.asked = None;
        } else {
            ctx.request_repaint_after_secs((a.at + DIFF_WAIT_S - now).max(0.0) as f32);
        }
    }

    /// "Changed since you opened it" rows: stamped when first drawn, gone after
    /// [`CHANGED_S`], woken once for that.
    fn tick(&mut self, ctx: &Context, now: f64) {
        for at in self.changed.values_mut() {
            if at.is_nan() {
                *at = now;
            }
        }
        self.changed.retain(|_, at| now - *at < CHANGED_S);
        if let Some(due) = self
            .changed
            .values()
            .map(|at| at + CHANGED_S - now)
            .reduce(f64::min)
        {
            ctx.request_repaint_after_secs(due.max(0.0) as f32);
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

    /// Go to a file: its first hunk not kept, else its first hunk, else its header.
    fn go_file(&mut self, cx: &Ctx<'_>, path: &str) {
        let first = self.diffs.get(path).and_then(|d| {
            d.hunks
                .iter()
                .find(|h| !cx.kept(path, &h.key))
                .or(d.hunks.first())
                .map(|h| Ctx::hunk_id(path, &h.key))
        });
        if let Some(f) = cx.state.changes.iter().find(|f| f.path == path) {
            self.set_open(f, true);
        }
        match first {
            Some(h) => self.go(h),
            None => {
                self.reveal = Some(Reveal {
                    path: path.to_string(),
                    key: None,
                })
            }
        }
    }
}

/// What a file is: the engine's word for it, or "deleted" from a loaded diff of a file that
/// is gone (`rev` "absent") until a host sends `deleted`.
fn file_kind(st: &ChangesUi, f: &FileChangeSummary) -> FileKind {
    let kind = FileKind::of(f);
    if kind == FileKind::Modified && st.diffs.get(&f.path).is_some_and(|d| d.rev == "absent") {
        FileKind::Deleted
    } else {
        kind
    }
}

/// A file's hunks: its loaded diff's, else the engine's count.
fn hunks_of(st: &ChangesUi, f: &FileChangeSummary) -> Option<usize> {
    match st.diffs.get(&f.path) {
        Some(d) => Some(d.hunks.len()),
        None => f.hunks.map(|n| n as usize),
    }
}

/// A file's kept hunks: of its loaded diff, else the marks the model holds for it.
fn kept_of(st: &ChangesUi, cx: &Ctx<'_>, f: &FileChangeSummary) -> usize {
    match st.diffs.get(&f.path) {
        Some(d) => d.hunks.iter().filter(|h| cx.kept(&f.path, &h.key)).count(),
        None => {
            let marks = cx
                .review
                .map_or(0, |r| r.kept.iter().filter(|(p, _)| *p == f.path).count());
            marks.min(f.hunks.unwrap_or(0) as usize)
        }
    }
}

/// The tab's totals: hunks kept, and all hunks (`None` while no count is known).
fn totals(st: &ChangesUi, cx: &Ctx<'_>) -> (usize, Option<usize>) {
    let mut kept = 0;
    let mut all = 0;
    let mut known = false;
    for f in &cx.state.changes {
        if let Some(n) = hunks_of(st, f) {
            known = true;
            all += n;
        }
        kept += kept_of(st, cx, f);
    }
    (kept, known.then_some(all))
}

/// The engine said, after the diff was asked for, that it cannot show it: the file's saved
/// copy cannot be read, or the session no longer has changes to it (as `session.diff`
/// tells these apart in the host). Its words, for "Details".
fn diff_failed(state: &AppState, asked: &Asked) -> Option<String> {
    let unreadable = format!("cannot show the changes to {}: ", asked.path);
    let gone = format!("{} has no changes from this session", asked.path);
    notices_after(state, asked.cells)
        .find(|t| t.starts_with(&unreadable) || *t == gone)
        .map(capitalised)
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

/// The reference "Mention in the message" puts into the composer: the new file's lines of a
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

/// The lines of a hunk the file's radios leave, by their place in the file's diff lines.
fn shown_lines(d: &FileDiff, h: &Hunk, filter: Filter) -> Vec<usize> {
    h.lines
        .clone()
        .filter(|&i| {
            let k = d.lines[i].kind;
            match filter {
                Filter::All => true,
                Filter::Added => k == DiffKind::Added,
                Filter::Removed => k == DiffKind::Removed,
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
    st.stats = ReviewStats::default();
    if files.is_empty() {
        st.diffs.clear();
        st.asked = None;
        st.current = None;
        st.selection = None;
        st.editing = None;
        if input.review_mode {
            bands::empty_band(ui, out);
        }
        empty(
            ui,
            Icon::Diff,
            "No changes yet",
            "Files this session edits appear here.",
        );
        if state.busy {
            let look = look(ui);
            let c = look.colors();
            ui.add_space(look.tokens().space.sp8);
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                super::text(
                    ui,
                    "LOW is working. Edits appear as they are made.",
                    Type::Small,
                    c.quiet,
                    Fit::Truncate(ui.available_width()),
                );
            });
        }
        return;
    }
    let now = ui.input(|i| i.time);
    st.wait(ui.ctx(), now, state);
    st.tick(ui.ctx(), now);
    let prefs = st.prefs_of(input.prefs);
    let full = ui.available_rect_before_wrap();
    let mode = input.review_mode;
    let rail = mode && review::rail_at(full.width()) && !st.rail_hidden;
    let rail_w = if rail { index::rail_width(st) } else { 0.0 };
    let pane_w = (full.width() - rail_w).max(0.0);
    let mut cx = Ctx {
        state,
        session: &state.session.id,
        review: input.review,
        out,
        prefs,
        mode,
        width: pane_w,
        split: mode && review::split_at(pane_w, prefs.split),
        now,
    };
    // The hunk the keys act on is one that is shown.
    let order = st.order(state);
    if st.current.as_ref().is_some_and(|c| !order.contains(c)) {
        st.current = None;
    }
    keys(ui, st, &mut cx, &order);
    ui.spacing_mut().item_spacing.y = 0.0;
    bands::summary(ui, st, &mut cx, &order, pane_w);
    let look = look(ui);
    let send = bands::send_shown(st, &cx);
    let send_h = if send { look.size.review_send } else { 0.0 };
    let w = ui.available_width();
    let h = (ui.available_height() - send_h).max(0.0);
    let (_, area) = ui.allocate_space(vec2(w, h));
    let clip = area.intersect(ui.clip_rect());
    if ui.is_rect_visible(area) {
        ui.painter()
            .rect_filled(area, 0.0, look.colors().background);
    }
    let pane = if rail {
        let rail_rect = Rect::from_min_size(area.min, vec2(rail_w, area.height()));
        index::rail(ui, st, &mut cx, rail_rect);
        Rect::from_min_max(pos2(rail_rect.right(), area.top()), area.max)
    } else {
        area
    };
    let mut body = ui.new_child(
        UiBuilder::new()
            .max_rect(pane)
            .layout(Layout::top_down(Align::Min)),
    );
    body.set_clip_rect(pane.intersect(clip));
    let mut scroll_area = crate::ui::widgets::scroll::vertical("inspector-review");
    if std::mem::take(&mut st.to_top) {
        scroll_area = scroll_area.vertical_scroll_offset(0.0);
    }
    let offset = crate::ui::widgets::scroll::show(&mut body, scroll_area, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let view = ui.clip_rect();
        let offset = view.top() - ui.max_rect().top();
        if !rail && files.len() >= 2 {
            index::list(ui, st, &mut cx);
        }
        for f in files {
            ui.push_id(f.path.as_str(), |ui| {
                section::section(ui, st, &mut cx, f, view)
            });
        }
        section::all_kept(ui, st, &cx);
        ui.add_space(look.tokens().space.sp24);
        offset
    });
    // Changes that arrive while the reader is scrolled away wait behind a pill at the
    // panel's bottom: nothing moves under the reader (6.1.5).
    let seen: Vec<(String, u32)> = files.iter().map(|f| (f.path.clone(), f.edits)).collect();
    let away = offset > PILL_AWAY;
    if !away || st.pill_base.is_none() {
        st.pill_base = Some(seen.clone());
    }
    let changed = st
        .pill_base
        .as_ref()
        .map_or(0, |base| changed_since(base, &seen));
    if changed > 0 && changes_pill(ui, pane, changed) {
        st.pill_base = Some(seen);
        st.to_top = true;
        ui.ctx().request_repaint();
    }
    if send {
        bands::send_bar(ui, st, &mut cx);
    }
}

/// Scrolled this far from the top, the reader is away: changes wait behind the pill.
const PILL_AWAY: f32 = 24.0;

/// How many of the files now are new or changed since `base` (`(path, edits)`).
pub fn changed_since(base: &[(String, u32)], now: &[(String, u32)]) -> usize {
    now.iter()
        .filter(|(p, e)| !base.iter().any(|(bp, be)| bp == p && be == e))
        .count()
}

/// "1 file changed · Show", "3 files changed · Show".
pub fn pill_words(n: usize) -> String {
    let files = if n == 1 {
        "1 file".to_string()
    } else {
        format!("{n} files")
    };
    crate::ui::a11y::names::fill(crate::ui::a11y::names::FILES_CHANGED, &[("files", &files)])
}

/// The changes pill: the "Jump to latest" pill's look (5.25), centred 12 above the pane's
/// bottom. Returns whether it was clicked.
fn changes_pill(ui: &mut Ui, pane: Rect, n: usize) -> bool {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let words = pill_words(n);
    let g = look.layout(ui.ctx(), &words, Type::Small, c.text, Fit::Extend);
    let size = vec2(g.size().x + 2.0 * t.space.sp12, 28.0);
    let rect = Rect::from_center_size(
        pos2(pane.center().x, pane.bottom() - 12.0 - size.y / 2.0),
        size,
    );
    let resp = ui.interact(
        rect,
        ui.scope_id().with("low-changes-pill"),
        egui::Sense::click(),
    );
    let p = ui.painter();
    let r = crate::ui::theme::corner(t.radius.pill);
    p.add(
        look.shadow(crate::ui::theme::Elevation::Overlay)
            .as_shape(rect, r),
    );
    p.rect(
        rect,
        r,
        c.overlay,
        egui::Stroke::new(t.stroke.hairline, c.border),
        egui::StrokeKind::Inside,
    );
    if resp.hovered() {
        p.rect_filled(rect, r, c.hover);
    }
    p.galley(
        pos2(
            rect.left() + t.space.sp12,
            rect.center().y - g.size().y / 2.0,
        ),
        g,
        c.text,
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &words));
    resp.clicked()
}

// ---------------------------------------------------------------------------------------
// Keys

/// The keys of 6.1.5, while the focus is in the tab (on one of its controls or lines) and
/// not in a text field. Shifted keys are read first: egui's match ignores an extra Shift.
fn keys(ui: &mut Ui, st: &mut ChangesUi, cx: &mut Ctx<'_>, order: &[HunkId]) {
    let ctx = ui.ctx().clone();
    let focused = ctx.memory(|m| m.focused());
    let typing = ctx.text_edit_focused();
    let within = focused.is_some_and(|f| st.ids.contains(&f));
    if !within || typing {
        return;
    }
    let mode = cx.mode;
    let shift = Modifiers::SHIFT;
    let none = Modifiers::NONE;
    let k = ui.input_mut(|i| Keyed {
        next_file: i.consume_key(shift, Key::N) || i.consume_key(none, Key::CloseBracket),
        prev_file: i.consume_key(shift, Key::P) || i.consume_key(none, Key::OpenBracket),
        next: i.consume_key(none, Key::N),
        prev: i.consume_key(none, Key::P),
        keep_file: i.consume_key(shift, Key::A),
        keep: i.consume_key(none, Key::A),
        extend_down: i.consume_key(shift, Key::ArrowDown),
        extend_up: i.consume_key(shift, Key::ArrowUp),
        down: i.consume_key(none, Key::ArrowDown),
        up: i.consume_key(none, Key::ArrowUp),
        revert: i.consume_key(none, Key::X),
        comment: i.consume_key(none, Key::C),
        open: i.consume_key(none, Key::O),
        wrap: i.consume_key(none, Key::W),
        files: i.consume_key(none, Key::F),
        mode: i.consume_key(none, Key::E),
        help: i.consume_key(none, Key::Questionmark),
        send: i.consume_key(Modifiers::COMMAND, Key::Enter),
        esc: (mode || st.selection.is_some()) && i.consume_key(none, Key::Escape),
    });
    let at = st
        .current
        .as_ref()
        .and_then(|c| order.iter().position(|h| h == c));
    if k.next || k.prev {
        let to = match (at, k.next) {
            (None, true) => order.first(),
            (None, false) => order.last(),
            (Some(i), true) => order.get(i + 1),
            (Some(i), false) => i.checked_sub(1).and_then(|i| order.get(i)),
        };
        if let Some(to) = to.cloned() {
            st.selection = None;
            st.peek.insert(to.clone());
            st.go(to);
        }
    }
    if k.next_file || k.prev_file {
        let files: Vec<&str> = cx.state.changes.iter().map(|f| f.path.as_str()).collect();
        let here = st
            .current
            .as_ref()
            .and_then(|c| files.iter().position(|p| *p == c.0));
        let to = match (here, k.next_file) {
            (None, true) => files.first(),
            (None, false) => files.last(),
            (Some(i), true) => files.get(i + 1),
            (Some(i), false) => i.checked_sub(1).and_then(|i| files.get(i)),
        };
        if let Some(path) = to {
            st.go_file(cx, path);
        }
    }
    if k.down || k.up || k.extend_down || k.extend_up {
        move_line(
            st,
            order,
            k.down || k.extend_down,
            k.extend_down || k.extend_up,
        );
    }
    if k.keep
        && let Some(cur) = st.current.clone()
    {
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
    if k.keep_file
        && let Some(cur) = st.current.clone()
    {
        keep_file(st, cx, &cur.0);
    }
    if k.revert
        && let Some(cur) = st.current.clone()
    {
        revert_and_go(st, cx, &cur.0, &cur.1);
    }
    if k.comment {
        comment_on_selection(st, cx.review);
    }
    if k.open {
        open_at_cursor(st, cx);
    }
    if k.wrap {
        let mut p = cx.prefs;
        p.wrap = !p.wrap;
        st.set_prefs(cx, p);
    }
    if k.files {
        go_to_files(st, cx);
    }
    if k.mode {
        cx.act(ReviewAction::Mode(!mode));
    }
    if k.help {
        st.keys_open = !st.keys_open;
    }
    if k.send && cx.drafts() > 0 {
        cx.act(ReviewAction::Send {
            session: cx.session.clone(),
        });
    }
    if k.esc {
        if st.selection.is_some() {
            st.selection = None;
        } else if mode {
            cx.act(ReviewAction::Mode(false));
        }
    }
}

/// The keys pressed this frame.
struct Keyed {
    next_file: bool,
    prev_file: bool,
    next: bool,
    prev: bool,
    keep_file: bool,
    keep: bool,
    extend_down: bool,
    extend_up: bool,
    down: bool,
    up: bool,
    revert: bool,
    comment: bool,
    open: bool,
    wrap: bool,
    files: bool,
    mode: bool,
    help: bool,
    send: bool,
    esc: bool,
}

/// F: the file list, which is review mode's rail (shown or hidden), or the index at the top
/// of the scroll.
fn go_to_files(st: &mut ChangesUi, cx: &Ctx<'_>) {
    if cx.mode && review::rail_at(cx.width + index::rail_width(st)) {
        st.rail_hidden = !st.rail_hidden;
    } else {
        st.reveal_index = true;
    }
}

/// O: the file at the line chosen, or at the cursor's hunk, else the first file.
fn open_at_cursor(st: &ChangesUi, cx: &mut Ctx<'_>) {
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

/// Down and Up: the line cursor in the cursor's hunk, on to the next or previous hunk at its
/// ends; with Shift the selection grows.
fn move_line(st: &mut ChangesUi, order: &[HunkId], down: bool, extend: bool) {
    let Some(cur) = st.current.clone().or_else(|| order.first().cloned()) else {
        return;
    };
    let Some(d) = st.diffs.get(&cur.0) else {
        return;
    };
    let filter = st.filters.get(&cur.0).copied().unwrap_or_default();
    let Some(h) = d.hunk(&cur.1) else {
        return;
    };
    let lines = shown_lines(d, h, filter);
    let here = st
        .selection
        .as_ref()
        .filter(|s| s.path == cur.0 && s.key == cur.1)
        .map(|s| s.end);
    let pos = here.and_then(|e| lines.iter().position(|&i| i == e));
    let next = match (pos, down) {
        (None, true) => lines.first().copied(),
        (None, false) => lines.last().copied(),
        (Some(p), true) => lines.get(p + 1).copied(),
        (Some(p), false) => p.checked_sub(1).and_then(|p| lines.get(p).copied()),
    };
    match next {
        Some(i) => {
            let anchor = match (&st.selection, extend) {
                (Some(s), true) if s.path == cur.0 && s.key == cur.1 => s.anchor,
                _ => i,
            };
            st.selection = Some(Selection {
                path: cur.0.clone(),
                key: cur.1.clone(),
                anchor,
                end: i,
            });
            st.current = Some(cur);
        }
        None if !extend => {
            // On to the next or previous hunk, at its first or last line.
            let at = order.iter().position(|h| *h == cur);
            let to = match (at, down) {
                (Some(a), true) => order.get(a + 1),
                (Some(a), false) => a.checked_sub(1).and_then(|a| order.get(a)),
                _ => None,
            };
            if let Some(to) = to.cloned()
                && let Some(d) = st.diffs.get(&to.0)
                && let Some(h) = d.hunk(&to.1)
            {
                let filter = st.filters.get(&to.0).copied().unwrap_or_default();
                let lines = shown_lines(d, h, filter);
                let i = if down { lines.first() } else { lines.last() };
                if let Some(&i) = i {
                    st.selection = Some(Selection {
                        path: to.0.clone(),
                        key: to.1.clone(),
                        anchor: i,
                        end: i,
                    });
                }
                st.peek.insert(to.clone());
                st.go(to);
            }
        }
        None => {}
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

/// The summary's button: the next hunk not kept; when every shown one is, the next file
/// whose diff is not here yet and has hunks to review.
fn go_next(st: &mut ChangesUi, cx: &Ctx<'_>, order: &[HunkId]) {
    st.selection = None;
    if let Some(to) = next_unkept(order, cx, st.current.as_ref()) {
        st.peek.insert(to.clone());
        st.go(to);
        return;
    }
    let waiting = cx
        .state
        .changes
        .iter()
        .find(|f| !st.diffs.contains_key(&f.path) && f.hunks.is_none_or(|n| n > 0))
        .map(|f| f.path.clone());
    if let Some(path) = waiting {
        st.go_file(cx, &path);
    }
}

/// Revert a hunk and put the cursor on the next hunk to review, so the keys go on acting
/// (the reverted hunk folds away with its buttons).
fn revert_and_go(st: &mut ChangesUi, cx: &mut Ctx<'_>, path: &str, key: &str) {
    st.revert_hunk(cx.state, path, key, cx.out);
    let order = st.order(cx.state);
    let from = Ctx::hunk_id(path, key);
    let start = order.iter().position(|h| *h == from).map_or(0, |k| k + 1);
    let others = || {
        (0..order.len())
            .map(|i| &order[(start + i) % order.len()])
            .filter(|h| **h != from && !st.is_reverting_hunk(&h.0, &h.1))
    };
    // The next one not kept, else any other.
    let next = others()
        .find(|h| !cx.kept(&h.0, &h.1))
        .or_else(|| others().next())
        .cloned();
    if let Some(n) = next {
        st.selection = None;
        st.go(n);
    }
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

/// "Keep all": every hunk shown, and the files whose diff has not come when it does; or,
/// when all are kept, none.
fn keep_all(st: &mut ChangesUi, cx: &mut Ctx<'_>, order: &[HunkId]) {
    let all_kept = !order.is_empty() && order.iter().all(|(p, k)| cx.kept(p, k));
    if all_kept {
        for hunk in order.iter().cloned() {
            cx.act(ReviewAction::Unkeep {
                session: cx.session.clone(),
                hunk,
            });
        }
        return;
    }
    if !order.is_empty() {
        cx.act(ReviewAction::Keep {
            session: cx.session.clone(),
            hunks: order.to_vec(),
        });
    }
    for f in &cx.state.changes {
        if !st.diffs.contains_key(&f.path) && f.hunks.is_none_or(|n| n > 0) {
            st.keep_on_load.insert(f.path.clone());
        }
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
    // A file too large to keep is left out: it has no revert (plan-windows-shell 2.4).
    let files: Vec<FileChangeSummary> = review::revertable(&state.changes).cloned().collect();
    if files.is_empty() {
        st.all_open = false;
        Dialog::reset(ctx, revert::ALL_DIALOG);
        return;
    }
    match revert::all_dialog(ctx, &files) {
        Some(DialogOutcome::Action(_)) => {
            st.all_open = false;
            for f in &files {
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
        assert_eq!(d.labels[0], "impl Lexer · peek", "the shared label");
        assert_eq!(d.digits, 2);
        assert_eq!(shown_lines(&d, &d.hunks[0], Filter::Added), [3]);
        assert_eq!(shown_lines(&d, &d.hunks[0], Filter::Removed), [2]);
        assert_eq!(shown_lines(&d, &d.hunks[0], Filter::All).len(), 5);
        // The changed words of the paired lines are marked.
        let marks = &d.marks[0];
        let text = |i: usize| d.lines[d.hunks[0].lines.start + i].text.as_str();
        assert_eq!(&text(1)[marks[1][0].clone()], "next");
        assert_eq!(&text(2)[marks[2][0].clone()], "scan");
    }

    #[test]
    fn side_by_side_starts_at_the_token() {
        let t = low_view::tokens::Tokens::get();
        assert_eq!(SIDE_BY_SIDE_FROM, t.layout.review_split_from);
    }
}
