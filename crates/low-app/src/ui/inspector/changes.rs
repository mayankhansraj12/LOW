//! The Changes tab (ui-spec.md 6.1.5, 6.9): what this session did to files, each measured
//! from its content before the session first touched it.
//!
//! ```text
//! | 2 files changed  +42 −4      [Revert all…]|  36
//! | [M] src/lexer.rs                 +18 −4   |  file rows 32; six, then the list scrolls
//! | [A] tests/lexer_peek.rs          +24 −0   |
//! | src/lexer.rs             (c) (cp) (^) (<) |  file header 36, on `surface`
//! | @@ -40,8 +40,10 @@ impl Lexer {           |  the diff view, filling the rest
//! | [ ] Mark as reviewed       0 of 2 reviewed|  40
//! ```
//!
//! The list follows `changes`. Selecting a file asks the engine for its diff
//! (`Op::FileDiff`): the first file's when the tab opens, and again whenever the file shown
//! changes. The list is one Tab stop; Up and Down move the selection. Reverting asks first
//! ([`super::revert`]).

use super::{InspectorAction, InspectorInput, empty, files_word, revert, text, text_in, weighted};
use crate::ui::a11y::names;
use crate::ui::icons::Icon;
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::widgets::rows::FileChange;
use crate::ui::widgets::{
    Button, Checkbox, Dialog, DialogOutcome, FileRow, IconButton, Menu, MenuEntry, MenuItem,
    Popover, Skeleton, scroll,
};
use egui::{
    Align, Context, EventFilter, Id, Key, Layout, Modifiers, Rect, Response, Role, Stroke, Ui,
    UiBuilder, WidgetInfo, pos2, vec2,
};
use low_types::{FileChangeSummary, Op};
use low_view::{AppState, CellKind};
use std::collections::BTreeMap;

/// File rows are 32 high; six show before the list scrolls (ui-spec.md 6.1.5).
const ROW_H: f32 = revert::ROW_H;
const VISIBLE_ROWS: usize = 6;
/// The summary row and the file header are 36 high, the foot 40.
const SUMMARY_H: f32 = 36.0;
const HEADER_H: f32 = 36.0;
const FOOT_H: f32 = 40.0;
/// How long the tab waits for a diff before it says it could not load it: as long as the
/// host's `session.diff` waits for the same answer (`low-bridge/src/changes.rs`).
const DIFF_WAIT_S: f64 = 8.0;
/// The words of a row whose revert waits for the turn to end (6.9).
const QUEUED: &str = "revert queued";

/// One state of a changed file as the engine counts it. A tool's next edit of the file
/// changes it (`edits` counts them), so a mark made on an earlier state no longer holds:
/// "the mark is cleared when the file changes again" (6.9).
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

/// What the Changes tab keeps between frames.
#[derive(Debug, Default)]
pub struct ChangesUi {
    /// The file whose diff is shown.
    pub selected: Option<String>,
    /// The user's "reviewed" marks, by path: the state of the file each was made on. The
    /// mark is the user's own note, kept with the window state (the shell may save and
    /// restore this); a mark goes when its file changes again or leaves the list.
    pub reviewed: BTreeMap<String, FileVersion>,
    /// The diff asked for last.
    asked: Option<Asked>,
    /// The last diff shown: (path, unified diff). It stays on screen while the next one of
    /// the same file is on its way.
    shown: Option<(String, String)>,
    /// Reverts sent whose file is still listed. During a turn they wait for it to end, and
    /// the row reads "revert queued".
    reverting: Vec<Reverting>,
    /// The "Revert all…" dialog is open.
    all_open: bool,
    /// The file the revert popover was opened for.
    prompt: Option<String>,
    /// The selection moved by keyboard: bring it into view.
    reveal: bool,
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
    failed: bool,
}

/// A revert sent.
#[derive(Debug)]
struct Reverting {
    path: String,
    /// The transcript's length then: a notice after it may say it could not be done.
    cells: usize,
}

/// What the diff area shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum DiffShown {
    /// `ChangesUi::shown`.
    Ready,
    /// On its way since this time.
    Loading(f64),
    /// "Could not load the diff."
    Failed,
}

