//! The settings area (plan-tui-settings 2 and 5.3): one full screen that holds Settings,
//! the model manager and Usage, opened with `/settings` and by `low settings`.
//!
//! [`Screen`] keeps an [`AppModel`] and runs the apps' own reducer on it: a key on an item
//! becomes the reducer's actions through `low_view::app::terminal::input`, and the
//! effects go to an [`AppHost`] (`low` gives one backed by `low_fx::Executor`). What
//! comes back, at once or later through [`Screen::on_app`], goes into the model again. The
//! screen answers some effects itself, because a terminal has no file dialog: a picker
//! becomes a path field, and copying, opening and showing become a [`Request`] for the
//! embedder.

mod chart;
mod editors;
mod hf;
mod inspect;
pub mod layout;
mod list;
mod models;
mod popup;
mod search;
mod shell;
mod usage;
mod widgets;

use crate::style::Palette;
use crate::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use low_types::{Op, PermissionMode, ProjectId};
use low_view::app::settings::{Scope, SettingsAction, SettingsEffect, SettingsOutcome};
use low_view::app::terminal::{
    self, Ask, Editor, Input, Item, Page, SessionFacts, Step, TerminalState,
};
use low_view::app::{ApiKey, AppAction, AppModel, Effect, Outcome, Route, UiAction};
use low_view::keymap::Keymap;
use low_view::words;
use ratatui::Frame;
use ratatui::layout::Rect;
use std::path::PathBuf;

/// Runs the effects of the shared app model for the screen.
pub trait AppHost: Send + Sync {
    /// Run one effect of the shared app model. What is known at once comes back; the rest
    /// arrives as `AppAction`s ([`Screen::on_app`], `TuiSession::on_app`).
    fn run(&self, effect: Effect) -> Option<Outcome>;
    /// The project this folder is, when LOW knows it.
    fn project(&self) -> Option<ProjectId>;
}

/// What the screen asks of its embedder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Open `file` in `$VISUAL` or `$EDITOR`, at `line` when it is known; read the
    /// configuration again when the editor closes.
    Edit { file: PathBuf, line: Option<u32> },
    /// `low setup`'s questions, then back.
    Setup,
    /// Copy the text: the system clipboard, then OSC 52.
    Copy(String),
    /// Open an address in the browser.
    Open(String),
    /// Show a file or folder in the file manager.
    Reveal(PathBuf),
    /// In the apps' terminal view: open the app's own page.
    Link(Link),
}

/// A page of the apps that the apps' terminal view asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    /// Settings, at a section's name or a search.
    Settings(Option<String>),
    Models,
    /// Usage, on a range (`week`) or `session`.
    Usage(Option<String>),
    Skills,
}

/// What the embedder does after a key, a click or a paste.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Stay,
    /// Back to the chat.
    Close,
    Ask(Request),
    /// An op for the terminal's session.
    Op(Op),
}

/// Where the screen opens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Target {
    /// The page last shown (General the first time).
    #[default]
    Last,
    Page(Page),
    /// Settings with the search holding these words.
    Search(String),
    /// The page of a row, with the row selected.
    Row(String),
}

impl Target {
    /// What `/settings WORDS` opens: a page a word names, else a search.
    pub fn from_words(words: &str) -> Target {
        let w = words.trim();
        if w.is_empty() {
            Target::Last
        } else if let Some(p) = Page::find(w) {
            Target::Page(p)
        } else if terminal::page_of(w).is_some() {
            Target::Row(w.to_string())
        } else {
            Target::Search(w.to_string())
        }
    }
}

/// What the chat around the screen says in the header.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chrome {
    /// A session runs: the light and the mode chip are shown (`low settings` has none).
    pub session: bool,
    pub busy: bool,
    /// The session waits for the user.
    pub waiting: bool,
    pub failed: bool,
    pub mode: PermissionMode,
    /// `LOW_ASCII=1`, or a locale that is not UTF-8.
    pub ascii: bool,
}

/// Which part has the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    Nav,
    Rows,
    Search,
}

/// What is open over the rows.
#[derive(Clone, Debug, PartialEq)]
enum Popup {
    /// A choice list: the editor, the item it is for, the choice under the cursor (an
    /// index of the editor's list) and the filter typed.
    Choice {
        item: Box<Item>,
        editor: Editor,
        at: usize,
        filter: editors::Line,
    },
    /// A field on the item's row. `pick`: it answers a file dialog the reducer asked for,
    /// not the item.
    Field {
        item: Box<Item>,
        editor: Editor,
        line: editors::Line,
        pick: Option<Pick>,
    },
    /// A secret field under the item: one dot a character. The key lives in an
    /// [`ApiKey`], which never prints itself.
    Secret {
        item: Box<Item>,
        help: String,
        key: ApiKey,
    },
    /// Several fields under the item, Tab between them; a secret field's text is kept
    /// apart, as an [`ApiKey`].
    Form {
        item: Box<Item>,
        fields: Vec<terminal::Field>,
        lines: Vec<editors::Line>,
        secret: ApiKey,
        at: usize,
    },
    /// "Press keys": the next chord is taken.
    Chord { item: Box<Item> },
    Confirm {
        item: Box<Item>,
        confirm: terminal::Confirm,
        /// What `y` does, in the hint: "Remove".
        verb: String,
    },
    /// "Add a model from Hugging Face" (`hf`): the address typed, and whether Enter
    /// asked for it to be looked up (the dialog closes onto its files once they come).
    Hf { line: editors::Line, asked: bool },
    /// A box of text that scrolls: the keys, an item's details, a log, the diagnostics.
    Text {
        title: String,
        lines: Vec<String>,
        top: usize,
    },
}

/// A file dialog the reducer asked for, answered by a path field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    Folder,
    Program,
}

/// What the session around the screen says on the status line (plan 2.2).
#[derive(Clone, Debug, Default, PartialEq)]
struct Notice {
    /// The session waits for the person: until it does not.
    waiting: Option<String>,
    /// "✓ The turn finished", for four seconds; "✗ The turn failed", until a key.
    turn: Option<(String, Option<std::time::Instant>)>,
    was_busy: bool,
}

