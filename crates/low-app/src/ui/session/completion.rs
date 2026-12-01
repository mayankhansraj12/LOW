//! The composer's completion popup (ui-spec.md 5.17).
//!
//! `/` at the start of the text completes a command; `@` at the start or after a space
//! completes a file; `#` at the start of a word completes a turn or a tool call by its
//! handle (`#6`, `#6.3`, plan-frontier 3.5), except a bare `#` at the start of a line,
//! where `# ` stays "remember a note". The popup opens above the composer, 6 away, aligned to its left edge,
//! min(480, column) wide: padding 4, radius `r.lg`, `overlay`, a `border` outline and the
//! overlay shadow. Items are `row` high; the current one has the `selected` layer and the
//! pointer moves it. At most 8 show, then the list scrolls; with no match one disabled item
//! says so. The foot reads "arrows move · Enter or Tab inserts · Esc closes".
//!
//! Keys, with the composer focused: Up and Down move (wrapping), Enter or Tab inserts the
//! item and a space (Enter on a command typed in full runs it), Esc closes and keeps the
//! text, typing filters; Tab with no command matching lists them all. Commands match by
//! prefix first, then by subsequence (`low_view::slash::rank`, as in the terminal and the
//! Mac app); files by the shared fuzzy scorer, best 50, after 80 ms without a keystroke.
//!
//! The popup never takes the focus: it stays in the composer, whose keys this module reads
//! before the text field sees them.

use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, Elevation, Fit, Look, Type};
use crate::ui::widgets::chip::{KeycapOn, paint_keycaps};
use crate::ui::widgets::{Keys, painter};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Area, Context, Id, Key, Margin, Modifiers, Order, Rect, Role, Sense, Stroke, Ui, UiKind,
    WidgetInfo, pos2, vec2,
};
use low_view::slash;
use low_view::tokens::Tokens;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A file or folder of the project as file completion offers it; folders end in `/`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FileItem {
    pub path: String,
    pub dir: bool,
}

impl FileItem {
    pub fn file(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            dir: false,
        }
    }

    pub fn folder(path: impl Into<String>) -> Self {
        let mut path = path.into();
        if !path.ends_with('/') {
            path.push('/');
        }
        Self { path, dir: true }
    }
}

/// What is completed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Commands,
    Files,
    /// Turns and tool calls, by their handles.
    Refs,
}

/// The word being completed: where it is in the text (character offsets, its first
/// character `/` or `@` included) and what is typed after its first character up to the
/// caret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
    pub query: String,
}

/// The token at the caret, if the caret is in one: `/` at the very start of the text, or
/// `@` at the start or after a space.
pub fn token_at(text: &str, caret: usize) -> Option<Token> {
    let chars: Vec<char> = text.chars().collect();
    let caret = caret.min(chars.len());
    // The word the caret is in or at the end of.
    let start = chars[..caret]
        .iter()
        .rposition(|c| c.is_whitespace())
        .map_or(0, |i| i + 1);
    let end = chars[caret..]
        .iter()
        .position(|c| c.is_whitespace())
        .map_or(chars.len(), |i| caret + i);
    let first = *chars.get(start)?;
    let query: String = chars[(start + 1).min(caret)..caret].iter().collect();
    let line_start = start == 0 || chars[start - 1] == '\n';
    let kind = match first {
        '/' if start == 0 && chars.get(1) != Some(&'/') => Kind::Commands,
        '@' => Kind::Files,
        // `# note` at a line's start is a note: a handle there needs its first digit.
        '#' if line_start && caret == start + 1 => return None,
        '#' if chars.get(start + 1) != Some(&'#') => Kind::Refs,
        _ => return None,
    };
    (caret > start).then_some(Token {
        kind,
        start,
        end,
        query,
    })
}

/// A command the popup offers: a built-in one, or one of the user's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandItem {
    /// With its slash: `/compact`.
    pub name: String,
    pub args: String,
    pub about: String,
}

impl CommandItem {
    pub fn new(name: impl Into<String>, args: impl Into<String>, about: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            args: args.into(),
            about: about.into(),
        }
    }

    /// One of the user's own commands (`low_core::commands`), with "your command" when it
    /// has no description.
    pub fn user(c: &low_core::commands::UserCommand) -> Self {
        Self::new(
            c.name.clone(),
            c.argument_hint.clone().unwrap_or_default(),
            c.description
                .clone()
                .unwrap_or_else(|| "your command".to_string()),
        )
    }
}