impl ChangesUi {
    /// The file is marked reviewed, and has not changed since.
    pub fn is_reviewed(&self, file: &FileChangeSummary) -> bool {
        self.reviewed.get(&file.path) == Some(&FileVersion::of(file))
    }

    /// Tick or untick "Mark as reviewed" for a file as it is now.
    pub fn set_reviewed(&mut self, file: &FileChangeSummary, on: bool) {
        if on {
            self.reviewed
                .insert(file.path.clone(), FileVersion::of(file));
        } else {
            self.reviewed.remove(&file.path);
        }
    }

    /// A revert of this file was sent and waits (during a turn) or is under way.
    pub fn is_reverting(&self, path: &str) -> bool {
        self.reverting.iter().any(|r| r.path == path)
    }

    /// Follow the session: drop marks whose file changed or left, and confirm the reverts
    /// that are done (their row left the list) with a toast. A revert the engine could not
    /// do says so in the transcript, and is forgotten here.
    pub(super) fn follow(&mut self, state: &AppState, out: &mut Vec<InspectorAction>) {
        let row = |p: &str| state.changes.iter().find(|c| c.path == p);
        self.reviewed
            .retain(|p, v| row(p).is_some_and(|f| FileVersion::of(f) == *v));
        self.reverting.retain(|r| {
            if row(&r.path).is_none() {
                out.push(InspectorAction::Toast(format!("Reverted {}", r.path)));
                return false;
            }
            !revert_failed(state, r)
        });
    }

    /// The pane was away (closed, or another route shown): its popover and dialog are gone.
    pub(super) fn came_back(&mut self, ctx: &Context) {
        if self.all_open {
            self.all_open = false;
            Dialog::reset(ctx, revert::ALL_DIALOG);
        }
    }

    /// Send `Op::RevertFile` for a file, unless one is under way already.
    fn revert(&mut self, state: &AppState, path: &str, out: &mut Vec<InspectorAction>) {
        if self.is_reverting(path) {
            return;
        }
        out.push(InspectorAction::Op(Op::RevertFile {
            path: path.to_string(),
        }));
        self.reverting.push(Reverting {
            path: path.to_string(),
            cells: state.cells.len(),
        });
    }

    /// Ask for a file's diff.
    fn ask(
        &mut self,
        ui: &Ui,
        state: &AppState,
        file: &FileChangeSummary,
        out: &mut Vec<InspectorAction>,
    ) {
        out.push(InspectorAction::Op(Op::FileDiff {
            path: file.path.clone(),
        }));
        self.asked = Some(Asked {
            path: file.path.clone(),
            version: FileVersion::of(file),
            at: ui.input(|i| i.time),
            cells: state.cells.len(),
            failed: false,
        });
    }

    /// The diff of the file shown: asked for once per state of the file, kept on screen
    /// until the next one of the same file arrives, and given up on when the engine says it
    /// cannot show it or does not answer in time.
    fn diff(
        &mut self,
        ui: &Ui,
        state: &AppState,
        file: &FileChangeSummary,
        out: &mut Vec<InspectorAction>,
    ) -> DiffShown {
        if let Some((path, unified)) = &state.diff
            && *path == file.path
        {
            if self
                .shown
                .as_ref()
                .is_none_or(|(p, u)| p != path || u != unified)
            {
                self.shown = Some((path.clone(), unified.clone()));
            }
            return DiffShown::Ready;
        }
        let version = FileVersion::of(file);
        let asked = self
            .asked
            .as_ref()
            .is_some_and(|a| a.path == file.path && a.version == version);
        if !asked {
            self.ask(ui, state, file, out);
        }
        let now = ui.input(|i| i.time);
        let Some(asked) = self.asked.as_mut() else {
            return DiffShown::Failed;
        };
        if !asked.failed && (diff_failed(state, asked) || now - asked.at >= DIFF_WAIT_S) {
            asked.failed = true;
        }
        let kept = self.shown.as_ref().is_some_and(|(p, _)| *p == file.path);
        if asked.failed {
            DiffShown::Failed
        } else {
            ui.ctx()
                .request_repaint_after_secs((asked.at + DIFF_WAIT_S - now).max(0.0) as f32);
            if kept {
                DiffShown::Ready
            } else {
                DiffShown::Loading(asked.at)
            }
        }
    }
}