/// The settings area.
pub struct Screen {
    model: AppModel,
    term: TerminalState,
    focus: Focus,
    /// The navigation's row (an index of `NAV`).
    nav_at: usize,
    /// The selected item's id on the page.
    selected: Option<String>,
    /// The first item line drawn.
    top: usize,
    /// The first section line drawn, under 24 rows.
    nav_top: usize,
    popup: Option<Popup>,
    /// The status line's words, until the next key.
    status: Option<String>,
    query: String,
    /// The page was read since the screen opened.
    loaded: bool,
    /// Where the terminal's cursor goes after a draw (a screen reader follows it).
    cursor: Option<(u16, u16)>,
    /// What the last draw put where, for the mouse.
    hit: shell::Hits,
    /// What the session says while the screen is open.
    notice: Notice,
    /// The screen runs with no session (`low settings`): Esc quits.
    alone: bool,
    /// The model asked LOW to restart into a ready update, not taken yet: `true` when
    /// "Restart now" asked, `false` when the update got ready with nothing working.
    restart: Option<bool>,
}

impl Screen {
    /// A screen for the session `session` (`None` for `low settings`), with the keymap in
    /// effect.
    pub fn new(keymap: Keymap, session: Option<SessionFacts>) -> Self {
        let mut model = AppModel::new(true);
        model.keymap = keymap;
        let alone = session.is_none();
        Screen {
            model,
            term: TerminalState {
                session,
                cwd: std::env::current_dir().ok(),
                env: TerminalState::read_env(),
                ..TerminalState::default()
            },
            alone,
            focus: Focus::Nav,
            nav_at: 0,
            selected: None,
            top: 0,
            nav_top: 0,
            popup: None,
            status: None,
            query: String::new(),
            loaded: false,
            cursor: None,
            hit: shell::Hits::default(),
            notice: Notice::default(),
            restart: None,
        }
    }

    /// The restart into a ready update the model asked for since this was last called:
    /// `Some(true)` when "Restart now" asked, `Some(false)` when the update got ready with
    /// nothing working, which the embedder declines while its session works or its
    /// message box holds text (the update then waits for "Restart now", or the quit).
    pub fn take_restart(&mut self) -> Option<bool> {
        self.restart.take()
    }

    /// Restart into the ready update: the host is told (`Host::restart_after_update`),
    /// and the embedder quits when this returns `true`. When the host cannot, the update
    /// says why and this returns `false`.
    pub fn restart(&mut self, host: &dyn AppHost) -> bool {
        match host.run(Effect::Settings(SettingsEffect::Restart)) {
            Some(o) => {
                self.done(o, host);
                false
            }
            None => true,
        }
    }

    /// An update is under way or ready: the screen is kept when it closes, so its job's
    /// events still reach it.
    pub fn follows_update(&self) -> bool {
        !matches!(
            self.model.settings.update,
            low_view::app::settings::UpdatePhase::Idle
                | low_view::app::settings::UpdatePhase::Failed(_)
        )
    }

    /// Take over the update `old` (a screen closed before) follows.
    pub fn carry_update(&mut self, old: &Screen) {
        self.model.settings.carry_update(&old.model.settings);
    }

    /// The model the screen draws, for an embedder that brings the chat up to date (the
    /// theme, `show_thinking`, the keymap) after a change.
    pub fn model(&self) -> &AppModel {
        &self.model
    }

    /// The terminal's own state.
    pub fn state(&self) -> &TerminalState {
        &self.term
    }

    /// The environment variables that decide rows for this run (read from the process by
    /// default; tests give their own).
    pub fn set_env(&mut self, env: std::collections::BTreeMap<String, String>) {
        self.term.env = env;
    }

    /// The system the rows are for (this one by default): the shell's rows show on
    /// Windows only. Tests fix it, so a frame is the same on every system.
    pub fn set_os(&mut self, os: low_view::app::settings::Os) {
        self.term.os = os;
    }

    /// The folder `low` runs in, for its memory files (the current directory by default).
    pub fn set_cwd(&mut self, cwd: Option<PathBuf>) {
        self.term.cwd = cwd;
    }

    /// The page on screen.
    pub fn page(&self) -> Page {
        self.term.page
    }

    /// Open at `target`: read everything again, and show the page.
    pub fn open(&mut self, target: Target, host: &dyn AppHost) {
        self.popup = None;
        self.status = None;
        let page = match &target {
            Target::Last => self.term.page,
            Target::Page(p) => *p,
            Target::Row(id) => terminal::page_of(id).unwrap_or_default(),
            Target::Search(_) => self.term.page,
        };
        self.dispatch(UiAction::Settings(SettingsAction::Open(None)), host);
        self.loaded = true;
        // "On this computer": the local model this process loaded last, and its slots.
        self.term.local_agents = low_core::local::agents_now();
        self.go(page, host);
        match target {
            Target::Search(q) => {
                self.query = q;
                self.focus = Focus::Search;
            }
            Target::Row(id) => {
                self.selected = Some(id);
                self.focus = Focus::Rows;
            }
            _ => {}
        }
    }

    /// Show `page`: its own reads run, the first row is selected.
    fn go(&mut self, page: Page, host: &dyn AppHost) {
        self.term.page = page;
        self.nav_at = terminal::NAV
            .iter()
            .position(|p| *p == page || matches!((p, page), (Page::Models(_), Page::Models(_))))
            .unwrap_or(0);
        self.selected = None;
        self.top = 0;
        if !page.is_screen() && self.loaded {
            self.model.route = Route::Settings(self.model.settings.section);
        }
        if let Page::Section(s) = page {
            self.dispatch(UiAction::Settings(SettingsAction::Section(s)), host);
        }
        for e in self.term.reads(page) {
            self.run_effect(e, host);
        }
        // The two screens are full width: the rows have the keys, and each reads its own.
        match page {
            Page::Models(_) => {
                self.focus = Focus::Rows;
                models::open(self, host);
            }
            Page::Usage => {
                self.focus = Focus::Rows;
                usage::open(self, host);
            }
            _ => {}
        }
    }

    /// Something is running on screen: the run loop ticks while it is.
    pub fn busy(&self) -> bool {
        let s = &self.model.settings;
        s.pending() > 0
            || s.checking_updates
            || s.checking_sandbox
            || s.diagnosing
            || models::busy(self)
            || usage::busy(self)
    }

    /// A tick of the run loop while [`Screen::busy`]: what waits for a pause runs (the
    /// model manager's what-if). Returns whether there is something new to draw.
    pub fn tick(&mut self, host: &dyn AppHost) -> bool {
        let a = models::tick(self, host);
        let b = usage::tick(self, host);
        a | b
    }

    /// Where the terminal's cursor goes: the selected row's first letter, or a field's
    /// caret.
    pub fn cursor(&self) -> Option<(u16, u16)> {
        self.cursor
    }

