//! Input handling: keys -> composer edits, engine ops and UI actions.

use crate::composer::Composer;
use crate::render::RenderCache;
use crate::style::Palette;
use crate::{OpSender, TuiExit, UiPrefs};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use low_core::commands::{self, UserCommand};
use low_types::{Decision, Level, Op, Pending, PermissionMode, Snapshot};
use low_view::AppState;
use low_view::keymap::{Action, Chord, Key, Keymap, Mods, Platform};
use low_view::slash::{self, UiCommand};
use std::path::PathBuf;

/// The actions of the keyboard map the terminal interface knows; their keys come from the
/// keymap (`[keys]` in config.toml), so a rebinding there changes them here too.
pub const ACTIONS: &[Action] = &[
    Action::StopTurn,
    Action::CycleMode,
    Action::ToggleReasoning,
    Action::ToggleLastTool,
    Action::JumpToLatest,
    Action::Shortcuts,
    Action::Settings,
    Action::Models,
    Action::Usage,
    Action::ShowAgents,
];

/// A key press as the keymap writes chords. The terminal reports Command only where it
/// passes the Super key on (the kitty keyboard protocol); elsewhere a chord with `cmd`
/// never comes.
pub fn chord_of(key: &KeyEvent) -> Option<Chord> {
    let m = key.modifiers;
    let mut mods = Mods {
        cmd: m.contains(KeyModifiers::SUPER),
        ctrl: m.contains(KeyModifiers::CONTROL),
        alt: m.contains(KeyModifiers::ALT),
        shift: m.contains(KeyModifiers::SHIFT),
    };
    let k = match key.code {
        KeyCode::Char(' ') => Key::Space,
        KeyCode::Char(c) => {
            if c.is_uppercase() {
                mods.shift = true;
            }
            Key::Char(c.to_lowercase().next()?)
        }
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Tab => Key::Tab,
        KeyCode::BackTab => {
            mods.shift = true;
            Key::Tab
        }
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Delete => Key::Delete,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::F(n) if (1..=35).contains(&n) => Key::F(n),
        _ => return None,
    };
    Some(Chord::new(mods, k))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Modal {
    Help,
    /// The confirmation before Allow everything (plan 3.1.3), with what the embedder said
    /// still stops or asks (`None`: it was not asked).
    AllowAll(Option<low_types::AllowAllInfo>),
    /// The Agents screen (the plan for parallel sub-agents, 4.8): full screen, its state
    /// in [`App::agents`]; the approval box is drawn over it and takes its keys first.
    Agents,
    /// Quitting while background commands run (plan-windows-shell 2.3): how many ran when
    /// it was asked. `y` or Enter closes and stops them; any other key cancels.
    Quit(usize),
}

/// The transcript's window: at the end and moving with it, or held at a line of a cell,
/// so lines that arrive below do not move what is being read (plan 4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub follow: bool,
    /// While not following: the cell at the window's top, and its line there.
    pub top: (usize, usize),
}

impl View {
    pub const FOLLOW: View = View {
        follow: true,
        top: (0, 0),
    };
}

/// The first line of a window `height` rows high onto `cache` as synced, from `view`. A
/// view held past the last full window (the transcript shrank, the window grew) follows
/// again. The chat's window and a sub-agent's page share it.
pub fn window_top(view: &mut View, cache: &RenderCache, height: usize) -> usize {
    let last = cache.total().saturating_sub(height);
    if view.follow {
        return last;
    }
    let (cell, line) = view.top;
    if cell >= cache.cells() {
        *view = View::FOLLOW;
        return last;
    }
    // A cell that shrank keeps the window on its last line.
    let line = line.min(cache.len(cell).saturating_sub(1));
    let top = cache.start(cell) + line;
    if top >= last {
        *view = View::FOLLOW;
        return last;
    }
    view.top = (cell, line);
    top
}

/// Move `view` by `delta` lines (negative: toward older lines) over `cache` as synced, in
/// a window `height` rows high. Reaching the end follows it again.
pub fn scroll(view: &mut View, cache: &RenderCache, height: usize, delta: i64) {
    let last = cache.total().saturating_sub(height);
    let top = window_top(view, cache, height) as i64;
    let to = (top + delta).clamp(0, last as i64) as usize;
    *view = if to >= last {
        View::FOLLOW
    } else {
        View {
            follow: false,
            top: cache.locate(to),
        }
    };
}

pub struct App {
    pub state: AppState,
    pub composer: Composer,
    pub pal: Palette,
    pub cache: RenderCache,
    /// The transcript's window.
    pub view: View,
    pub modal: Option<Modal>,
    pub spinner: usize,
    /// Ticks since the launch docked, while its sheen passes over the header's mark.
    pub docked: Option<usize>,
    pub exit: Option<TuiExit>,
    pub cwd_label: String,
    pub transcript_height: u16,
    /// The width the transcript was last wrapped at (0 before the first draw).
    pub transcript_width: u16,
    /// Where the "lines below" label was drawn, for a click.
    pub below_label: Option<ratatui::layout::Rect>,
    pub themes_dir: PathBuf,
    pub prefs: UiPrefs,
    pub prefs_file: PathBuf,
    pub auto_allowed: bool,
    pub gui_available: bool,
    /// Providers whose requests use the user's ChatGPT plan (Sign in with ChatGPT).
    pub plans: Vec<crate::PlanAccount>,
    /// The chords in effect: the defaults with `[keys]` over them.
    pub keymap: Keymap,
    /// The user's own commands (`<config>/commands`, and the folder's when trusted).
    pub commands: Vec<UserCommand>,
    /// The transcript's window as last drawn.
    pub view_info: crate::TranscriptView,
    /// The wheel and clicks are LOW's (mouse reporting on; `/mouse` switches it).
    pub mouse: bool,
    /// A line the welcome shows under its own (the mouse note, the first time).
    pub welcome_note: Option<&'static str>,
    /// Draw the header's mark in ASCII (`LOW_ASCII=1`, a locale that is not UTF-8).
    pub ascii: bool,
    /// The last turn failed: the header's light is red until the next one starts.
    pub failed: bool,
    /// Keeps the confirmation of Allow everything and lets the engine take the mode.
    pub allow_all: Option<Box<dyn crate::AllowAll>>,
    /// The launch while it plays (ui-spec.md 6.14).
    pub intro: Option<crate::intro::Intro>,
    /// Each cell's place among the steps, and the state they were found for.
    pub places: (Option<PlacesKey>, Vec<crate::render::Place>),
    /// The skills the session offers (`/skills`).
    pub skills: Vec<low_types::SkillInfo>,
    /// LOW's folders, for `/fork`; `None` in an embedder that did not say.
    pub paths: Option<low_core::config::Paths>,
    /// Stages and plans attached files; `None`: this view cannot attach files.
    pub files: Option<std::sync::Arc<dyn crate::files::FileHost>>,
    /// The files that go with the next message.
    pub tray: crate::files::Tray,
    /// The transcript's files as the engine committed them, for `/files`.
    pub known: crate::files::Known,
    /// The command menu over the message box.
    pub menu: crate::menu::Menu,
    /// Reads the system clipboard for Ctrl+V (an image, copied files); `None`: this view
    /// cannot (an embedder with a clipboard of its own).
    pub clipboard: Option<Box<dyn crate::clipboard::Clipboard>>,
    /// Where pasted images are written before they are staged.
    pub paste_dir: PathBuf,
    /// The settings area while it is open (plan-tui-settings 5.3): it takes the keys and
    /// the whole screen until Esc.
    pub settings: Option<Box<crate::settings::Screen>>,
    /// What runs the settings area's effects; `None`: `/settings` asks the embedder.
    pub app_host: Option<std::sync::Arc<dyn crate::settings::AppHost>>,
    /// What the settings area asked of the embedder, oldest first.
    pub requests: std::collections::VecDeque<crate::settings::Request>,
    /// The models to choose, for the command menu's `/model` (read through `app_host`
    /// when the menu first lists them, and again when the host says they changed).
    pub models: low_view::app::ModelsState,
    /// When the menu first asked for the models.
    pub models_asked: Option<std::time::Instant>,
    /// The models this session used, newest first: the menu lists them first.
    pub recent_models: Vec<String>,
    /// The Agents screen's selection and what it opened, kept while it is closed.
    pub agents: crate::agents::Agents,
    /// The sub-agent's conversation shown as a page over the Agents screen (ui-spec.md
    /// 6.18's terminal page): its own state, render cache and window.
    pub agent_page: Option<Box<crate::agents::Page>>,
    /// The sub-agent the page asked the embedder for, not taken yet.
    pub agent_request: Option<String>,
    /// A page whose sub-agent the embedder may follow was closed since it last asked.
    pub agent_closed: bool,
    /// The time the sub-agents' rows are drawn at, Unix ms; `None`: the system's clock.
    pub clock: Option<u64>,
    /// A `/rewind` whose preview's notes are said once the conversation went back
    /// (plan-windows-shell 2.4): the message it goes back to, and the notes once the
    /// preview came.
    pub rewinding: Option<(low_types::ItemId, Option<Vec<String>>)>,
}

/// What [`App::places`] were found for: the state's generation, whether it was busy, how
/// many requests were pending, the second a live sub-agent's time was said at (0 with
/// none live), and the ASCII forms.
pub type PlacesKey = (u64, bool, usize, u64, bool);

/// What the menu over the message box shows: the commands, or a command's choices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Drawer {
    Commands(crate::menu::Open),
    Args(crate::menu::Args),
}

/// How long a signed-in plan's models say "Loading…" before the menu stops waiting.
const PLAN_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