/// The engine said, after the diff was asked for, that it cannot show it: the file's saved
/// copy cannot be read, or the session no longer has changes to it (as `session.diff`
/// tells these apart in the host).
fn diff_failed(state: &AppState, asked: &Asked) -> bool {
    let unreadable = format!("cannot show the changes to {}: ", asked.path);
    let gone = format!("{} has no changes from this session", asked.path);
    state
        .cells
        .get(asked.cells..)
        .unwrap_or_default()
        .iter()
        .any(|c| {
            matches!(c.kind, CellKind::Notice(_))
                && (c.text.starts_with(&unreadable) || c.text == gone)
        })
}

/// The engine said, after a revert was sent, that it could not do it.
fn revert_failed(state: &AppState, r: &Reverting) -> bool {
    let failed = format!("cannot revert {}: ", r.path);
    let nothing = format!("{} has no changes from this session to revert", r.path);
    state
        .cells
        .get(r.cells..)
        .unwrap_or_default()
        .iter()
        .any(|c| {
            matches!(c.kind, CellKind::Notice(_))
                && (c.text.starts_with(&failed) || c.text == nothing)
        })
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

/// The Changes tab.
pub(super) fn show(
    ui: &mut Ui,
    input: &InspectorInput<'_>,
    st: &mut ChangesUi,
    out: &mut Vec<InspectorAction>,
) {
    let state = input.state;
    let files = &state.changes;
    if files.is_empty() {
        st.selected = None;
        st.shown = None;
        st.asked = None;
        empty(
            ui,
            Icon::Diff,
            "No changes yet",
            "Files this session edits appear here.",
        );
        return;
    }
    // The first file is selected when the tab opens, and when the selected one leaves.
    if !st
        .selected
        .as_deref()
        .is_some_and(|p| files.iter().any(|f| f.path == p))
    {
        st.selected = Some(files[0].path.clone());
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let undo_id = ui.scope_id().with("revert-file");
    summary(ui, state, st);
    list(ui, state, st, undo_id, out);
    let Some(file) = files
        .iter()
        .find(|f| st.selected.as_deref() == Some(f.path.as_str()))
    else {
        return;
    };
    let shown = st.diff(ui, state, file, out);
    header(ui, state, st, file, undo_id, out);
    body(ui, state, st, file, shown, out);
    foot(ui, state, st, file);
}

/// "2 files changed  +42 −4", and the small ghost "Revert all…" at the right.
fn summary(ui: &mut Ui, state: &AppState, st: &mut ChangesUi) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let (_, rect) = ui.allocate_space(vec2(w, SUMMARY_H));
    let inner = Rect::from_min_max(
        pos2(rect.left() + t.space.sp12, rect.top()),
        pos2(rect.right() - t.space.sp8, rect.bottom()),
    );
    let button = Button::new("Revert all\u{2026}").small().ghost();
    let button_w = button.width(ui);
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = 0.0;
    let n = state.changes.len();
    let (added, removed) = state
        .changes
        .iter()
        .fold((0u32, 0u32), |(a, r), f| (a + f.added, r + f.removed));
    let room = (inner.width() - button_w - t.space.sp8).max(0.0);
    let said = format!("{} changed", files_word(n));
    let label = weighted(Type::Small, 500, c.text, &row);
    let said_w = text_in(&mut row, &said, label, Fit::Truncate(room))
        .rect
        .width();
    row.add_space(t.space.sp8);
    let counts = format!("+{added} \u{2212}{removed}");
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &format!("+{added}"),
        0.0,
        look.format(Type::CodeSmall, c.diff_add),
    );
    job.append(
        &format!("\u{2212}{removed}"),
        t.space.sp6,
        look.format(Type::CodeSmall, c.diff_del),
    );
    let g = row.ctx().fonts_mut(|f| f.layout_job(job));
    if said_w + t.space.sp8 + g.size().x <= room {
        let (r, resp) = row.allocate_exact_size(g.size(), egui::Sense::hover());
        row.painter().galley(r.min, g, c.text);
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &counts));
    }
    row.add_space((inner.width() - row.min_rect().width() - button_w).max(0.0));
    let resp = row.add(button);
    // The name of 8.3, without the ellipsis the label ends in.
    row.ctx()
        .accesskit_node_builder(resp.id, |n| n.set_label(names::REVERT_ALL));
    if resp.clicked() {
        st.all_open = true;
    }
}