    /// The page's items as they are now.
    pub fn items(&self) -> Vec<Item> {
        match self.focus {
            Focus::Search if !self.query.trim().is_empty() => search::items(self),
            _ => terminal::items(&self.model, &self.term, self.term.page),
        }
    }

    /// Everything about an item, on its own page (a search's hit is on another).
    fn detail(&self, item: &Item) -> terminal::Detail {
        if self.focus == Focus::Search
            && !self.query.trim().is_empty()
            && let Some(h) = search::hit(self, &item.id)
        {
            let mut t = self.term.clone();
            t.page = h.page;
            return terminal::detail(&self.model, &t, &h.item);
        }
        terminal::detail(&self.model, &self.term, item)
    }

    /// The selected item, when the rows have the keys.
    fn current(&self, items: &[Item]) -> Option<Item> {
        let id = self.selected.as_ref()?;
        items.iter().find(|i| &i.id == id).cloned()
    }

    /// Select the first item the cursor can stop on, when none is.
    fn settle(&mut self, items: &[Item]) {
        let ok = self
            .selected
            .as_ref()
            .is_some_and(|id| items.iter().any(|i| &i.id == id && i.selectable()));
        if !ok {
            self.selected = items
                .iter()
                .find(|i| i.selectable() && !i.id.starts_with('!'))
                .or_else(|| items.iter().find(|i| i.selectable()))
                .map(|i| i.id.clone());
        }
    }

    /// Move the selection by `by` items the cursor can stop on.
    fn step(&mut self, by: isize) {
        let items = self.items();
        self.settle(&items);
        let stops: Vec<&Item> = items.iter().filter(|i| i.selectable()).collect();
        if stops.is_empty() {
            return;
        }
        let at = self
            .selected
            .as_ref()
            .and_then(|id| stops.iter().position(|i| &i.id == id))
            .unwrap_or(0) as isize;
        let next = (at + by).clamp(0, stops.len() as isize - 1) as usize;
        self.selected = Some(stops[next].id.clone());
    }

    /// Feed a UI action to the reducer, and run what it asks.
    fn dispatch(&mut self, action: UiAction, host: &dyn AppHost) {
        let effects = self.model.apply(AppAction::Ui(action));
        self.after(effects, host);
    }

    /// Run effects, reduce what comes back at once, and take the toasts as the status.
    fn after(&mut self, effects: Vec<Effect>, host: &dyn AppHost) {
        for e in effects {
            self.run_effect(e, host);
        }
        while let Some(t) = self.model.toasts.pop_front() {
            self.status = Some(t.text);
        }
        if !self.loaded {
            return;
        }
        // A key on a settings page that opens a screen (a provider's `u`): go there.
        match self.model.route {
            Route::Usage if self.term.page != Page::Usage => return self.go(Page::Usage, host),
            Route::Models(v) if !matches!(self.term.page, Page::Models(_)) => {
                return self.go(Page::Models(v), host);
            }
            _ => {}
        }
        // The reducer leaves Settings for the chat ("Back"): the screen stays until Esc.
        let keep = match self.model.route {
            Route::Settings(_) => true,
            Route::Models(_) | Route::Usage => self.term.page.is_screen(),
            _ => false,
        };
        if !keep {
            self.model.route = Route::Settings(self.model.settings.section);
        }
    }

    /// One effect: the screen's own, or the host's.
    fn run_effect(&mut self, effect: Effect, host: &dyn AppHost) {
        match effect {
            Effect::Notify(_) | Effect::SaveState => {}
            // The embedder decides whether to quit ([`Screen::take_restart`]).
            Effect::Settings(SettingsEffect::Restart) => {
                let asked = matches!(
                    self.model.settings.update,
                    low_view::app::settings::UpdatePhase::Restarting
                );
                self.restart = Some(asked);
            }
            Effect::Copy(text) => self.status = Some(format!("{}{text}", COPY_MARK)),
            Effect::OpenUrl(url) => self.status = Some(format!("{}{url}", OPEN_MARK)),
            // A terminal has no file dialog: a path field on the row takes its place, and
            // answers as the dialog would.
            Effect::Settings(e @ (SettingsEffect::PickFolder | SettingsEffect::PickProgram)) => {
                let folder = e == SettingsEffect::PickFolder;
                let items = self.items();
                let item = self.current(&items).unwrap_or_default();
                self.popup = Some(Popup::Field {
                    item: Box::new(item),
                    editor: Editor::Path {
                        folder,
                        text: String::new(),
                    },
                    line: editors::Line::default(),
                    pick: Some(if folder { Pick::Folder } else { Pick::Program }),
                });
            }
            other => {
                if let Some(o) = host.run(other) {
                    self.done(o, host);
                }
            }
        }
    }

    /// What came of an effect.
    fn done(&mut self, o: Outcome, host: &dyn AppHost) {
        let saved = match &o {
            Outcome::Settings(SettingsOutcome::Saved {
                key,
                result: Ok(()),
                ..
            }) => terminal::row(key).and_then(|r| r.applies.saved()),
            _ => None,
        };
        if let Outcome::Terminal(t) = &o {
            terminal::done(&mut self.term, t);
            if let low_view::app::TerminalOutcome::Doctor(text) = t {
                self.status = None;
                self.popup = Some(Popup::Text {
                    title: "Diagnostics".into(),
                    lines: text.lines().map(str::to_string).collect(),
                    top: 0,
                });
            }
            if matches!(t, low_view::app::TerminalOutcome::CleanedUp(_)) {
                self.run_effect(
                    Effect::Terminal(low_view::app::TerminalEffect::Storage),
                    host,
                );
            }
        }
        let effects = self.model.apply(AppAction::Done(o));
        self.after(effects, host);
        if let Some(words) = saved {
            self.status = Some(words.into());
        }
    }

    /// An action from the host (an outcome that took time, a host event). Returns whether
    /// there is something new to draw.
    pub fn on_app(&mut self, action: AppAction, host: &dyn AppHost) -> bool {
        match action {
            AppAction::Done(o) => self.done(o, host),
            other => {
                let effects = self.model.apply(other);
                self.after(effects, host);
            }
        }
        hf::settle(self, host);
        true
    }