/// The commands, in the order of `slash::COMMANDS` (the `# <note>` line is not one), then
/// the user's own `user` that no built-in one has the name of.
pub fn commands(user: &[CommandItem]) -> impl Iterator<Item = CommandItem> + '_ {
    let builtin = slash::COMMANDS
        .iter()
        .filter(|(name, _, _)| name.starts_with('/'))
        .map(|(name, args, about)| CommandItem::new(*name, *args, *about));
    let own = user
        .iter()
        .filter(|c| c.name.starts_with('/') && !slash::is_builtin(&c.name))
        .cloned();
    builtin.chain(own)
}

/// The commands for a query (typed after `/`): those starting with it, then those that
/// contain its letters in order; the built-in ones before the user's `user`.
pub fn match_commands(query: &str, user: &[CommandItem]) -> Vec<CommandItem> {
    let all: Vec<CommandItem> = commands(user).collect();
    slash::rank(query, &all, |c| c.name.as_str())
        .into_iter()
        .cloned()
        .collect()
}

/// The names of the user's own commands, for `slash::validity`.
pub fn user_names(user: &[CommandItem]) -> Vec<&str> {
    user.iter().map(|c| c.name.as_str()).collect()
}

/// The text's first word: the command it starts with, if it starts with one.
pub fn first_word(text: &str) -> &str {
    text.split(char::is_whitespace).next().unwrap_or("")
}

/// At most this many files are offered (ui-spec.md 5.17).
pub const FILE_LIMIT: usize = 50;

/// The files for a query (typed after `@`), best first by the shared fuzzy scorer
/// (`low_view::fuzzy`, ui-spec.md 11.1); equal scores keep path order. Best 50.
pub fn match_files(files: &[FileItem], query: &str) -> Vec<FileItem> {
    if query.is_empty() {
        return files.iter().take(FILE_LIMIT).cloned().collect();
    }
    low_view::fuzzy::rank(query, files, |f| f.path.as_str())
        .into_iter()
        .take(FILE_LIMIT)
        .map(|r| r.item.clone())
        .collect()
}

/// A turn or a tool call `#` completion offers: "#6 Fix the flaky parser test", "#6.3
/// bash cargo test -p parser".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefItem {
    /// `#6.3`.
    pub handle: String,
    /// The user's message's first line, or the call's title.
    pub title: String,
}

/// At most this many references are offered.
pub const REF_LIMIT: usize = 50;

/// The references of a session's cells, newest first: each turn once (its user message's
/// first line, else its answer's), and each tool call.
pub fn refs_of(cells: &[low_view::Cell]) -> Vec<RefItem> {
    use low_view::CellKind;
    let mut out: Vec<RefItem> = Vec::new();
    for c in cells {
        let Some(h) = &c.handle else { continue };
        let handle = h.to_string();
        let title = match c.kind {
            CellKind::Tool => c.label.clone().unwrap_or_else(|| c.title.clone()),
            _ => c
                .text
                .trim()
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string(),
        };
        if out.iter().any(|r| r.handle == handle) {
            continue;
        }
        out.push(RefItem { handle, title });
    }
    out.reverse();
    out
}

/// The references for a query (typed after `#`): handles that start with it when it is
/// a number (`6`, `6.3`), else the titles the shared fuzzy scorer ranks; best 50.
pub fn match_refs(refs: &[RefItem], query: &str) -> Vec<RefItem> {
    if query.is_empty() {
        return refs.iter().take(REF_LIMIT).cloned().collect();
    }
    if query
        .chars()
        .all(|c| c.is_ascii_digit() || c == '.' || c == ':' || c == '-')
    {
        let want = format!("#{query}");
        let mut hits: Vec<RefItem> = refs
            .iter()
            .filter(|r| r.handle == want || r.handle.starts_with(&format!("{want}.")))
            .cloned()
            .collect();
        hits.extend(
            refs.iter()
                .filter(|r| r.handle.starts_with(&want) && !hits.contains(r))
                .cloned()
                .collect::<Vec<_>>(),
        );
        hits.truncate(REF_LIMIT);
        return hits;
    }
    low_view::fuzzy::rank(query, refs, |r| r.title.as_str())
        .into_iter()
        .take(REF_LIMIT)
        .map(|r| r.item.clone())
        .collect()
}

/// An item of the popup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Command(CommandItem),
    File(FileItem),
    Ref(RefItem),
}

impl Item {
    /// What it puts in place of the token: the command or `@path`, and a space.
    pub fn insertion(&self) -> String {
        match self {
            Item::Command(c) => format!("{} ", c.name),
            Item::File(f) => format!("@{} ", f.path),
            Item::Ref(r) => format!("{} ", r.handle),
        }
    }

    /// Its accessible name.
    pub fn name(&self) -> &str {
        match self {
            Item::Command(c) => &c.name,
            Item::File(f) => &f.path,
            Item::Ref(r) => &r.handle,
        }
    }
}