impl App {
    /// Open the settings area at `target` (plan-tui-settings 2.2), or, with no host to
    /// run it, ask the embedder for its own page ([`crate::settings::Request::Link`]).
    pub fn open_settings(&mut self, target: crate::settings::Target) {
        use crate::settings::{Link, Request, Screen, Target};
        use low_view::app::terminal::Page;
        let Some(host) = self.app_host.clone() else {
            let link = match target {
                Target::Page(Page::Models(_)) => Link::Models,
                Target::Page(Page::Usage) => Link::Usage(None),
                Target::Page(Page::Skills) => Link::Skills,
                Target::Page(p) => Link::Settings(Some(p.slug().to_string())),
                Target::Search(q) | Target::Row(q) => Link::Settings(Some(q)),
                Target::Last => Link::Settings(None),
            };
            self.requests.push_back(Request::Link(link));
            return;
        };
        let session = low_view::app::terminal::SessionFacts {
            id: Some(self.state.session.id.clone()),
            title: self.state.session.title.clone().unwrap_or_default(),
            model: self.state.model.clone(),
            mode: self.state.mode,
        };
        let mut screen = self
            .settings
            .take()
            .unwrap_or_else(|| Box::new(Screen::new(self.keymap.clone(), Some(session))));
        screen.set_cwd(Some(PathBuf::from(&self.state.session.cwd)));
        screen.open(target, host.as_ref());
        self.settings = Some(screen);
    }

    /// Bring the chat up to date with what the settings area changed: the theme, "Show
    /// reasoning" and the keymap (plan 5.3).
    pub fn sync_from_settings(&mut self) {
        let Some(screen) = self.settings.as_ref() else {
            return;
        };
        let m = screen.model();
        let theme = m.settings.theme.clone();
        let thinking = m.settings.show_thinking;
        let keymap = m.keymap.clone();
        let loaded = !m.settings.facts.config_file.is_empty();
        if keymap != self.keymap {
            self.keymap = keymap;
        }
        if !loaded {
            return;
        }
        if !theme.is_empty()
            && theme != self.pal.theme.name
            && let Ok(t) = low_view::theme::load(&self.themes_dir, &theme)
        {
            self.pal.set_theme(t);
            self.cache.clear();
        }
        if thinking != self.state.show_thinking {
            self.state.toggle_thinking();
        }
    }

    /// `/usage RANGE` with the settings area: Usage on that range, or this session's
    /// requests for `session`.
    fn open_usage(&mut self, range: &str) {
        use low_view::app::terminal::Page;
        use low_view::app::usage::UsageAction;
        use low_view::app::{AppAction, UiAction};
        self.open_settings(crate::settings::Target::Page(Page::Usage));
        let action = if range == "session" {
            UsageAction::Open {
                range: None,
                session: Some(self.state.session.id.clone()),
            }
        } else {
            match low_types::UsageRange::parse(range) {
                Some(r) => UsageAction::Range(r),
                None => return,
            }
        };
        if let (Some(screen), Some(host)) = (self.settings.as_mut(), self.app_host.clone()) {
            screen.on_app(AppAction::Ui(UiAction::Usage(action)), host.as_ref());
        }
    }

    /// The ChatGPT plan account the session's model uses, if it uses one.
    pub fn plan(&self) -> Option<&crate::PlanAccount> {
        let provider = self.state.model.split('/').next().unwrap_or("");
        self.plans.iter().find(|p| p.provider == provider)
    }

    pub fn new(snap: &Snapshot, pal: Palette, opts: &crate::TuiOptions) -> Self {
        Self::with_state(AppState::new(snap, opts.prefs.show_thinking), pal, opts)
    }

    /// The interface for a session state built elsewhere (another view of the session).
    pub fn with_state(state: AppState, pal: Palette, opts: &crate::TuiOptions) -> Self {
        let home = std::env::home_dir();
        let cwd = state.session.cwd.clone();
        let recent_models = vec![state.model.clone()];
        let cwd_label = match home.and_then(|h| {
            std::path::Path::new(&cwd)
                .strip_prefix(&h)
                .ok()
                .map(|p| p.display().to_string())
        }) {
            Some(rest) => format!("~/{rest}"),
            None => cwd,
        };
        Self {
            state,
            composer: Composer::new(),
            pal,
            cache: RenderCache::default(),
            view: View::FOLLOW,
            modal: None,
            spinner: 0,
            docked: None,
            exit: None,
            cwd_label,
            transcript_height: 20,
            transcript_width: 0,
            below_label: None,
            themes_dir: opts.themes_dir.clone(),
            prefs: opts.prefs.clone(),
            prefs_file: opts.prefs_file.clone(),
            auto_allowed: opts.auto_allowed,
            gui_available: opts.gui_available,
            plans: Vec::new(),
            keymap: Keymap::new(Platform::current()),
            commands: Vec::new(),
            view_info: Default::default(),
            mouse: true,
            welcome_note: None,
            ascii: crate::mark::ascii_from_env(|k| std::env::var(k).ok()),
            failed: false,
            allow_all: None,
            intro: None,
            places: (None, Vec::new()),
            skills: Vec::new(),
            paths: None,
            files: None,
            tray: Default::default(),
            known: Default::default(),
            menu: Default::default(),
            clipboard: None,
            paste_dir: std::env::temp_dir().join("low-paste"),
            settings: None,
            app_host: None,
            requests: Default::default(),
            models: Default::default(),
            models_asked: None,
            recent_models,
            agents: Default::default(),
            agent_page: None,
            agent_request: None,
            agent_closed: false,
            clock: None,
            rewinding: None,
        }
    }

    /// After an event of the session, while a `/rewind` waits: its preview's notes are
    /// kept when they come (what commands it also undoes, what it cannot put back, that
    /// ignored files and git's history stay), then said under "rewound" once the message
    /// left the transcript. The background commands it stopped the engine says itself.
    pub fn follow_rewind(&mut self) {
        let Some((to, notes)) = self.rewinding.as_mut() else {
            return;
        };
        if notes.is_none()
            && let Some((at, _)) = &self.state.rewind_preview
            && at == to
        {
            *notes = Some(self.state.rewind_notes.clone());
        }
        let to = *to;
        let gone = !self.state.cells.iter().any(|c| c.item == Some(to));
        if let Some((_, Some(notes))) = self.rewinding.take_if(|_| gone) {
            for line in notes
                .iter()
                .filter(|n| !low_view::app::review::stops_note(n))
            {
                self.state.note(Level::Info, line.clone());
            }
        }
    }

    /// Bring the transcript's wrapped lines up to date at the width last drawn, the steps
    /// first (once per change of the state).
    pub fn sync_cache(&mut self) {
        let now = self.now_ms();
        let st = &self.state;
        // A live sub-agent's rows say its time: they are found again each second.
        let live = st.agents.iter().any(|e| e.node.status.is_live());
        let second = if live { now / 1000 } else { 0 };
        let key = (st.generation, st.busy, st.pending.len(), second, self.ascii);
        if self.places.0 != Some(key) {
            let places = crate::render::places(
                &st.cells,
                &st.agents,
                &st.pending,
                st.busy,
                &st.todos,
                now,
                self.ascii,
            );
            self.places = (Some(key), places);
        }
        let show = self.state.show_thinking;
        let st = &self.state;
        self.cache.sync(
            &st.cells,
            &self.places.1,
            self.transcript_width,
            &self.pal,
            show,
            &|c| st.outside_mark(c),
        );
    }