    /// Pasted text: into the field that is open, as one paste, line ends removed. A paste
    /// into a secret field goes into its key and shows as dots at once.
    pub fn on_paste(&mut self, text: &str) {
        let clean: String = text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
        match (&mut self.popup, self.focus) {
            (Some(Popup::Field { line, .. } | Popup::Hf { line, .. }), _) => line.insert(&clean),
            (Some(Popup::Choice { filter, .. }), _) => filter.insert(&clean),
            (Some(Popup::Secret { key, .. }), _) => {
                *key = ApiKey::new(format!("{}{clean}", key.expose()));
            }
            (
                Some(Popup::Form {
                    fields,
                    lines,
                    secret,
                    at,
                    ..
                }),
                _,
            ) => {
                if fields.get(*at).is_some_and(|f| f.secret) {
                    *secret = ApiKey::new(format!("{}{clean}", secret.expose()));
                } else if let Some(l) = lines.get_mut(*at) {
                    l.insert(&clean);
                }
            }
            (None, Focus::Search) => {
                self.query.push_str(&clean);
                self.selected = None;
            }
            _ => {}
        }
    }

    /// A mouse report (reporting is on only with `/mouse on`): a click on a section opens
    /// it; on a row selects it, and on the selected row does what Enter does; the wheel
    /// scrolls the part under the pointer three rows; a click on a key hint presses that
    /// key, on the scope chip is `s`; a click outside a popup closes it (a confirmation
    /// counts as any other key).
    pub fn on_mouse(&mut self, ev: MouseEvent, host: &dyn AppHost) -> Reply {
        let (x, y) = (ev.column, ev.row);
        let at = ratatui::layout::Position::new(x, y);
        match ev.kind {
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let by = if ev.kind == MouseEventKind::ScrollUp {
                    -3
                } else {
                    3
                };
                if let Some(Popup::Text { top, .. }) = &mut self.popup {
                    *top = (*top as isize + by).max(0) as usize;
                } else if self.popup.is_some() {
                } else if self.hit.nav_part.contains(at) && self.hit.rows_part != self.hit.nav_part
                {
                    let n = terminal::NAV.len() as isize;
                    let i = (self.nav_at as isize + by).clamp(0, n - 1) as usize;
                    self.go(terminal::NAV[i], host);
                } else {
                    self.step(by);
                }
                Reply::Stay
            }
            MouseEventKind::Down(crate::MouseButton::Left) => {
                if let Some(r) = self.hit.popup {
                    if r.contains(at) {
                        return self.click_popup(y, host);
                    }
                    // Outside the box: as Esc, or "any other key" for a confirmation.
                    return self.on_key(plain(KeyCode::Esc), host);
                }
                if let Some(p) = &self.popup {
                    // A field on its row: a click there stays; anywhere else is Esc.
                    let on = match p {
                        Popup::Field { item, .. }
                        | Popup::Secret { item, .. }
                        | Popup::Form { item, .. }
                        | Popup::Chord { item } => self.hit.row_at(x, y).as_ref() == Some(&item.id),
                        _ => false,
                    };
                    return if on {
                        Reply::Stay
                    } else {
                        self.on_key(plain(KeyCode::Esc), host)
                    };
                }
                if let Some(key) = self.hit.hint_at(x, y) {
                    return self.on_key(key, host);
                }
                if self.hit.scope.is_some_and(|r| r.contains(at)) {
                    return self.on_key(plain(KeyCode::Char('s')), host);
                }
                if self.hit.transfers.is_some_and(|r| r.contains(at)) {
                    self.go(Page::Models(low_view::app::ModelsView::Activity), host);
                    return Reply::Stay;
                }
                if let Some(id) = self.hit.row_at(x, y) {
                    let again =
                        self.selected.as_deref() == Some(id.as_str()) && self.focus != Focus::Nav;
                    self.selected = Some(id);
                    if self.focus == Focus::Nav {
                        self.focus = Focus::Rows;
                    }
                    if again {
                        return self.on_key(plain(KeyCode::Enter), host);
                    }
                } else if let Some(i) = self.hit.nav_at(x, y) {
                    self.go(terminal::NAV[i], host);
                    if self.hit.rows_part == self.hit.nav_part {
                        // One column: a section is a page of its own.
                        self.focus = Focus::Rows;
                        let items = self.items();
                        self.settle(&items);
                    }
                } else if self.hit.search.is_some_and(|r| r.contains(at)) {
                    self.focus = Focus::Search;
                }
                Reply::Stay
            }
            _ => Reply::Stay,
        }
    }

    /// A click inside a popup: a choice is picked, a confirmation is left alone.
    fn click_popup(&mut self, y: u16, host: &dyn AppHost) -> Reply {
        if let Some(Popup::Choice {
            editor, at, filter, ..
        }) = &mut self.popup
            && let Some(first) = self.hit.popup_first
        {
            let list = editors::shown(editor, &filter.text);
            let skip = self.hit.popup_skip;
            if let Some(i) = y
                .checked_sub(first)
                .and_then(|n| list.get(skip + n as usize))
            {
                *at = *i;
                return self.on_key(plain(KeyCode::Enter), host);
            }
        }
        Reply::Stay
    }

    /// A key press.
    pub fn on_key(&mut self, key: KeyEvent, host: &dyn AppHost) -> Reply {
        self.status = None;
        if self
            .notice
            .turn
            .as_ref()
            .is_some_and(|(_, until)| until.is_none())
        {
            self.notice.turn = None;
        }
        if self.popup.is_some() {
            return self.popup_key(key, host);
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c' | 'd') if ctrl => return Reply::Close,
            KeyCode::Char('p') if ctrl => return self.on_key(plain(KeyCode::Up), host),
            KeyCode::Char('n') if ctrl => return self.on_key(plain(KeyCode::Down), host),
            KeyCode::Char('u') if ctrl && self.focus == Focus::Search => {
                self.query.clear();
                self.selected = None;
                return Reply::Stay;
            }
            _ => {}
        }
        if self.focus == Focus::Search {
            return self.search_key(key, host);
        }
        if self.term.page.is_screen() {
            let r = match self.term.page {
                Page::Models(_) => models::key(self, key, host),
                Page::Usage => usage::key(self, key, host),
                _ => None,
            };
            if let Some(r) = r {
                return r;
            }
        }
        match key.code {
            KeyCode::Esc | KeyCode::Left if self.focus == Focus::Rows => {
                // Esc first tells the item (a shortcut's conflict is left as it was).
                if key.code == KeyCode::Esc {
                    let items = self.items();
                    if let Some(item) = self.current(&items) {
                        let step =
                            terminal::input(&self.model, &mut self.term, &item, Input::Cancel);
                        if step != Step::Nothing {
                            return self.step_of(item, step, host);
                        }
                    }
                }
                if self.term.page.is_screen() {
                    // The screens have no sections beside them: back to the one before.
                    self.go(terminal::NAV[self.last_section()], host);
                }
                self.focus = Focus::Nav;
            }
            KeyCode::Esc => return Reply::Close,
            KeyCode::Char('q') => return Reply::Close,
            KeyCode::Char('/') => {
                self.focus = Focus::Search;
                self.selected = None;
            }
            KeyCode::Char('?') | KeyCode::F(1) => {
                self.popup = Some(Popup::Text {
                    title: popup::KEYS_TITLE.into(),
                    lines: Vec::new(),
                    top: 0,
                });
            }
            KeyCode::F(5) => self.open(Target::Page(self.term.page), host),
            KeyCode::Char('[') => self.next_page(-1, host),
            KeyCode::Char(']') => self.next_page(1, host),
            KeyCode::Tab | KeyCode::BackTab => {
                self.focus = match self.focus {
                    Focus::Nav => Focus::Rows,
                    _ => Focus::Nav,
                };
                if self.focus == Focus::Rows {
                    let items = self.items();
                    self.settle(&items);
                }
            }
            KeyCode::Char('s') if !self.term.page.is_screen() => self.switch_scope(host),
            _ if self.focus == Focus::Nav => return self.nav_key(key, host),
            _ => return self.rows_key(key, host),
        }
        Reply::Stay
    }

    /// The last section shown before a screen, as an index of `NAV`.
    fn last_section(&self) -> usize {
        terminal::NAV
            .iter()
            .position(|p| *p == Page::Section(self.model.settings.section))
            .unwrap_or(0)
    }

    fn next_page(&mut self, by: isize, host: &dyn AppHost) {
        let n = terminal::NAV.len() as isize;
        let at = (self.nav_at as isize + by).rem_euclid(n) as usize;
        let rows = self.focus == Focus::Rows;
        self.go(terminal::NAV[at], host);
        if rows {
            self.focus = Focus::Rows;
            let items = self.items();
            self.settle(&items);
        }
    }

    /// `s`: your settings, or this project for you alone (never the shared file).
    fn switch_scope(&mut self, host: &dyn AppHost) {
        let s = &self.model.settings;
        if s.layers.folder.is_none() {
            self.status = Some(words::NOT_A_PROJECT.into());
            return;
        }
        let next = match s.scope {
            Scope::User => Scope::ProjectLocal,
            _ => Scope::User,
        };
        self.dispatch(UiAction::Settings(SettingsAction::Scope(next)), host);
    }

    fn nav_key(&mut self, key: KeyEvent, host: &dyn AppHost) -> Reply {
        let n = terminal::NAV.len();
        match key.code {
            KeyCode::Up => {
                let at = self.nav_at.saturating_sub(1);
                self.go(terminal::NAV[at], host);
            }
            KeyCode::Down => {
                let at = (self.nav_at + 1).min(n - 1);
                self.go(terminal::NAV[at], host);
            }
            KeyCode::PageUp => self.go(terminal::NAV[self.nav_at.saturating_sub(8)], host),
            KeyCode::PageDown => self.go(terminal::NAV[(self.nav_at + 8).min(n - 1)], host),
            KeyCode::Home => self.go(terminal::NAV[0], host),
            KeyCode::End => self.go(terminal::NAV[n - 1], host),
            KeyCode::Right | KeyCode::Enter => {
                self.focus = Focus::Rows;
                let items = self.items();
                self.settle(&items);
            }
            _ => {}
        }
        Reply::Stay
    }

    fn rows_key(&mut self, key: KeyEvent, host: &dyn AppHost) -> Reply {
        let items = self.items();
        self.settle(&items);
        let page = self.rows_page();
        match key.code {
            KeyCode::Up => self.step(-1),
            KeyCode::Down => self.step(1),
            KeyCode::PageUp => self.step(-(page as isize)),
            KeyCode::PageDown => self.step(page as isize),
            KeyCode::Home => self.step(-10_000),
            KeyCode::End => self.step(10_000),
            KeyCode::Right => {}
            KeyCode::Char('i') => {
                if let Some(item) = self.current(&items) {
                    let d = self.detail(&item);
                    let mut lines = inspect::lines(&d, 60);
                    let title = if lines.is_empty() {
                        String::new()
                    } else {
                        lines.remove(0)
                    };
                    self.popup = Some(Popup::Text {
                        title,
                        lines,
                        top: 0,
                    });
                }
            }
            code => {
                let input = match code {
                    KeyCode::Enter => Input::Enter,
                    KeyCode::Char(' ') => Input::Space,
                    KeyCode::Char('r') if !self.term.page.is_screen() => Input::Reset,
                    KeyCode::Char(c) => Input::Act(c),
                    _ => return Reply::Stay,
                };
                if let Some(item) = self.current(&items) {
                    if let Some(reason) = &item.disabled
                        && matches!(input, Input::Enter | Input::Space)
                    {
                        self.status = Some(shell::not_available(reason));
                        return Reply::Stay;
                    }
                    return self.input(item, input, host);
                }
            }
        }
        Reply::Stay
    }

    /// The rows a page key moves.
    fn rows_page(&self) -> usize {
        usize::from(self.hit.rows_height.max(2)) - 1
    }

    /// Send an input on an item to its page, and do what it says.
    fn input(&mut self, item: Item, input: Input, host: &dyn AppHost) -> Reply {
        let step = terminal::input(&self.model, &mut self.term, &item, input);
        self.step_of(item, step, host)
    }

    fn step_of(&mut self, item: Item, step: Step, host: &dyn AppHost) -> Reply {
        match step {
            Step::Do(actions) => {
                for a in actions {
                    self.dispatch(a, host);
                }
            }
            Step::Edit(editor) => self.edit(item, editor),
            Step::Confirm(confirm) => {
                let verb = verb_of(&confirm.question);
                self.popup = Some(Popup::Confirm {
                    item: Box::new(item),
                    confirm,
                    verb,
                });
            }
            Step::Ask(ask) => return self.ask(ask, host),
            Step::Say(words) => self.status = Some(words),
            Step::Show { title, text } => {
                self.popup = Some(Popup::Text {
                    title,
                    lines: text.lines().map(str::to_string).collect(),
                    top: 0,
                });
            }
            Step::Nothing => {}
        }
        Reply::Stay
    }

    /// Open an editor on an item.
    fn edit(&mut self, item: Item, editor: Editor) {
        let item = Box::new(item);
        self.popup = Some(match editor {
            Editor::Choice { at, .. } => Popup::Choice {
                item,
                editor,
                at,
                filter: editors::Line::default(),
            },
            Editor::Number { ref text, .. }
            | Editor::Text { ref text, .. }
            | Editor::Path { ref text, .. } => Popup::Field {
                line: editors::Line::new(text),
                item,
                editor,
                pick: None,
            },
            Editor::Secret { help } => Popup::Secret {
                item,
                help,
                key: ApiKey::default(),
            },
            Editor::Form(fields) => Popup::Form {
                lines: fields
                    .iter()
                    .map(|f| editors::Line::new(if f.secret { "" } else { &f.text }))
                    .collect(),
                secret: ApiKey::default(),
                at: 0,
                fields,
                item,
            },
            Editor::Chord => Popup::Chord { item },
            Editor::HfAddress { ref text } => Popup::Hf {
                line: editors::Line::new(text),
                asked: false,
            },
        });
    }

    fn ask(&mut self, ask: Ask, host: &dyn AppHost) -> Reply {
        match ask {
            Ask::Edit { file, key } => {
                let line = key
                    .as_deref()
                    .and_then(|k| low_core::settings::line_of(std::path::Path::new(&file), k));
                Reply::Ask(Request::Edit {
                    file: PathBuf::from(file),
                    line,
                })
            }
            Ask::Copy(text) => Reply::Ask(Request::Copy(text)),
            Ask::Open(url) => Reply::Ask(Request::Open(url)),
            Ask::Reveal(path) => Reply::Ask(Request::Reveal(path)),
            Ask::Setup => Reply::Ask(Request::Setup),
            Ask::Op(op) => Reply::Op(op),
            Ask::Go(page) => {
                self.go(page, host);
                if !page.is_screen() {
                    self.focus = Focus::Rows;
                    let items = self.items();
                    self.settle(&items);
                }
                Reply::Stay
            }
            Ask::Run(effect) => {
                self.run_effect(effect, host);
                Reply::Stay
            }
            Ask::Doctor => {
                self.status = Some(DIAGNOSING.into());
                self.run_effect(
                    Effect::Terminal(low_view::app::TerminalEffect::Doctor),
                    host,
                );
                Reply::Stay
            }
        }
    }

    /// Esc on an editor: it closes, and the item hears it (a page drops what it held).
    fn cancel(&mut self, item: Item, host: &dyn AppHost) -> Reply {
        let step = terminal::input(&self.model, &mut self.term, &item, Input::Cancel);
        self.step_of(item, step, host)
    }

    fn popup_key(&mut self, key: KeyEvent, host: &dyn AppHost) -> Reply {
        let Some(popup) = self.popup.take() else {
            return Reply::Stay;
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match popup {
            Popup::Text { title, lines, top } => {
                let room = usize::from(self.hit.popup_rows.max(1));
                let top = match key.code {
                    KeyCode::Up => top.saturating_sub(1),
                    KeyCode::Down => top + 1,
                    KeyCode::PageUp => top.saturating_sub(room),
                    KeyCode::PageDown => top + room,
                    KeyCode::Home => 0,
                    KeyCode::End => usize::MAX / 2,
                    _ => return Reply::Stay,
                };
                let len = if lines.is_empty() {
                    popup::KEYS.len() + popup::MARKS.len() + 2
                } else {
                    lines.len()
                };
                let top = top.min(len.saturating_sub(room));
                self.popup = Some(Popup::Text { title, lines, top });
                Reply::Stay
            }
            Popup::Confirm { item, confirm, .. } => {
                if key.code == KeyCode::Char('y') {
                    self.step_of(*item, *confirm.then, host)
                } else {
                    Reply::Stay
                }
            }
            Popup::Chord { item } => match key.code {
                KeyCode::Esc => self.cancel(*item, host),
                KeyCode::Backspace if key.modifiers.is_empty() => {
                    self.input(*item, Input::Chord(None), host)
                }
                _ => match crate::app::chord_of(&key) {
                    Some(chord) => self.input(*item, Input::Chord(Some(chord)), host),
                    None => {
                        self.popup = Some(Popup::Chord { item });
                        Reply::Stay
                    }
                },
            },
            Popup::Choice {
                item,
                editor,
                at,
                mut filter,
            } => {
                let filtering = editors::filters(&editor);
                let list = editors::shown(&editor, &filter.text);
                let pos = list.iter().position(|i| *i == at);
                match key.code {
                    KeyCode::Esc => return self.cancel(*item, host),
                    KeyCode::Enter => {
                        if list.contains(&at) {
                            return self.input(*item, Input::Pick(at), host);
                        }
                        self.popup = Some(Popup::Choice {
                            item,
                            editor,
                            at,
                            filter,
                        });
                        return Reply::Stay;
                    }
                    KeyCode::Char(' ') if !filtering => {
                        return self.input(*item, Input::Pick(at), host);
                    }
                    KeyCode::Up
                    | KeyCode::Down
                    | KeyCode::PageUp
                    | KeyCode::PageDown
                    | KeyCode::Home
                    | KeyCode::End => {
                        let n = list.len();
                        let p = pos.unwrap_or(0);
                        let next = match key.code {
                            KeyCode::Up => p.saturating_sub(1),
                            KeyCode::Down => (p + 1).min(n.saturating_sub(1)),
                            KeyCode::PageUp => p.saturating_sub(8),
                            KeyCode::PageDown => (p + 8).min(n.saturating_sub(1)),
                            KeyCode::Home => 0,
                            _ => n.saturating_sub(1),
                        };
                        let at = list.get(next).copied().unwrap_or(at);
                        self.popup = Some(Popup::Choice {
                            item,
                            editor,
                            at,
                            filter,
                        });
                        return Reply::Stay;
                    }
                    KeyCode::Char(c) if filtering && !ctrl => filter.insert(&c.to_string()),
                    _ if filtering => {
                        filter.edit(&key);
                    }
                    _ => {}
                }
                // The filter changed: the cursor goes to the first choice left.
                let list = editors::shown(&editor, &filter.text);
                let at = if list.contains(&at) {
                    at
                } else {
                    list.first().copied().unwrap_or(at)
                };
                self.popup = Some(Popup::Choice {
                    item,
                    editor,
                    at,
                    filter,
                });
                Reply::Stay
            }
            Popup::Hf { line, asked } => hf::key(self, line, asked, key, host),
            Popup::Field {
                item,
                editor,
                mut line,
                pick,
            } => {
                match key.code {
                    KeyCode::Esc => {
                        if let Some(p) = pick {
                            return self.picked(p, None, host);
                        }
                        return self.cancel(*item, host);
                    }
                    KeyCode::Enter => {
                        if let Some(p) = terminal::problem(&editor, &line.text) {
                            self.status = Some(p);
                            self.popup = Some(Popup::Field {
                                item,
                                editor,
                                line,
                                pick,
                            });
                            return Reply::Stay;
                        }
                        if let Some(p) = pick {
                            let path = terminal::expand_home(line.text.trim());
                            return self.picked(p, Some(path), host);
                        }
                        return self.input(*item, Input::Text(line.text), host);
                    }
                    KeyCode::Tab if matches!(editor, Editor::Path { .. }) => {
                        let cwd = self.term.cwd.clone().unwrap_or_default();
                        let (text, names) = editors::complete(&line.text, &cwd);
                        line = editors::Line::new(&text);
                        if names.len() > 1 {
                            self.status = Some(names.join("  "));
                        }
                    }
                    KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown => {
                        editors::nudge(&editor, &mut line.text, key.code);
                        line = editors::Line::new(&line.text);
                    }
                    KeyCode::Char(c) if !ctrl && editors::takes(&editor, c) => {
                        line.insert(&c.to_string())
                    }
                    _ => {
                        line.edit(&key);
                    }
                }
                if self.status.is_none()
                    && let Some(p) = terminal::problem(&editor, &line.text)
                    && !line.text.trim().is_empty()
                {
                    self.status = Some(p);
                }
                self.popup = Some(Popup::Field {
                    item,
                    editor,
                    line,
                    pick,
                });
                Reply::Stay
            }
            Popup::Secret {
                item,
                help,
                key: typed,
            } => match key.code {
                // The typed key is dropped with the popup.
                KeyCode::Esc => {
                    drop(typed);
                    self.cancel(*item, host)
                }
                KeyCode::Enter if !typed.trimmed().is_empty() => {
                    self.input(*item, Input::Secret(typed), host)
                }
                _ => {
                    let typed = secret_key(typed, &key);
                    self.popup = Some(Popup::Secret {
                        item,
                        help,
                        key: typed,
                    });
                    Reply::Stay
                }
            },
            Popup::Form {
                item,
                fields,
                mut lines,
                mut secret,
                mut at,
            } => {
                let n = fields.len().max(1);
                match key.code {
                    KeyCode::Esc => {
                        drop(secret);
                        return self.cancel(*item, host);
                    }
                    KeyCode::Tab | KeyCode::Down => at = (at + 1) % n,
                    KeyCode::BackTab | KeyCode::Up => at = (at + n - 1) % n,
                    KeyCode::Enter if at + 1 < n => at += 1,
                    KeyCode::Enter => {
                        let texts = fields
                            .iter()
                            .zip(&lines)
                            .map(|(f, l)| {
                                if f.secret {
                                    String::new()
                                } else {
                                    l.text.clone()
                                }
                            })
                            .collect();
                        let has = fields.iter().any(|f| f.secret) && !secret.expose().is_empty();
                        return self.input(
                            *item,
                            Input::Form {
                                fields: texts,
                                secret: has.then_some(secret),
                            },
                            host,
                        );
                    }
                    _ if fields.get(at).is_some_and(|f| f.secret) => {
                        secret = secret_key(secret, &key);
                    }
                    KeyCode::Char(c) if !ctrl => lines[at].insert(&c.to_string()),
                    _ => {
                        lines[at].edit(&key);
                    }
                }
                self.popup = Some(Popup::Form {
                    item,
                    fields,
                    lines,
                    secret,
                    at,
                });
                Reply::Stay
            }
        }
    }

    /// Answer a file dialog the reducer asked for with the path typed (`None`: cancelled).
    fn picked(&mut self, pick: Pick, path: Option<PathBuf>, host: &dyn AppHost) -> Reply {
        let o = match pick {
            Pick::Folder => SettingsOutcome::FolderPicked(path),
            Pick::Program => SettingsOutcome::ProgramPicked(path),
        };
        self.done(Outcome::Settings(o), host);
        Reply::Stay
    }

    fn search_key(&mut self, key: KeyEvent, host: &dyn AppHost) -> Reply {
        match key.code {
            KeyCode::Esc => {
                self.focus = Focus::Nav;
                self.selected = None;
            }
            KeyCode::Backspace => {
                self.query.pop();
                self.selected = None;
            }
            KeyCode::Up => self.step(-1),
            KeyCode::Down => self.step(1),
            KeyCode::PageUp => self.step(-(self.rows_page() as isize)),
            KeyCode::PageDown => self.step(self.rows_page() as isize),
            KeyCode::Enter | KeyCode::Char(' ') if !self.query.trim().is_empty() => {
                let items = self.items();
                self.settle(&items);
                let Some(hit) = self.selected.as_ref().and_then(|id| search::hit(self, id)) else {
                    return Reply::Stay;
                };
                // A toggle switches where it is, and the search stays.
                if matches!(hit.item.kind, low_view::app::terminal::Kind::Toggle(_))
                    && hit.item.disabled.is_none()
                {
                    let keep = self.term.page;
                    self.term.page = hit.page;
                    let step =
                        terminal::input(&self.model, &mut self.term, &hit.item, Input::Space);
                    self.term.page = keep;
                    return self.step_of(hit.item, step, host);
                }
                if key.code == KeyCode::Enter {
                    self.go(hit.page, host);
                    self.focus = Focus::Rows;
                    self.selected = Some(hit.item.id);
                }
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.query.push(c);
                self.selected = None;
            }
            _ => {}
        }
        Reply::Stay
    }

    /// What the session says while the screen is open, given before each draw: the
    /// question it waits on (`None` when it waits on nothing), whether a turn runs, and
    /// whether the last one failed.
    pub fn session(&mut self, waiting: Option<String>, busy: bool, failed: bool) {
        let n = &mut self.notice;
        n.waiting = waiting;
        if n.was_busy && !busy {
            n.turn = Some(if failed {
                (format!("✗ {}", words::TURN_FAILED), None)
            } else {
                (
                    format!("✓ {}", words::TURN_FINISHED),
                    Some(std::time::Instant::now() + std::time::Duration::from_secs(4)),
                )
            });
        }
        if busy {
            n.turn = None;
        }
        n.was_busy = busy;
    }

    /// The session's words for the status line, if it has any now.
    fn notice_text(&self) -> Option<String> {
        if let Some(w) = &self.notice.waiting {
            return Some(format!("◆ {w}   {}", ESC_CHAT));
        }
        let (text, until) = self.notice.turn.as_ref()?;
        match until {
            Some(t) if std::time::Instant::now() >= *t => None,
            _ => Some(text.clone()),
        }
    }

    /// Draw the area into `area`.
    pub fn draw(&mut self, f: &mut Frame, area: Rect, pal: &Palette, chrome: &Chrome) {
        shell::draw(self, f, area, pal, chrome);
    }

    /// Put words on the status line (what the embedder did for a request).
    pub fn say(&mut self, words: String) {
        self.status = Some(words);
    }

    /// Leaving for the chat: a key typed and not saved is dropped.
    pub fn close(&mut self) {
        self.popup = None;
        self.model
            .apply(AppAction::Ui(UiAction::Settings(SettingsAction::Back)));
    }
}