/// Put `item` in place of `token` in `text`; returns where the caret goes (after it).
pub fn insert(text: &mut String, token: &Token, item: &Item) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let before: String = chars[..token.start.min(chars.len())].iter().collect();
    let mut after: String = chars[token.end.min(chars.len())..].iter().collect();
    let ins = item.insertion();
    // The item ends in a space: one already there is not doubled.
    if after.starts_with(' ') {
        after.remove(0);
    }
    *text = format!("{before}{ins}{after}");
    before.chars().count() + ins.chars().count()
}

/// The message of the one disabled item when nothing matches.
pub fn no_match(kind: Kind) -> &'static str {
    match kind {
        Kind::Commands => slash::NO_MATCH,
        Kind::Files => "No files match",
        Kind::Refs => "No turns or tool calls match",
    }
}

/// The popup's state between frames, per composer.
#[derive(Clone, Debug, Default)]
pub struct Completion {
    /// The token Esc closed the popup for: it stays closed until the token changes.
    dismissed: Option<(Kind, usize, String)>,
    selected: usize,
    /// The query the selection belongs to; another query selects the first item.
    selected_for: Option<(Kind, String)>,
    /// File results and the query they are for.
    files: Vec<FileItem>,
    files_for: Option<String>,
    /// The file query that waits, and since when.
    waiting: Option<(String, f64)>,
    /// The token and items shown last frame, which the keys act on.
    shown: Option<(Token, Vec<Item>)>,
    /// The text's first word last frame: Enter runs the command when it is typed in full.
    word: String,
    /// Tab on a command no one has: every command, for this first word.
    all: Option<String>,
    /// The pointer moved the selection: no scrolling to it.
    pointer: bool,
    /// Where the popup was drawn last frame, and the caret it was for: a press on it takes
    /// the focus from the text field for a moment, which must not close it.
    rect: Option<Rect>,
    caret: Option<usize>,
}

/// What the popup's keys did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyAction {
    /// Insert this item for this token.
    Insert(Token, Item),
    /// The selection moved or the popup closed: nothing for the composer to do.
    Handled,
}

impl Completion {
    fn id(text_id: Id) -> Id {
        text_id.with("low-completion")
    }

    pub fn load(ctx: &Context, text_id: Id) -> Completion {
        ctx.data(|d| d.get_temp(Self::id(text_id)))
            .unwrap_or_default()
    }

    pub fn store(self, ctx: &Context, text_id: Id) {
        ctx.data_mut(|d| d.insert_temp(Self::id(text_id), self));
    }

    /// Whether the popup was open last frame (the keys go to it).
    pub fn is_open(&self) -> bool {
        self.shown.is_some()
    }

    /// The highlighted item, if the popup is open and has one.
    pub fn selected(&self) -> Option<&Item> {
        let (_, items) = self.shown.as_ref()?;
        items.get(self.selected)
    }