/// The changed files: one Tab stop with Up, Down, Home and End inside; six rows, then the
/// list scrolls. Each row has its `undo` on hover and keyboard focus, and a context menu
/// (7.5): the secondary button, or the menu key and Shift+F10 on the list.
fn list(
    ui: &mut Ui,
    state: &AppState,
    st: &mut ChangesUi,
    undo_id: Id,
    out: &mut Vec<InspectorAction>,
) {
    let files = &state.changes;
    let w = ui.available_width();
    let h = files.len().min(VISIBLE_ROWS) as f32 * ROW_H;
    let (rect, list) = ui.allocate_exact_size(vec2(w, h), egui::Sense::focusable_noninteractive());
    list.widget_info(|| WidgetInfo::labeled(Role::List, true, names::CHANGES));
    let current = files
        .iter()
        .position(|f| st.selected.as_deref() == Some(f.path.as_str()))
        .unwrap_or(0);
    let mut menu_key = false;
    if list.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                list.id,
                EventFilter {
                    vertical_arrows: true,
                    ..Default::default()
                },
            )
        });
        let (up, down, home, end, menu) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Home),
                i.consume_key(Modifiers::NONE, Key::End),
                i.consume_key(Modifiers::NONE, Key::Menu)
                    || i.consume_key(Modifiers::SHIFT, Key::F10),
            )
        });
        let last = files.len() - 1;
        let to = if home {
            0
        } else if end {
            last
        } else if up {
            current.saturating_sub(1)
        } else if down {
            (current + 1).min(last)
        } else {
            current
        };
        if to != current {
            st.selected = Some(files[to].path.clone());
            st.reveal = true;
        }
        menu_key = menu;
    }
    let ring = list.has_focus() && theme::focus_visible(ui.ctx());
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min))
            .accessibility_parent(list.id),
    );
    scroll::show(
        &mut child,
        scroll::vertical("inspector-changed-files"),
        |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for f in files {
                ui.push_id(f.path.as_str(), |ui| {
                    row(ui, state, st, f, ring, menu_key, list.id, undo_id, out)
                });
            }
        },
    );
}

/// One changed file.
#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut Ui,
    state: &AppState,
    st: &mut ChangesUi,
    f: &FileChangeSummary,
    ring: bool,
    menu_key: bool,
    list_id: Id,
    undo_id: Id,
    out: &mut Vec<InspectorAction>,
) {
    let ctx = ui.ctx().clone();
    let selected = st.selected.as_deref() == Some(f.path.as_str());
    let reviewed = st.is_reviewed(f);
    let queued = state.busy && st.is_reverting(&f.path);
    let kind = if f.created {
        FileChange::Created
    } else {
        FileChange::Changed
    };
    let mut undo = false;
    let resp = if queued {
        queued_row(ui, f, kind, selected, selected && ring)
    } else {
        ui.add(
            FileRow::new(f.path.as_str(), kind, f.added, f.removed)
                .reviewed(reviewed)
                .selected(selected)
                .list_item(selected && ring)
                .revert(&mut undo),
        )
    };
    if resp.clicked() {
        st.selected = Some(f.path.clone());
        ctx.memory_mut(|m| m.request_focus(list_id));
    }
    if undo {
        open_prompt(&ctx, st, &f.path, undo_id);
    }
    if selected && st.reveal {
        resp.scroll_to_me(None);
        st.reveal = false;
    }
    // The context menu: at the pointer, or by keyboard on the list's current row.
    if selected && menu_key {
        Menu::open_at(&ctx, resp.id, resp.rect.left_bottom());
        ctx.memory_mut(|m| m.request_focus(resp.id));
    }
    let revert_item = if queued {
        MenuItem::new("Revert this file\u{2026}").disabled(QUEUED)
    } else {
        MenuItem::new("Revert this file\u{2026}")
    };
    let entries = [
        MenuEntry::item("Open the file"),
        MenuEntry::item("Copy path"),
        MenuEntry::item("Comment to the agent"),
        MenuEntry::item(names::MARK_REVIEWED),
        MenuEntry::Separator,
        revert_item.destructive().into(),
    ];
    let chosen = Menu::new(&entries)
        .current(reviewed.then_some(3))
        .context(ui, &resp);
    match chosen {
        Some(0) => out.push(InspectorAction::OpenFile(f.path.clone())),
        Some(1) => out.push(InspectorAction::Copy(f.path.clone())),
        Some(2) => out.push(InspectorAction::Mention(reference(&f.path, None))),
        Some(3) => st.set_reviewed(f, !reviewed),
        Some(5) => open_prompt(&ctx, st, &f.path, undo_id),
        _ => {}
    }
    // A row holds the focus only while its menu is open; then the list has it again.
    if resp.has_focus() && !Menu::is_open(&ctx, resp.id) {
        ctx.memory_mut(|m| m.request_focus(list_id));
    }
}