/// The status line's start for a copy the embedder makes (`Effect::Copy`).
const COPY_MARK: &str = "Copy: ";
/// The status line's start for an address the embedder opens (`Effect::OpenUrl`).
const OPEN_MARK: &str = "Open: ";

// Words kept in `low_view::words::NEW` (plan-tui-settings 4.4).
use low_view::words::{DIAGNOSING, ESC_CHAT};

/// A key in a secret field: a character is added, Backspace takes the last one, Ctrl+U
/// clears. The key never leaves its `ApiKey`.
fn secret_key(typed: ApiKey, key: &KeyEvent) -> ApiKey {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Char('u') if ctrl => ApiKey::default(),
        KeyCode::Char(c) if !ctrl && !c.is_control() => {
            ApiKey::new(format!("{}{c}", typed.expose()))
        }
        KeyCode::Backspace => {
            let mut t = typed.expose().to_string();
            t.pop();
            ApiKey::new(t)
        }
        _ => typed,
    }
}

/// What `y` does, for the hint: the question's first word ("Remove site from LOW?"
/// gives "Remove"), or "yes".
fn verb_of(question: &str) -> String {
    if question.starts_with("Sign out") {
        return "Sign out".into();
    }
    match question.split_whitespace().next() {
        Some(w) if w.chars().all(char::is_alphabetic) => w.to_string(),
        _ => "yes".into(),
    }
}