    /// Read the popup's keys, before the text field sees them.
    pub fn keys(&mut self, ctx: &Context) -> Option<KeyAction> {
        let (token, items) = self.shown.clone()?;
        let take = |m: Modifiers, k: Key| {
            ctx.input_mut(|i| {
                let mut hit = false;
                i.events.retain(|e| {
                    let is = matches!(e, egui::Event::Key { key, pressed: true, modifiers, .. }
                        if *key == k && modifiers.matches_exact(m));
                    hit |= is;
                    !is
                });
                hit
            })
        };
        let n = items.len();
        if take(Modifiers::NONE, Key::Escape) {
            self.dismissed = Some((token.kind, token.start, token.query.clone()));
            self.all = None;
            self.shown = None;
            return Some(KeyAction::Handled);
        }
        if n == 0 {
            // Tab with no command matching lists them all.
            if token.kind == Kind::Commands && take(Modifiers::NONE, Key::Tab) {
                let word = self.word.clone();
                self.show_all(&word);
                return Some(KeyAction::Handled);
            }
            return None;
        }
        if take(Modifiers::NONE, Key::ArrowDown) {
            self.selected = (self.selected + 1) % n;
            self.pointer = false;
            return Some(KeyAction::Handled);
        }
        if take(Modifiers::NONE, Key::ArrowUp) {
            self.selected = (self.selected + n - 1) % n;
            self.pointer = false;
            return Some(KeyAction::Handled);
        }
        // Enter on a command typed in full runs it: the composer sends the text.
        let item = items.get(self.selected.min(n - 1))?.clone();
        if let Item::Command(c) = &item
            && token.start == 0
            && slash::runs_on_enter(&self.word, &c.name)
            && ctx.input(|i| {
                i.events.iter().any(|e| {
                    matches!(e, egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. }
                        if modifiers.matches_exact(Modifiers::NONE))
                })
            })
        {
            self.shown = None;
            return None;
        }
        if take(Modifiers::NONE, Key::Enter) || take(Modifiers::NONE, Key::Tab) {
            self.shown = None;
            self.all = None;
            return Some(KeyAction::Insert(token, item));
        }
        None
    }

    /// Tab on a command no one has: list every command for the text's first word `word`,
    /// the choice to take its place.
    pub fn show_all(&mut self, word: &str) {
        self.all = Some(word.to_string());
        self.dismissed = None;
        self.selected = 0;
        self.selected_for = None;
    }

    /// The token and items for the text and caret now; `files` is what file completion
    /// searches (`None`: not known yet), `user` the user's own commands, `cells` the
    /// session's cells, whose handles `#` completes. Waits 80 ms after a change of the file
    /// query.
    pub fn update(
        &mut self,
        ctx: &Context,
        text: &str,
        caret: Option<usize>,
        files: Option<&[FileItem]>,
        user: &[CommandItem],
        cells: &[low_view::Cell],
    ) -> Option<(Token, Vec<Item>)> {
        let word = first_word(text);
        self.word = word.to_string();
        if self.all.as_deref().is_some_and(|w| w != word) {
            self.all = None;
        }
        // Every command, for the first word, after Tab on one no one has.
        let every = self.all.is_some();
        let token = if every {
            Some(Token {
                kind: Kind::Commands,
                start: 0,
                end: word.chars().count(),
                query: String::new(),
            })
        } else {
            caret.and_then(|c| token_at(text, c))
        };
        let Some(token) = token else {
            self.shown = None;
            self.rect = None;
            self.dismissed = None;
            return None;
        };
        if self.dismissed.as_ref() == Some(&(token.kind, token.start, token.query.clone())) {
            self.shown = None;
            return None;
        }
        self.dismissed = None;
        let items: Vec<Item> = match token.kind {
            Kind::Commands => {
                let items: Vec<Item> = match_commands(&token.query, user)
                    .into_iter()
                    .map(Item::Command)
                    .collect();
                // An alias the popup does not list (`/ask`) is a command: no popup.
                if items.is_empty() && slash::is_known(word, &user_names(user)) {
                    self.shown = None;
                    return None;
                }
                items
            }
            Kind::Refs => match_refs(&refs_of(cells), &token.query)
                .into_iter()
                .map(Item::Ref)
                .collect(),
            Kind::Files => {
                let now = ctx.input(|i| i.time);
                if self.files_for.as_deref() != Some(token.query.as_str()) {
                    let since = match &self.waiting {
                        Some((q, at)) if *q == token.query => *at,
                        _ => {
                            self.waiting = Some((token.query.clone(), now));
                            now
                        }
                    };
                    let wait = f64::from(Tokens::get().motion.completion_debounce_ms) / 1000.0;
                    if now - since >= wait
                        && let Some(files) = files
                    {
                        self.files = match_files(files, &token.query);
                        self.files_for = Some(token.query.clone());
                        self.waiting = None;
                    } else if now - since < wait {
                        ctx.request_repaint_after(Duration::from_secs_f64(wait - (now - since)));
                    }
                }
                // Until the first answer there is nothing to show.
                if self.files_for.is_none() {
                    self.shown = None;
                    return None;
                }
                self.files.iter().cloned().map(Item::File).collect()
            }
        };
        let key = (
            token.kind,
            format!("{}{}", if every { "*" } else { "" }, token.query),
        );
        if self.selected_for.as_ref() != Some(&key) {
            self.selected = 0;
            self.selected_for = Some(key);
        }
        if self.selected >= items.len() {
            self.selected = 0;
        }
        self.shown = Some((token.clone(), items.clone()));
        Some((token, items))
    }

    /// Close it (a message was sent, the text was replaced).
    pub fn close(&mut self) {
        self.shown = None;
        self.rect = None;
        self.all = None;
    }

    /// Whether the pointer works on the popup now (pressed, down or released over it).
    pub fn pointer_on(&self, ctx: &Context) -> bool {
        let Some(rect) = self.rect.filter(|_| self.shown.is_some()) else {
            return false;
        };
        ctx.input(|i| {
            let busy = i.pointer.any_pressed() || i.pointer.any_down() || i.pointer.any_released();
            busy && i.pointer.interact_pos().is_some_and(|p| rect.contains(p))
        })
    }

    /// The caret the popup was shown for.
    pub fn caret(&self) -> Option<usize> {
        self.caret
    }

    /// Remember the caret the popup is shown for.
    pub fn set_caret(&mut self, caret: Option<usize>) {
        self.caret = caret;
    }

    /// Draw the popup above `anchor` (the composer's box), as wide as min(480, its width).
    /// Returns the item clicked.
    pub fn popup(
        &mut self,
        ctx: &Context,
        text_id: Id,
        anchor: Rect,
        token: &Token,
        items: &[Item],
    ) -> Option<Item> {
        let look = theme::look_of(ctx);
        let t = look.tokens();
        let pad = t.space.sp4;
        let border = t.stroke.hairline;
        let w = t.layout.completion_max_w.min(anchor.width());
        let inner_w = w - 2.0 * (pad + border);
        let row = look.size.row;
        let rows = items.len().clamp(1, t.layout.completion_rows);
        let foot = FOOT_H + pad;
        let h = rows as f32 * row + foot + 2.0 * (pad + border);
        let pos = pos2(anchor.left(), anchor.top() - t.space.sp6 - h);
        let frame = look.floating_frame(Elevation::Overlay, t.radius.lg, Margin::same(pad as i8));
        let mut clicked = None;
        let area_id = Self::id(text_id).with("area");
        let shown = Area::new(area_id)
            .kind(UiKind::Popup)
            .order(Order::Foreground)
            .fixed_pos(pos)
            .interactable(true)
            .accessibility_parent(text_id)
            .accessible_name("Completions")
            .show(ctx, |ui| {
                frame.show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    let list_h = rows as f32 * row;
                    let mut list = |ui: &mut Ui| {
                        if items.is_empty() {
                            empty_row(ui, &look, token.kind, inner_w);
                        }
                        for (k, item) in items.iter().enumerate() {
                            if self.item(ui, &look, text_id, k, item, inner_w) {
                                clicked = Some(item.clone());
                            }
                        }
                    };
                    if items.len() > t.layout.completion_rows {
                        let area = egui::ScrollArea::vertical()
                            .id_salt(area_id.with("scroll"))
                            .max_height(list_h)
                            .auto_shrink([false, true]);
                        crate::ui::widgets::scroll::show(ui, area, list);
                    } else {
                        list(ui);
                    }
                    ui.add_space(pad);
                    foot_row(ui, &look, inner_w);
                });
            });
        self.rect = Some(shown.response.rect);
        // The text field keeps the focus; assistive technology follows the selection.
        let active = self.selected;
        let has = !items.is_empty();
        ctx.accesskit_node_builder(text_id, |n| {
            n.set_expanded(true);
            if has {
                n.set_active_descendant(item_id(text_id, active).accesskit_id());
            }
        });
        clicked
    }

    /// One item. Returns whether it was clicked.
    fn item(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        text_id: Id,
        k: usize,
        item: &Item,
        w: f32,
    ) -> bool {
        let t = look.tokens();
        let c = look.colors();
        let h = look.size.row;
        let (_, rect) = ui.allocate_space(vec2(w, h));
        let rect = Rect::from_min_size(rect.min, vec2(w, h));
        let resp = ui.interact(rect, item_id(text_id, k), Sense::CLICK);
        let moved = ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO);
        if resp.hovered() && moved {
            self.selected = k;
            self.pointer = true;
        }
        let on = self.selected == k;
        if on && !self.pointer {
            ui.scroll_to_rect(rect, None);
        }
        let p = painter(ui);
        if on {
            p.rect_filled(rect, theme::corner(t.radius.sm), c.selected);
        }
        let pad = t.space.sp8;
        let gap = t.space.sp8;
        let y = rect.center().y;
        let ctx = ui.ctx().clone();
        match item {
            Item::Command(cmd) => {
                let about = look.layout(&ctx, &cmd.about, Type::Small, c.text_muted, Fit::Extend);
                let about_w = about.size().x.min(w * 0.5);
                let about = look.layout(
                    &ctx,
                    &cmd.about,
                    Type::Small,
                    c.text_muted,
                    Fit::Truncate(about_w),
                );
                p.galley(
                    pos2(
                        rect.right() - pad - about.size().x,
                        y - about.size().y / 2.0,
                    ),
                    about.clone(),
                    c.text_muted,
                );
                let room = (rect.width() - 2.0 * pad - about.size().x - gap).max(0.0);
                let mut job = LayoutJob::default();
                job.append(&cmd.name, 0.0, look.format(Type::CodeSmall, c.text));
                if !cmd.args.is_empty() {
                    job.append(" ", 0.0, look.format(Type::CodeSmall, c.text_muted));
                    job.append(&cmd.args, 0.0, look.format(Type::CodeSmall, c.text_muted));
                }
                job.wrap = TextWrapping {
                    max_width: room,
                    max_rows: 1,
                    break_anywhere: true,
                    ..Default::default()
                };
                let g = ctx.fonts_mut(|f| f.layout_job(job));
                p.galley(pos2(rect.left() + pad, y - g.size().y / 2.0), g, c.text);
            }
            Item::Ref(r) => {
                let handle =
                    look.layout(&ctx, &r.handle, Type::CodeSmall, c.text_muted, Fit::Extend);
                let hw = handle.size().x;
                p.galley(
                    pos2(rect.left() + pad, y - handle.size().y / 2.0),
                    handle,
                    c.text_muted,
                );
                let x = rect.left() + pad + hw.max(36.0) + gap;
                let g = look.layout(
                    &ctx,
                    &r.title,
                    Type::Ui,
                    c.text,
                    Fit::Truncate((rect.right() - pad - x).max(0.0)),
                );
                p.galley(pos2(x, y - g.size().y / 2.0), g, c.text);
            }
            Item::File(f) => {
                let icon = t.size.fixed.icon_sm;
                let mark = if f.dir { Icon::Folder } else { Icon::File };
                icons::paint(
                    &p,
                    mark,
                    pos2(rect.left() + pad + icon / 2.0, y),
                    icon,
                    c.text_muted,
                );
                let x = rect.left() + pad + icon + gap;
                let room = (rect.right() - pad - x).max(0.0);
                let shown = look.elide_path(&ctx, &f.path, Type::CodeSmall, room);
                // Folders in `text_muted`, the name in `text`.
                let trimmed = shown.trim_end_matches('/');
                let split = trimmed.rfind('/').map_or(0, |i| i + 1);
                let mut job = LayoutJob::default();
                job.append(
                    &shown[..split],
                    0.0,
                    look.format(Type::CodeSmall, c.text_muted),
                );
                job.append(&shown[split..], 0.0, look.format(Type::CodeSmall, c.text));
                let g = ctx.fonts_mut(|fonts| fonts.layout_job(job));
                p.galley(pos2(x, y - g.size().y / 2.0), g, c.text);
            }
        }
        let name = item.name().to_string();
        resp.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, on, &name));
        resp.clicked()
    }
}