/// Select a file and ask before reverting it, in the popover of the file header's `undo`.
fn open_prompt(ctx: &Context, st: &mut ChangesUi, path: &str, undo_id: Id) {
    st.selected = Some(path.to_string());
    st.prompt = Some(path.to_string());
    Popover::open(ctx, undo_id);
}

/// A row whose revert waits for the turn to end: "revert queued" at its right, and no
/// `undo`. (`FileRow` has no place for the words; they sit beside it.)
fn queued_row(
    ui: &mut Ui,
    f: &FileChangeSummary,
    kind: FileChange,
    selected: bool,
    current: bool,
) -> Response {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let g = look.layout(ui.ctx(), QUEUED, Type::Small, c.text_muted, Fit::Extend);
    let w = ui.available_width();
    let (_, rect) = ui.allocate_space(vec2(w, ROW_H));
    let words_w = g.size().x + t.space.sp8;
    let row = Rect::from_min_max(rect.min, pos2(rect.right() - words_w, rect.bottom()));
    let mut child = ui.new_child(UiBuilder::new().max_rect(row));
    let resp = child.add(
        FileRow::new(f.path.as_str(), kind, f.added, f.removed)
            .selected(selected)
            .list_item(current),
    );
    let at = pos2(row.right(), rect.center().y - g.size().y / 2.0);
    let words = Rect::from_min_size(at, g.size());
    if ui.is_rect_visible(words) {
        ui.painter().galley(at, g, c.text_muted);
    }
    ui.interact(words, ui.scope_id().with("queued"), egui::Sense::hover())
        .widget_info(|| WidgetInfo::labeled(Role::Label, true, QUEUED));
    resp
}