    /// The time now, Unix ms: the clock set for a test or a recording, else the system's.
    pub fn now_ms(&self) -> u64 {
        self.clock.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64)
        })
    }

    /// Quit (Ctrl+C or Ctrl+D on an empty box, `/quit`), asking first while background
    /// commands run: closing stops them.
    pub fn quit(&mut self) {
        match self.state.running_processes() {
            0 => self.exit = Some(TuiExit::Quit),
            n => self.modal = Some(Modal::Quit(n)),
        }
    }

    /// Open the Agents screen (Ctrl+G, `/agents`).
    pub fn open_agents(&mut self) {
        self.modal = Some(Modal::Agents);
    }

    /// A key on the Agents screen, or on the sub-agent's page over it.
    fn agents_key(&mut self, key: &KeyEvent, h: &dyn OpSender) {
        use crate::agents::Act;
        let now = self.now_ms();
        let act = match self.agent_page.is_some() {
            true => self.page_key(key, now),
            false => self.agents.key(key, &self.state, now),
        };
        match act {
            Act::Stay => {}
            Act::Close => self.close_agents(),
            Act::Stop { call, .. } => h.send(Op::StopAgent { call }),
            Act::Chat(call) => {
                self.close_agents();
                self.show_call(&call);
            }
            Act::Copy(path) => self
                .requests
                .push_back(crate::settings::Request::Copy(path)),
            Act::Transcript(call) => self.open_page(call),
            Act::Back => self.close_page(),
            Act::CtrlC => {
                if self.state.busy {
                    h.send(Op::Interrupt);
                } else {
                    self.close_agents();
                    self.quit();
                }
            }
        }
        // Stop / Stop all on a background command.
        for op in self.agents.take_ops() {
            h.send(op);
        }
        self.read_opened();
    }

    /// Close the Agents screen, and the page over it.
    fn close_agents(&mut self) {
        self.close_page();
        self.modal = None;
    }

    /// Show the conversation of the sub-agent of `call` as a page over the Agents screen:
    /// its head at once, its transcript once the embedder answers
    /// ([`App::agent_opened`]). A page open before is closed first.
    pub fn open_page(&mut self, call: String) {
        self.close_page();
        let live = self
            .state
            .agents
            .get(&call)
            .is_some_and(|e| e.node.status.is_live());
        self.agent_page = Some(Box::new(crate::agents::Page::new(call.clone(), live)));
        self.agent_request = Some(call);
    }

    /// Back from the page to the tree; the embedder stops following its sub-agent.
    pub fn close_page(&mut self) {
        if let Some(page) = self.agent_page.take() {
            if self.agent_request.as_deref() == Some(page.call.as_str()) {
                self.agent_request = None;
            }
            self.agent_closed = true;
        }
    }

    /// What the embedder found for the sub-agent of `call`: the page shows it, at its end.
    pub fn agent_opened(&mut self, call: &str, source: crate::AgentSource) {
        use crate::AgentSource as S;
        use crate::agents::Shown;
        let show = self.state.show_thinking;
        let node = self.state.agents.get(call).map(|e| &e.node);
        let asked = node.map(|n| (n.status, n.log.clone()));
        let Some(page) = self.agent_page.as_mut().filter(|p| p.call == call) else {
            return;
        };
        let shown = match source {
            S::Live(snap) | S::Saved(snap) => {
                Shown::Transcript(Box::new(AppState::new(&snap, show)))
            }
            S::NotStarted => Shown::NotStarted,
            S::Missing => Shown::Missing,
        };
        page.show(shown, asked);
    }

    /// An event of the live sub-agent of `call`: the page's state takes it.
    pub fn agent_event(&mut self, call: &str, ev: &low_types::Event) {
        if let Some(page) = self.agent_page.as_mut().filter(|p| p.call == call)
            && let crate::agents::Shown::Transcript(st) = &mut page.shown
        {
            st.apply(ev);
        }
    }

    /// After an event of the session: a `/rewind`'s notes are said once it went back
    /// ([`Self::follow_rewind`]), and the page follows its sub-agent's node. Its end is
    /// said once; a queued one asks again once it started; one a rewind took away closes
    /// the page.
    pub fn page_follows_node(&mut self) {
        use crate::agents::Shown;
        self.follow_rewind();
        let Some(page) = self.agent_page.as_mut() else {
            return;
        };
        let Some(node) = self.state.agents.get(&page.call).map(|e| &e.node) else {
            self.close_page();
            return;
        };
        let live = node.status.is_live();
        if page.was_live
            && !live
            && let Some(words) = low_view::agents::sheet_ended(node.status)
        {
            self.agents.said = Some(words.to_string());
        }
        page.was_live = live;
        let now = (node.status, node.log.clone());
        if matches!(page.shown, Shown::NotStarted)
            && node.status != low_types::AgentStatus::Queued
            && page.asked.as_ref().is_some_and(|a| *a != now)
        {
            page.shown = Shown::Opening;
            page.asked = None;
            self.agent_request = Some(page.call.clone());
        }
    }

    /// A key on the sub-agent's page (ui-spec.md 6.18's terminal page): ↑ ↓ `k` `j`, PgUp,
    /// PgDn, Home and End move its window; `[` `]` show the turn's other sub-agents; `s`,
    /// `c` and `l` act as on the tree; Ctrl+T shows reasoning; Esc, `q` and ← go back to
    /// the tree.
    fn page_key(&mut self, key: &KeyEvent, now: u64) -> crate::agents::Act {
        use crate::agents::{Act, COPIED_LOG, Shown};
        self.agents.said = None;
        let Some(call) = self.agent_page.as_ref().map(|p| p.call.clone()) else {
            return Act::Stay;
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            return Act::CtrlC;
        }
        // The keymap's own: reasoning shown or hidden, the latest.
        let actions = chord_of(key)
            .map(|c| self.keymap.actions(c))
            .unwrap_or_default();
        if actions.contains(&Action::ToggleReasoning) {
            self.state.toggle_thinking();
            self.prefs.show_thinking = self.state.show_thinking;
            self.save_prefs();
            let show = self.state.show_thinking;
            if let Some(page) = self.agent_page.as_mut()
                && let Shown::Transcript(st) = &mut page.shown
                && st.show_thinking != show
            {
                st.toggle_thinking();
            }
            return Act::Stay;
        }
        if actions.contains(&Action::JumpToLatest) {
            if let Some(page) = self.agent_page.as_mut() {
                page.view = View::FOLLOW;
            }
            return Act::Stay;
        }
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
        {
            return Act::Stay;
        }
        let node = self.state.agents.get(&call).map(|e| e.node.clone());
        let (pal, ascii) = (&self.pal, self.ascii);
        let Some(page) = self.agent_page.as_mut() else {
            return Act::Stay;
        };
        let rows = (page.height as i64 - 2).max(1);
        let by = match key.code {
            KeyCode::Up | KeyCode::Char('k') => Some(-1),
            KeyCode::Down | KeyCode::Char('j') => Some(1),
            KeyCode::PageUp => Some(-rows),
            KeyCode::PageDown => Some(rows),
            _ => None,
        };
        if let Some(by) = by {
            page.scroll_by(by, pal, now, ascii);
            return Act::Stay;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Left => Act::Back,
            KeyCode::Home => {
                page.view = View {
                    follow: false,
                    top: (0, 0),
                };
                Act::Stay
            }
            KeyCode::End => {
                page.view = View::FOLLOW;
                Act::Stay
            }
            KeyCode::Char('[') => self.step_page(&call, -1),
            KeyCode::Char(']') => self.step_page(&call, 1),
            KeyCode::Char('s') => match node {
                Some(n) if n.status.is_live() => {
                    self.agents.said = Some(low_view::words::fill(
                        low_view::words::AGENT_STOPPED_SAID,
                        &[("task", &n.title)],
                    ));
                    Act::Stop {
                        call,
                        task: n.title,
                    }
                }
                _ => Act::Stay,
            },
            KeyCode::Char('c') => Act::Chat(call),
            KeyCode::Char('l') => match page.log(node.as_ref()) {
                Some(log) => {
                    self.agents.said = Some(COPIED_LOG.into());
                    Act::Copy(log)
                }
                None => Act::Stay,
            },
            _ => Act::Stay,
        }
    }

    /// `[` and `]` on the page: the turn's sub-agent before or after this one, its row
    /// selected on the tree.
    fn step_page(&mut self, call: &str, by: isize) -> crate::agents::Act {
        let (at, calls) = crate::agents::turn_calls(&self.state, call);
        if let Some(to) = at.and_then(|i| i.checked_add_signed(by))
            && let Some(next) = calls.get(to)
        {
            self.agents.selected = Some(format!("agent/{next}"));
            return crate::agents::Act::Transcript(next.clone());
        }
        crate::agents::Act::Stay
    }

    /// A finished sub-agent opened on the Agents screen whose steps are not in memory:
    /// they are read from its log (its notice says so when the log is gone).
    fn read_opened(&mut self) {
        use low_view::agents::Trace;
        let wanted: Vec<(String, Option<String>)> = self
            .state
            .agents
            .iter()
            .filter(|e| {
                !e.node.status.is_live()
                    && e.trace == Trace::NotAsked
                    && e.steps.is_empty()
                    && self
                        .agents
                        .open
                        .get(&format!("agent/{}", e.node.call))
                        .unwrap_or(false)
            })
            .map(|e| (e.node.call.clone(), e.node.log.clone()))
            .collect();
        for (call, log) in wanted {
            let trace =
                log.and_then(|l| low_core::subagent::read_trace(std::path::Path::new(&l)).ok());
            self.state.agents.loaded(&call, trace);
            self.state.generation += 1;
        }
    }

    /// Put the transcript at the row of the sub-agent of `call`: its step's line.
    pub fn show_call(&mut self, call: &str) {
        self.sync_cache();
        let cells = &self.state.cells;
        let cell = self
            .state
            .agents
            .get(call)
            .and_then(|e| e.cell)
            .filter(|&i| {
                cells
                    .get(i)
                    .is_some_and(|c| c.call.as_deref() == Some(call))
            })
            .or_else(|| cells.iter().rposition(|c| c.call.as_deref() == Some(call)));
        let Some(i) = cell else { return };
        let places = &self.places.1;
        let head = (0..=i)
            .rev()
            .find(|&j| places.get(j).is_some_and(|p| p.head.is_some()))
            .unwrap_or(i);
        self.view = View {
            follow: false,
            top: (head, 0),
        };
    }

    /// The window's first line, from the view and the cache as synced ([`window_top`]).
    pub fn window_top(&mut self) -> usize {
        window_top(&mut self.view, &self.cache, self.transcript_height as usize)
    }

    /// Scroll the transcript by `delta` lines (negative: toward older lines). Reaching the
    /// end follows it again.
    pub fn scroll_by(&mut self, delta: i64) {
        if self.state.cells.is_empty() || self.transcript_width == 0 {
            return;
        }
        self.sync_cache();
        let h = self.transcript_height as usize;
        scroll(&mut self.view, &self.cache, h, delta);
    }

    /// Show the end and move with it again.
    pub fn follow(&mut self) {
        self.view = View::FOLLOW;
    }

    /// A page: the window less two lines of overlap.
    fn page(&self) -> i64 {
        (self.transcript_height as i64 - 2).max(1)
    }

    /// `/mode allow-all`: confirmed in this project before, the mode at once; otherwise
    /// the confirmation first.
    fn choose_allow_all(&mut self, h: &dyn OpSender) {
        if self.state.mode == PermissionMode::AllowAll {
            return;
        }
        let info = match &self.allow_all {
            Some(hook) => match hook.info() {
                Ok(info) => Some(info),
                Err(e) => {
                    self.state
                        .note(Level::Warn, format!("Allow everything: {e}"));
                    return;
                }
            },
            None => None,
        };
        if info.as_ref().is_some_and(|i| i.acked) {
            h.send(Op::SetMode {
                mode: PermissionMode::AllowAll,
            });
        } else {
            self.modal = Some(Modal::AllowAll(info));
        }
    }

    /// `y` in the confirmation: keep it for this project, then the mode. Without a hook
    /// the engine decides (and says so when the project is not confirmed).
    fn confirm_allow_all(&mut self, h: &dyn OpSender) {
        if let Some(hook) = &self.allow_all
            && let Err(e) = hook.confirm()
        {
            self.state
                .note(Level::Warn, format!("Allow everything: {e}"));
            return;
        }
        h.send(Op::SetMode {
            mode: PermissionMode::AllowAll,
        });
    }

    /// Run an action of the keymap the interface knows. `false` when it does nothing now,
    /// so the key goes on to its built-in meaning (End moves in a message being typed).
    fn run(&mut self, action: Action, h: &dyn OpSender) -> bool {
        match action {
            Action::StopTurn => {
                if self.state.busy {
                    h.send(Op::Interrupt);
                } else {
                    self.composer.clear();
                }
            }
            Action::CycleMode => {
                // The session says whether it offers auto mode; the options are the fallback.
                let auto = self.state.auto_allowed.unwrap_or(self.auto_allowed);
                let next = self.state.mode.next(auto);
                h.send(Op::SetMode { mode: next });
            }
            Action::ToggleReasoning => {
                self.state.toggle_thinking();
                self.prefs.show_thinking = self.state.show_thinking;
                self.save_prefs();
            }
            Action::ToggleLastTool => self.state.toggle_last_tool(),
            Action::JumpToLatest if self.composer.is_empty() => self.follow(),
            Action::Shortcuts => self.modal = Some(Modal::Help),
            Action::ShowAgents => self.open_agents(),
            Action::Settings => self.open_settings(crate::settings::Target::Last),
            Action::Models => self.open_settings(crate::settings::Target::Page(
                low_view::app::terminal::Page::Models(low_view::app::ModelsView::Library),
            )),
            Action::Usage => self.open_settings(crate::settings::Target::Page(
                low_view::app::terminal::Page::Usage,
            )),
            _ => return false,
        }
        true
    }

    /// Every command the menu offers: the built-in ones, then the user's.
    pub fn menu_items(&self) -> Vec<crate::menu::Item> {
        let builtin =
            slash::COMMANDS
                .iter()
                .filter(|c| c.0.starts_with('/'))
                .map(|(name, args, about)| crate::menu::Item {
                    name: name.to_string(),
                    args: args.to_string(),
                    about: about.to_string(),
                });
        // Built-in names are not among the user's (`TuiSession::set_commands`).
        let own = self
            .commands
            .iter()
            .filter(|c| c.name.starts_with('/'))
            .map(|c| crate::menu::Item {
                name: c.name.clone(),
                args: c.argument_hint.clone().unwrap_or_default(),
                about: c
                    .description
                    .clone()
                    .unwrap_or_else(|| "your command".to_string()),
            });
        builtin.chain(own).collect()
    }

    fn user_names(&self) -> Vec<&str> {
        self.commands.iter().map(|c| c.name.as_str()).collect()
    }

    /// What is known of the command the message starts with (`None`: it starts with none).
    pub fn validity(&self) -> Option<slash::Validity> {
        slash::validity(&self.composer.text(), &self.user_names())
    }

    /// The command menu as it is open now: `/` at the start of the message, the cursor in
    /// its first word, nothing else asking for the keys.
    pub fn menu_open(&mut self) -> Option<crate::menu::Open> {
        if self.modal.is_some() || !self.state.pending.is_empty() || self.intro.is_some() {
            return None;
        }
        let word = self.composer.first_word().to_string();
        let (row, col) = self.composer.cursor();
        let cursor = (row == 0 && col <= word.chars().count()).then_some(col);
        let known = slash::is_known(&word, &self.user_names());
        let items = self.menu_items();
        self.menu.open(&word, cursor, &items, known)
    }

    /// Put the menu's item `k` in place of the command typed.
    pub fn menu_choose(&mut self, k: usize) {
        let Some(open) = self.menu_open() else {
            return;
        };
        if let Some(item) = open.items.get(k) {
            self.composer.replace_first_word(&item.name);
            self.menu.all_for = None;
            self.menu.dismissed = None;
        }
    }

    /// The menu's keys while it is open: ↑ ↓ move, Tab or Enter put the command in (Enter
    /// runs one typed in full), Esc closes it. Tab with nothing
    /// matching lists every command. Returns whether the key was the menu's.
    fn menu_key(&mut self, key: &KeyEvent, h: &dyn OpSender) -> bool {
        if !key.modifiers.is_empty() {
            return false;
        }
        let Some(open) = self.menu_open() else {
            return false;
        };
        let n = open.items.len();
        match key.code {
            KeyCode::Esc => {
                self.menu.dismissed = Some(open.word);
                self.menu.all_for = None;
            }
            KeyCode::Up => self.menu.step(-1, n),
            KeyCode::Down => self.menu.step(1, n),
            KeyCode::Tab if n == 0 => {
                self.menu.all_for = Some(open.word);
                self.menu.selected = 0;
            }
            KeyCode::Tab => self.menu_choose(open.selected),
            KeyCode::Enter if n == 0 => return false,
            KeyCode::Enter => {
                let item = &open.items[open.selected];
                let alone = self.composer.text().trim() == open.word;
                // A command that needs its argument lists its choices instead.
                let needs = slash::arg_need(&item.name) == slash::ArgNeed::Required;
                if alone && slash::runs_on_enter(&open.word, &item.name) && !needs {
                    self.submit(h);
                } else {
                    self.menu_choose(open.selected);
                }
            }
            _ => return false,
        }
        true
    }

    /// What the menu shows now: the commands while the command's name is typed, its
    /// choices once it is in and takes an argument.
    pub fn drawer(&mut self) -> Option<Drawer> {
        if let Some(open) = self.menu_open() {
            self.menu.args_closed();
            return Some(Drawer::Commands(open));
        }
        self.args_open().map(Drawer::Args)
    }

    /// The menu's second stage as it is open now: a command that takes an argument, a space
    /// after it, the cursor at the end of a one-line message, nothing else asking for the
    /// keys.
    pub fn args_open(&mut self) -> Option<crate::menu::Args> {
        if self.modal.is_some() || !self.state.pending.is_empty() || self.intro.is_some() {
            return None;
        }
        let text = self.composer.text();
        let word = self.composer.first_word().to_string();
        let (row, col) = self.composer.cursor();
        let past = row == 0
            && !text.contains('\n')
            && col == text.chars().count()
            && col > word.chars().count();
        if !past || !word.starts_with('/') || word.starts_with("//") {
            self.menu.arg_dismissed = None;
            self.menu.args_closed();
            return None;
        }
        if !slash::is_known(&word, &self.user_names()) {
            return None;
        }
        let command = slash::args::canonical(&word);
        let start = if command == "/attach" {
            last_word_start(&text).max(word.len() + 1)
        } else {
            let rest = &text[word.len()..];
            word.len() + (rest.len() - rest.trim_start().len())
        };
        let typed = text[start..].to_string();
        if command == "/model" {
            self.ask_models();
        }
        let menu = self.arg_menu(&word, &typed)?;
        self.menu.args(&word, menu, start, &typed)
    }

    /// The choices of the command `word` with `typed` after it, from what the session and
    /// this view know (`low_view::slash::arg_menu`).
    fn arg_menu(&self, word: &str, typed: &str) -> Option<slash::ArgMenu> {
        use slash::args::canonical;
        let command = canonical(word);
        let cwd = PathBuf::from(&self.state.session.cwd);
        let paths = (command == "/attach" && self.files.is_some())
            .then(|| crate::files::path_choices(typed, &cwd));
        let themes = if command == "/theme" {
            low_view::theme::available(&self.themes_dir)
        } else {
            Vec::new()
        };
        let tray: Vec<(String, String)> = self
            .tray
            .files
            .iter()
            .map(|f| (f.name.clone(), crate::files::row_facts(f)))
            .collect();
        let turns: Vec<String> = self
            .state
            .cells
            .iter()
            .rev()
            .filter(|c| c.kind == low_view::state::CellKind::User && c.item.is_some())
            .map(|c| c.text.clone())
            .collect();
        let user: Vec<(String, String, String)> = self
            .commands
            .iter()
            .map(|c| {
                (
                    c.name.clone(),
                    c.argument_hint.clone().unwrap_or_default(),
                    c.description.clone().unwrap_or_default(),
                )
            })
            .collect();
        let waiting = self.models_asked.is_some_and(|t| t.elapsed() < PLAN_WAIT);
        let plans: Vec<slash::PlanList> = self
            .plans
            .iter()
            .filter(|p| !self.models.rows.iter().any(|r| r.provider == p.provider))
            .map(|p| slash::PlanList {
                heading: match &p.account {
                    Some(a) => format!("ChatGPT plan · {a}"),
                    None => "ChatGPT plan".into(),
                },
                loading: waiting,
            })
            .collect();
        let facts = slash::ArgFacts {
            model: &self.state.model,
            models: self.app_host.is_some().then_some(&self.models),
            recents: &self.recent_models,
            plans: &plans,
            mode: self.state.mode,
            auto_allowed: self.state.auto_allowed.unwrap_or(self.auto_allowed),
            reasoning: self.state.reasoning,
            reasoning_control: self.state.reasoning_control.as_ref(),
            themes: &themes,
            theme: &self.pal.theme.name,
            mouse: Some(self.mouse),
            tray: &tray,
            paths: paths.as_deref(),
            pins: &self.state.pins,
            turns: &turns,
            user: &user,
        };
        slash::arg_menu(word, typed, &facts)
    }

    /// Ask the host for the models to choose, once (and the overview, for the local
    /// models' sizes). What it answers later comes through [`App::on_models`].
    fn ask_models(&mut self) {
        use low_view::app::Effect;
        if self.models_asked.is_some() {
            return;
        }
        let Some(host) = self.app_host.clone() else {
            return;
        };
        self.models_asked = Some(std::time::Instant::now());
        for effect in [Effect::LoadModelRows, Effect::LoadModels] {
            if let Some(o) = host.run(effect) {
                self.on_models(&low_view::app::AppAction::Done(o));
            }
        }
    }

    /// What the host says of the models, for the menu's `/model`: the rows, the overview,
    /// a local server's state; a change reads the rows again once the menu has read them.
    /// Returns whether there is something new to draw.
    pub fn on_models(&mut self, action: &low_view::app::AppAction) -> bool {
        use low_view::app::{AppAction, Effect, Outcome};
        match action {
            AppAction::Done(Outcome::ModelRows(rows)) => {
                self.models.rows = rows.clone();
                self.models.rows_read = true;
                true
            }
            AppAction::Done(Outcome::Models {
                overview: Ok(o), ..
            }) => {
                self.models.overview = Some((**o).clone());
                true
            }
            AppAction::Host(low_types::AppEvent::ModelsChanged) if self.models_asked.is_some() => {
                match self
                    .app_host
                    .clone()
                    .and_then(|h| h.run(Effect::LoadModelRows))
                {
                    Some(o) => self.on_models(&AppAction::Done(o)),
                    None => false,
                }
            }
            AppAction::Host(low_types::AppEvent::Server { model, state }) => {
                let id = format!("local/{model}");
                let mut changed = false;
                for r in self.models.rows.iter_mut().filter(|r| r.id == id) {
                    r.state = Some(state.clone());
                    changed = true;
                }
                changed
            }
            _ => false,
        }
    }

    /// The second stage's keys: ↑ ↓ move, Enter runs the command with the choice, Tab puts
    /// it in, Esc closes it. Returns whether the key was the menu's.
    fn args_key(&mut self, key: &KeyEvent, h: &dyn OpSender) -> bool {
        if !key.modifiers.is_empty() {
            return false;
        }
        let Some(a) = self.args_open() else {
            return false;
        };
        let n = a.menu.choices().len();
        match key.code {
            KeyCode::Esc => {
                self.menu.arg_dismissed = Some(a.word);
                self.menu.args_closed();
            }
            KeyCode::Up | KeyCode::Down if n == 0 => return false,
            KeyCode::Up => self.menu.arg_step(-1, n),
            KeyCode::Down => self.menu.arg_step(1, n),
            KeyCode::Tab if n == 0 => return false,
            KeyCode::Tab => self.arg_insert(&a, a.selected),
            KeyCode::Enter => return self.arg_enter(&a, h),
            _ => return false,
        }
        true
    }

    /// Enter in the second stage: the command with the selected choice. Nothing listed
    /// (a usage hint, nothing matching), or nothing typed and nothing moved for a command
    /// that runs alone, runs the line as typed: `false`, and the key goes on.
    fn arg_enter(&mut self, a: &crate::menu::Args, h: &dyn OpSender) -> bool {
        let choices = a.menu.choices();
        let Some(c) = choices.get(a.selected) else {
            return false;
        };
        let required = slash::arg_need(&a.word) == slash::ArgNeed::Required;
        if a.typed.trim().is_empty() && !a.touched && !required {
            return false;
        }
        // A folder typed in full is attached as typed (and says it cannot be).
        if c.more && a.typed == c.value.trim_end_matches('/') {
            return false;
        }
        self.arg_pick(a, a.selected, h);
        true
    }

    /// Choice `k` of the second stage, chosen (Enter, a click): one that takes more typing
    /// is put in; the value in effect says so; any other runs the command with it.
    pub fn arg_pick(&mut self, a: &crate::menu::Args, k: usize, h: &dyn OpSender) {
        let choices = a.menu.choices();
        let Some(c) = choices.get(k) else {
            return;
        };
        if c.more {
            self.arg_insert(a, k);
            return;
        }
        if c.current {
            let words = slash::args::already(&a.menu.command, &c.label);
            self.composer.clear();
            self.state.note(Level::Info, words);
            return;
        }
        let text = self.composer.text();
        let line = format!("{}{}", &text[..a.start], c.value);
        self.composer.set_text(&line);
        self.submit(h);
    }

    /// Put choice `k` in place of what is typed of the argument. A folder or a flag that
    /// takes a value is typed on; another choice is followed by a space, and the menu
    /// closes unless the command takes more of them (`/attach`'s paths).
    fn arg_insert(&mut self, a: &crate::menu::Args, k: usize) {
        let choices = a.menu.choices();
        let Some(c) = choices.get(k) else {
            return;
        };
        let text = self.composer.text();
        let end = if c.more { "" } else { " " };
        self.composer
            .set_text(&format!("{}{}{end}", &text[..a.start], c.value));
        if !c.more && a.menu.command != "/attach" {
            self.menu.arg_dismissed = Some(a.word.clone());
        }
    }

    /// A model the session moved to: first among the recent ones.
    fn used_model(&mut self, model: String) {
        self.recent_models.retain(|m| *m != model);
        self.recent_models.insert(0, model);
        self.recent_models.truncate(8);
    }

    fn save_prefs(&self) {
        self.prefs.save(&self.prefs_file);
    }

    pub fn on_paste(&mut self, text: &str) {
        if self
            .state
            .pending
            .front()
            .is_some_and(|p| matches!(p, Pending::Approval(_)))
        {
            return;
        }
        // An empty paste (a terminal's for an image) reads the clipboard itself.
        if text.trim().is_empty() {
            self.paste_clipboard(true);
            return;
        }
        // A file copied in the Finder pastes as its name or path: the file it names. Only
        // a paste that could be file names asks the clipboard.
        if crate::clipboard::may_name_files(text)
            && let Some(board) = self.clipboard.as_mut()
        {
            let copied = board.files();
            if let Some(files) = crate::clipboard::named_files(text, &copied) {
                self.paste_files(files);
                return;
            }
        }
        // A file dragged onto the terminal: its path, as `@path` or into the tray.
        if let Some(host) = self.files.clone() {
            let cwd = PathBuf::from(&self.state.session.cwd);
            if let Some(p) = crate::files::pasted(text, &cwd, host.as_ref()) {
                self.composer.insert_str(&p.text);
                for path in p.attach {
                    self.attach_path(path, crate::files::SendOpts::default());
                }
                return;
            }
        }
        self.composer.insert_str(text);
    }

    /// Ctrl+V, or a paste that came empty: what the system clipboard holds. Copied files
    /// attach as a drop does, an image and no text is a "Pasted image", text is typed.
    pub fn paste_clipboard(&mut self, empty_paste: bool) {
        if self
            .state
            .pending
            .front()
            .is_some_and(|p| matches!(p, Pending::Approval(_)))
        {
            return;
        }
        let Some(board) = self.clipboard.as_mut() else {
            if !empty_paste {
                self.state.note(
                    Level::Info,
                    "this view cannot read the clipboard; paste with your terminal's keys",
                );
            }
            return;
        };
        match crate::clipboard::read(board.as_mut()) {
            crate::clipboard::Clip::Files(paths) => self.paste_files(paths),
            crate::clipboard::Clip::Text(text) => self.composer.insert_str(&text),
            crate::clipboard::Clip::Image(png) => self.paste_image(png),
            crate::clipboard::Clip::Nothing => self.state.note(
                Level::Info,
                "the clipboard holds no text, image or file to paste",
            ),
        }
    }

    /// Copied files: as a paste of their paths, so images, PDFs and Office files attach
    /// (`@path` inside the project) and other files are named as typed.
    fn paste_files(&mut self, paths: Vec<PathBuf>) {
        let text = crate::files::paths_text(&paths);
        if let Some(host) = self.files.clone() {
            let cwd = PathBuf::from(&self.state.session.cwd);
            if let Some(p) = crate::files::pasted(&text, &cwd, host.as_ref()) {
                self.composer.insert_str(&p.text);
                for path in p.attach {
                    self.attach_path(path, crate::files::SendOpts::default());
                }
                return;
            }
        }
        self.composer.insert_str(&format!("{text} "));
    }

    /// A pasted image: "Pasted image" in the tray at once, staged once written.
    fn paste_image(&mut self, png: Vec<u8>) {
        let Some(host) = self.files.clone() else {
            self.state.note(
                Level::Info,
                "this view cannot attach files; use the app's composer, or `low` in a terminal",
            );
            return;
        };
        if self.tray.files.len() >= low_types::FILES_PER_MESSAGE {
            self.state.note(Level::Warn, low_view::attach::too_many(1));
            return;
        }
        let dir = self.paste_dir.clone();
        self.tray.add_pasted(&host, &dir, png);
    }

    pub fn on_key(&mut self, key: KeyEvent, h: &dyn OpSender) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

        if let Some(Modal::Quit(_)) = &self.modal {
            // `y` or Enter: Close and stop; anything else cancels.
            self.modal = None;
            if matches!(
                key.code,
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter
            ) && !ctrl
            {
                self.exit = Some(TuiExit::Quit);
            }
            return;
        }
        if let Some(Modal::AllowAll(_)) = &self.modal {
            // `y` confirms; anything else, Enter too, cancels (Cancel is the default).
            self.modal = None;
            if matches!(key.code, KeyCode::Char('y') | KeyCode::Char('Y')) && !ctrl {
                self.confirm_allow_all(h);
            } else {
                self.state.note(Level::Info, "Allow everything: not chosen");
            }
            return;
        }
        // The Agents screen: the approval box over it takes its keys first (all but
        // Enter, which the tree keeps).
        if let Some(Modal::Agents) = &self.modal {
            let approval = matches!(self.state.current_pending(), Some(Pending::Approval(_)));
            if !(approval && key.code != KeyCode::Enter && self.approval_key(&key, h)) {
                self.agents_key(&key, h);
            }
            return;
        }
        if self.modal.is_some() {
            self.modal = None;
            return;
        }

        // Ctrl+G: the Agents screen, a request waiting or not, unless `[keys]` gave the
        // chord to another action.
        let taken = chord_of(&key).is_some_and(|c| {
            self.keymap
                .actions(c)
                .into_iter()
                .any(|a| a != Action::ShowAgents && ACTIONS.contains(&a))
        });
        if ctrl && key.code == KeyCode::Char('g') && !taken {
            self.open_agents();
            return;
        }

        if matches!(self.state.current_pending(), Some(Pending::Approval(_))) {
            self.approval_key(&key, h);
            return;
        }

        // The command menu, while it is open, takes its keys first.
        if self.menu_key(&key, h) || self.args_key(&key, h) {
            return;
        }

        self.chat_key(key, h);
    }

    /// Approval prompts take the keyboard: `y` once, `a` this pattern, `t` the whole tool
    /// (when offered), `n` deny (plan 3.1.2); Tab or `]` shows the next request that waits
    /// and Shift+Tab or `[` the one before, without answering this one. Whether the key was
    /// the prompt's.
    fn approval_key(&mut self, key: &KeyEvent, h: &dyn OpSender) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if let Some(Pending::Approval(r)) = self.state.current_pending().cloned() {
            let is_plan = r.kind == low_types::ToolKind::Meta;
            let offers = Offers::of(&r);
            match key.code {
                KeyCode::Tab | KeyCode::Char(']') => {
                    self.state.step_pending(true);
                    return true;
                }
                KeyCode::BackTab | KeyCode::Char('[') => {
                    self.state.step_pending(false);
                    return true;
                }
                _ => {}
            }
            let answered = |s: &mut AppState| {
                s.pending
                    .retain(|p| !matches!(p, Pending::Approval(a) if a.id == r.id))
            };
            let decision = match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    Some(Decision::AllowOnce)
                }
                KeyCode::Char('a') | KeyCode::Char('A') if offers.rule => {
                    Some(Decision::AllowSession)
                }
                KeyCode::Char('t') | KeyCode::Char('T') if offers.tool => Some(Decision::AllowTool),
                KeyCode::Char('n') | KeyCode::Char('N') => Some(Decision::Deny { feedback: None }),
                KeyCode::Esc => {
                    h.send(Op::Interrupt);
                    answered(&mut self.state);
                    return true;
                }
                KeyCode::Char('c') if ctrl => {
                    h.send(Op::Interrupt);
                    answered(&mut self.state);
                    return true;
                }
                _ => None,
            };
            if let Some(d) = decision {
                let label = match (&d, is_plan) {
                    (Decision::AllowOnce, false) => "allowed once".to_string(),
                    (Decision::AllowSession, false) => "allowed for this session".to_string(),
                    (Decision::AllowTool, false) => format!("allowed {}", tool_scope(&r)),
                    (Decision::Deny { .. }, false) => "denied".to_string(),
                    (Decision::Deny { .. }, true) => "keep planning".to_string(),
                    (_, true) => "plan approved".to_string(),
                    _ => String::new(),
                };
                let from = r
                    .agent
                    .as_deref()
                    .map(|a| format!(" (sub-agent: {a})"))
                    .unwrap_or_default();
                self.state
                    .note(Level::Info, format!("{}{from} · {label}", r.title));
                h.send(Op::Approval {
                    request: r.id,
                    decision: d,
                });
                answered(&mut self.state);
                return true;
            }
            return false;
        }
        false
    }

    /// A key in the chat, with nothing over it.
    fn chat_key(&mut self, key: KeyEvent, h: &dyn OpSender) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        // The keymap first: its chords for the actions the interface knows.
        if let Some(chord) = chord_of(&key)
            && let Some(action) = self
                .keymap
                .actions(chord)
                .into_iter()
                .find(|a| ACTIONS.contains(a))
            && self.run(action, h)
        {
            return;
        }

        match key.code {
            KeyCode::Enter if alt => self.composer.newline(),
            KeyCode::Char('j') if ctrl => self.composer.newline(),
            KeyCode::Enter => self.submit(h),
            KeyCode::Char('c') if ctrl => {
                if self.state.busy {
                    h.send(Op::Interrupt);
                } else if !self.composer.is_empty() {
                    self.composer.clear();
                } else {
                    self.quit();
                }
            }
            KeyCode::Char('d') if ctrl => {
                if self.composer.is_empty() {
                    self.quit();
                } else {
                    self.composer.delete();
                }
            }
            KeyCode::Char('l') if ctrl => self.cache.clear(),
            KeyCode::Char('v') if ctrl => self.paste_clipboard(false),
            KeyCode::Char('a') if ctrl => self.composer.home(),
            KeyCode::Char('e') if ctrl => self.composer.end(),
            KeyCode::Char('w') if ctrl => self.composer.delete_word(),
            KeyCode::Char('u') if ctrl => self.composer.delete_to_start(),
            KeyCode::Backspace if alt => self.composer.delete_word(),
            KeyCode::F(1) => self.modal = Some(Modal::Help),
            KeyCode::Char('?') if self.composer.is_empty() => self.modal = Some(Modal::Help),
            KeyCode::Char(c) if !ctrl => {
                // Numbers pick an option when a question is open and nothing is typed.
                if let Some(Pending::Ask(q)) = self.state.pending.front().cloned()
                    && self.composer.is_empty()
                    && let Some(d) = c.to_digit(10)
                    && d >= 1
                    && (d as usize) <= q.options.len()
                {
                    let answer = q.options[d as usize - 1].clone();
                    h.send(Op::AskAnswer {
                        request: q.id,
                        answer,
                    });
                    self.state.pending.pop_front();
                    return;
                }
                self.composer.insert_char(c);
            }
            KeyCode::Backspace => self.composer.backspace(),
            KeyCode::Delete => self.composer.delete(),
            KeyCode::Left if ctrl || alt => self.composer.word_left(),
            KeyCode::Right if ctrl || alt => self.composer.word_right(),
            KeyCode::Left => self.composer.left(),
            KeyCode::Right => self.composer.right(),
            KeyCode::Home => self.composer.home(),
            KeyCode::End => self.composer.end(),
            KeyCode::Up if ctrl => self.scroll_by(-3),
            KeyCode::Down if ctrl => self.scroll_by(3),
            // In an empty box the arrows scroll while a turn runs or the view is held, so
            // a terminal that turns the wheel into arrows scrolls too; otherwise they walk
            // the history, which keeps a typed draft (plan 4.1).
            KeyCode::Up | KeyCode::Down => {
                let up = key.code == KeyCode::Up;
                if self.composer.is_empty()
                    && !self.composer.walking()
                    && (self.state.busy || !self.view.follow)
                {
                    self.scroll_by(if up { -1 } else { 1 });
                } else if up {
                    self.composer.up();
                } else {
                    self.composer.down();
                }
            }
            KeyCode::PageUp => self.scroll_by(-self.page()),
            KeyCode::PageDown => self.scroll_by(self.page()),
            KeyCode::Tab => {
                // Complete a handle (`#6.3`), a path (`/attach`, `@`) or a slash command.
                let t = self.composer.text();
                if self.complete_path(&t) {
                    return;
                }
                match crate::refs::complete(&t, &self.state.cells) {
                    crate::refs::Completion::One(text) => {
                        self.composer.set_text(&text);
                        return;
                    }
                    crate::refs::Completion::Many(list) => {
                        self.state.note(Level::Info, list);
                        return;
                    }
                    crate::refs::Completion::Nothing => {
                        self.state
                            .note(Level::Info, "no turn or tool result has that handle");
                        return;
                    }
                    crate::refs::Completion::None => {}
                }
                // A command: Tab opens the menu again after Esc, and lists every command
                // for a name no command has.
                match self.validity() {
                    Some(slash::Validity::Unknown) => {
                        self.menu.all_for = Some(self.composer.first_word().to_string());
                        self.menu.dismissed = None;
                        self.menu.selected = 0;
                    }
                    Some(slash::Validity::Partial) => self.menu.dismissed = None,
                    // A command's choices open again after Esc.
                    Some(slash::Validity::Known) => self.menu.arg_dismissed = None,
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn submit(&mut self, h: &dyn OpSender) {
        if self.composer.is_empty() {
            // Files alone are a message too.
            if !self.tray.is_empty()
                && !self
                    .state
                    .pending
                    .front()
                    .is_some_and(|p| matches!(p, Pending::Ask(_)))
            {
                self.follow();
                self.send_message(String::new(), "", h);
                return;
            }
            self.send_queued_now(h);
            return;
        }
        // A command no one has stays in the box, and says so: it is not sent as text.
        let asking = matches!(self.state.pending.front(), Some(Pending::Ask(_)));
        if !asking
            && let Some(v) = self.validity()
            && v != slash::Validity::Known
        {
            let text = self.composer.text();
            let name = slash::command_name(&text).unwrap_or_default();
            self.state.note(Level::Warn, slash::unknown_note(name));
            return;
        }
        let text = self.composer.take();
        self.follow();
        if let Some(Pending::Ask(q)) = self.state.pending.front().cloned() {
            h.send(Op::AskAnswer {
                request: q.id,
                answer: text,
            });
            self.state.pending.pop_front();
            return;
        }
        // A user command sends its text; a built-in of the same name wins.
        if !slash::is_builtin(&text)
            && let Some(expanded) = commands::expand(&self.commands, &text)
        {
            self.send_message(expanded, &text, h);
            return;
        }
        if let Some(on) = mouse_command(&text) {
            self.mouse = on.unwrap_or(!self.mouse);
            let words = if self.mouse {
                "mouse on: the wheel scrolls the chat; hold Shift (Option in iTerm2) to select text"
            } else {
                "mouse off: the terminal selects text; PgUp and PgDn scroll the chat"
            };
            self.state.note(Level::Info, words);
            return;
        }
        match slash::parse(&text) {
            Some(UiCommand::Op(Op::SetMode {
                mode: PermissionMode::AllowAll,
            })) => self.choose_allow_all(h),
            Some(UiCommand::Op(op)) => {
                if let Op::SetModel { model } = &op {
                    self.used_model(model.to_string());
                }
                h.send(op)
            }
            // With the settings area, `/usage` opens Usage on that range (plan 2.2); the
            // apps' terminal view keeps the text report from the engine.
            Some(UiCommand::Usage(range)) if self.app_host.is_some() => self.open_usage(&range),
            Some(UiCommand::Usage(range)) => h.send(Op::Command {
                command: low_types::Command::Usage { range },
            }),
            Some(UiCommand::Help) => self.modal = Some(Modal::Help),
            Some(UiCommand::Quit) => self.quit(),
            Some(UiCommand::ToggleThinking) => {
                self.state.toggle_thinking();
                self.prefs.show_thinking = self.state.show_thinking;
                self.save_prefs();
            }
            Some(UiCommand::SwitchUi) => {
                if self.gui_available {
                    // `/app` hands the session to the app; `/gui` and `/tui` switch views.
                    self.exit = Some(if slash::is_hand_off(&text) {
                        TuiExit::HandOffToApp
                    } else {
                        TuiExit::SwitchToGui
                    });
                } else {
                    self.state.note(
                        Level::Info,
                        "no LOW app was found: install the app, or run `low-app`",
                    );
                }
            }
            Some(UiCommand::Rewind(n)) => {
                if self.state.busy {
                    self.state.note(
                        Level::Warn,
                        "wait for the current turn to finish (or press Esc) before rewinding",
                    );
                } else if let Some((id, text)) = self.state.user_turn_back(n) {
                    // The preview first, for its notes (plan-windows-shell 2.4): the engine
                    // answers it before it rewinds, and they are said after.
                    h.send(Op::RewindPreview { to: id });
                    h.send(Op::Rewind {
                        to: id,
                        conversation: true,
                        files: true,
                    });
                    self.rewinding = Some((id, None));
                    self.composer.set_text(&text);
                } else {
                    self.state.note(Level::Info, "nothing to rewind");
                }
            }
            // With the settings area, `/theme` alone opens Appearance on the theme list.
            Some(UiCommand::Theme(None)) if self.app_host.is_some() => {
                self.open_settings(crate::settings::Target::Page(
                    low_view::app::terminal::Page::Section(
                        low_view::app::settings::Section::Appearance,
                    ),
                ));
            }
            Some(UiCommand::Theme(None)) => {
                let names = low_view::theme::available(&self.themes_dir);
                self.state.note(
                    Level::Info,
                    format!(
                        "themes: {} (current: {})",
                        names.join(", "),
                        self.pal.theme.name
                    ),
                );
            }
            Some(UiCommand::Theme(Some(name))) => {
                match low_view::theme::load(&self.themes_dir, &name) {
                    Ok(t) => {
                        self.prefs.theme = Some(t.name.clone());
                        self.pal.set_theme(t);
                        self.cache.clear();
                        self.save_prefs();
                    }
                    Err(e) => self.state.note(Level::Warn, e),
                }
            }
            Some(UiCommand::Note(n)) => self.state.note(Level::Info, n),
            // With the settings area, `/skills` opens Settings › Skills (plan 3.8).
            Some(UiCommand::Skills) if self.app_host.is_some() => {
                self.open_settings(crate::settings::Target::Page(
                    low_view::app::terminal::Page::Skills,
                ));
            }
            Some(UiCommand::Skills) => {
                let text = skills_words(&self.skills);
                self.state.note(Level::Info, text);
            }
            Some(UiCommand::Fork) => self.fork(),
            Some(UiCommand::Settings(words)) => {
                self.open_settings(crate::settings::Target::from_words(&words));
            }
            Some(UiCommand::Models(view)) => {
                use low_view::app::ModelsView as V;
                let view = match view.trim() {
                    "discover" => V::Discover,
                    "activity" => V::Activity,
                    _ => V::Library,
                };
                self.open_settings(crate::settings::Target::Page(
                    low_view::app::terminal::Page::Models(view),
                ));
            }
            Some(UiCommand::Agents) => self.open_agents(),
            Some(UiCommand::Attach(args)) => self.attach(&args),
            Some(UiCommand::Detach(n)) => self.detach(n),
            Some(UiCommand::Files) => {
                let words = self.files_words();
                self.state.note(Level::Info, words);
            }
            None => {
                let text = text
                    .strip_prefix('/')
                    .filter(|_| text.starts_with("//"))
                    .map(str::to_string)
                    .unwrap_or(text);
                let typed = text.clone();
                self.send_message(text, &typed, h);
            }
        }
    }
}

impl App {
    /// Enter in an empty box while a turn runs: the oldest waiting message goes now, into
    /// the running turn (`Op::Steer` naming it).
    fn send_queued_now(&mut self, h: &dyn OpSender) {
        if !self.state.busy || !self.state.pending.is_empty() {
            return;
        }
        let Some(q) = self.state.queued.first().cloned() else {
            return;
        };
        h.send(Op::Steer {
            text: q.text,
            queued: Some(q.id),
        });
        self.state
            .note(Level::Info, "sent now: the running turn reads it next");
    }

    /// `/fork`: a copy of this session as saved so far, to go on with separately.
    fn fork(&mut self) {
        if self.state.busy {
            self.state.note(
                Level::Warn,
                "wait for the current turn to finish (or press Esc) before forking",
            );
            return;
        }
        let Some(paths) = &self.paths else {
            self.state.note(
                Level::Info,
                "this view cannot fork; use `low sessions fork ID`",
            );
            return;
        };
        let log = paths
            .sessions_dir()
            .join(low_core::engine::project_key(std::path::Path::new(
                &self.state.session.cwd,
            )))
            .join(format!("{}.jsonl", self.state.session.id.0));
        match low_core::fork::fork_log(&log, None) {
            Ok(meta) => self.state.note(
                Level::Info,
                format!(
                    "Forked into {}. This session goes on here; open the fork with `low --resume {}`.",
                    meta.id, meta.id
                ),
            ),
            Err(e) => self
                .state
                .note(Level::Warn, format!("cannot fork this session: {e}")),
        }
    }
}

/// Attached files (plan-attachments 7.13).
impl App {
    /// Send `text` with the tray's files. While a file is read or waits for a choice
    /// nothing is sent: `typed` goes back in the box and the way out is said.
    fn send_message(&mut self, text: String, typed: &str, h: &dyn OpSender) {
        if let Some(hold) = self.tray.hold() {
            self.composer.set_text(typed);
            let level = if hold.choice {
                Level::Warn
            } else {
                Level::Info
            };
            self.state.note(level, hold.words);
            return;
        }
        let files = self.tray.sends();
        if self.state.busy {
            self.state.note(
                Level::Info,
                "queued: it will be sent when the current turn finishes",
            );
        }
        if files.is_empty() {
            h.send(Op::user(text));
            return;
        }
        self.tray.files.clear();
        self.tray.total = None;
        h.send(Op::UserMessage {
            text,
            images: Vec::new(),
            files,
        });
    }

    /// `/attach <path>… [flags]`; alone, the tray.
    fn attach(&mut self, args: &str) {
        let (words, opts) = match crate::files::parse_attach(args) {
            Ok(v) => v,
            Err(e) => {
                self.state.note(Level::Warn, e);
                return;
            }
        };
        if words.is_empty() {
            if opts.is_default() {
                let room = crate::files::room(&self.state);
                let report = crate::files::tray_report(&self.tray, &room);
                self.state.note(Level::Info, report);
            } else {
                self.state.note(
                    Level::Warn,
                    "name the file the flags are for: /attach <path> --text",
                );
            }
            return;
        }
        if self.files.is_none() {
            self.state.note(
                Level::Info,
                "this view cannot attach files; use the app's composer, or `low` in a terminal",
            );
            return;
        }
        let cwd = PathBuf::from(&self.state.session.cwd);
        for w in words {
            let path = crate::files::resolve(&w, &cwd);
            // A file in the tray already: the flags change how it goes.
            if let Some(i) = self.tray.find(&path, &w) {
                if opts.is_default() {
                    let name = self.tray.files[i].name.clone();
                    self.state
                        .note(Level::Info, format!("{name} is attached already"));
                } else {
                    self.tray.files[i].opts = opts.clone();
                }
                continue;
            }
            if let Some(why) = crate::files::not_a_file(&path, &w) {
                self.state.note(Level::Warn, why);
                continue;
            }
            self.attach_path(path, opts.clone());
        }
        self.replan();
    }

    /// Put `path` in the tray and start reading it; at most ten files a message.
    pub fn attach_path(&mut self, path: PathBuf, opts: crate::files::SendOpts) {
        let Some(host) = self.files.clone() else {
            return;
        };
        if self.tray.files.len() >= low_types::FILES_PER_MESSAGE {
            self.state.note(Level::Warn, low_view::attach::too_many(1));
            return;
        }
        self.tray.add(&host, path, opts);
    }

    /// `/detach <n>`, `/detach all`.
    fn detach(&mut self, n: Option<u32>) {
        match n {
            None if self.tray.is_empty() => self.state.note(Level::Info, "no files are attached"),
            None => {
                let k = self.tray.files.len();
                self.tray.files.clear();
                self.state.note(
                    Level::Info,
                    format!("took back {k} {}", if k == 1 { "file" } else { "files" }),
                );
            }
            Some(n) if (n as usize) <= self.tray.files.len() => {
                let f = self.tray.files.remove(n as usize - 1);
                self.state
                    .note(Level::Info, format!("took back {}", f.name));
            }
            Some(n) => self
                .state
                .note(Level::Info, format!("there is no file {n} in the tray")),
        }
        self.replan();
    }

    /// `/files`: the files in context with their tokens.
    fn files_words(&self) -> String {
        let limits = self.state.inputs.clone().unwrap_or_default();
        let room = crate::files::room(&self.state);
        let host = self.files.clone();
        let plan = |b: &low_types::FileBlock| host.as_ref().map(|h| h.plan(b, &limits, &room));
        crate::files::files_report(
            &self.state.cells,
            &self.known,
            self.state.meter.epoch,
            &plan,
        )
    }

    /// Tab on a path: `/attach`'s last word, or an `@` mention's. `false` when the text
    /// does not end in one.
    fn complete_path(&mut self, text: &str) -> bool {
        use crate::files::PathCompletion as P;
        let attach = text.starts_with("/attach ");
        let start = text
            .rfind(char::is_whitespace)
            .map(|i| i + text[i..].chars().next().map_or(1, char::len_utf8))
            .unwrap_or(0);
        // `/attach`'s path may hold escaped spaces: complete from the last unescaped one.
        let start = if attach {
            last_word_start(text).max("/attach ".len())
        } else {
            start
        };
        let word = &text[start..];
        let (lead, word) = match word.strip_prefix('@') {
            Some(rest) if !attach => ("@", rest),
            _ if attach && !word.starts_with("--") => ("", word),
            _ => return false,
        };
        let cwd = PathBuf::from(&self.state.session.cwd);
        match crate::files::complete_path(word, &cwd) {
            P::One(done) => {
                // A mention ends at a space: a file's is added, a folder's is not.
                self.composer
                    .set_text(&format!("{}{lead}{done}", &text[..start]));
            }
            P::Many(common, names) => {
                if common.len() > word.len() {
                    self.composer
                        .set_text(&format!("{}{lead}{common}", &text[..start]));
                }
                self.state.note(Level::Info, names.join("  "));
            }
            P::Nothing => self.state.note(Level::Info, "no file there has that name"),
        }
        true
    }

    /// Plan the tray again for the session's model and room.
    pub fn replan(&mut self) {
        let Some(host) = self.files.clone() else {
            return;
        };
        if self.tray.is_empty() {
            self.tray.total = None;
            return;
        }
        let limits = self.state.inputs.clone().unwrap_or_default();
        let room = crate::files::room(&self.state);
        self.tray.plan(host.as_ref(), &limits, &room);
    }

    /// A report from a file's reader.
    pub fn on_staging(&mut self, token: u64, s: crate::files::Staging) {
        match self.tray.on_staging(token, s) {
            Some(Ok(_)) => self.replan(),
            Some(Err(why)) => {
                self.state.note(Level::Warn, why);
                self.replan();
            }
            None => {}
        }
    }
}

/// Where the last word of `text` starts, a backslash-escaped space kept inside it.
fn last_word_start(text: &str) -> usize {
    let b = text.as_bytes();
    let mut i = b.len();
    while i > 0 {
        let c = b[i - 1];
        if c == b' ' && !(i >= 2 && b[i - 2] == b'\\') {
            break;
        }
        i -= 1;
    }
    i
}

/// `/skills`: each skill with its description and where it is from, or how to add one.
pub fn skills_words(skills: &[low_types::SkillInfo]) -> String {
    if skills.is_empty() {
        return "No skills. A folder with a SKILL.md in <config>/skills adds one (docs/skills.md)."
            .into();
    }
    let mut s = format!(
        "{} {} (the model loads one when a task matches it):",
        skills.len(),
        if skills.len() == 1 { "skill" } else { "skills" }
    );
    for k in skills {
        let from = match k.source {
            low_types::SkillSource::User => "yours",
            low_types::SkillSource::Project => "this project's",
        };
        s.push_str(&format!("\n  {}", k.name));
        if !k.description.is_empty() {
            s.push_str(&format!(" · {}", k.description));
        }
        s.push_str(&format!(" · {from}"));
    }
    s
}

/// Which longer grants an approval offers: `a` (its rules, for the session) and `t` (the
/// whole tool). A request without scopes (an older engine, a plan) offers `a` as before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offers {
    pub rule: bool,
    pub tool: bool,
}

impl Offers {
    pub fn of(r: &low_types::ApprovalRequest) -> Self {
        use low_types::ApprovalScope;
        if r.scopes.is_empty() {
            return Self {
                rule: true,
                tool: false,
            };
        }
        Self {
            rule: r.scopes.contains(&ApprovalScope::Rule),
            tool: r.scopes.contains(&ApprovalScope::Tool),
        }
    }
}

/// What `t` grants, in words: "every bash call this session"; edits grant every edit, an
/// MCP call its server's tools.
pub fn tool_scope(r: &low_types::ApprovalRequest) -> String {
    match r.kind {
        low_types::ToolKind::Edit => "every edit this session".into(),
        low_types::ToolKind::Mcp => match low_view::format::mcp_server(&r.title) {
            Some(server) => format!("every {server} call this session"),
            None => format!("every {} call this session", r.call.name),
        },
        _ => format!("every {} call this session", r.call.name),
    }
}

/// `/mouse`, `/mouse on`, `/mouse off`: `Some(None)` switches, `Some(Some(on))` sets.
fn mouse_command(text: &str) -> Option<Option<bool>> {
    let rest = text.trim().strip_prefix("/mouse")?;
    match rest.trim() {
        "" => Some(None),
        "on" => Some(Some(true)),
        "off" => Some(Some(false)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::{TuiOptions, TuiSession, UiPrefs};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use low_types::{Event, Level, Op};
    use std::cell::RefCell;

    fn options() -> TuiOptions {
        TuiOptions {
            theme: low_view::theme::low_dark(),
            themes_dir: std::env::temp_dir(),
            prefs: UiPrefs::default(),
            prefs_file: std::env::temp_dir().join("low-ui-test.toml"),
            auto_allowed: false,
            gui_available: false,
            intro: false,
        }
    }

    fn notices(tui: &TuiSession) -> Vec<String> {
        tui.state()
            .cells
            .iter()
            .filter(|c| c.kind == low_view::CellKind::Notice(Level::Info))
            .map(|c| c.text.clone())
            .collect()
    }

    /// `/rewind` asks for the preview before it rewinds, and says the preview's notes
    /// under "rewound" (plan-windows-shell 2.4); the background commands it stops the
    /// engine says itself.
    #[test]
    fn a_rewind_says_what_its_preview_noted_once_it_went_back() {
        let state = low_view::AppState::new(&low_view::sample::long_session(1), false);
        let mut tui = TuiSession::from_state(state, options());
        tui.apply(&Event::ItemCommitted(low_types::TranscriptItem {
            id: low_types::ItemId(40),
            epoch: 0,
            turn: 2,
            origin: low_types::Origin::User,
            message: low_types::Message::user_text("Run the build script."),
            tokens: Default::default(),
            shown: Default::default(),
        }));
        let sent = RefCell::new(Vec::new());
        let ops = |op: Op| sent.borrow_mut().push(op);
        tui.set_draft("/rewind");
        tui.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE), &ops);
        let to = match sent.borrow().as_slice() {
            [Op::RewindPreview { to }, Op::Rewind { to: t, .. }] if t == to => *to,
            other => panic!("sent {other:?}"),
        };
        let notes = vec![
            "Also undoes what 2 commands changed (5 files).".to_string(),
            "Stops 1 background command started after this message.".to_string(),
            "Not undone: build output and other ignored files.".to_string(),
        ];
        tui.apply(&Event::RewindPreview {
            to,
            files: Vec::new(),
            notes: notes.clone(),
        });
        assert!(
            notices(&tui).is_empty(),
            "nothing is said before it went back"
        );
        tui.apply(&Event::Changes { files: Vec::new() });
        tui.apply(&Event::Rewound { to });
        assert_eq!(notices(&tui), [notes[0].clone(), notes[2].clone()]);
        tui.apply(&Event::Rewound { to });
        assert_eq!(notices(&tui).len(), 2, "said once");
    }
}