/// The foot is 24 high (ui-spec.md 5.17).
const FOOT_H: f32 = 24.0;

fn item_id(text_id: Id, k: usize) -> Id {
    Completion::id(text_id).with(("item", k))
}

/// "No commands match" or "No files match".
fn empty_row(ui: &mut Ui, look: &Look, kind: Kind, w: f32) {
    let t = look.tokens();
    let c = look.colors();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, look.size.row), Sense::hover());
    let text = no_match(kind);
    let g = look.layout(ui.ctx(), text, Type::Ui, c.text_disabled, Fit::Truncate(w));
    ui.painter().galley(
        pos2(
            rect.left() + t.space.sp8,
            rect.center().y - g.size().y / 2.0,
        ),
        g,
        c.text_disabled,
    );
    resp.widget_info(|| WidgetInfo::labeled(Role::ListBoxOption, false, text));
}

/// "arrows move · Enter or Tab inserts · Esc closes", with keycaps, under a line.
fn foot_row(ui: &mut Ui, look: &Look, w: f32) {
    let t = look.tokens();
    let c = look.colors();
    let (rect, _) = ui.allocate_exact_size(vec2(w, FOOT_H), Sense::hover());
    let p = ui.painter();
    p.hline(
        rect.x_range(),
        rect.top() + t.stroke.hairline / 2.0,
        Stroke::new(t.stroke.hairline, c.border_subtle),
    );
    let y = rect.center().y + t.stroke.hairline / 2.0;
    let mut x = rect.left() + t.space.sp8;
    let ctx = ui.ctx().clone();
    let words = |p: &egui::Painter, x: &mut f32, s: &str| {
        let g = look.layout(&ctx, s, Type::Micro, c.text_muted, Fit::Extend);
        p.galley(pos2(*x, y - g.size().y / 2.0), g.clone(), c.text_muted);
        *x += g.size().x;
    };
    let caps = |p: &egui::Painter, x: &mut f32, keys: Keys| {
        *x += paint_keycaps(ui, p, look, &keys, *x, y, KeycapOn::Surface);
    };
    let sp = t.space.sp4;
    caps(p, &mut x, Keys::from(Key::ArrowUp));
    x += t.space.sp2;
    caps(p, &mut x, Keys::from(Key::ArrowDown));
    x += sp;
    words(p, &mut x, "move · ");
    caps(p, &mut x, Keys::from(Key::Enter));
    x += sp;
    words(p, &mut x, "or ");
    caps(p, &mut x, Keys::from(Key::Tab));
    x += sp;
    words(p, &mut x, "inserts · ");
    caps(p, &mut x, Keys::from(Key::Escape));
    x += sp;
    words(p, &mut x, "closes");
}