/// The file header: the path in `code_small` at weight 500, cut in the middle, on `surface`,
/// and its small icon buttons: comment, copy, open, revert. The revert's popover asks first.
fn header(
    ui: &mut Ui,
    state: &AppState,
    st: &mut ChangesUi,
    f: &FileChangeSummary,
    undo_id: Id,
    out: &mut Vec<InspectorAction>,
) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    let (_, rect) = ui.allocate_space(vec2(w, HEADER_H));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, 0.0, c.surface);
        let line = Stroke::new(t.stroke.hairline, c.border_subtle);
        p.hline(rect.x_range(), rect.top() + t.stroke.hairline / 2.0, line);
        p.hline(
            rect.x_range(),
            rect.bottom() - t.stroke.hairline / 2.0,
            line,
        );
    }
    let small = 24.0;
    let gap = t.space.sp2;
    let buttons_w = 4.0 * small + 3.0 * gap;
    let inner = Rect::from_min_max(
        pos2(rect.left() + t.space.sp12, rect.top()),
        pos2(rect.right() - t.space.sp6, rect.bottom()),
    );
    // The path, in what the buttons leave.
    let room = (inner.width() - buttons_w - t.space.sp6).max(0.0);
    let shown = look.elide_path(&ctx, &f.path, Type::CodeSmall, room);
    let g = look.layout(&ctx, shown.as_str(), Type::CodeSmall, c.text, Fit::Extend);
    let at = pos2(inner.left(), rect.center().y - g.size().y / 2.0);
    let path_rect = Rect::from_min_size(at, g.size());
    if ui.is_rect_visible(path_rect) {
        ui.painter().galley(at, g, c.text);
    }
    let path_resp = ui.interact(
        path_rect,
        ui.scope_id().with("header-path"),
        egui::Sense::hover(),
    );
    path_resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &f.path));
    if shown != f.path {
        crate::ui::widgets::tooltip::show(&path_resp, &f.path, None);
    }
    // The buttons, left to right in reading order (and Tab order).
    let buttons = Rect::from_min_max(pos2(inner.right() - buttons_w, inner.top()), inner.max);
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(buttons)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = gap;
    if row
        .add(IconButton::new(Icon::Chat, "Comment to the agent").small())
        .clicked()
    {
        out.push(InspectorAction::Mention(reference(&f.path, None)));
    }
    if row
        .add(IconButton::new(Icon::Copy, "Copy path").small())
        .clicked()
    {
        out.push(InspectorAction::Copy(f.path.clone()));
    }
    if row
        .add(IconButton::new(Icon::External, "Open the file").small())
        .clicked()
    {
        out.push(InspectorAction::OpenFile(f.path.clone()));
    }
    let undo = row.add(
        IconButton::new(Icon::Undo, names::REVERT_FILE)
            .small()
            .id(undo_id),
    );
    let before = Popover::is_open(&ctx, undo_id);
    let answer = Popover::new(&undo, names::REVERT_FILE)
        .show(&row, |ui| revert::prompt(ui, f, state.busy))
        .flatten();
    let open = Popover::is_open(&ctx, undo_id);
    if open && !before {
        // Opened by this button.
        st.prompt = Some(f.path.clone());
    }
    match answer {
        Some(yes) => {
            if yes {
                st.revert(state, &f.path, out);
            }
            st.prompt = None;
            Popover::close(&ctx, undo_id);
        }
        None if open && st.prompt.as_deref() != Some(f.path.as_str()) => {
            // The file it asked about is no longer the one shown.
            st.prompt = None;
            Popover::close(&ctx, undo_id);
        }
        None if !open => st.prompt = None,
        None => {}
    }
}

/// The diff area, on `surface`, filling what the foot leaves: the diff, skeleton lines once
/// it has taken 150 ms, or "Could not load the diff." and "Try again".
fn body(
    ui: &mut Ui,
    state: &AppState,
    st: &mut ChangesUi,
    f: &FileChangeSummary,
    shown: DiffShown,
    out: &mut Vec<InspectorAction>,
) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let h = (ui.available_height() - FOOT_H).max(0.0);
    let (_, rect) = ui.allocate_space(vec2(w, h));
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, 0.0, c.surface);
    }
    let mut area = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    area.set_clip_rect(rect.intersect(ui.clip_rect()));
    match shown {
        DiffShown::Ready => {
            if let Some((path, unified)) = &st.shown {
                diff_view(&mut area, unified, path);
            }
        }
        DiffShown::Loading(since) => {
            let inner = rect.shrink(t.space.sp12);
            let mut pad = area.new_child(UiBuilder::new().max_rect(inner));
            pad.add(Skeleton::lines(3).after(since));
        }
        DiffShown::Failed => {
            area.add_space(((h - 2.0 * look.line(Type::Ui) - t.space.sp8) / 2.0).max(0.0));
            area.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = t.space.sp8;
                text(
                    ui,
                    "Could not load the diff.",
                    Type::Ui,
                    c.text_muted,
                    Fit::Truncate(w),
                );
                if ui.add(Button::new("Try again").small()).clicked() {
                    st.ask(ui, state, f, out);
                }
            });
        }
    }
}

