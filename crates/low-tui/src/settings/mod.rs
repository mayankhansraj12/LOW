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
use low_view::app::{AppAction, AppModel, Effect, Outcome, Route, UiAction};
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
    /// A choice list: the editor, and the item it is for.
    Choice {
        item: Box<Item>,
        editor: Editor,
        at: usize,
    },
    /// A field on the item's row: its text and what is wrong with it.
    Field {
        item: Box<Item>,
        editor: Editor,
        text: String,
    },
    Confirm {
        item: Box<Item>,
        confirm: terminal::Confirm,
    },
    /// A box of text: the keys, an item's details.
    Text { title: String, lines: Vec<String> },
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
}

impl Screen {
    /// A screen for the session `session` (`None` for `low settings`), with the keymap in
    /// effect.
    pub fn new(keymap: Keymap, session: Option<SessionFacts>) -> Self {
        let mut model = AppModel::new(true);
        model.keymap = keymap;
        Screen {
            model,
            term: TerminalState {
                session,
                cwd: std::env::current_dir().ok(),
                env: TerminalState::read_env(),
                ..TerminalState::default()
            },
            focus: Focus::Nav,
            nav_at: 0,
            selected: None,
            top: 0,
            popup: None,
            status: None,
            query: String::new(),
            loaded: false,
            cursor: None,
            hit: shell::Hits::default(),
        }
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
        if let Page::Section(s) = page {
            self.dispatch(UiAction::Settings(SettingsAction::Section(s)), host);
        }
        for e in self.term.reads(page) {
            self.run_effect(e, host);
        }
    }

    /// Something is running on screen: the run loop ticks while it is.
    pub fn busy(&self) -> bool {
        let s = &self.model.settings;
        s.pending() > 0 || s.checking_updates || s.checking_sandbox || s.diagnosing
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
        // The reducer leaves Settings for the chat ("Back"): the screen stays until Esc.
        if !matches!(self.model.route, Route::Settings(_)) && self.loaded {
            self.model.route = Route::Settings(self.model.settings.section);
        }
    }