/// The project's files and folders for file completion, walked once in the background
/// the first time they are asked for, by low-core's walker (`low_core::files`): what the
/// agent's own tools see, `.gitignore` honoured, hidden entries and links left out, sorted,
/// at most 50,000 (as the bridge keeps).
#[derive(Clone, Default)]
pub struct ProjectFiles {
    root: std::path::PathBuf,
    files: Arc<Mutex<Option<Arc<Vec<FileItem>>>>>,
    started: bool,
}

/// At most this many paths are kept (the bridge's limit).
pub const MAX_FILES: usize = low_core::files::MAX_FILES;

impl ProjectFiles {
    pub fn new(root: impl Into<std::path::PathBuf>) -> Self {
        Self {
            root: root.into(),
            files: Arc::default(),
            started: false,
        }
    }

    /// The files, once walked. The first call starts the walk; `ctx` is asked to repaint
    /// when it ends.
    pub fn get(&mut self, ctx: &Context) -> Option<Arc<Vec<FileItem>>> {
        if !self.started {
            self.started = true;
            let root = self.root.clone();
            let out = self.files.clone();
            let ctx = ctx.clone();
            std::thread::Builder::new()
                .name("low-files".into())
                .spawn(move || {
                    let files = walk(&root);
                    *out.lock().unwrap() = Some(Arc::new(files));
                    ctx.request_repaint();
                })
                .ok();
        }
        self.files.lock().unwrap().clone()
    }
}