/// THE DIFF VIEW PLUGS IN HERE: `widgets::diff` (ui-spec.md 5.23) is the composer package's
/// (E4), and still a stub on the branch this was built on. Until it lands, the lines of the
/// unified diff are listed plainly in `code_small`, under the view's accessible name. With
/// it, this becomes `ui.add(DiffView::new(unified, path).fill().id_salt(path))`.
fn diff_view(ui: &mut Ui, unified: &str, path: &str) {
    let look = look(ui);
    let c = look.colors();
    let t = look.tokens();
    let name = crate::ui::a11y::names::fill(names::DIFF, &[("path", path)]);
    let lines = low_view::format::diff_lines(unified);
    let area = egui::ScrollArea::both()
        .id_salt(("inspector-diff", path))
        .auto_shrink([false, false]);
    let resp = ui
        .scope(|ui| {
            scroll::show(ui, area, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for l in &lines {
                    let (marker, ink) = match l.kind {
                        low_view::format::DiffKind::Added => ("+", c.diff_add),
                        low_view::format::DiffKind::Removed => ("\u{2212}", c.diff_del),
                        _ => (" ", c.text_muted),
                    };
                    let number = l.number().map(|n| n.to_string()).unwrap_or_default();
                    let line = match l.kind {
                        low_view::format::DiffKind::Hunk => l.text.to_string(),
                        _ => format!("{number:>4} {marker} {}", l.text),
                    };
                    let g = look.layout(ui.ctx(), line, Type::CodeSmall, ink, Fit::Extend);
                    let (r, _) = ui.allocate_exact_size(
                        vec2(g.size().x + 2.0 * t.space.sp12, look.line(Type::CodeSmall)),
                        egui::Sense::hover(),
                    );
                    ui.painter()
                        .galley(pos2(r.left() + t.space.sp12, r.top()), g, ink);
                }
            })
        })
        .response;
    resp.widget_info(|| WidgetInfo::labeled(Role::MultilineTextInput, true, &name));
}

/// The foot: "Mark as reviewed" for the shown file and, at the right, "0 of 2 reviewed".
fn foot(ui: &mut Ui, state: &AppState, st: &mut ChangesUi, f: &FileChangeSummary) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let (_, rect) = ui.allocate_space(vec2(w, FOOT_H));
    if ui.is_rect_visible(rect) {
        ui.painter().hline(
            rect.x_range(),
            rect.top() + t.stroke.hairline / 2.0,
            Stroke::new(t.stroke.hairline, c.border_subtle),
        );
    }
    let inner = rect.shrink2(vec2(t.space.sp12, 0.0));
    let done = state.changes.iter().filter(|f| st.is_reviewed(f)).count();
    let said = format!("{done} of {} reviewed", state.changes.len());
    let g = look.layout_numbers(
        ui.ctx(),
        said.as_str(),
        Type::Small,
        c.text_muted,
        Fit::Extend,
    );
    let at = pos2(
        inner.right() - g.size().x,
        inner.center().y - g.size().y / 2.0,
    );
    let said_rect = Rect::from_min_size(at, g.size());
    if ui.is_rect_visible(said_rect) {
        ui.painter().galley(at, g, c.text_muted);
    }
    ui.interact(
        said_rect,
        ui.scope_id().with("reviewed-count"),
        egui::Sense::hover(),
    )
    .widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_max(
                inner.min,
                pos2(at.x - t.space.sp8, inner.bottom()),
            ))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let mut on = st.is_reviewed(f);
    if row
        .add(Checkbox::new(&mut on, names::MARK_REVIEWED))
        .changed()
    {
        st.set_reviewed(f, on);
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
                st.revert(state, &f.path, out);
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

    #[test]
    fn a_mark_holds_for_the_state_it_was_made_on() {
        let mut st = ChangesUi::default();
        let mut f = FileChangeSummary {
            path: "src/lexer.rs".into(),
            created: false,
            added: 18,
            removed: 4,
            edits: 2,
        };
        st.set_reviewed(&f, true);
        assert!(st.is_reviewed(&f));
        f.edits = 3;
        assert!(!st.is_reviewed(&f), "the file changed again");
        f.edits = 2;
        st.set_reviewed(&f, false);
        assert!(!st.is_reviewed(&f));
    }
}