    /// One effect: the screen's own, or the host's.
    fn run_effect(&mut self, effect: Effect, host: &dyn AppHost) {
        match effect {
            Effect::Notify(_) | Effect::SaveState => {}
            Effect::Copy(text) => self.status = Some(format!("{}{text}", COPY_MARK)),
            Effect::OpenUrl(url) => self.status = Some(format!("{}{url}", OPEN_MARK)),
            Effect::Settings(SettingsEffect::PickFolder | SettingsEffect::PickProgram) => {
                // A path field on the row takes the place of the dialog (TUI-CORE).
                self.status = Some(words::NOT_BUILT.into());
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
        true
    }

    /// Pasted text: into the field that is open, as one paste, line ends removed.
    pub fn on_paste(&mut self, text: &str) {
        let clean: String = text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
        match (&mut self.popup, self.focus) {
            (Some(Popup::Field { text, .. }), _) => text.push_str(&clean),
            (None, Focus::Search) => self.query.push_str(&clean),
            _ => {}
        }
    }

    /// A mouse report: the wheel moves the rows, a click selects (TUI-CORE adds the rest).
    pub fn on_mouse(&mut self, ev: MouseEvent, host: &dyn AppHost) -> Reply {
        let _ = host;
        match ev.kind {
            MouseEventKind::ScrollUp => self.step(-3),
            MouseEventKind::ScrollDown => self.step(3),
            MouseEventKind::Down(_) => {
                if let Some(id) = self.hit.row_at(ev.column, ev.row) {
                    self.selected = Some(id);
                    self.focus = Focus::Rows;
                } else if let Some(i) = self.hit.nav_at(ev.column, ev.row) {
                    self.nav_at = i;
                    self.go(terminal::NAV[i], host);
                }
            }
            _ => {}
        }
        Reply::Stay
    }

    /// A key press.
    pub fn on_key(&mut self, key: KeyEvent, host: &dyn AppHost) -> Reply {
        self.status = None;
        if self.popup.is_some() {
            return self.popup_key(key, host);
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c' | 'd') if ctrl => return Reply::Close,
            KeyCode::Char('p') if ctrl => return self.on_key(plain(KeyCode::Up), host),
            KeyCode::Char('n') if ctrl => return self.on_key(plain(KeyCode::Down), host),
            KeyCode::Char('u') if ctrl && self.focus == Focus::Search => self.query.clear(),
            _ => {}
        }
        if self.focus == Focus::Search {
            return self.search_key(key, host);
        }
        match key.code {
            KeyCode::Esc | KeyCode::Left if self.focus == Focus::Rows => self.focus = Focus::Nav,
            KeyCode::Esc => return Reply::Close,
            KeyCode::Char('q') => return Reply::Close,
            KeyCode::Char('/') => {
                self.focus = Focus::Search;
            }
            KeyCode::Char('?') | KeyCode::F(1) => {
                self.popup = Some(Popup::Text {
                    title: "Keys".into(),
                    lines: shell::KEYS.iter().map(|s| s.to_string()).collect(),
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
            }
            KeyCode::Char('s') if !self.term.page.is_screen() => self.switch_scope(host),
            _ if self.focus == Focus::Nav => return self.nav_key(key, host),
            _ => return self.rows_key(key, host),
        }
        Reply::Stay
    }

    fn next_page(&mut self, by: isize, host: &dyn AppHost) {
        let n = terminal::NAV.len() as isize;
        let at = (self.nav_at as isize + by).rem_euclid(n) as usize;
        self.go(terminal::NAV[at], host);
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
            KeyCode::Char('i') => {
                if let Some(item) = self.current(&items) {
                    let d = terminal::detail(&self.model, &self.term, &item);
                    self.popup = Some(Popup::Text {
                        title: d.title.clone(),
                        lines: inspect::lines(&d, 60),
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
            Step::Edit(editor) => {
                self.popup = Some(match editor {
                    Editor::Choice { at, .. } => Popup::Choice {
                        item: Box::new(item),
                        editor,
                        at,
                    },
                    Editor::Number { ref text, .. }
                    | Editor::Text { ref text, .. }
                    | Editor::Path { ref text, .. } => Popup::Field {
                        text: text.clone(),
                        item: Box::new(item),
                        editor,
                    },
                    other => Popup::Field {
                        text: String::new(),
                        item: Box::new(item),
                        editor: other,
                    },
                });
            }
            Step::Confirm(confirm) => {
                self.popup = Some(Popup::Confirm {
                    item: Box::new(item),
                    confirm,
                });
            }
            Step::Ask(ask) => return self.ask(ask, host),
            Step::Say(words) => self.status = Some(words),
            Step::Show { title, text } => {
                self.popup = Some(Popup::Text {
                    title,
                    lines: text.lines().map(str::to_string).collect(),
                });
            }
            Step::Nothing => {}
        }
        Reply::Stay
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
                Reply::Stay
            }
            Ask::Run(effect) => {
                self.run_effect(effect, host);
                Reply::Stay
            }
            Ask::Doctor => {
                self.status = Some("Making the diagnostics…".into());
                self.run_effect(
                    Effect::Terminal(low_view::app::TerminalEffect::Doctor),
                    host,
                );
                Reply::Stay
            }
        }
    }

    fn popup_key(&mut self, key: KeyEvent, host: &dyn AppHost) -> Reply {
        let Some(popup) = self.popup.take() else {
            return Reply::Stay;
        };
        match popup {
            Popup::Text { .. } => Reply::Stay,
            Popup::Confirm { item, confirm } => {
                if key.code == KeyCode::Char('y') {
                    self.step_of(*item, *confirm.then, host)
                } else {
                    Reply::Stay
                }
            }
            Popup::Choice { item, editor, at } => {
                let n = match &editor {
                    Editor::Choice { choices, .. } => choices.len(),
                    _ => 0,
                };
                match key.code {
                    KeyCode::Esc => Reply::Stay,
                    KeyCode::Up | KeyCode::Down => {
                        let at = if key.code == KeyCode::Up {
                            at.saturating_sub(1)
                        } else {
                            (at + 1).min(n.saturating_sub(1))
                        };
                        self.popup = Some(Popup::Choice { item, editor, at });
                        Reply::Stay
                    }
                    KeyCode::Enter | KeyCode::Char(' ') => self.input(*item, Input::Pick(at), host),
                    _ => {
                        self.popup = Some(Popup::Choice { item, editor, at });
                        Reply::Stay
                    }
                }
            }
            Popup::Field {
                item,
                editor,
                mut text,
            } => {
                match key.code {
                    KeyCode::Esc => return Reply::Stay,
                    KeyCode::Enter => {
                        if let Some(p) = terminal::problem(&editor, &text) {
                            self.status = Some(p);
                            self.popup = Some(Popup::Field { item, editor, text });
                            return Reply::Stay;
                        }
                        return self.input(*item, Input::Text(text), host);
                    }
                    KeyCode::Backspace => {
                        text.pop();
                    }
                    KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        text.clear()
                    }
                    KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown => {
                        editors::nudge(&editor, &mut text, key.code);
                    }
                    KeyCode::Char(c) if editors::takes(&editor, c) => text.push(c),
                    _ => {}
                }
                if let Some(p) = terminal::problem(&editor, &text) {
                    self.status = Some(p);
                }
                self.popup = Some(Popup::Field { item, editor, text });
                Reply::Stay
            }
        }
    }

    fn search_key(&mut self, key: KeyEvent, host: &dyn AppHost) -> Reply {
        match key.code {
            KeyCode::Esc => self.focus = Focus::Nav,
            KeyCode::Backspace => {
                self.query.pop();
            }
            KeyCode::Up => self.step(-1),
            KeyCode::Down => self.step(1),
            KeyCode::Enter => {
                let items = self.items();
                self.settle(&items);
                if let Some(hit) = self.selected.as_ref().and_then(|id| search::hit(self, id)) {
                    self.focus = Focus::Rows;
                    self.go(hit.page, host);
                    self.selected = Some(hit.item.id);
                }
            }
            KeyCode::Char(c) => {
                self.query.push(c);
                self.selected = None;
            }
            _ => {}
        }
        Reply::Stay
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