/// The files and folders under `root` as completion offers them (`low_core::files`).
pub fn walk(root: &std::path::Path) -> Vec<FileItem> {
    low_core::files::project_files(root, MAX_FILES)
        .into_iter()
        .map(|f| FileItem {
            path: f.path,
            dir: f.dir,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_completes_handles_but_a_note_stays_a_note() {
        let tok = |t: &str| token_at(t, t.chars().count()).map(|k| (k.kind, k.query));
        assert_eq!(tok("see #"), Some((Kind::Refs, String::new())));
        assert_eq!(tok("see #6.3"), Some((Kind::Refs, "6.3".into())));
        assert_eq!(tok("#"), None, "a bare # at a line's start waits");
        assert_eq!(tok("#6"), Some((Kind::Refs, "6".into())));
        assert_eq!(tok("# remember"), None, "a note");
        assert_eq!(tok("first\n#"), None);
        assert_eq!(tok("## heading"), None);
        let refs = vec![
            RefItem {
                handle: "#6.3".into(),
                title: "bash cargo test -p parser".into(),
            },
            RefItem {
                handle: "#6".into(),
                title: "Fix the flaky parser test".into(),
            },
            RefItem {
                handle: "#12".into(),
                title: "Tidy the lexer".into(),
            },
        ];
        let handles = |q: &str| -> Vec<String> {
            match_refs(&refs, q).into_iter().map(|r| r.handle).collect()
        };
        assert_eq!(handles("6"), ["#6.3", "#6"]);
        assert_eq!(handles("6.3"), ["#6.3"]);
        assert_eq!(handles("1"), ["#12"]);
        assert_eq!(handles("lexer"), ["#12"]);
        assert_eq!(handles("").len(), 3);
        let mut text = "see #6".to_string();
        let token = token_at(&text, 6).unwrap();
        let caret = insert(&mut text, &token, &Item::Ref(refs[0].clone()));
        assert_eq!(text, "see #6.3 ");
        assert_eq!(caret, 9);
    }

    #[test]
    fn tokens_start_with_a_slash_at_the_start_or_an_at_after_a_space() {
        let t =
            |text: &str, caret| token_at(text, caret).map(|t| (t.kind, t.start, t.end, t.query));
        assert_eq!(t("/co", 3), Some((Kind::Commands, 0, 3, "co".into())));
        assert_eq!(t("/", 1), Some((Kind::Commands, 0, 1, String::new())));
        assert_eq!(
            t("/compact now", 3),
            Some((Kind::Commands, 0, 8, "co".into()))
        );
        assert_eq!(
            t("/compact now", 12),
            None,
            "only the first word is a command"
        );
        assert_eq!(t("a /co", 5), None, "a slash elsewhere is text");
        assert_eq!(t("//x", 3), None, "two slashes are not a command");
        assert_eq!(t("@src", 4), Some((Kind::Files, 0, 4, "src".into())));
        assert_eq!(
            t("see @src/le now", 11),
            Some((Kind::Files, 4, 11, "src/le".into()))
        );
        assert_eq!(
            t("mail@host", 9),
            None,
            "an @ inside a word is not a mention"
        );
        assert_eq!(t("see @", 5), Some((Kind::Files, 4, 5, String::new())));
        assert_eq!(t("see @x", 4), None, "the caret before the @");
    }

    #[test]
    fn commands_match_by_prefix_then_subsequence() {
        let names = |q: &str| -> Vec<String> {
            match_commands(q, &[]).into_iter().map(|c| c.name).collect()
        };
        assert_eq!(names("co"), ["/context", "/compact"]);
        assert_eq!(names("cpt"), ["/compact"]);
        assert!(names("").len() >= 10 && !names("").iter().any(|n| n == "# <note>"));
        assert!(names("zzz").is_empty());
        assert_eq!(names("th")[..2], ["/theme", "/thinking"]);
    }

    #[test]
    fn the_users_commands_follow_the_built_in_ones_and_never_replace_them() {
        let user = [
            CommandItem::new("/review", "<file>", "Review a file"),
            CommandItem::new("/compact", "", "Mine"),
        ];
        let found = match_commands("rev", &user);
        assert_eq!(
            found,
            [CommandItem::new("/review", "<file>", "Review a file")]
        );
        let compact = match_commands("compact", &user);
        assert_eq!(compact.len(), 1, "a built-in name is offered once");
        assert_ne!(compact[0].about, "Mine");
        let all = match_commands("", &user);
        assert_eq!(all.last().map(|c| c.name.as_str()), Some("/review"));
    }

    #[test]
    fn files_rank_by_the_shared_fuzzy_scorer_best_50() {
        let files: Vec<FileItem> = [
            FileItem::file("README.md"),
            FileItem::folder("src"),
            FileItem::file("src/lib.rs"),
            FileItem::file("src/parse.rs"),
            FileItem::folder("src/parser"),
            FileItem::file("src/parser/number.rs"),
            FileItem::file("tests/parse_all.rs"),
        ]
        .into();
        let paths = |q: &str| -> Vec<String> {
            match_files(&files, q).into_iter().map(|f| f.path).collect()
        };
        assert!(paths("src/pa")[0].starts_with("src/parse"));
        assert_eq!(paths("src/pa").len(), 3, "tests/parse_all.rs has no /pa");
        // A word start scores above letters scattered inside one.
        assert!(paths("pars")[0].starts_with("src/parse"));
        assert_eq!(paths("srclib")[0], "src/lib.rs");
        assert!(paths("pars").contains(&"tests/parse_all.rs".to_string()));
        assert!(paths("zzz").is_empty());
        assert_eq!(
            paths("").len(),
            files.len(),
            "no query: every path, in order"
        );
        let many: Vec<FileItem> = (0..80)
            .map(|i| FileItem::file(format!("f{i}.rs")))
            .collect();
        assert_eq!(match_files(&many, "f").len(), FILE_LIMIT);
    }

    #[test]
    fn an_item_replaces_its_token_and_adds_a_space() {
        let mut text = String::from("/co");
        let token = token_at(&text, 3).unwrap();
        let compact = match_commands("compact", &[]).remove(0);
        let caret = insert(&mut text, &token, &Item::Command(compact));
        assert_eq!((text.as_str(), caret), ("/compact ", 9));

        let mut text = String::from("look at @src/le please");
        let token = token_at(&text, 15).unwrap();
        let caret = insert(
            &mut text,
            &token,
            &Item::File(FileItem::file("src/lexer.rs")),
        );
        assert_eq!(text, "look at @src/lexer.rs please");
        assert_eq!(caret, "look at @src/lexer.rs ".chars().count());
    }

    #[test]
    fn the_walk_leaves_hidden_entries_out_and_marks_folders() {
        let dir = std::env::temp_dir().join(format!("low-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src/parser")).unwrap();
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        for f in [
            "README.md",
            "src/lib.rs",
            "src/parser/number.rs",
            ".env",
            ".git/HEAD",
        ] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        let paths: Vec<String> = walk(&dir).into_iter().map(|f| f.path).collect();
        assert_eq!(
            paths,
            [
                "README.md",
                "src/",
                "src/lib.rs",
                "src/parser/",
                "src/parser/number.rs"
            ]
        );
        // What `.gitignore` ignores is left out, as the agent's tools leave it out.
        std::fs::create_dir_all(dir.join("target")).unwrap();
        std::fs::write(dir.join("target/out.o"), "x").unwrap();
        std::fs::write(dir.join(".gitignore"), "target/\n").unwrap();
        let paths: Vec<String> = walk(&dir).into_iter().map(|f| f.path).collect();
        assert!(!paths.iter().any(|p| p.starts_with("target")), "{paths:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