fn plain(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// The words a draw of `screen` puts in a `w` × `h` buffer, one line a row: what the
/// frame tests compare.
pub fn frame_text(screen: &mut Screen, w: u16, h: u16, pal: &Palette, chrome: &Chrome) -> String {
    let backend = ratatui::backend::TestBackend::new(w, h);
    let mut term = ratatui::Terminal::new(backend).expect("a test terminal");
    term.draw(|f| screen.draw(f, f.area(), pal, chrome))
        .expect("a draw");
    let buf = term.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        let mut line = String::new();
        for x in 0..buf.area.width {
            line.push_str(buf[(x, y)].symbol());
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host that runs nothing.
    struct Nothing;

    impl AppHost for Nothing {
        fn run(&self, _: Effect) -> Option<Outcome> {
            None
        }
        fn project(&self) -> Option<ProjectId> {
            None
        }
    }

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    fn choice(n: usize, filter: bool) -> Editor {
        Editor::Choice {
            title: "Default model".into(),
            choices: (0..n)
                .map(|i| (format!("model-{i}"), (i == 3).then(|| "default".into())))
                .collect(),
            at: 0,
            filter,
        }
    }

    #[test]
    fn a_long_choice_list_filters_as_you_type() {
        let mut s = Screen::new(Keymap::new(low_view::keymap::Platform::current()), None);
        s.edit(Item::default(), choice(12, false));
        for c in "model-1".chars() {
            s.on_key(key(c), &Nothing);
        }
        let Some(Popup::Choice {
            editor, at, filter, ..
        }) = &s.popup
        else {
            panic!("the popup closed");
        };
        assert_eq!(filter.text, "model-1");
        assert_eq!(editors::shown(editor, &filter.text), vec![1, 10, 11]);
        assert_eq!(*at, 1, "the cursor goes to the first choice left");
        s.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE), &Nothing);
        assert!(matches!(&s.popup, Some(Popup::Choice { at: 10, .. })));
        // Backspace widens it again.
        for _ in 0..7 {
            s.on_key(
                KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE),
                &Nothing,
            );
        }
        let Some(Popup::Choice { editor, filter, .. }) = &s.popup else {
            panic!("the popup closed");
        };
        assert_eq!(editors::shown(editor, &filter.text).len(), 12);
    }

    #[test]
    fn a_short_choice_list_does_not_filter() {
        let mut s = Screen::new(Keymap::new(low_view::keymap::Platform::current()), None);
        s.edit(Item::default(), choice(3, false));
        s.on_key(key('m'), &Nothing);
        let Some(Popup::Choice { filter, .. }) = &s.popup else {
            panic!("the popup closed");
        };
        assert!(filter.text.is_empty());
    }

    #[test]
    fn a_secret_never_prints_and_esc_drops_it() {
        let mut s = Screen::new(Keymap::new(low_view::keymap::Platform::current()), None);
        s.edit(
            Item::default(),
            Editor::Secret {
                help: "Stored in credentials.toml".into(),
            },
        );
        for c in "sk-SECRET".chars() {
            s.on_key(key(c), &Nothing);
        }
        s.on_paste("-MORE\n");
        let Some(Popup::Secret { key: typed, .. }) = &s.popup else {
            panic!("the field closed");
        };
        assert_eq!(typed.expose(), "sk-SECRET-MORE");
        assert!(!format!("{:?}", s.popup).contains("SECRET"));
        s.on_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), &Nothing);
        assert!(s.popup.is_none());
    }

    #[test]
    fn a_line_edits_at_its_caret() {
        let mut l = editors::Line::new("hello world");
        l.edit(&KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        l.edit(&KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        assert_eq!((l.text.as_str(), l.at), ("hello word", 9));
        l.edit(&KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL));
        assert_eq!(l.text, "hello d");
        l.edit(&KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        l.insert("¡");
        assert_eq!(l.text, "¡hello d");
        l.edit(&KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        assert!(l.text.is_empty());
    }

    #[test]
    fn the_session_notices_come_and_go() {
        let mut s = Screen::new(Keymap::new(low_view::keymap::Platform::current()), None);
        s.session(Some("The session asks: which file?".into()), true, false);
        assert!(s.notice_text().unwrap().starts_with("◆ The session asks"));
        s.session(None, false, false);
        assert_eq!(s.notice_text().as_deref(), Some("✓ The turn finished"));
        s.session(None, true, false);
        s.session(None, false, true);
        assert_eq!(s.notice_text().as_deref(), Some("✗ The turn failed"));
        // A failure stays until a key.
        s.on_key(key('x'), &Nothing);
        assert_eq!(s.notice_text(), None);
    }
}
