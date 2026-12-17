//! LOW's terminal interface.
//!
//! [`TuiSession`] is the interface without a terminal: it takes engine events and keys and
//! draws into any ratatui [`Frame`], so the desktop app can show the same interface in a
//! window. [`run`] drives one in a real terminal: it draws only when something changed (zero
//! CPU when idle), redraws at most ~25 times a second while streaming, and restores the
//! terminal on exit or panic.

mod agents;
mod app;
pub mod bell;
pub mod clipboard;
mod composer;
mod files;
mod intro;
mod logo;
mod mark;
mod menu;
pub mod mouse;
mod procs;
mod refs;
mod render;
pub mod settings;
mod store_files;
mod style;

use crossterm::event::{Event as TermEvent, EventStream};
use futures_util::StreamExt;
use low_core::engine::EngineHandle;
use low_types::{Event, Op, Snapshot};
use low_view::{AppState, Theme};
use ratatui::Frame;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The key types [`TuiSession::on_key`] takes, so an embedder needs no crossterm of its own.
pub use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
/// The mouse types [`TuiSession::on_mouse`] takes.
pub use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
pub use files::{FileHost, Staging};
pub use low_view::UiPrefs;
pub use settings::{AppHost, Chrome, Link, Reply, Request, Screen, Target};
pub use store_files::{StoreFiles, Wake};
pub use style::Palette;

/// Where the interface sends engine operations: an [`EngineHandle`], or any `Fn(Op)` (an
/// embedder's own sink, or a recorder in tests).
pub trait OpSender {
    fn send(&self, op: Op);
}

impl OpSender for EngineHandle {
    fn send(&self, op: Op) {
        EngineHandle::send(self, op);
    }
}

impl<F: Fn(Op)> OpSender for F {
    fn send(&self, op: Op) {
        self(op);
    }
}

#[derive(Clone, Debug)]
pub struct TuiOptions {
    pub theme: Theme,
    pub themes_dir: PathBuf,
    pub prefs: UiPrefs,
    pub prefs_file: PathBuf,
    pub auto_allowed: bool,
    /// The binary was built with the GUI (so `/gui` can switch).
    pub gui_available: bool,
    /// Play the launch animation (ui-spec.md 6.14), if the screen is large enough for it.
    /// The embedder decides from what it knows (`[ui] intro` with [`UiPrefs::intro_due`],
    /// `LOW_INTRO`, `TERM`, a resumed session, reduce motion). `low` plays it before the
    /// main loop; the apps' terminal view offers it for the first terminal view of a run
    /// and starts it with [`TuiSession::start_intro`] once the grid has its size. Whoever
    /// plays it notes it with [`UiPrefs::mark_intro_seen`].
    pub intro: bool,
}

/// A provider whose requests use the user's ChatGPT plan (Sign in with ChatGPT). While the
/// session's model is one of its models, the status bar says so, with the account and
/// where usage is managed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanAccount {
    /// The provider id, e.g. `chatgpt` or `chatgpt-work`.
    pub provider: String,
    /// Who is signed in (an email, with the slot when it is not `chatgpt`).
    pub account: Option<String>,
}

/// The transcript's window as last drawn ([`TuiSession::transcript_view`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TranscriptView {
    /// Where the transcript was drawn.
    pub area: ratatui::layout::Rect,
    /// The window moves with the end as lines arrive.
    pub following: bool,
    /// Lines the transcript has at this width.
    pub total: usize,
    /// The first line shown.
    pub top: usize,
    /// Lines under the window (the "lines below" label says this many).
    pub below: usize,
    /// While not following: the cell and its line at the top of the window, which new
    /// lines do not move.
    pub anchor: Option<(usize, usize)>,
}

/// Allow everything as the embedder keeps it (plan 3.1.3): what the confirmation says
/// still stops or asks, and the confirmation itself. `low` in a terminal writes
/// `acks.toml` and sets the engine's shared flag; the apps call `Host::ack_allow_all`.
/// Without one, `/mode allow-all` shows the confirmation in general words and the engine
/// decides.
pub trait AllowAll: Send {
    /// The sandbox, the user's rules, and whether this project is confirmed already (then
    /// there is no confirmation).
    fn info(&self) -> Result<low_types::AllowAllInfo, String>;
    /// The user pressed `y`: keep the confirmation for the project and let its sessions
    /// take the mode. The interface asks the engine for the mode next.
    fn confirm(&self) -> Result<(), String>;
}

/// What the embedder found for a sub-agent whose transcript the user asked to see
/// ([`TuiSession::take_agent_request`], [`TuiSession::agent_opened`]; ui-spec.md 6.18).
#[derive(Clone, Debug)]
pub enum AgentSource {
    /// It runs: its state now. Its events follow by [`TuiSession::agent_event`].
    Live(Box<Snapshot>),
    /// It ended: its conversation, read from its own log.
    Saved(Box<Snapshot>),
    /// Queued, or never started: there is nothing to show yet.
    NotStarted,
    /// Its log is gone.
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TuiExit {
    Quit,
    SwitchToGui,
    /// `/app`: hand the session to the app, which resumes it.
    HandOffToApp,
    /// "Restart now" after an update got ready, or an update that got ready with nothing
    /// working: quit, put the update in place and run the new `low` on the same session.
    Restart,
}

/// One session's terminal interface, with no terminal attached.
///
/// Feed it the engine's events with [`apply`](Self::apply) and the user's keys with
/// [`on_key`](Self::on_key) and [`on_paste`](Self::on_paste); draw it with
/// [`draw`](Self::draw) whenever one of those (or [`tick`](Self::tick)) changed something,
/// and stop when [`exit`](Self::exit) says so.
pub struct TuiSession {
    app: app::App,
    /// The settings area closed while an update downloads or waits for a restart: its
    /// job's events still reach it, and it hands the update to the area opened next.
    kept: Option<Box<Screen>>,
    /// Opens what a click on a link names ([`TuiSession::set_link_opener`]).
    opener: LinkOpener,
}

/// What a click on a link in an answer opens, outside LOW.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// A local file or folder, by its full path: with the system's default application for
    /// it, a folder in the file manager ([`low_core::open::open_path`]).
    File(PathBuf),
    /// A web or mail address, in the browser ([`low_core::open::open_url`]).
    Url(String),
}

/// Opens a [`LinkTarget`]; `Err` is what went wrong, in words.
pub type LinkOpener = std::sync::Arc<dyn Fn(&LinkTarget) -> Result<(), String> + Send + Sync>;

/// The system's own opener for links.
fn system_opener() -> LinkOpener {
    std::sync::Arc::new(|t: &LinkTarget| match t {
        LinkTarget::File(p) => low_core::open::open_path(p),
        LinkTarget::Url(u) => low_core::open::open_url(u),
    })
}

/// What a click on a link to `href` opens, for a session in `cwd` with `home` as the home
/// folder: a local file (a `low:file:` href) found in `cwd` or under `~` and there; an
/// `http:`, `https:` or `mailto:` address. `Ok(None)`: nothing (`low:#6.3`, another
/// scheme). `Err`: the note when the file is not there.
pub fn link_target(
    href: &str,
    cwd: &std::path::Path,
    home: Option<&std::path::Path>,
) -> Result<Option<LinkTarget>, String> {
    if let Some(f) = low_view::markdown::file_of_href(href) {
        let full = low_core::open::resolve(cwd, home, &f.path);
        if !full.exists() {
            return Err(format!(
                "Could not open {}: it is not there any more",
                f.path
            ));
        }
        return Ok(Some(LinkTarget::File(full)));
    }
    let lower = href.to_ascii_lowercase();
    let web = ["http://", "https://", "mailto:"]
        .iter()
        .any(|p| lower.starts_with(p));
    Ok(web.then(|| LinkTarget::Url(href.to_string())))
}

impl TuiSession {
    pub fn new(snapshot: &Snapshot, opts: TuiOptions) -> Self {
        let pal = style::Palette::new(opts.theme.clone());
        let mut app = app::App::new(snapshot, pal, &opts);
        for item in &snapshot.items {
            app.known.note(item);
        }
        Self {
            app,
            kept: None,
            opener: system_opener(),
        }
    }

    /// The interface for a session whose state another view already holds, so it can take
    /// over that view mid-turn without attaching to the engine again. Feed it the events
    /// that follow that state.
    pub fn from_state(state: AppState, opts: TuiOptions) -> Self {
        let pal = style::Palette::new(opts.theme.clone());
        Self {
            app: app::App::with_state(state, pal, &opts),
            kept: None,
            opener: system_opener(),
        }
    }

    /// Open links with `opener` instead of the system's (tests).
    pub fn set_link_opener(&mut self, opener: LinkOpener) {
        self.opener = opener;
    }

    /// The link under the terminal cell at `column`, `row` in the transcript, as last
    /// drawn: where it goes ([`render::link_at`]).
    pub fn link_at(&self, column: u16, row: u16) -> Option<String> {
        let view = self.app.view_info;
        let at = ratatui::layout::Position::new(column, row);
        if !view.area.contains(at) {
            return None;
        }
        let line = view.top + usize::from(row - view.area.y);
        render::link_at(&self.app, line, usize::from(column - view.area.x))
    }

    /// Open what a click on a link to `href` names ([`link_target`]); a note says why not.
    fn open_link(&mut self, href: &str) {
        let cwd = PathBuf::from(&self.app.state.session.cwd);
        let home = std::env::home_dir();
        let said = match link_target(href, &cwd, home.as_deref()) {
            Ok(Some(t)) => (self.opener)(&t).err().map(|e| {
                let what = match &t {
                    LinkTarget::File(p) => p.display().to_string(),
                    LinkTarget::Url(u) => u.clone(),
                };
                format!("Could not open {what}: {e}")
            }),
            Ok(None) => None,
            Err(text) => Some(text),
        };
        if let Some(text) = said {
            self.app.state.note(low_types::Level::Warn, text);
        }
    }

    /// An event from the engine.
    pub fn apply(&mut self, event: &Event) {
        // The header's light turns red after a failed turn, until the next one.
        match event {
            Event::TurnStarted { .. } => self.app.failed = false,
            Event::TurnFinished { reason, .. } => {
                use low_types::StopReason as R;
                if matches!(
                    reason,
                    R::Other { .. } | R::ContextOverflow | R::Refusal { .. }
                ) {
                    self.app.failed = true;
                }
            }
            Event::Notice {
                level: low_types::Level::Error,
                ..
            } if self.app.state.busy => self.app.failed = true,
            _ => {}
        }
        self.app.state.apply(event);
        match event {
            Event::ItemCommitted(item) => self.app.known.note(item),
            // The tray's plans follow the model and the room left.
            Event::ModelChanged { .. } | Event::Context(_) if !self.app.tray.is_empty() => {
                self.app.replan()
            }
            _ => {}
        }
        // A sub-agent's page follows its node: its end, its start, a rewind.
        self.app.page_follows_node();
    }

    /// The text in the message box, typed and not sent.
    pub fn draft(&self) -> String {
        self.app.composer.text()
    }

    /// Replace the text in the message box (a draft carried over from another view), the
    /// cursor at its end.
    pub fn set_draft(&mut self, text: &str) {
        self.app.composer.set_text(text);
    }

    /// A key press (releases are ignored). Operations for the engine go to `ops`.
    ///
    /// While the launch plays, a key ends it at once; Esc, Enter and Space are spent on
    /// that, any other key goes on to the message box as typed.
    pub fn on_key(&mut self, key: KeyEvent, ops: &dyn OpSender) {
        self.on_key_inner(key, ops);
        self.after_settings();
    }

    fn on_key_inner(&mut self, key: KeyEvent, ops: &dyn OpSender) {
        if key.kind == KeyEventKind::Release {
            return;
        }
        if self.app.intro.take().is_some()
            && key.modifiers.difference(KeyModifiers::SHIFT).is_empty()
            && matches!(key.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char(' '))
        {
            return;
        }
        if let (Some(screen), Some(host)) = (self.app.settings.as_mut(), self.app.app_host.clone())
        {
            let reply = screen.on_key(key, host.as_ref());
            self.app.sync_from_settings();
            self.reply(reply, ops);
            return;
        }
        self.app.on_key(key, ops);
    }

    /// Do what the settings area answered.
    fn reply(&mut self, reply: Reply, ops: &dyn OpSender) {
        match reply {
            Reply::Stay => {}
            Reply::Close => self.close_settings(),
            Reply::Ask(r) => self.app.requests.push_back(r),
            Reply::Op(op) => ops.send(op),
        }
    }

    /// What runs the settings area's effects (`low`'s embedded host). Without one,
    /// `/settings` asks the embedder to open its own page ([`Request::Link`]).
    pub fn set_app_host(&mut self, host: std::sync::Arc<dyn AppHost>) {
        self.app.app_host = Some(host);
    }

    /// Open the settings area at `target`, or, with no [`AppHost`], ask the embedder for
    /// its own page.
    pub fn open_settings(&mut self, target: Target) {
        self.app.open_settings(target);
        self.after_settings();
    }

    /// After the settings area had a say: one opened again takes over the update the
    /// closed one followed, and a restart into a ready update is done or declined. A
    /// restart that came by itself (the update got ready) waits while the session works,
    /// waits on the user, or its message box holds text; "Restart now" does not wait.
    fn after_settings(&mut self) {
        if let Some(screen) = self.app.settings.as_mut()
            && let Some(old) = self.kept.take()
        {
            screen.carry_update(&old);
        }
        let Some(host) = self.app.app_host.clone() else {
            return;
        };
        let screen = match self.app.settings.as_deref_mut() {
            Some(s) => Some(s),
            None => self.kept.as_deref_mut(),
        };
        let Some(screen) = screen else {
            return;
        };
        let Some(asked) = screen.take_restart() else {
            return;
        };
        let busy = self.app.state.busy
            || !self.app.state.pending.is_empty()
            || !self.app.composer.text().trim().is_empty();
        if (asked || !busy) && screen.restart(host.as_ref()) {
            self.app.exit = Some(TuiExit::Restart);
        }
    }

    /// The settings area is open.
    pub fn settings_open(&self) -> bool {
        self.app.settings.is_some()
    }

    /// Back to the chat, as it was: the draft, the tray, the scroll position.
    pub fn close_settings(&mut self) {
        if let Some(mut screen) = self.app.settings.take() {
            screen.close();
            if screen.follows_update() {
                self.kept = Some(screen);
            }
        }
    }

    /// An action from the settings area's host (an outcome that took time, a host event).
    /// Returns whether there is something new to draw.
    pub fn on_app(&mut self, action: low_view::app::AppAction) -> bool {
        // The command menu's `/model` keeps the models too.
        let models = self.app.on_models(&action);
        let screen = match self.app.settings.as_deref_mut() {
            Some(s) => Some(s),
            None => self.kept.as_deref_mut(),
        };
        let redraw = match (screen, self.app.app_host.clone()) {
            (Some(screen), Some(host)) => screen.on_app(action, host.as_ref()),
            _ => false,
        } || models;
        self.app.sync_from_settings();
        self.after_settings();
        redraw
    }

    /// The sub-agent whose transcript the user asked for since this was last called (`t`
    /// on the Agents screen, Enter on its details, `[` or `]` on a page, or a queued one
    /// that started while its page is open), by its `task` call: the embedder finds it
    /// (`low_core::subagent::watch`, or the host's) and answers with
    /// [`agent_opened`](Self::agent_opened).
    ///
    /// Call [`take_agent_closed`](Self::take_agent_closed) first: `[` and `]` close one
    /// page and ask for the next at once.
    pub fn take_agent_request(&mut self) -> Option<String> {
        self.app.agent_request.take()
    }

    /// What the embedder found for the sub-agent `call`: the page shows it, at its end. An
    /// answer for a page no longer open is dropped.
    pub fn agent_opened(&mut self, call: &str, source: AgentSource) {
        self.app.agent_opened(call, source);
    }

    /// An event of the live sub-agent `call` whose page is open (those of any other call
    /// are dropped).
    pub fn agent_event(&mut self, call: &str, ev: &Event) {
        self.app.agent_event(call, ev);
    }

    /// The sub-agent's page was closed since this was last called (Esc, `q` or ←, `[` or
    /// `]`, `c`, the Agents screen closed, a rewind that took the sub-agent away): the
    /// embedder stops following its events.
    pub fn take_agent_closed(&mut self) -> bool {
        std::mem::take(&mut self.app.agent_closed)
    }

    /// The `task` call of the sub-agent whose page is open over the Agents screen.
    pub fn agent_page(&self) -> Option<&str> {
        self.app.agent_page.as_ref().map(|p| p.call.as_str())
    }

    /// The oldest thing the settings area asked of the embedder.
    pub fn take_request(&mut self) -> Option<Request> {
        self.app.requests.pop_front()
    }

    /// Something on the settings area is running: the run loop ticks while it is.
    pub fn settings_busy(&self) -> bool {
        self.app.settings.as_ref().is_some_and(|s| s.busy())
    }

    /// Pasted text, inserted into the message box as typed (it ends the launch).
    pub fn on_paste(&mut self, text: &str) {
        self.app.intro = None;
        if let Some(screen) = self.app.settings.as_mut() {
            screen.on_paste(text);
            return;
        }
        self.app.on_paste(text);
        self.after_settings();
    }

    /// Start the launch animation (ui-spec.md 6.14) for a screen `width` x `height`: the
    /// whole launch from 64 x 20, the mini form from 40 x 12, else nothing. Over SSH it
    /// draws 15 frames a second. Returns whether it plays; while it does,
    /// [`draw`](Self::draw) draws its frame, [`intro_at`](Self::intro_at) moves it on, and
    /// a key, a paste, a click or [`end_intro`](Self::end_intro) ends it.
    pub fn start_intro(&mut self, width: u16, height: u16) -> bool {
        let env = intro::Env::from_env(|k| std::env::var(k).ok(), self.app.ascii);
        self.start_intro_with(width, height, env)
    }

    fn start_intro_with(&mut self, width: u16, height: u16, env: intro::Env) -> bool {
        self.app.intro = intro::Intro::new(width, height, env);
        self.app.intro.is_some()
    }

    /// The launch is playing.
    pub fn intro_live(&self) -> bool {
        self.app.intro.is_some()
    }

    /// The time between the launch's frames, while it plays.
    pub fn intro_interval(&self) -> Option<Duration> {
        self.app.intro.as_ref().map(intro::Intro::interval)
    }

    /// Move the launch to the frame due `elapsed` after it started, ending it once its
    /// time is up. Returns whether it still plays.
    pub fn intro_at(&mut self, elapsed: Duration) -> bool {
        if let Some(intro) = &mut self.app.intro
            && !intro.seek(elapsed)
        {
            // The whole launch played to its end: a sheen passes over the header's mark,
            // a tick at a time (see `animating`).
            if intro.docks() {
                self.app.docked = Some(0);
            }
            self.app.intro = None;
        }
        self.intro_live()
    }

    /// The header's mark is moving after the launch (its sheen): the run loop ticks while it
    /// is, as while busy, and stops once it has passed.
    pub fn animating(&self) -> bool {
        self.app.docked.is_some()
    }

    /// End the launch at once (a resize): the next draw is the interface.
    pub fn end_intro(&mut self) {
        self.app.intro = None;
    }

    /// Scroll the transcript by `lines`: negative toward older lines (the wheel up),
    /// positive toward the end. The wheel sends [`mouse::WHEEL_LINES`] a notch. The bridge
    /// and the egui terminal view call this for their `scroll` input instead of
    /// synthesising Ctrl+Up/Down (plan 4.1). Never touches the message box.
    ///
    /// The window then holds still while lines arrive below it, until it is scrolled back
    /// to the end (or End, or a message is sent), when it follows the end again. While a
    /// sub-agent's page is open, its transcript scrolls instead.
    pub fn on_scroll(&mut self, lines: i32) {
        if self.app.modal == Some(app::Modal::Agents) && self.app.agent_page.is_some() {
            let now = self.app.now_ms();
            let a = &mut self.app;
            if let Some(page) = a.agent_page.as_mut() {
                page.scroll_by(i64::from(lines), &a.pal, now, a.ascii);
            }
            return;
        }
        self.app.scroll_by(i64::from(lines));
    }

    /// A mouse report (with [`mouse::EnableMouse`] on: buttons and the wheel, SGR
    /// coordinates). The wheel scrolls the transcript ([`TuiSession::on_scroll`]); a click
    /// on the "lines below" label follows the end again, and one on a link in an answer
    /// opens it (a file with its default application, a web address in the browser). `ops` gets what acts on the
    /// engine (nothing yet).
    pub fn on_mouse(&mut self, event: MouseEvent, ops: &dyn OpSender) {
        self.on_mouse_inner(event, ops);
        self.after_settings();
    }

    fn on_mouse_inner(&mut self, event: MouseEvent, ops: &dyn OpSender) {
        // A click or the wheel ends the launch, and does nothing else.
        if self.app.intro.take().is_some() {
            return;
        }
        if let (Some(screen), Some(host)) = (self.app.settings.as_mut(), self.app.app_host.clone())
        {
            let reply = screen.on_mouse(event, host.as_ref());
            self.app.sync_from_settings();
            self.reply(reply, ops);
            return;
        }
        // A sub-agent's page: the wheel scrolls its transcript.
        if self.app.modal == Some(app::Modal::Agents) && self.app.agent_page.is_some() {
            match event.kind {
                MouseEventKind::ScrollUp => self.on_scroll(-mouse::WHEEL_LINES),
                MouseEventKind::ScrollDown => self.on_scroll(mouse::WHEEL_LINES),
                _ => {}
            }
            return;
        }
        // The Agents screen: the wheel scrolls the part under it, a click selects a row.
        if self.app.modal == Some(app::Modal::Agents) {
            let now = self.app.now_ms();
            let a = &mut self.app;
            match event.kind {
                MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => a.agents.wheel(
                    event.column,
                    event.row,
                    event.kind == MouseEventKind::ScrollDown,
                    &a.state,
                    now,
                ),
                MouseEventKind::Down(MouseButton::Left) => {
                    a.agents.click(event.column, event.row, &a.state, now)
                }
                _ => {}
            }
            return;
        }
        // Over the command menu the wheel moves its choice, and a click picks a row: a
        // command is put in, a command's choice runs it.
        let on_menu = self.app.menu.contains(event.column, event.row);
        match event.kind {
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown if on_menu => {
                let by = if event.kind == MouseEventKind::ScrollUp {
                    -1
                } else {
                    1
                };
                match self.app.drawer() {
                    Some(app::Drawer::Commands(o)) => self.app.menu.step(by, o.items.len()),
                    Some(app::Drawer::Args(a)) => {
                        self.app.menu.arg_step(by, a.menu.choices().len())
                    }
                    None => {}
                }
            }
            MouseEventKind::ScrollUp => self.on_scroll(-mouse::WHEEL_LINES),
            MouseEventKind::ScrollDown => self.on_scroll(mouse::WHEEL_LINES),
            MouseEventKind::Down(MouseButton::Left) if on_menu => {
                if let Some(k) = self.app.menu.item_at(event.column, event.row) {
                    match self.app.drawer() {
                        Some(app::Drawer::Args(a)) => self.app.arg_pick(&a, k, ops),
                        _ => self.app.menu_choose(k),
                    }
                }
            }
            // The "lines below" label follows the end again; a link opens.
            MouseEventKind::Down(MouseButton::Left) => {
                let at = ratatui::layout::Position::new(event.column, event.row);
                if self.app.below_label.is_some_and(|r| r.contains(at)) {
                    self.app.follow();
                } else if let Some(href) = self.link_at(event.column, event.row) {
                    self.open_link(&href);
                }
            }
            _ => {}
        }
    }

    /// Draw the sub-agents' times as at `now_ms` (Unix ms) instead of the system's clock:
    /// for tests and recordings that must draw the same frame each time.
    pub fn set_clock(&mut self, now_ms: Option<u64>) {
        self.app.clock = now_ms;
        self.app.places.0 = None;
    }

    /// Whether the Agents screen (Ctrl+G, `/agents`) is open.
    pub fn agents_open(&self) -> bool {
        self.app.modal == Some(app::Modal::Agents)
    }

    /// Whether a background command's clock shows on the open Agents screen: the chat
    /// ticks once a second while it does, so the time turns.
    pub fn procs_ticking(&self) -> bool {
        self.agents_open() && self.app.agent_page.is_none() && self.app.agents.ticking()
    }

    /// Draw the whole interface into the frame.
    pub fn draw(&mut self, frame: &mut Frame) {
        // How the session runs its commands, as this process's host keeps it: the header,
        // the Allow everything confirmation and the command rows say the session's own.
        let own = low_core::sandbox::session_report(&self.app.state.session.id.0);
        if self.app.state.sandbox != own {
            self.app.state.set_sandbox(own);
        }
        render::draw(frame, &mut self.app);
    }

    /// Where the transcript was at the last [`draw`](Self::draw): the window onto it and
    /// whether it follows the end.
    pub fn transcript_view(&self) -> TranscriptView {
        self.app.view_info
    }

    /// Set once the user quit, or asked to switch to the graphical interface.
    pub fn exit(&self) -> Option<TuiExit> {
        self.app.exit
    }

    /// Reduced motion (`[app] reduce_motion`, or `motion = "reduced"`): the working light
    /// and the running marks are drawn still, and no sheen passes.
    pub fn set_reduce_motion(&mut self, on: bool) {
        if on {
            self.app.spinner = render::STILL;
        } else if render::still(&self.app) {
            self.app.spinner = 0;
        }
    }

    /// Advance the activity spinner. Call it every 100 ms or so while
    /// [`state`](Self::state)`().busy`; returns whether there is something new to draw.
    pub fn tick(&mut self) -> bool {
        if self.app.state.busy && !render::still(&self.app) {
            self.app.spinner += 1;
        }
        // The sheen after the launch moves on, and ends; this tick still draws its end.
        let shining = self.app.docked.is_some();
        self.app.docked = self
            .app
            .docked
            .map(|n| n + 1)
            .filter(|&n| n < crate::mark::SHEEN_TICKS);
        let mut screen = false;
        if let (Some(s), Some(host)) = (self.app.settings.as_mut(), self.app.app_host.clone())
            && s.busy()
        {
            screen = s.tick(host.as_ref());
        }
        // A sub-agent's page moves while its sub-agent works; a finished one never asks.
        let page = self.app.agent_page.as_ref().is_some_and(|p| p.busy());
        // A background command's time on the Agents screen turned.
        let procs = self.procs_ticking() && self.app.agents.due(self.app.now_ms());
        self.app.state.busy || screen || shining || page || procs
    }

    /// The transcript and session state the interface shows.
    pub fn state(&self) -> &AppState {
        &self.app.state
    }

    /// The providers that use the user's ChatGPT plan (see [`PlanAccount`]).
    pub fn set_plan_accounts(&mut self, plans: Vec<PlanAccount>) {
        self.app.plans = plans;
    }

    /// The chords in effect, `[keys]` of config.toml over the defaults
    /// ([`Keymap::from_config`](low_view::keymap::Keymap::from_config)). The interface takes
    /// the keys of the actions it knows from it: stopping the turn, the next mode, showing
    /// reasoning, the last tool, jumping to the latest and the list of shortcuts. Until
    /// this is called it has the defaults.
    pub fn set_keymap(&mut self, keymap: low_view::keymap::Keymap) {
        self.app.keymap = keymap;
    }

    /// The user's own commands this session can run
    /// ([`low_core::commands::for_folder`]): `/name args` sends the command's text, and
    /// help and Tab completion list them. A built-in command of the same name wins.
    pub fn set_commands(&mut self, commands: Vec<low_core::commands::UserCommand>) {
        self.app.commands = commands
            .into_iter()
            .filter(|c| !low_view::slash::is_builtin(&c.name))
            .collect();
    }

    /// The keymap and the user's commands of the configuration in `paths`, for a session
    /// in `cwd`: what [`run`] reads before it starts.
    pub fn configure(&mut self, paths: &low_core::config::Paths, cwd: &std::path::Path) {
        let cfg = low_core::config::load_user(paths).ok();
        // The terminal has no system setting for motion: the user's own (ui-spec.md 5.9).
        self.set_reduce_motion(cfg.as_ref().is_some_and(|c| {
            c.app.reduce_motion || c.app.motion == low_types::MotionSetting::Reduced
        }));
        let keys = cfg.map(|c| c.keys).unwrap_or_default();
        let platform = low_view::keymap::Platform::current();
        self.set_keymap(low_view::keymap::Keymap::from_config(platform, &keys).0);
        self.set_commands(low_core::commands::for_folder(paths, cwd));
        self.app.skills = session_skills(paths, cwd, self.app.state.profile.as_deref());
        self.app.paste_dir = paths.cache.join("paste");
        self.app.paths = Some(paths.clone());
    }

    /// What stages and plans attached files (plan-attachments 7.13): `/attach`, a pasted
    /// path, the tray. Without one, `/attach` says this view cannot attach files.
    pub fn set_files(&mut self, host: std::sync::Arc<dyn FileHost>) {
        self.app.files = Some(host);
    }

    /// The clipboard Ctrl+V and an empty paste read ([`clipboard::system`] in a terminal):
    /// copied files attach, an image is staged as "Pasted image". Without one (an embedder
    /// whose own clipboard pastes), Ctrl+V says this view cannot read it.
    pub fn set_clipboard(&mut self, board: Box<dyn clipboard::Clipboard>) {
        self.app.clipboard = Some(board);
    }

    /// Where pasted images are written before they are staged (`<cache>/paste`; tests
    /// keep them in a temporary folder).
    pub fn set_paste_dir(&mut self, dir: PathBuf) {
        self.app.paste_dir = dir;
    }

    /// Take the readers' reports that came in (an embedder calls this on its own ticks;
    /// [`run`] waits on them). Returns whether there is something new to draw.
    pub fn poll_files(&mut self) -> bool {
        let reports = self.app.tray.drain();
        let any = !reports.is_empty();
        for (token, s) in reports {
            self.app.on_staging(token, s);
        }
        any
    }

    /// The files that go with the next message, as `Op::UserMessage` would send them.
    pub fn tray(&self) -> Vec<low_types::FileSend> {
        self.app.tray.sends()
    }

    /// What keeps Allow everything's confirmation for this session's project.
    pub fn set_allow_all(&mut self, hook: Box<dyn AllowAll>) {
        self.app.allow_all = Some(hook);
    }

    /// Whether the wheel and clicks should be LOW's: mouse reporting on (`/mouse` switches
    /// it). [`run`] turns the terminal's reporting on and off to match; an embedder that
    /// has its own pointer ignores it.
    pub fn mouse(&self) -> bool {
        self.app.mouse
    }

    /// Mouse reporting on or off.
    pub fn set_mouse(&mut self, on: bool) {
        self.app.mouse = on;
    }

    /// The current theme (`/theme` changes it).
    pub fn theme(&self) -> &Theme {
        &self.app.pal.theme
    }

    /// Use 24-bit colours (`true`) or the nearest of 256 (`false`). By default this follows
    /// the terminal's environment; an embedder that draws its own cells wants `true`.
    pub fn set_truecolor(&mut self, truecolor: bool) {
        self.app.pal.set_truecolor(truecolor);
        self.app.cache.clear();
        if let Some(page) = self.app.agent_page.as_mut() {
            page.cache.clear();
        }
    }

    /// Draw in ASCII (`true`) or Unicode. By default this follows the environment
    /// (`LOW_ASCII=1`, a locale that is not UTF-8).
    pub fn set_ascii(&mut self, ascii: bool) {
        self.app.ascii = ascii;
        self.app.cache.clear();
        if let Some(page) = self.app.agent_page.as_mut() {
            page.cache.clear();
        }
    }
}

/// The skills a session of `profile` in `cwd` offers, as its engine finds them: the
/// user's, a trusted project's, less `[skills] disabled`, those the profile names.
fn session_skills(
    paths: &low_core::config::Paths,
    cwd: &std::path::Path,
    profile: Option<&str>,
) -> Vec<low_types::SkillInfo> {
    use low_core::skills;
    let cfg = low_core::config::load_user(paths).unwrap_or_default();
    let trusted = low_core::project::Projects::load(paths).trusted(cwd);
    let found = skills::enabled(skills::discover(paths, cwd, trusted), &cfg.skills.disabled);
    let profile = low_core::profiles::find(paths, profile.unwrap_or(low_core::profiles::DEFAULT))
        .unwrap_or_default();
    skills::for_profile(&found, &profile)
        .into_iter()
        .map(|s| s.info)
        .collect()
}

pub async fn run(handle: EngineHandle, opts: TuiOptions) -> anyhow::Result<TuiExit> {
    run_with(handle, opts, RunExtras::default()).await
}

/// [`run`], with the providers that use the user's ChatGPT plan (see [`PlanAccount`]).
pub async fn run_with_plans(
    handle: EngineHandle,
    opts: TuiOptions,
    plans: Vec<PlanAccount>,
) -> anyhow::Result<TuiExit> {
    let extras = RunExtras {
        plans,
        ..Default::default()
    };
    run_with(handle, opts, extras).await
}

/// What [`run_with`] takes besides the engine and the options.
#[derive(Default)]
pub struct RunExtras {
    /// The providers that use the user's ChatGPT plan (see [`PlanAccount`]).
    pub plans: Vec<PlanAccount>,
    /// Mouse reporting at the start (`[ui] mouse`); `None`: on. `LOW_TUI_MOUSE=0` turns
    /// it off either way, and `/mouse` switches it.
    pub mouse: Option<bool>,
    /// Keeps Allow everything's confirmation ([`TuiSession::set_allow_all`]).
    pub allow_all: Option<Box<dyn AllowAll>>,
    /// Stages and plans attached files ([`TuiSession::set_files`]).
    pub files: Option<std::sync::Arc<dyn FileHost>>,
    /// Runs the settings area's effects ([`TuiSession::set_app_host`]).
    pub app_host: Option<std::sync::Arc<dyn AppHost>>,
    /// What the host sends the settings area later (`low_fx::Executor`'s sink).
    pub app_events: Option<tokio::sync::mpsc::UnboundedReceiver<low_view::app::AppAction>>,
    /// Does what needs the terminal put aside: the editor, `low setup`.
    pub requests: Option<Box<dyn Requests>>,
    /// Reads the plan accounts again each time Settings closes: a ChatGPT sign-in or
    /// sign-out there changes them ([`TuiSession::set_plan_accounts`]).
    pub plans_again: Option<Box<dyn FnMut() -> Vec<PlanAccount> + Send>>,
}

/// What the embedder does for the settings area with the terminal put aside (the
/// alternate screen left, the mouse off): open the editor, ask `low setup`'s questions.
pub trait Requests: Send {
    /// Do `request` (`Request::Edit` or `Request::Setup`); the words to say after, if any.
    fn handle(&mut self, request: Request) -> Option<String>;
}

impl AppHost for low_fx::Executor {
    fn run(&self, effect: low_view::app::Effect) -> Option<low_view::app::Outcome> {
        low_fx::Executor::run(self, effect)
    }

    fn project(&self) -> Option<low_types::ProjectId> {
        None
    }
}

/// Do what the settings area asked: copy (the clipboard, else OSC 52), open, show; the
/// editor and setup through `requests` with the terminal put aside. Returns the words for
/// the status line.
fn do_request(
    request: Request,
    session: &mut TuiSession,
    requests: &mut Option<Box<dyn Requests>>,
    terminal: &mut ratatui::DefaultTerminal,
) -> Option<String> {
    match request {
        Request::Copy(text) => {
            let copied = session
                .app
                .clipboard
                .as_mut()
                .is_some_and(|b| b.set_text(&text));
            if !copied {
                use std::io::Write;
                let mut out = std::io::stdout();
                let _ = out.write_all(clipboard::osc52(&text).as_bytes());
                let _ = out.flush();
            }
            Some("Copied".into())
        }
        Request::Open(url) => low_core::open::open_url(&url).err(),
        Request::Reveal(path) => low_core::open::reveal(&path).err(),
        Request::Link(_) => None,
        r @ (Request::Edit { .. } | Request::Setup) => {
            let Some(h) = requests.as_mut() else {
                return Some(low_view::words::NOT_BUILT.into());
            };
            let mouse = MOUSE_ON.load(std::sync::atomic::Ordering::SeqCst);
            set_mouse_reporting(false);
            ratatui::restore();
            let said = h.handle(r);
            *terminal = ratatui::init();
            let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableBracketedPaste);
            set_mouse_reporting(mouse);
            let _ = terminal.clear();
            said
        }
    }
}

/// Mouse reporting is on in the terminal now: the panic hook turns it off.
static MOUSE_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Turn mouse reporting on or off in the terminal, as `on` says.
fn set_mouse_reporting(on: bool) {
    use std::sync::atomic::Ordering;
    if MOUSE_ON.swap(on, Ordering::SeqCst) == on {
        return;
    }
    let _ = if on {
        crossterm::execute!(std::io::stdout(), mouse::EnableMouse::default())
    } else {
        crossterm::execute!(std::io::stdout(), mouse::DisableMouse)
    };
}

/// The terminal's focus reports (DECSET 1004) are on now, for the bell: the panic hook
/// turns them off.
static FOCUS_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Ask the terminal for focus reports, or stop, as `on` says (the bell's `unfocused`).
fn set_focus_reports(on: bool) {
    use std::sync::atomic::Ordering;
    if FOCUS_ON.swap(on, Ordering::SeqCst) == on {
        return;
    }
    let _ = if on {
        crossterm::execute!(std::io::stdout(), crossterm::event::EnableFocusChange)
    } else {
        crossterm::execute!(std::io::stdout(), crossterm::event::DisableFocusChange)
    };
}

/// Once per process, before ratatui's own hook restores the screen: a panic turns mouse
/// reporting, focus reports and bracketed paste off, which `ratatui::restore()` does not.
fn install_panic_hook() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if MOUSE_ON.swap(false, std::sync::atomic::Ordering::SeqCst) {
                let _ = crossterm::execute!(std::io::stdout(), mouse::DisableMouse);
            }
            if FOCUS_ON.swap(false, std::sync::atomic::Ordering::SeqCst) {
                let _ =
                    crossterm::execute!(std::io::stdout(), crossterm::event::DisableFocusChange);
            }
            let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableBracketedPaste);
            previous(info);
        }));
    });
}

/// Whether the environment allows mouse reporting: `LOW_TUI_MOUSE=0` does not.
pub fn mouse_allowed() -> bool {
    std::env::var("LOW_TUI_MOUSE").map_or(true, |v| v.trim() != "0")
}

/// Said once (a marker beside the preferences file) the first time the wheel is LOW's.
const MOUSE_NOTE: &str = "The wheel scrolls the chat. Hold Shift (Option in iTerm2) to select \
                          text; /mouse turns this off.";

/// [`run`], with the extras.
pub async fn run_with(
    handle: EngineHandle,
    opts: TuiOptions,
    extras: RunExtras,
) -> anyhow::Result<TuiExit> {
    let Some((snapshot, mut rx)) = handle.attach().await else {
        anyhow::bail!("the engine is not running");
    };
    let mut terminal = ratatui::init();
    install_panic_hook();
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableBracketedPaste);
    let cwd = PathBuf::from(&snapshot.session.cwd);
    let note_seen = opts.prefs_file.with_file_name("tui-mouse-note");
    let prefs_file = opts.prefs_file.clone();
    let intro = opts.intro;
    let mut session = TuiSession::new(&snapshot, opts);
    session.set_plan_accounts(extras.plans);
    session.configure(&low_core::config::Paths::resolve(), &cwd);
    session.set_mouse(extras.mouse.unwrap_or(true) && mouse_allowed());
    if let Some(hook) = extras.allow_all {
        session.set_allow_all(hook);
    }
    if let Some(files) = extras.files {
        session.set_files(files);
    }
    if let Some(host) = extras.app_host {
        session.set_app_host(host);
    }
    let mut app_events = extras.app_events;
    let mut requests = extras.requests;
    let mut plans_again = extras.plans_again;
    let mut settings_were_open = false;
    if let Some(board) = clipboard::system() {
        session.set_clipboard(board);
    }
    let mut staged = session.app.tray.take_receiver();
    if session.mouse() && !note_seen.exists() {
        if session.state().cells.is_empty() {
            session.app.welcome_note = Some(MOUSE_NOTE);
        } else {
            session.app.state.note(low_types::Level::Info, MOUSE_NOTE);
        }
        let _ = std::fs::write(&note_seen, "");
    }
    let mut events = EventStream::new();
    // The launch first, before the wheel is LOW's (a click in it would scroll).
    if intro
        && let Ok(size) = terminal.size()
        && session.start_intro(size.width, size.height)
    {
        // Played, or begun and skipped: either way not again this minor version.
        let version = env!("CARGO_PKG_VERSION");
        let _ = UiPrefs::mark_intro_seen(&prefs_file, version);
        session.app.prefs.intro_seen = Some(low_view::prefs::minor_version(version).into());
        if let Err(e) = play_intro(&mut terminal, &mut session, &mut events, &mut rx, &handle).await
        {
            set_mouse_reporting(false);
            let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableBracketedPaste);
            ratatui::restore();
            return Err(e);
        }
    }
    set_mouse_reporting(session.mouse());
    // The bell (plan-windows-shell 2.6): written to this terminal only, never drawn, so the
    // app's terminal view (which draws a `TuiSession` itself) never has it.
    let config_paths = low_core::config::Paths::resolve();
    let mut bell = bell::Bell::new(bell::configured(&config_paths));
    set_focus_reports(bell.wants_focus());
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let min_frame = Duration::from_millis(40);
    let mut last_draw = Instant::now() - min_frame;
    let mut dirty = true;
    // The sub-agent whose page is open: being found, then its events while it runs.
    let mut finding: Option<(String, Finding)> = None;
    let mut watched: Option<(String, tokio::sync::mpsc::UnboundedReceiver<Event>)> = None;

    let result: anyhow::Result<TuiExit> = loop {
        let settings_open = session.settings_open();
        if settings_were_open && !settings_open {
            // "Ring when a turn ends or waits" may have changed.
            bell.set(bell::configured(&config_paths));
            set_focus_reports(bell.wants_focus());
        }
        if settings_were_open
            && !settings_open
            && let Some(read) = plans_again.as_mut()
        {
            session.set_plan_accounts(read());
            dirty = true;
        }
        settings_were_open = settings_open;
        if dirty && last_draw.elapsed() >= min_frame {
            if let Err(e) = terminal.draw(|f| session.draw(f)) {
                break Err(e.into());
            }
            last_draw = Instant::now();
            dirty = false;
        }
        if let Some(exit) = session.exit() {
            break Ok(exit);
        }
        while let Some(r) = session.take_request() {
            if let Some(words) = do_request(r, &mut session, &mut requests, &mut terminal)
                && let Some(screen) = session.app.settings.as_mut()
            {
                screen.say(words);
            }
            dirty = true;
        }
        // A page closed stops following its sub-agent; one opened finds it (the engine's
        // live child, else its log).
        if session.take_agent_closed() {
            finding = None;
            watched = None;
        }
        if let Some(call) = session.take_agent_request() {
            watched = None;
            finding = None;
            match session.state().agents.get(&call).map(|e| e.node.clone()) {
                Some(node) => {
                    let engine = handle.clone();
                    let find: Finding =
                        Box::pin(async move { low_core::subagent::watch(&engine, &node).await });
                    finding = Some((call, find));
                }
                None => session.agent_opened(&call, AgentSource::Missing),
            }
            dirty = true;
        }
        tokio::select! {
            ev = events.next() => match ev {
                Some(Ok(TermEvent::Key(k))) if k.kind != KeyEventKind::Release => {
                    session.on_key(k, &handle);
                    // `/mouse` switches reporting.
                    set_mouse_reporting(session.mouse());
                    dirty = true;
                }
                Some(Ok(TermEvent::Mouse(m))) => {
                    session.on_mouse(m, &handle);
                    dirty = true;
                }
                Some(Ok(TermEvent::Paste(text))) => {
                    session.on_paste(&text);
                    dirty = true;
                }
                Some(Ok(TermEvent::Resize(_, _))) => dirty = true,
                Some(Ok(TermEvent::FocusGained)) => bell.focus(true),
                Some(Ok(TermEvent::FocusLost)) => bell.focus(false),
                Some(Ok(_)) => {}
                Some(Err(e)) => break Err(e.into()),
                None => break Ok(TuiExit::Quit),
            },
            ev = rx.recv() => match ev {
                Some(ev) => {
                    bell.set_title(session.state().session.title.clone());
                    let mut ring = bell.hear(&ev, Instant::now());
                    session.apply(&ev);
                    // Drain whatever else is queued before drawing.
                    while let Ok(more) = rx.try_recv() {
                        ring = ring.or(bell.hear(&more, Instant::now()));
                        session.apply(&more);
                    }
                    if let Some(r) = ring {
                        bell::ring(&r);
                    }
                    dirty = true;
                }
                None => break Ok(TuiExit::Quit),
            },
            Some((token, s)) = next_staged(&mut staged) => {
                session.app.on_staging(token, s);
                dirty = true;
            }
            Some(a) = next_app(&mut app_events) => {
                dirty |= session.on_app(a);
            }
            (call, found) = next_found(&mut finding) => {
                finding = None;
                let source = match found {
                    low_core::subagent::Watch::Live(snap, rx) => {
                        watched = Some((call.clone(), rx));
                        AgentSource::Live(snap)
                    }
                    low_core::subagent::Watch::Saved(snap) => AgentSource::Saved(snap),
                    low_core::subagent::Watch::NotStarted => AgentSource::NotStarted,
                    low_core::subagent::Watch::Missing => AgentSource::Missing,
                };
                session.agent_opened(&call, source);
                dirty = true;
            }
            ev = next_watched(&mut watched) => match ev {
                Some(ev) => {
                    if let Some((call, rx)) = watched.as_mut() {
                        session.agent_event(call, &ev);
                        while let Ok(more) = rx.try_recv() {
                            session.agent_event(call, &more);
                        }
                    }
                    dirty = true;
                }
                // Its engine stopped: what it showed last stays.
                None => watched = None,
            },
            _ = tick.tick(), if session.state().busy || dirty || session.settings_busy() || session.animating() || session.procs_ticking() => {
                if session.tick() {
                    dirty = true;
                }
            }
        }
    };

    set_mouse_reporting(false);
    set_focus_reports(false);
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableBracketedPaste);
    ratatui::restore();
    result
}

/// A sub-agent being found for its page (`low_core::subagent::watch`).
type Finding = std::pin::Pin<Box<dyn std::future::Future<Output = low_core::subagent::Watch>>>;

/// What was found for the page's sub-agent; never, while nothing is being found.
async fn next_found(
    finding: &mut Option<(String, Finding)>,
) -> (String, low_core::subagent::Watch) {
    match finding {
        Some((call, find)) => (call.clone(), find.await),
        None => std::future::pending().await,
    }
}

/// The next event of the sub-agent whose page is open; `None` once its engine stopped;
/// never, while none is followed.
async fn next_watched(
    watched: &mut Option<(String, tokio::sync::mpsc::UnboundedReceiver<Event>)>,
) -> Option<Event> {
    match watched {
        Some((_, rx)) => rx.recv().await,
        None => std::future::pending().await,
    }
}

/// The next action of the settings area's host; never, without a receiver.
async fn next_app(
    rx: &mut Option<tokio::sync::mpsc::UnboundedReceiver<low_view::app::AppAction>>,
) -> Option<low_view::app::AppAction> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

/// `low settings`: the settings area on its own, with no session, until it is closed
/// ([`TuiExit::Quit`]) or LOW restarts into a ready update ([`TuiExit::Restart`]; with no
/// session, it never waits).
pub async fn run_settings(
    host: std::sync::Arc<dyn AppHost>,
    mut events: tokio::sync::mpsc::UnboundedReceiver<low_view::app::AppAction>,
    opts: TuiOptions,
    target: Target,
    mut requests: Option<Box<dyn Requests>>,
) -> anyhow::Result<TuiExit> {
    let paths = low_core::config::Paths::resolve();
    let keys = low_core::config::load_user(&paths)
        .map(|c| c.keys)
        .unwrap_or_default();
    let keymap =
        low_view::keymap::Keymap::from_config(low_view::keymap::Platform::current(), &keys).0;
    let pal = style::Palette::new(opts.theme.clone());
    let chrome = Chrome {
        ascii: mark::ascii_from_env(|k| std::env::var(k).ok()),
        ..Chrome::default()
    };
    let mut screen = Screen::new(keymap, None);
    screen.open(target, host.as_ref());
    let mut terminal = ratatui::init();
    install_panic_hook();
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableBracketedPaste);
    let mouse = mouse_allowed()
        && low_core::config::load_user(&paths)
            .map(|c| c.ui.mouse)
            .unwrap_or(true);
    set_mouse_reporting(mouse);
    let mut term_events = EventStream::new();
    let mut board = clipboard::system();
    // Ticks only while something on screen runs (`Screen::busy`).
    let mut tick = tokio::time::interval(std::time::Duration::from_millis(125));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let result: anyhow::Result<TuiExit> = loop {
        // Drawn after every key, answer and resize; never while idle.
        if let Err(e) = terminal.draw(|f| {
            screen.draw(f, f.area(), &pal, &chrome);
            if let Some((x, y)) = screen.cursor() {
                f.set_cursor_position((x, y));
            }
        }) {
            break Err(e.into());
        }
        let reply = tokio::select! {
            ev = term_events.next() => match ev {
                Some(Ok(TermEvent::Key(k))) if k.kind != KeyEventKind::Release => {
                    screen.on_key(k, host.as_ref())
                }
                Some(Ok(TermEvent::Mouse(m))) => screen.on_mouse(m, host.as_ref()),
                Some(Ok(TermEvent::Paste(text))) => {
                    screen.on_paste(&text);
                    Reply::Stay
                }
                Some(Ok(_)) => Reply::Stay,
                Some(Err(e)) => break Err(e.into()),
                None => break Ok(TuiExit::Quit),
            },
            Some(a) = events.recv() => {
                screen.on_app(a, host.as_ref());
                Reply::Stay
            }
            _ = tick.tick(), if screen.busy() => {
                screen.tick(host.as_ref());
                Reply::Stay
            }
        };
        if screen.take_restart().is_some() && screen.restart(host.as_ref()) {
            break Ok(TuiExit::Restart);
        }
        match reply {
            Reply::Close => break Ok(TuiExit::Quit),
            Reply::Stay | Reply::Op(_) => {}
            Reply::Ask(Request::Copy(text)) => {
                if !board.as_mut().is_some_and(|b| b.set_text(&text)) {
                    use std::io::Write;
                    let _ = std::io::stdout().write_all(clipboard::osc52(&text).as_bytes());
                }
            }
            Reply::Ask(Request::Open(url)) => {
                if let Err(e) = low_core::open::open_url(&url) {
                    screen.say(e);
                }
            }
            Reply::Ask(Request::Reveal(path)) => {
                if let Err(e) = low_core::open::reveal(&path) {
                    screen.say(e);
                }
            }
            Reply::Ask(Request::Link(_)) => {}
            Reply::Ask(r @ (Request::Edit { .. } | Request::Setup)) => match requests.as_mut() {
                None => screen.say(low_view::words::NOT_BUILT.into()),
                Some(h) => {
                    set_mouse_reporting(false);
                    ratatui::restore();
                    let said = h.handle(r);
                    terminal = ratatui::init();
                    let _ = crossterm::execute!(
                        std::io::stdout(),
                        crossterm::event::EnableBracketedPaste
                    );
                    set_mouse_reporting(mouse);
                    let _ = terminal.clear();
                    screen.open(Target::Last, host.as_ref());
                    if let Some(w) = said {
                        screen.say(w);
                    }
                }
            },
        }
    };
    set_mouse_reporting(false);
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableBracketedPaste);
    ratatui::restore();
    result
}

/// The next report of a file's reader; never, without a receiver.
async fn next_staged(
    rx: &mut Option<tokio::sync::mpsc::UnboundedReceiver<(u64, Staging)>>,
) -> Option<(u64, Staging)> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

/// Play the launch until its last frame, a key, a paste, a click or a resize. A key other
/// than Esc, Enter and Space goes on to the message box; the engine's events are applied
/// as they come, so the interface the launch reveals is up to date.
async fn play_intro(
    terminal: &mut ratatui::DefaultTerminal,
    session: &mut TuiSession,
    events: &mut EventStream,
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<Event>,
    handle: &EngineHandle,
) -> anyhow::Result<()> {
    let Some(every) = session.intro_interval() else {
        return Ok(());
    };
    let start = Instant::now();
    let mut frames = tokio::time::interval(every);
    frames.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // The first tick is at once: the first frame is drawn before it.
    frames.tick().await;
    let mut engine_open = true;
    while session.intro_live() {
        terminal.draw(|f| session.draw(f))?;
        tokio::select! {
            ev = events.next() => match ev {
                Some(Ok(TermEvent::Key(k))) if k.kind != KeyEventKind::Release => {
                    session.on_key(k, handle);
                }
                Some(Ok(TermEvent::Paste(text))) => session.on_paste(&text),
                Some(Ok(TermEvent::Resize(_, _) | TermEvent::Mouse(_))) => session.end_intro(),
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(e.into()),
                None => session.end_intro(),
            },
            ev = rx.recv(), if engine_open => match ev {
                Some(ev) => {
                    session.apply(&ev);
                    while let Ok(more) = rx.try_recv() {
                        session.apply(&more);
                    }
                }
                // The main loop sees it closed and ends.
                None => engine_open = false,
            },
            _ = frames.tick() => {
                session.intro_at(start.elapsed());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{
        BlockKind, ContentBlock, ContextMeter, Decision, ItemId, Message, ModelRef, Origin,
        PermissionMode, Role, SessionId, SessionInfo, SessionStats, StopReason, TokenCount,
        ToolSummary, TranscriptItem, TurnStats,
    };
    use ratatui::{Terminal, backend::TestBackend};
    use std::cell::RefCell;

    fn snapshot() -> Snapshot {
        Snapshot {
            processes: Vec::new(),
            agents_off: None,
            agents: Vec::new(),
            inputs: None,
            profile: None,
            vision: None,
            session: SessionInfo {
                id: SessionId("t".into()),
                cwd: "/work/app".into(),
                title: None,
                created: "now".into(),
            },
            items: Vec::new(),
            live: None,
            pending: Vec::new(),
            meter: ContextMeter {
                window: 65_536,
                used: 18_200,
                cached_prefix: 17_900,
                warn_at: 40_000,
                compact_at: 50_000,
                ..Default::default()
            },
            todos: Vec::new(),
            changes: Vec::new(),
            pins: Vec::new(),
            queued: Vec::new(),
            mode: PermissionMode::Ask,
            model: ModelRef::new("local", "bonsai"),
            reasoning: None,
            reasoning_control: None,
            stats: SessionStats::default(),
            server: None,
            busy: false,
            problem: None,
            place: None,
            auto_allowed: None,
            modes: Vec::new(),
            billing: None,
            price: None,
        }
    }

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

    fn screen(term: &Terminal<TestBackend>) -> String {
        let buf = term.backend().buffer();
        let mut out = String::new();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                out.push_str(buf[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    /// Records what the interface sends to the engine.
    #[derive(Default)]
    struct Sent(RefCell<Vec<Op>>);

    impl OpSender for Sent {
        fn send(&self, op: Op) {
            self.0.borrow_mut().push(op);
        }
    }

    #[test]
    fn takes_over_a_state_mid_turn_and_carries_a_draft() {
        let mut state = low_view::AppState::new(&snapshot(), false);
        state.apply(&Event::TurnStarted { turn: 1 });
        let mut tui = TuiSession::from_state(state, options());
        assert!(tui.state().busy, "the turn goes on in the new view");
        assert_eq!(tui.draft(), "");
        tui.set_draft("half a\nmessage");
        assert_eq!(tui.draft(), "half a\nmessage");
        tui.on_key(key(KeyCode::Char('!')), &Sent::default());
        assert_eq!(tui.draft(), "half a\nmessage!", "the cursor is at the end");
        let mut term = Terminal::new(TestBackend::new(60, 12)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(screen(&term).contains("message!"), "{}", screen(&term));
    }

    /// A settings host that answers nothing and keeps what it was asked.
    #[derive(Default)]
    struct Quiet(std::sync::Mutex<Vec<low_view::app::Effect>>);

    impl AppHost for Quiet {
        fn run(&self, effect: low_view::app::Effect) -> Option<low_view::app::Outcome> {
            self.0.lock().unwrap().push(effect);
            None
        }
        fn project(&self) -> Option<low_types::ProjectId> {
            None
        }
    }

    impl Quiet {
        fn restarts(&self) -> usize {
            use low_view::app::settings::SettingsEffect;
            self.0
                .lock()
                .unwrap()
                .iter()
                .filter(|e| matches!(e, low_view::app::Effect::Settings(SettingsEffect::Restart)))
                .count()
        }
    }

    /// A session whose settings area has an update of LOW's own downloading as job 7.
    fn updating(host: &std::sync::Arc<Quiet>) -> TuiSession {
        use low_view::app::settings::{SettingsAction, SettingsJob, SettingsOutcome};
        use low_view::app::{AppAction, Outcome, UiAction};
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.set_app_host(host.clone());
        tui.open_settings(Target::Last);
        let info = low_types::UpdateInfo {
            current: "0.2.0".into(),
            latest: Some("0.3.0".into()),
            url: None,
            install: Some(low_types::InstallUpdate::Own {
                kind: low_types::InstallKind::Archive,
                asks_password: false,
            }),
        };
        tui.on_app(AppAction::Done(Outcome::Settings(
            SettingsOutcome::Updates(Ok(info)),
        )));
        tui.on_app(AppAction::Ui(UiAction::Settings(
            SettingsAction::StartUpdate,
        )));
        tui.on_app(AppAction::Done(Outcome::Settings(
            SettingsOutcome::JobStarted {
                id: low_types::JobId(7),
                job: SettingsJob::Update,
            },
        )));
        tui
    }

    fn job(id: u64, event: low_types::JobEvent) -> low_view::app::AppAction {
        low_view::app::AppAction::Host(low_types::AppEvent::Job {
            id: low_types::JobId(id),
            event,
        })
    }

    fn ready() -> low_types::JobEvent {
        low_types::JobEvent::Finished {
            ok: true,
            message: String::new(),
            data: Some(serde_json::json!({"version": "0.3.0"})),
        }
    }

    #[test]
    fn a_ready_update_restarts_when_nothing_waits() {
        let host = std::sync::Arc::new(Quiet::default());
        let mut tui = updating(&host);
        assert_eq!(tui.exit(), None);
        tui.on_app(job(7, ready()));
        assert_eq!(tui.exit(), Some(TuiExit::Restart));
        assert_eq!(host.restarts(), 1, "the host was told");
    }

    #[test]
    fn a_closed_settings_area_follows_the_update_and_waits_for_a_draft() {
        use low_view::app::settings::{SettingsAction, UpdatePhase};
        use low_view::app::{AppAction, UiAction};
        let host = std::sync::Arc::new(Quiet::default());
        let mut tui = updating(&host);
        tui.close_settings();
        assert!(!tui.settings_open());
        tui.on_app(job(
            7,
            low_types::JobEvent::Progress {
                done: 1,
                total: 2,
                note: "download".into(),
                rate: None,
            },
        ));
        // Text in the message box: the ready update waits for "Restart now".
        tui.set_draft("half a message");
        tui.on_app(job(7, ready()));
        assert_eq!(tui.exit(), None);
        assert_eq!(host.restarts(), 0);

        // Settings opened again shows it ready, and "Restart now" does not wait.
        tui.open_settings(Target::Last);
        let phase = tui
            .app
            .settings
            .as_ref()
            .unwrap()
            .model()
            .settings
            .update
            .clone();
        assert_eq!(
            phase,
            UpdatePhase::Ready {
                version: "0.3.0".into(),
                command: None
            }
        );
        tui.on_app(AppAction::Ui(UiAction::Settings(
            SettingsAction::RestartToUpdate,
        )));
        assert_eq!(tui.exit(), Some(TuiExit::Restart));
        assert_eq!(host.restarts(), 1);
    }

    #[test]
    fn a_ready_update_waits_while_a_turn_runs() {
        let host = std::sync::Arc::new(Quiet::default());
        let mut tui = updating(&host);
        tui.apply(&Event::TurnStarted { turn: 1 });
        tui.on_app(job(7, ready()));
        assert_eq!(tui.exit(), None);
        assert_eq!(host.restarts(), 0);
    }

    /// A transcript of `n` numbered notices.
    fn long(n: usize) -> TuiSession {
        let mut tui = TuiSession::new(&snapshot(), options());
        for i in 0..n {
            tui.apply(&Event::Notice {
                level: low_types::Level::Info,
                text: format!("line {i}"),
            });
        }
        tui
    }

    fn wheel(kind: MouseEventKind) -> MouseEvent {
        MouseEvent {
            kind,
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        }
    }

    #[test]
    fn the_wheel_scrolls_and_never_touches_the_draft() {
        let mut tui = long(100);
        let mut term = Terminal::new(TestBackend::new(60, 20)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        tui.set_draft("half a message");
        let sent = Sent::default();
        tui.on_mouse(wheel(MouseEventKind::ScrollUp), &sent);
        tui.on_mouse(wheel(MouseEventKind::ScrollUp), &sent);
        term.draw(|f| tui.draw(f)).unwrap();
        let v = tui.transcript_view();
        assert!(!v.following);
        assert_eq!(v.below, 2 * mouse::WHEEL_LINES as usize);
        assert!(
            screen(&term).contains("↓ 6 lines below · End"),
            "{}",
            screen(&term)
        );
        tui.on_scroll(1);
        tui.on_mouse(wheel(MouseEventKind::ScrollDown), &sent);
        term.draw(|f| tui.draw(f)).unwrap();
        assert_eq!(tui.transcript_view().below, 2);
        assert!(screen(&term).contains("↓ 2 lines below"));
        tui.on_scroll(10);
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(tui.transcript_view().following, "back at the end");
        assert!(!screen(&term).contains("below · End"));
        assert_eq!(tui.draft(), "half a message");
        assert!(sent.0.borrow().is_empty());
    }

    #[test]
    fn slash_mouse_switches_reporting() {
        let mut tui = TuiSession::new(&snapshot(), options());
        assert!(tui.mouse(), "on by default (D11)");
        for (line, on) in [
            ("/mouse", false),
            ("/mouse", true),
            ("/mouse off", false),
            ("/mouse on", true),
        ] {
            tui.set_draft(line);
            tui.on_key(key(KeyCode::Enter), &Sent::default());
            assert_eq!(tui.mouse(), on, "{line}");
        }
        // The command menu lists it as its name is typed.
        tui.set_draft("/mo");
        let mut term = Terminal::new(TestBackend::new(100, 20)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(screen(&term).contains("/mouse"), "{}", screen(&term));
    }

    #[test]
    fn a_click_on_the_label_follows_the_end() {
        let mut tui = long(100);
        let mut term = Terminal::new(TestBackend::new(60, 20)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        tui.on_scroll(-30);
        term.draw(|f| tui.draw(f)).unwrap();
        let v = tui.transcript_view();
        assert_eq!(v.below, 30);
        let row = v.area.y + v.area.height - 1;
        let click = |column| MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row,
            modifiers: KeyModifiers::NONE,
        };
        // Beside the label: nothing.
        tui.on_mouse(click(0), &Sent::default());
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(!tui.transcript_view().following);
        tui.on_mouse(click(v.area.width - 4), &Sent::default());
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(tui.transcript_view().following);
        assert!(screen(&term).contains("line 99"));
    }

    /// New lines do not move a window that was scrolled up; the label counts them.
    #[test]
    fn a_held_window_does_not_drift() {
        let mut tui = long(100);
        let mut term = Terminal::new(TestBackend::new(60, 20)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        tui.on_scroll(-20);
        term.draw(|f| tui.draw(f)).unwrap();
        let before = tui.transcript_view();
        let top = screen(&term).lines().nth(1).unwrap().to_string();
        for i in 0..50 {
            tui.apply(&Event::Notice {
                level: low_types::Level::Info,
                text: format!("more {i}"),
            });
        }
        term.draw(|f| tui.draw(f)).unwrap();
        let after = tui.transcript_view();
        assert_eq!(after.top, before.top);
        assert_eq!(after.below, before.below + 50);
        assert_eq!(screen(&term).lines().nth(1).unwrap(), top);
        // End follows; so does sending a message.
        tui.on_key(key(KeyCode::End), &Sent::default());
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(tui.transcript_view().following);
        tui.on_scroll(-5);
        tui.set_draft("next");
        tui.on_key(key(KeyCode::Enter), &Sent::default());
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(tui.transcript_view().following);
    }

    /// Only the window's lines are drawn, whatever the transcript's length.
    #[test]
    fn only_the_window_is_copied() {
        let mut tui = long(5000);
        let mut term = Terminal::new(TestBackend::new(60, 20)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        assert_eq!(tui.transcript_view().total, 5000);
        assert!(screen(&term).contains("line 4999"));
        tui.on_scroll(-4000);
        term.draw(|f| tui.draw(f)).unwrap();
        let v = tui.transcript_view();
        assert_eq!(v.top, 5000 - 4000 - v.area.height as usize);
        assert!(screen(&term).contains(&format!("line {}", v.top)));
    }

    /// The arrows in an empty box scroll while a turn runs, so a terminal that sends the
    /// wheel as arrows scrolls; with text typed they walk the history and keep it.
    #[test]
    fn arrows_scroll_an_empty_box_while_a_turn_runs() {
        let mut tui = long(100);
        let sent = Sent::default();
        tui.set_draft("an earlier message");
        tui.on_key(key(KeyCode::Enter), &sent);
        let mut term = Terminal::new(TestBackend::new(60, 20)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        tui.apply(&Event::TurnStarted { turn: 1 });
        tui.on_key(key(KeyCode::Up), &sent);
        tui.on_key(key(KeyCode::Up), &sent);
        term.draw(|f| tui.draw(f)).unwrap();
        assert_eq!(tui.transcript_view().below, 2);
        assert_eq!(tui.draft(), "");
        tui.set_draft("typed");
        tui.on_key(key(KeyCode::Up), &sent);
        assert_eq!(tui.draft(), "an earlier message");
        tui.on_key(key(KeyCode::Down), &sent);
        assert_eq!(tui.draft(), "typed");
    }

    #[test]
    fn draws_a_conversation() {
        let mut tui = TuiSession::new(&snapshot(), options());
        let item = |origin, m| TranscriptItem {
            id: ItemId(1),
            epoch: 0,
            turn: 1,
            origin,
            message: m,
            tokens: TokenCount::default(),
            shown: Default::default(),
        };
        tui.apply(&Event::ItemCommitted(item(
            Origin::User,
            Message::user_text("list the rust files"),
        )));
        tui.apply(&Event::TurnStarted { turn: 1 });
        tui.apply(&Event::ToolStarted {
            call: "c1".into(),
            name: "glob".into(),
            title: "glob *.rs".into(),
            label: None,
        });
        tui.apply(&Event::ToolFinished {
            call: "c1".into(),
            summary: ToolSummary {
                ok: true,
                title: "glob *.rs".into(),
                detail: Some("3 files".into()),
                tokens: 18,
                ..Default::default()
            },
        });
        tui.apply(&Event::BlockStart {
            index: 0,
            kind: BlockKind::Text,
            note: false,
        });
        tui.apply(&Event::TextDelta {
            index: 0,
            text: "Found **3** files:\n\n- main.rs\n- lib.rs".into(),
        });
        tui.apply(&Event::ItemCommitted(item(
            Origin::Assistant,
            Message::new(
                Role::Assistant,
                vec![ContentBlock::Text {
                    text: "Found **3** files:\n\n- main.rs\n- lib.rs".into(),
                }],
            ),
        )));
        tui.apply(&Event::TurnFinished {
            reason: StopReason::EndTurn,
            stats: TurnStats::default(),
        });

        let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        // 80 x 24: the medium mark, "low" and the model beside it.
        let mark = if tui.app.ascii {
            " (======)       low"
        } else {
            " ⠺⠿⠿⠿⠿⠗     low"
        };
        assert!(s.starts_with(&format!("{mark}  local/bonsai")), "{s}");
        assert!(s.contains("local/bonsai"), "{s}");
        assert!(s.contains(" ask "), "{s}");
        assert!(s.contains("› list the rust files"), "{s}");
        // The call is a finished step: one line, titled from it, folded.
        assert!(s.contains("  ○ Explored 1 search"), "{s}");
        assert!(s.contains("1 action"), "{s}");
        assert!(!s.contains("glob *.rs"), "{s}");
        assert!(s.contains("● Found 3 files:"), "{s}");
        assert!(s.contains("• main.rs"), "{s}");
        assert!(s.contains("18.2K/65.5K"), "{s}");
        // After a turn the line says its tokens; before one, what the server holds.
        assert!(s.contains("18.2K/65.5K 28% · input "), "{s}");
    }

    /// The header's mark: the bars from the brand, the light by state, ASCII on request;
    /// Allow everything in reverse warning.
    #[test]
    fn the_header_mark_lights_up() {
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.app.ascii = false;
        let mut term = Terminal::new(TestBackend::new(80, 12)).unwrap();
        let header = |tui: &mut TuiSession, term: &mut Terminal<TestBackend>| {
            term.draw(|f| tui.draw(f)).unwrap();
            let buf = term.backend().buffer().clone();
            (screen(term).lines().next().unwrap().to_string(), buf)
        };
        let (h, buf) = header(&mut tui, &mut term);
        assert!(h.starts_with(" ⠭⠭⠭⠤⠤◦ low "), "{h}");
        let pal = &tui.app.pal;
        assert_eq!(buf[(6, 0)].fg, pal.muted().fg.unwrap());
        tui.apply(&Event::TurnStarted { turn: 1 });
        let (h, buf) = header(&mut tui, &mut term);
        assert!(h.starts_with(" ⠭⠭⠭⠤⠤● low "), "{h}");
        assert_eq!(buf[(6, 0)].fg, tui.app.pal.accent().fg.unwrap());
        tui.apply(&Event::TurnFinished {
            reason: StopReason::Other {
                detail: "the server went away".into(),
            },
            stats: TurnStats::default(),
        });
        let (_, buf) = header(&mut tui, &mut term);
        assert_eq!(buf[(6, 0)].fg, tui.app.pal.error().fg.unwrap());
        tui.app.ascii = true;
        tui.apply(&Event::ModeChanged {
            mode: PermissionMode::AllowAll,
        });
        let (h, buf) = header(&mut tui, &mut term);
        assert!(h.starts_with(" =-* low "), "{h}");
        assert!(h.ends_with(" ALLOW ALL "), "{h}");
        let chip = &buf[(75, 0)];
        assert_eq!(chip.fg, tui.app.pal.warning().fg.unwrap());
        assert!(chip.modifier.contains(ratatui::style::Modifier::REVERSED));
        // The composer's border too.
        let border = &buf[(0, 8)];
        assert_eq!(border.symbol(), "┌", "{}", screen(&term));
        assert_eq!(border.fg, tui.app.pal.warning().fg.unwrap());
    }

    /// A grant that is more than a pattern says what it covers, and the line above it how
    /// long it can last.
    #[test]
    fn the_approval_prompt_says_what_a_session_grant_covers() {
        use low_types::ApprovalScope::{Once, Rule};
        let why = "For this session at most: runs outside the sandbox";
        let mut term = Terminal::new(TestBackend::new(100, 24)).unwrap();
        for (id, rule, words) in [
            (
                1,
                "bash-outside(npm install*)",
                "[a] Allow npm install outside the sandbox for this session",
            ),
            (
                2,
                "bash-exact(git push --force)",
                "[a] Allow this command for this session",
            ),
            (
                3,
                "read(/srv/data/**)",
                "[a] Allow reading /srv/data for this session",
            ),
        ] {
            let mut tui = TuiSession::new(&snapshot(), options());
            tui.apply(&approval(id, vec![Once, Rule], &[rule], Some(why)));
            term.draw(|f| tui.draw(f)).unwrap();
            let s = screen(&term);
            assert!(s.contains(words), "{rule}: {s}");
            assert!(s.contains(why), "{rule}: {s}");
            assert!(s.contains("[y] once   [a] this pattern   [n] no"), "{s}");
        }
    }

    fn approval(
        id: u64,
        scopes: Vec<low_types::ApprovalScope>,
        rules: &[&str],
        why: Option<&str>,
    ) -> Event {
        Event::ApprovalRequested(low_types::ApprovalRequest {
            id: low_types::RequestId(id),
            call: low_types::ToolCall {
                id: format!("c{id}"),
                name: "bash".into(),
                input: Default::default(),
            },
            title: "bash cargo test".into(),
            label: None,
            kind: low_types::ToolKind::Execute,
            preview: Some("cargo test".into()),
            preview_kind: low_types::PreviewKind::Command,
            risk: Vec::new(),
            suggested_rule: rules.first().map(|r| r.to_string()),
            scopes,
            rules: rules.iter().map(|r| r.to_string()).collect(),
            why: why.map(String::from),
            agent: None,
        })
    }

    /// `y` once, `a` the request's rules for the session, `t` the whole tool when offered;
    /// the line under the prompt says what `a` grants, or why only once.
    #[test]
    fn the_approval_prompt_offers_its_scopes() {
        use low_types::ApprovalScope::{Once, Project, Rule, Tool};
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.apply(&approval(
            1,
            vec![Once, Rule, Tool, Project],
            &["bash(cargo test*)"],
            None,
        ));
        let mut term = Terminal::new(TestBackend::new(100, 24)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        assert!(
            s.contains("[a] allows bash(cargo test*) for this session"),
            "{s}"
        );
        assert!(
            s.contains("[y] once   [a] this pattern   [t] every bash call this session   [n] no"),
            "{s}"
        );
        let sent = Sent::default();
        tui.on_key(key(KeyCode::Char('t')), &sent);
        assert!(matches!(
            sent.0.borrow()[..],
            [Op::Approval {
                decision: Decision::AllowTool,
                ..
            }]
        ));

        // A risk: only once, and the reason.
        tui.apply(&approval(
            2,
            vec![Once],
            &[],
            Some("Asked every time: runs as administrator"),
        ));
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        assert!(s.contains("Asked every time: runs as administrator"), "{s}");
        assert!(
            !s.contains("[a] this pattern") && !s.contains("[t] every"),
            "{s}"
        );
        let sent = Sent::default();
        tui.on_key(key(KeyCode::Char('a')), &sent);
        tui.on_key(key(KeyCode::Char('t')), &sent);
        assert!(sent.0.borrow().is_empty(), "not offered");
        tui.on_key(key(KeyCode::Char('y')), &sent);
        assert!(matches!(
            sent.0.borrow()[..],
            [Op::Approval {
                decision: Decision::AllowOnce,
                ..
            }]
        ));

        // No rule: once or the whole tool.
        tui.apply(&approval(3, vec![Once, Tool], &[], None));
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        assert!(s.contains("[t] allows every bash call this session"), "{s}");
        let sent = Sent::default();
        tui.on_key(key(KeyCode::Char('a')), &sent);
        assert!(sent.0.borrow().is_empty());
        tui.on_key(key(KeyCode::Char('n')), &sent);
        assert!(matches!(
            sent.0.borrow()[..],
            [Op::Approval {
                decision: Decision::Deny { .. },
                ..
            }]
        ));

        // An older engine's request (no scopes): `a` as before.
        tui.apply(&approval(4, Vec::new(), &["bash(cargo test*)"], None));
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(screen(&term).contains("[a] always (bash(cargo test*))"));
        let sent = Sent::default();
        tui.on_key(key(KeyCode::Char('t')), &sent);
        tui.on_key(key(KeyCode::Char('a')), &sent);
        assert!(matches!(
            sent.0.borrow()[..],
            [Op::Approval {
                decision: Decision::AllowSession,
                ..
            }]
        ));
    }

    /// Keeps confirmations in memory.
    #[derive(Clone, Default)]
    struct Confirmations {
        acked: std::sync::Arc<std::sync::atomic::AtomicBool>,
        sandbox: bool,
        fail: bool,
    }

    impl AllowAll for Confirmations {
        fn info(&self) -> Result<low_types::AllowAllInfo, String> {
            if self.fail {
                return Err("unknown project".into());
            }
            Ok(low_types::AllowAllInfo {
                acked: self.acked.load(std::sync::atomic::Ordering::SeqCst),
                sandbox: self.sandbox,
                network: false,
                ask_rules: vec!["bash(git push*)".into(), "fetch".into()],
                deny_rules: vec!["read(~/.aws/**)".into()],
            })
        }
        fn confirm(&self) -> Result<(), String> {
            self.acked.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
    }

    fn allow_all_mode() -> Op {
        Op::SetMode {
            mode: PermissionMode::AllowAll,
        }
    }

    /// `/mode allow-all`: the confirmation first, once per project; `y` keeps it and asks
    /// the engine for the mode; anything else, Enter too, cancels.
    #[test]
    fn allow_everything_is_confirmed_once_with_its_three_lines() {
        let hook = Confirmations {
            sandbox: true,
            ..Default::default()
        };
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.set_allow_all(Box::new(hook.clone()));
        let sent = Sent::default();
        tui.set_draft("/mode allow-all");
        tui.on_key(key(KeyCode::Enter), &sent);
        assert!(sent.0.borrow().is_empty(), "not before the confirmation");
        let mut term = Terminal::new(TestBackend::new(110, 30)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        for words in [
            "Allow everything in app?",
            "LOW will edit files and run commands in this session without asking.",
            "Sandbox on: commands start inside it and can write only inside this project and \
             cannot use the",
            "network. One the sandbox stops may run again outside it without asking, unless it reads",
            "credentials, runs as administrator or runs what LOW cannot read.",
            "Still asked: erasing a disk or your home folder; your 2 \"ask first\" rules.",
            "Still blocked: keys and credentials; your deny rules.",
            "It lasts until you change the mode or this session closes. It is never a default.",
            "[y] allow everything",
        ] {
            assert!(s.contains(words), "{words}\n{s}");
        }
        // Enter is Cancel.
        tui.on_key(key(KeyCode::Enter), &sent);
        assert!(sent.0.borrow().is_empty());
        assert!(!hook.acked.load(std::sync::atomic::Ordering::SeqCst));
        tui.set_draft("/mode allow-all");
        tui.on_key(key(KeyCode::Enter), &sent);
        tui.on_key(key(KeyCode::Char('y')), &sent);
        assert!(hook.acked.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(*sent.0.borrow(), [allow_all_mode()]);
        // Confirmed in this project: no confirmation the next time.
        tui.apply(&Event::ModeChanged {
            mode: PermissionMode::Ask,
        });
        tui.set_draft("/mode allow-all");
        tui.on_key(key(KeyCode::Enter), &sent);
        assert_eq!(*sent.0.borrow(), [allow_all_mode(), allow_all_mode()]);
        // Shift+Tab leaves it for Ask.
        tui.apply(&Event::ModeChanged {
            mode: PermissionMode::AllowAll,
        });
        tui.on_key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT), &sent);
        assert_eq!(
            sent.0.borrow().last(),
            Some(&Op::SetMode {
                mode: PermissionMode::Ask
            })
        );
    }

    /// A session opened with the sandbox off says so beside its mode and in the Allow
    /// everything confirmation, although Settings has it on now (the hook says so).
    #[test]
    fn the_session_says_its_own_sandbox_not_settings() {
        let mut snap = snapshot();
        let id = format!("tui-own-sandbox-{}", std::process::id());
        snap.session.id = SessionId(id.clone());
        let d = std::env::temp_dir().join(&id);
        let home = d.clone();
        let paths = low_core::config::Paths::from_env(
            move |k| (k == "LOW_HOME").then(|| home.clone()),
            None,
        );
        let off = low_core::sandbox::for_session(
            &low_core::config::Config::default(),
            &paths,
            &d,
            &d.join(&id),
            &[],
        );
        let mut tui = TuiSession::new(&snap, options());
        tui.set_allow_all(Box::new(Confirmations {
            sandbox: true,
            ..Default::default()
        }));
        let mut term = Terminal::new(TestBackend::new(110, 30)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(
            screen(&term).contains("● ask sandbox off"),
            "{}",
            screen(&term)
        );
        tui.set_draft("/mode allow-all");
        tui.on_key(key(KeyCode::Enter), &Sent::default());
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        assert!(
            s.contains("Sandbox off: commands can change anything you can."),
            "{s}"
        );
        assert!(!s.contains("Sandbox on"), "{s}");
        drop(off);
    }

    #[test]
    fn allow_everything_without_the_sandbox_or_a_hook() {
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.set_allow_all(Box::new(Confirmations::default()));
        tui.set_draft("/mode allow-all");
        tui.on_key(key(KeyCode::Enter), &Sent::default());
        let mut term = Terminal::new(TestBackend::new(110, 30)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(
            screen(&term).contains("Sandbox off: commands can change anything you can."),
            "{}",
            screen(&term)
        );
        // A hook that cannot tell: said, and nothing changes.
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.set_allow_all(Box::new(Confirmations {
            fail: true,
            ..Default::default()
        }));
        let sent = Sent::default();
        tui.set_draft("/mode allow-all");
        tui.on_key(key(KeyCode::Enter), &sent);
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(screen(&term).contains("Allow everything: unknown project"));
        assert!(sent.0.borrow().is_empty());
        // No hook: the confirmation in general words, then the engine decides.
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.set_draft("/mode allow-all");
        tui.on_key(key(KeyCode::Enter), &sent);
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(screen(&term).contains("Allow everything in app?"));
        tui.on_key(key(KeyCode::Char('y')), &sent);
        assert_eq!(*sent.0.borrow(), [allow_all_mode()]);
    }

    fn item(origin: Origin, message: Message) -> TranscriptItem {
        TranscriptItem {
            id: ItemId(1),
            epoch: 0,
            turn: 1,
            origin,
            message,
            tokens: TokenCount::default(),
            shown: Default::default(),
        }
    }

    fn tool(tui: &mut TuiSession, call: &str, title: &str, label: Option<&str>, done: bool) {
        tui.apply(&Event::ToolStarted {
            call: call.into(),
            name: title.split(' ').next().unwrap().into(),
            title: title.into(),
            label: label.map(String::from),
        });
        if done {
            tui.apply(&Event::ToolFinished {
                call: call.into(),
                summary: ToolSummary {
                    ok: true,
                    title: title.into(),
                    detail: Some("exit 0".into()),
                    ..Default::default()
                },
            });
        }
    }

    fn note(tui: &mut TuiSession, index: u32, text: &str) {
        tui.apply(&Event::BlockStart {
            index,
            kind: BlockKind::Thinking,
            note: true,
        });
        tui.apply(&Event::ThinkingDelta {
            index,
            text: text.into(),
        });
    }

    /// A progress note titles the step of the calls after it; the live step shows its
    /// last three trace rows, quiet, with a command's label as its verb; a finished one
    /// folds to its line.
    #[test]
    fn steps_title_quiet_tool_rows_and_fold() {
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.apply(&Event::ItemCommitted(item(
            Origin::User,
            Message::user_text("fix the parser test"),
        )));
        tui.apply(&Event::TurnStarted { turn: 1 });
        note(
            &mut tui,
            0,
            "Checking the lexer's comment handling. It may drop tokens.",
        );
        for (n, title) in [
            "read src/lexer.rs",
            "grep comment src",
            "read src/token.rs",
            "glob src/*.rs",
        ]
        .iter()
        .enumerate()
        {
            tool(&mut tui, &format!("c{n}"), title, None, true);
        }
        tool(
            &mut tui,
            "c9",
            "bash cargo test parser",
            Some("Run the parser tests"),
            false,
        );
        let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        assert!(
            s.contains("  ● Checking the lexer's comment handling"),
            "{s}"
        );
        assert!(s.contains("live"), "{s}");
        // The note says more than its title: shown whole while the step is live.
        assert!(s.contains("It may drop tokens."), "{s}");
        // The last three rows only.
        assert!(!s.contains("src/lexer.rs"), "{s}");
        assert!(s.contains("  │ ✓ read  src/token.rs · exit 0"), "{s}");
        assert!(s.contains("  │ ✓ glob  src/*.rs"), "{s}");
        assert!(
            // While the turn runs, the running row's mark turns: its first frame.
            s.contains("  │ ⣾ Run the parser tests  cargo test parser"),
            "{s}"
        );
        // The trace is quiet.
        let quiet = tui.app.pal.quiet().fg;
        let row = s.lines().position(|l| l.contains("src/token.rs")).unwrap();
        let col = s
            .lines()
            .nth(row)
            .unwrap()
            .chars()
            .position(|c| c == 's')
            .unwrap();
        assert_eq!(
            term.backend().buffer()[(col as u16, row as u16)].fg,
            quiet.unwrap()
        );

        // Done: the step folds to its line, with its meta.
        tui.apply(&Event::ToolFinished {
            call: "c9".into(),
            summary: ToolSummary {
                ok: true,
                title: "bash cargo test parser".into(),
                elapsed_ms: 8000,
                ..Default::default()
            },
        });
        tui.apply(&Event::BlockStart {
            index: 1,
            kind: BlockKind::Text,
            note: false,
        });
        tui.apply(&Event::TextDelta {
            index: 1,
            text: "The comment token came after the newline.".into(),
        });
        tui.apply(&Event::TurnFinished {
            reason: StopReason::EndTurn,
            stats: TurnStats::default(),
        });
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        assert!(
            s.contains("  ○ Checking the lexer's comment handling"),
            "{s}"
        );
        assert!(s.contains("5 actions · 0:08"), "{s}");
        assert!(!s.contains("│ ✓"), "folded: {s}");
        assert!(!s.contains("It may drop tokens."), "{s}");
        assert!(
            s.contains("The comment token came after the newline."),
            "{s}"
        );
        // Ctrl+O opens the last call wherever it is.
        tui.on_key(
            KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL),
            &Sent::default(),
        );
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(
            screen(&term).contains("│ ✓ Run the parser tests"),
            "{}",
            screen(&term)
        );
    }

    /// Text before calls stays prose and titles their step; calls with no narration are
    /// titled from what they did; a failed step's node is a cross.
    #[test]
    fn steps_without_notes_and_a_failed_step() {
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.apply(&Event::TurnStarted { turn: 1 });
        tui.apply(&Event::ItemCommitted(item(
            Origin::Assistant,
            Message::new(
                Role::Assistant,
                vec![ContentBlock::Text {
                    text: "I'll look at the **lexer** first. Then the tests.".into(),
                }],
            ),
        )));
        tool(&mut tui, "c1", "read src/lexer.rs", None, true);
        tui.apply(&Event::ToolStarted {
            call: "c2".into(),
            name: "bash".into(),
            title: "bash cargo test".into(),
            label: None,
        });
        tui.apply(&Event::ToolFinished {
            call: "c2".into(),
            summary: ToolSummary {
                ok: false,
                title: "bash cargo test".into(),
                detail: Some("exit 101".into()),
                ..Default::default()
            },
        });
        tui.apply(&Event::TurnFinished {
            reason: StopReason::EndTurn,
            stats: TurnStats::default(),
        });
        let mut term = Terminal::new(TestBackend::new(90, 20)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        assert!(
            s.contains("● I'll look at the lexer first. Then the tests."),
            "{s}"
        );
        // The step is titled from its calls: the prose above already says its sentence.
        assert!(s.contains("  ✗ Explored 1 file, ran cargo test"), "{s}");
        assert!(s.contains("2 actions"), "{s}");
        let row = s.lines().position(|l| l.contains("  ✗ Explored")).unwrap();
        assert_eq!(
            term.backend().buffer()[(2, row as u16)].fg,
            tui.app.pal.error_quiet().fg.unwrap()
        );
    }

    /// The approval card asks in the command's label when it has one.
    #[test]
    fn a_labelled_command_asks_in_its_words() {
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.apply(&Event::TurnStarted { turn: 1 });
        tool(
            &mut tui,
            "c1",
            "bash cargo test",
            Some("Run the parser tests"),
            false,
        );
        tui.apply(&approval(1, Vec::new(), &[], None));
        let mut term = Terminal::new(TestBackend::new(100, 24)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        assert!(s.contains(" Run the parser tests? "), "{s}");
        assert!(s.contains("$ cargo test"), "{s}");
        assert!(
            s.contains("│ ◆ Run the parser tests  cargo test · waiting for approval"),
            "{s}"
        );
    }

    /// The status line says how much of the last turn's prompt was cached.
    #[test]
    fn the_status_line_says_the_cached_share() {
        let mut tui = TuiSession::new(&snapshot(), options());
        let mut term = Terminal::new(TestBackend::new(100, 12)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(status_line(&term).contains(" · cached 17.9K"));
        tui.apply(&Event::TurnStarted { turn: 1 });
        tui.apply(&Event::TurnFinished {
            reason: StopReason::EndTurn,
            stats: TurnStats {
                cached_pct: Some(97),
                ..Default::default()
            },
        });
        term.draw(|f| tui.draw(f)).unwrap();
        let status = status_line(&term);
        assert!(
            status.contains("18.2K/65.5K 28% · input 0 · output 0 · 97 % cached"),
            "{status}"
        );
        assert!(!status.contains("cached 17.9K"), "{status}");
    }

    /// A local model that has not loaded says so until a message loads it; the load shows
    /// its stage and time left, as the apps' load sequence does.
    #[test]
    fn a_local_model_not_loaded_says_so_and_its_load_shows_the_time_left() {
        let mut snap = snapshot();
        snap.place = Some(low_types::ModelPlace::Local);
        let mut tui = TuiSession::new(&snap, options());
        let mut term = Terminal::new(TestBackend::new(140, 12)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(
            screen(&term).contains(low_view::format::NOT_LOADED),
            "{}",
            screen(&term)
        );

        tui.apply(&Event::TurnStarted { turn: 1 });
        tui.apply(&Event::Server(low_types::ServerEvent::Loading {
            model: "bonsai".into(),
        }));
        tui.apply(&Event::Server(low_types::ServerEvent::Stage {
            stage: low_types::LoadStage::Weights,
            progress: Some(0.4),
            eta_ms: Some(3_000),
        }));
        term.draw(|f| tui.draw(f)).unwrap();
        let all = screen(&term);
        assert!(all.contains("Loading bonsai · about 3 s left"), "{all}");
        assert!(!all.contains("Not loaded"), "{all}");

        tui.apply(&Event::Server(low_types::ServerEvent::Ready {
            ctx: 4096,
            port: 1,
        }));
        tui.apply(&Event::TurnFinished {
            reason: StopReason::EndTurn,
            stats: TurnStats::default(),
        });
        term.draw(|f| tui.draw(f)).unwrap();
        let all = screen(&term);
        assert!(
            !all.contains("Not loaded") && !all.contains("Loading"),
            "{all}"
        );

        // A server that already runs: nothing to say.
        snap.server = Some(low_types::ServerStatus {
            model: "bonsai".into(),
            port: 1,
            ctx: 4096,
            ready: true,
        });
        let mut tui = TuiSession::new(&snap, options());
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(!screen(&term).contains("Not loaded"));
        // A cloud model: nothing either.
        snap.server = None;
        snap.place = Some(low_types::ModelPlace::Cloud);
        let mut tui = TuiSession::new(&snap, options());
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(!screen(&term).contains("Not loaded"));
    }

    /// While a turn runs the activity line shows the working light: the mark's bars with
    /// the dot moving along the lower bar, in accent; the diamond while it waits.
    #[test]
    fn the_working_light_moves() {
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.app.ascii = false;
        tui.apply(&Event::TurnStarted { turn: 1 });
        let mut term = Terminal::new(TestBackend::new(80, 12)).unwrap();
        let mut seen = Vec::new();
        for _ in 0..8 {
            term.draw(|f| tui.draw(f)).unwrap();
            let row = screen(&term).lines().nth(7).unwrap().to_string();
            assert!(row.contains("esc to stop"), "{row}");
            let light: String = row.chars().skip(2).take(5).collect();
            seen.push(light);
            tui.tick();
        }
        assert!(seen[0].starts_with('⡭'), "{seen:?}");
        assert!(seen.iter().any(|l| l != &seen[0]), "it moves: {seen:?}");
        tui.apply(&approval(1, Vec::new(), &[], None));
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(screen(&term).lines().nth(7).unwrap().starts_with("  ◆ "));
    }

    /// What runs moves: a running tool row's mark turns with the ticks, an eighth of a turn
    /// each; with reduced motion it stays the still `◌` and the working light rests at the
    /// hole (ui-spec.md 5.9).
    #[test]
    fn running_marks_turn_and_reduced_motion_keeps_them_still() {
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.app.ascii = false;
        tui.apply(&Event::TurnStarted { turn: 1 });
        tool(&mut tui, "c1", "bash cargo test parser", None, false);
        let mut term = Terminal::new(TestBackend::new(80, 16)).unwrap();
        let mark = |term: &Terminal<TestBackend>| {
            let s = screen(term);
            let row = s
                .lines()
                .find(|l| l.contains("bash  cargo test parser"))
                .unwrap_or_else(|| panic!("{s}"))
                .to_string();
            // "  │ ⣾ bash …": after the rail.
            row.chars().nth(4).unwrap()
        };
        let light = |term: &Terminal<TestBackend>| {
            let s = screen(term);
            let row = s
                .lines()
                .find(|l| l.contains("esc to stop"))
                .unwrap()
                .to_string();
            row.chars().skip(2).take(5).collect::<String>()
        };
        let mut seen = Vec::new();
        for _ in 0..4 {
            term.draw(|f| tui.draw(f)).unwrap();
            seen.push(mark(&term));
            tui.tick();
        }
        assert_eq!(seen, ['⣾', '⣽', '⣻', '⢿'], "{}", screen(&term));
        tui.set_reduce_motion(true);
        let mut lights = Vec::new();
        for _ in 0..4 {
            term.draw(|f| tui.draw(f)).unwrap();
            assert_eq!(mark(&term), '◌', "{}", screen(&term));
            lights.push(light(&term));
            tui.tick();
        }
        assert!(lights.iter().all(|l| l == "⠭⠭⠭⠤⢤"), "{lights:?}");
        // Back to motion: it turns again.
        tui.set_reduce_motion(false);
        term.draw(|f| tui.draw(f)).unwrap();
        assert_eq!(mark(&term), '⣾');
    }

    fn intro_env() -> intro::Env {
        intro::Env {
            fps: intro::FPS,
            ascii: false,
        }
    }

    fn buffer(term: &Terminal<TestBackend>) -> ratatui::buffer::Buffer {
        term.backend().buffer().clone()
    }

    /// The launch: 60 frames, the mark docked at the top left before the reveal, and its
    /// last frame the interface itself; then it is over.
    #[test]
    fn the_intro_plays_sixty_frames_and_ends_on_the_interface() {
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.app.ascii = false;
        assert!(tui.start_intro_with(80, 24, intro_env()));
        assert_eq!(
            tui.intro_interval(),
            Some(Duration::from_secs_f64(1.0 / 30.0))
        );
        let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
        let mut frames = 0;
        let mut docked = None;
        loop {
            term.draw(|f| tui.draw(f)).unwrap();
            frames += 1;
            let intro = tui.app.intro.as_mut().unwrap();
            assert!(intro.writes() <= intro::MAX_WRITES);
            if !intro.over_interface() {
                docked = Some(screen(&term));
            }
            if !intro.step() {
                break;
            }
        }
        assert_eq!(frames, 60);
        let docked = docked.unwrap();
        let top = docked.lines().next().unwrap();
        assert!(
            top.starts_with(' ') && top[1..].starts_with(|c: char| c != ' '),
            "{docked}"
        );
        assert!(top.contains("low"), "{docked}");
        let last = buffer(&term);
        assert!(
            last.content
                .iter()
                .all(|c| !c.modifier.contains(ratatui::style::Modifier::DIM))
        );
        // The clock ends it; the interface is what the last frame showed.
        assert!(!tui.intro_at(Duration::from_millis(2000)));
        assert!(!tui.intro_live());
        term.draw(|f| tui.draw(f)).unwrap();
        assert_eq!(buffer(&term), last, "the last frame is the interface");
        assert!(screen(&term).starts_with(" ⠺⠿⠿⠿⠿⠗     low "));
        // The reveal's first frames are dim, but for the header's mark, which stays steady.
        let mut tui2 = TuiSession::new(&snapshot(), options());
        tui2.start_intro_with(80, 24, intro_env());
        assert!(tui2.intro_at(Duration::from_millis(1920)));
        term.draw(|f| tui2.draw(f)).unwrap();
        let dim = |x: u16, y: u16| {
            buffer(&term)[(x, y)]
                .modifier
                .contains(ratatui::style::Modifier::DIM)
        };
        assert!(!dim(5, 0), "the mark is not dimmed");
        assert!(dim(5, 2) && dim(40, 0), "the interface is");
        // Over SSH: 30 frames, the same length.
        let mut tui3 = TuiSession::new(&snapshot(), options());
        tui3.start_intro_with(
            80,
            24,
            intro::Env {
                fps: intro::FPS_SSH,
                ascii: false,
            },
        );
        assert_eq!(tui3.app.intro.as_ref().unwrap().frames(), 30);
        assert!(tui3.intro_at(Duration::from_millis(1990)));
        assert!(!tui3.intro_at(Duration::from_millis(2000)));
    }

    /// A key mid-launch ends it at once and reaches the message box; Esc, Enter and Space
    /// only end it; a paste ends it and is typed; a click only ends it.
    #[test]
    fn a_key_mid_intro_reaches_the_composer() {
        let sent = Sent::default();
        let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.start_intro_with(80, 24, intro_env());
        assert!(tui.intro_at(Duration::from_millis(600)));
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(
            !screen(&term).contains("Ask LOW anything"),
            "the dots, not the interface"
        );
        tui.on_key(key(KeyCode::Char('h')), &sent);
        assert!(!tui.intro_live());
        tui.on_key(key(KeyCode::Char('i')), &sent);
        assert_eq!(tui.draft(), "hi");
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(screen(&term).contains("hi"), "{}", screen(&term));
        for spent in [KeyCode::Esc, KeyCode::Enter, KeyCode::Char(' ')] {
            tui.start_intro_with(80, 24, intro_env());
            tui.on_key(key(spent), &sent);
            assert!(!tui.intro_live());
            assert_eq!(tui.draft(), "hi", "{spent:?} is spent on the launch");
        }
        assert!(sent.0.borrow().is_empty(), "Enter sent nothing");
        tui.start_intro_with(80, 24, intro_env());
        tui.on_paste(" there");
        assert!(!tui.intro_live());
        assert_eq!(tui.draft(), "hi there");
        tui.start_intro_with(80, 24, intro_env());
        tui.on_mouse(wheel(MouseEventKind::ScrollUp), &sent);
        assert!(!tui.intro_live());
        // A release is not a key.
        tui.start_intro_with(80, 24, intro_env());
        let mut release = key(KeyCode::Char('x'));
        release.kind = KeyEventKind::Release;
        tui.on_key(release, &sent);
        assert!(tui.intro_live());
        tui.end_intro();
        assert!(!tui.intro_live());
        assert_eq!(tui.draft(), "hi there");
    }

    /// The header follows the screen: the full lockup (half blocks shaded in true colour,
    /// 6 rows) on 120 x 40, the medium (Braille, 2 rows) on 80 x 24, the one-row mark on
    /// 60 x 20; ASCII's two-row mark; the words to the mark's right; the hole lights with
    /// the light (in the lockup, glowing).
    #[test]
    fn the_header_follows_the_screen() {
        let frame = |tui: &mut TuiSession, w: u16, h: u16| {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            term.draw(|f| tui.draw(f)).unwrap();
            (screen(&term), buffer(&term))
        };
        let rows = |s: &str, n: usize| s.lines().take(n).map(str::to_string).collect::<Vec<_>>();
        let from = |row: &str, x: usize| row.chars().skip(x).collect::<String>();
        // The lockup from column 1 is `logo::cells`, cell for cell, on the screen's own
        // background where a cell has none.
        let lockup = |tui: &TuiSession, buf: &ratatui::buffer::Buffer, light| {
            let pal = &tui.app.pal;
            let look = crate::logo::Look { light, sheen: None };
            let base = pal.base().bg.unwrap_or(ratatui::style::Color::Reset);
            for (x, y, c, st) in crate::logo::cells(pal, look) {
                let cell = &buf[(1 + x, y)];
                assert_eq!(
                    (cell.symbol(), cell.fg, cell.bg),
                    (
                        c.to_string().as_str(),
                        st.fg.unwrap_or(ratatui::style::Color::Reset),
                        st.bg.unwrap_or(base)
                    ),
                    "({}, {y})",
                    1 + x
                );
            }
        };
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.app.ascii = false;
        tui.set_truecolor(true);
        let (s, buf) = frame(&mut tui, 120, 40);
        let top = rows(&s, 7);
        lockup(&tui, &buf, None);
        // The "l" rises above the bars; the words take the x-height's rows.
        assert!(from(&top[0], 27).chars().take(3).all(|c| c != ' '), "{s}");
        assert!(top[0].chars().take(27).all(|c| c == ' '), "{s}");
        assert!(from(&top[2], 61).starts_with("local/bonsai "), "{s}");
        assert!(top[2].ends_with(" ● ask "), "{s}");
        assert!(from(&top[3], 61).starts_with("/work/app "), "{s}");
        assert!(
            top[6].trim().is_empty(),
            "the transcript starts under it: {s}"
        );
        assert!(
            buf[(61, 2)]
                .modifier
                .contains(ratatui::style::Modifier::BOLD)
        );
        assert_eq!(buf[(61, 2)].fg, tui.app.pal.text().fg.unwrap());
        assert_eq!(buf[(61, 3)].fg, tui.app.pal.muted().fg.unwrap());
        // At rest the hole is open, on the screen's own background; busy, it fills with
        // the light's colour and the bar round it glows.
        assert_eq!(buf[(20, 4)].bg, tui.app.pal.base().bg.unwrap());
        let rest = buf;
        tui.apply(&Event::TurnStarted { turn: 1 });
        let (_, buf) = frame(&mut tui, 120, 40);
        let accent = tui.app.pal.theme.colors.accent;
        lockup(&tui, &buf, Some(accent));
        assert_eq!(buf[(20, 4)].bg, tui.app.pal.accent().fg.unwrap());
        assert_ne!(buf[(18, 4)].fg, rest[(18, 4)].fg, "the glow");
        assert_eq!(buf[(5, 4)].fg, rest[(5, 4)].fg);
        // The medium mark: Braille, the hole filled in the light's colour.
        let (s, buf) = frame(&mut tui, 80, 24);
        let top = rows(&s, 3);
        assert!(top[0].starts_with(" ⠺⠿⠿⠿⠿⠗     low  local/bonsai"), "{s}");
        assert!(top[1].starts_with(" ⢾⣿⣿⣿⣿⣿⣿⣿⡷  /work/app"), "{s}");
        assert_eq!(buf[(8, 1)].fg, tui.app.pal.accent().fg.unwrap());
        assert_eq!(buf[(2, 1)].fg, tui.app.pal.text().fg.unwrap());
        tui.apply(&Event::TurnFinished {
            reason: StopReason::EndTurn,
            stats: TurnStats::default(),
        });
        let (s, _) = frame(&mut tui, 80, 24);
        assert!(rows(&s, 2)[1].starts_with(" ⢾⣿⣿⣿⣿⣿⣿⣏⡱  /work/app"), "{s}");
        // Small: the one-row mark, as before.
        for (w, h) in [(60, 20), (69, 40), (120, 23)] {
            let (s, _) = frame(&mut tui, w, h);
            assert!(s.starts_with(" ⠭⠭⠭⠤⠤◦ low  local/bonsai"), "{w}x{h}: {s}");
            assert!(!s.lines().nth(1).unwrap().contains('⣿'), "{w}x{h}: {s}");
        }
        // ASCII: two rows on full and medium screens, the light an `o`, `*` when on.
        tui.app.ascii = true;
        for (w, h) in [(120, 40), (80, 24)] {
            let (s, _) = frame(&mut tui, w, h);
            let top = rows(&s, 3);
            assert!(
                top[0].starts_with(" (======)       low  local/bonsai"),
                "{s}"
            );
            assert!(top[1].starts_with(" (==========o)  /work/app"), "{s}");
            assert!(top[..2].concat().is_ascii(), "{s}");
        }
        tui.apply(&Event::TurnStarted { turn: 2 });
        let (s, buf) = frame(&mut tui, 80, 24);
        assert!(rows(&s, 2)[1].starts_with(" (==========*)"), "{s}");
        assert_eq!(buf[(12, 1)].fg, tui.app.pal.accent().fg.unwrap());
        let (s, _) = frame(&mut tui, 60, 20);
        assert!(s.starts_with(" =-* low "), "{s}");
        // NO_COLOR: no colours at all, whole pixels, and the lit hole is filled, so the
        // shapes and the state still read.
        tui.app.ascii = false;
        tui.app.pal = crate::style::Palette::new(low_view::theme::mono());
        let (s, buf) = frame(&mut tui, 120, 40);
        lockup(&tui, &buf, Some(accent));
        assert_eq!(buf[(20, 4)].symbol(), "█");
        assert!(
            (0..6).all(
                |y| (0..60).all(|x| buf[(x, y)].fg == ratatui::style::Color::Reset
                    && buf[(x, y)].bg == ratatui::style::Color::Reset)
            ),
            "{s}"
        );
        tui.apply(&Event::TurnFinished {
            reason: StopReason::EndTurn,
            stats: TurnStats::default(),
        });
        let (_, buf) = frame(&mut tui, 120, 40);
        assert_eq!(buf[(20, 4)].symbol(), " ");
        // The light theme: the lockup in its ink.
        tui.app.pal = crate::style::Palette::new(low_view::theme::low_light());
        tui.set_truecolor(true);
        let (_, buf) = frame(&mut tui, 120, 40);
        lockup(&tui, &buf, None);
        // 256 colours: the ink's shades are the greys; 16: whole pixels in the ink.
        tui.set_truecolor(false);
        let (_, buf) = frame(&mut tui, 120, 40);
        lockup(&tui, &buf, None);
        let greys = (0..6)
            .flat_map(|y| (1..58).map(move |x| (x, y)))
            .filter(|&(x, y)| buf[(x, y)].symbol() != " ")
            .all(|(x, y)| {
                matches!(
                    buf[(x, y)].fg,
                    ratatui::style::Color::Indexed(16 | 231 | 232..=255)
                )
            });
        assert!(greys);
        tui.app.pal.set_ansi16(true);
        let (_, buf) = frame(&mut tui, 120, 40);
        let ink = tui.app.pal.text().fg.unwrap();
        assert!(
            (0..6).all(|y| (1..58).all(|x| buf[(x, y)].symbol() == " " || buf[(x, y)].fg == ink))
        );
    }

    /// After a whole launch a sheen passes over the header's lockup, a tick at a time, and
    /// stops: then nothing ticks, so the screen at rest draws no frames. A launch cut short
    /// has none. While LOW works one passes every `SHEEN_EVERY` ticks.
    #[test]
    fn a_sheen_passes_after_the_launch_and_stops() {
        let draw = |tui: &mut TuiSession| {
            let mut term = Terminal::new(TestBackend::new(120, 40)).unwrap();
            term.draw(|f| tui.draw(f)).unwrap();
            buffer(&term)
        };
        let mark = |buf: &ratatui::buffer::Buffer| {
            (0..6)
                .flat_map(|y| (0..60).map(move |x| (x, y)))
                .map(|(x, y)| (buf[(x, y)].symbol().to_string(), buf[(x, y)].fg))
                .collect::<Vec<_>>()
        };
        let env = intro::Env {
            fps: intro::FPS,
            ascii: false,
        };
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.app.ascii = false;
        tui.set_truecolor(true);
        let rest = mark(&draw(&mut tui));
        assert!(!tui.animating() && !tui.tick());
        assert!(tui.start_intro_with(120, 40, env));
        assert!(!tui.intro_at(Duration::from_secs(3)));
        assert!(tui.animating());
        // It enters off the mark: the first frame is the header the launch docked onto.
        assert_eq!(mark(&draw(&mut tui)), rest);
        let mut shone = 0;
        for _ in 0..crate::mark::SHEEN_TICKS {
            assert!(tui.tick());
            shone += usize::from(mark(&draw(&mut tui)) != rest);
        }
        assert!(shone >= crate::mark::SHEEN_TICKS / 2, "{shone}");
        assert!(!tui.animating());
        assert!(!tui.tick(), "at rest nothing ticks");
        assert_eq!(mark(&draw(&mut tui)), rest);
        // Cut short (a key, a resize): no sheen; nor onto the one-row mark.
        assert!(tui.start_intro_with(120, 40, env));
        tui.end_intro();
        assert!(!tui.animating());
        assert!(tui.start_intro_with(64, 20, env));
        assert!(!tui.intro_at(Duration::from_secs(3)));
        assert!(!tui.animating());
        // While working, one passes every so often, from the spinner's ticks.
        tui.apply(&Event::TurnStarted { turn: 1 });
        let lit = mark(&draw(&mut tui));
        tui.app.spinner = crate::mark::SHEEN_EVERY + crate::mark::SHEEN_TICKS / 2;
        assert_ne!(mark(&draw(&mut tui)), lit);
        tui.app.spinner = crate::mark::SHEEN_EVERY + crate::mark::SHEEN_TICKS;
        assert_eq!(mark(&draw(&mut tui)), lit);
    }

    /// The launch docks exactly onto the interface's header at every size: the cells the
    /// last dock frame (the hold) shows are the interface's own header cells, glyph and
    /// colour, so the reveal changes nothing under them.
    #[test]
    fn the_intro_docks_onto_the_interface_s_header() {
        for (w, h) in [(120, 40), (80, 24), (64, 20)] {
            for ascii in [false, true] {
                let mut tui = TuiSession::new(&snapshot(), options());
                tui.app.ascii = ascii;
                assert!(tui.start_intro_with(
                    w,
                    h,
                    intro::Env {
                        fps: intro::FPS,
                        ascii
                    }
                ));
                let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
                // The hold: the last frame before the reveal.
                assert!(tui.intro_at(Duration::from_millis(1850)));
                term.draw(|f| tui.draw(f)).unwrap();
                assert!(!tui.app.intro.as_ref().unwrap().over_interface());
                let hold = buffer(&term);
                tui.end_intro();
                term.draw(|f| tui.draw(f)).unwrap();
                let ui = buffer(&term);
                let mut n = 0;
                for y in 0..h {
                    for x in 0..w {
                        let c = &hold[(x, y)];
                        if c.symbol() == " " {
                            continue;
                        }
                        n += 1;
                        let u = &ui[(x, y)];
                        assert_eq!(
                            (c.symbol(), c.fg, c.bg, c.modifier),
                            (u.symbol(), u.fg, u.bg, u.modifier),
                            "{w}x{h} ascii {ascii} at ({x}, {y})\n{}",
                            screen(&term)
                        );
                    }
                }
                assert!(n >= 6, "{w}x{h} ascii {ascii}: the mark and low");
            }
        }
    }

    /// Below 64 x 20 the header's mark types in over 6 frames; below 40 x 12, nothing.
    #[test]
    fn the_mini_and_none_forms_by_size() {
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.app.ascii = false;
        assert!(tui.start_intro_with(50, 15, intro_env()));
        let mut term = Terminal::new(TestBackend::new(50, 15)).unwrap();
        let mut tops = Vec::new();
        loop {
            term.draw(|f| tui.draw(f)).unwrap();
            tops.push(screen(&term).lines().next().unwrap().to_string());
            if !tui.app.intro.as_mut().unwrap().step() {
                break;
            }
        }
        assert_eq!(tops.len(), intro::MINI_FRAMES);
        assert!(tops[0].starts_with(" ⠭⠭   "), "{tops:#?}");
        assert!(tops[2].starts_with(" ⠭⠭⠭⠤⠤ "), "{tops:#?}");
        assert!(tops[5].starts_with(" ⠭⠭⠭⠤⠤◦ low "), "{tops:#?}");
        // The rest of the interface is there all along.
        assert!(screen(&term).contains("Ask LOW anything"));
        let last = buffer(&term);
        tui.end_intro();
        term.draw(|f| tui.draw(f)).unwrap();
        assert_eq!(buffer(&term), last);
        // ASCII types `=-o low`.
        tui.app.ascii = true;
        tui.start_intro_with(
            50,
            15,
            intro::Env {
                fps: intro::FPS,
                ascii: true,
            },
        );
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(screen(&term).starts_with(" =      "), "{}", screen(&term));
        // Too small: nothing plays.
        let mut tui = TuiSession::new(&snapshot(), options());
        for (w, h) in [(39, 30), (120, 11), (20, 8)] {
            assert!(!tui.start_intro_with(w, h, intro_env()), "{w}x{h}");
            assert!(!tui.intro_live());
        }
        // The full launch from 64 x 20.
        assert!(tui.start_intro_with(64, 20, intro_env()));
        assert_eq!(tui.app.intro.as_ref().unwrap().form(), intro::Form::Full);
    }

    #[test]
    fn keys_reach_the_sender() {
        let mut tui = TuiSession::new(&snapshot(), options());
        let sent = Sent::default();
        for c in "hi there".chars() {
            tui.on_key(key(KeyCode::Char(c)), &sent);
        }
        // Releases are not presses.
        let mut release = key(KeyCode::Enter);
        release.kind = KeyEventKind::Release;
        tui.on_key(release, &sent);
        assert!(sent.0.borrow().is_empty());
        tui.on_key(key(KeyCode::Enter), &sent);
        tui.on_key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT), &sent);
        let ops = sent.0.borrow();
        assert!(
            matches!(&ops[..], [Op::UserMessage { text, .. }, Op::SetMode { .. }] if text == "hi there"),
            "{ops:?}"
        );
    }

    #[test]
    fn slash_model_switches_the_session_in_place() {
        let mut tui = TuiSession::new(&snapshot(), options());
        let sent = Sent::default();
        tui.on_paste("/model anthropic/claude-opus-5-5");
        tui.on_key(key(KeyCode::Enter), &sent);
        assert_eq!(
            sent.0.borrow()[..],
            [Op::SetModel {
                model: low_types::ModelRef::new("anthropic", "claude-opus-5-5")
            }]
        );
        // The header follows the engine's switch.
        tui.apply(&Event::ModelChanged {
            agents_off: None,
            inputs: None,
            model: low_types::ModelRef::new("anthropic", "claude-opus-5-5"),
            reasoning_control: None,
            place: None,
            billing: None,
            price: None,
            vision: None,
        });
        let mut term = Terminal::new(TestBackend::new(80, 12)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        assert!(s.contains("anthropic/claude-opus-5-5"), "{s}");
    }

    #[test]
    fn a_closure_is_a_sender_and_pastes_are_typed() {
        let mut tui = TuiSession::new(&snapshot(), options());
        let sent = RefCell::new(Vec::new());
        let record = |op: Op| sent.borrow_mut().push(op);
        tui.on_paste("two\nlines");
        tui.on_key(key(KeyCode::Enter), &record);
        assert!(
            matches!(&sent.borrow()[..], [Op::UserMessage { text, .. }] if text == "two\nlines"),
            "{:?}",
            sent.borrow()
        );
    }

    #[test]
    fn reports_how_it_should_end() {
        let none = |_: Op| {};
        let mut tui = TuiSession::new(&snapshot(), options());
        assert_eq!(tui.exit(), None);
        tui.on_key(ctrl('d'), &none);
        assert_eq!(tui.exit(), Some(TuiExit::Quit));

        let mut opts = options();
        opts.gui_available = true;
        let mut tui = TuiSession::new(&snapshot(), opts);
        tui.on_paste("/gui");
        tui.on_key(key(KeyCode::Enter), &none);
        assert_eq!(tui.exit(), Some(TuiExit::SwitchToGui));
    }

    #[test]
    fn ticks_only_while_busy() {
        let mut tui = TuiSession::new(&snapshot(), options());
        assert!(!tui.tick());
        tui.apply(&Event::TurnStarted { turn: 1 });
        assert!(tui.state().busy);
        assert!(tui.tick());
    }

    #[test]
    fn truecolor_uses_the_theme_colours_exactly() {
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.set_truecolor(true);
        let mut term = Terminal::new(TestBackend::new(40, 10)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let bg = tui.theme().colors.background;
        let cell = &term.backend().buffer()[(39, 1)];
        assert_eq!(cell.bg, ratatui::style::Color::Rgb(bg.0, bg.1, bg.2));
    }

    #[test]
    fn small_screens_do_not_panic() {
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.apply(&Event::ApprovalRequested(low_types::ApprovalRequest {
            id: low_types::RequestId(1),
            call: low_types::ToolCall {
                id: "c1".into(),
                name: "bash".into(),
                input: Default::default(),
            },
            title: "bash ls".into(),
            label: None,
            kind: low_types::ToolKind::Execute,
            preview: Some("ls".into()),
            preview_kind: low_types::PreviewKind::Command,
            risk: Vec::new(),
            suggested_rule: None,
            scopes: Vec::new(),
            rules: Vec::new(),
            why: None,
            agent: None,
        }));
        for (w, h) in [
            (1, 1),
            (4, 2),
            (10, 5),
            (12, 6),
            (20, 8),
            (24, 10),
            (80, 8),
            (20, 40),
        ] {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            term.draw(|f| tui.draw(f)).unwrap();
        }
    }

    fn status_line(term: &Terminal<TestBackend>) -> String {
        screen(term)
            .lines()
            .last()
            .unwrap_or("")
            .trim_end()
            .to_string()
    }

    #[test]
    fn the_status_bar_says_when_the_chatgpt_plan_is_used() {
        let mut snap = snapshot();
        snap.model = ModelRef::new("chatgpt", "gpt-6.2-sol");
        let mut tui = TuiSession::new(&snap, options());
        tui.set_plan_accounts(vec![PlanAccount {
            provider: "chatgpt".into(),
            account: Some("ada@example.com".into()),
        }]);
        let mut term = Terminal::new(TestBackend::new(120, 12)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let all = screen(&term);
        assert!(
            all.contains("chatgpt/gpt-6.2-sol"),
            "the header names the model: {all}"
        );
        let status = status_line(&term);
        assert!(
            status
                .ends_with(" · Using ChatGPT plan · ada@example.com · chatgpt.com/settings/usage"),
            "{status}"
        );

        // Narrow: the badge stays, the account and the link go.
        let mut term = Terminal::new(TestBackend::new(72, 12)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let status = status_line(&term);
        assert!(status.ends_with(" · Using ChatGPT plan"), "{status}");

        // Another provider's model: no badge.
        tui.apply(&Event::ModelChanged {
            agents_off: None,
            inputs: None,
            model: ModelRef::new("local", "bonsai"),
            reasoning_control: None,
            place: None,
            billing: None,
            price: None,
            vision: None,
        });
        let mut term = Terminal::new(TestBackend::new(120, 12)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(!screen(&term).contains("ChatGPT plan"));

        // A second account's slot has its own badge.
        tui.set_plan_accounts(vec![PlanAccount {
            provider: "chatgpt-work".into(),
            account: Some("ada@work.example (chatgpt-work)".into()),
        }]);
        tui.apply(&Event::ModelChanged {
            agents_off: None,
            inputs: None,
            model: ModelRef::new("chatgpt-work", "gpt-6.1-sol"),
            reasoning_control: None,
            place: None,
            billing: None,
            price: None,
            vision: None,
        });
        let mut term = Terminal::new(TestBackend::new(140, 12)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(
            status_line(&term).contains("Using ChatGPT plan · ada@work.example (chatgpt-work)")
        );
    }

    #[test]
    fn chatgpt_plan_errors_show_their_exact_text() {
        let mut snap = snapshot();
        snap.model = ModelRef::new("chatgpt", "gpt-6.2-sol");
        let mut tui = TuiSession::new(&snap, options());
        let limit = format!(
            "Usage limit reached. Review your plan or app limit in ChatGPT settings: {}",
            low_types::CHATGPT_USAGE_URL
        );
        let signed_out = "Your ChatGPT sign-in has expired or was disconnected. Sign in again.";
        tui.apply(&Event::Notice {
            level: low_types::Level::Error,
            text: limit.clone(),
        });
        tui.apply(&Event::Notice {
            level: low_types::Level::Error,
            text: signed_out.into(),
        });
        let mut term = Terminal::new(TestBackend::new(160, 14)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let all = screen(&term);
        assert!(all.contains(&limit), "{all}");
        assert!(all.contains(signed_out), "{all}");
    }

    fn press(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    /// `[keys]` as config.toml holds it gives the terminal interface its keys (low-app's
    /// `tests/keys.rs` gives the same table to the app).
    #[test]
    fn a_rebinding_in_keys_changes_the_terminal_interface() {
        use low_view::keymap::{Keymap, Platform};
        let table = "[keys]\n\"reasoning.toggle\" = \"ctrl+r\"\n\"mode.cycle\" = []\n\
                     \"turn.stop\" = [\"esc\", \"ctrl+g\"]\n";
        let cfg: low_core::config::Config = toml::from_str(table).unwrap();

        // The terminal interface.
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.set_keymap(Keymap::from_config(Platform::Other, &cfg.keys).0);
        let sent = Sent::default();
        assert!(!tui.state().show_thinking);
        tui.on_key(ctrl('t'), &sent);
        assert!(!tui.state().show_thinking, "Ctrl+T is no longer the key");
        tui.on_key(ctrl('r'), &sent);
        assert!(tui.state().show_thinking, "Ctrl+R is");
        tui.on_key(press(KeyCode::BackTab, KeyModifiers::SHIFT), &sent);
        assert!(sent.0.borrow().is_empty(), "the next mode has no key");
        tui.apply(&Event::TurnStarted { turn: 1 });
        tui.on_key(ctrl('g'), &sent);
        tui.on_key(key(KeyCode::Esc), &sent);
        assert_eq!(*sent.0.borrow(), [Op::Interrupt, Op::Interrupt]);
    }

    #[test]
    fn the_defaults_stand_until_a_keymap_is_given() {
        let mut tui = TuiSession::new(&snapshot(), options());
        let sent = Sent::default();
        tui.on_key(ctrl('t'), &sent);
        assert!(tui.state().show_thinking);
        tui.on_key(press(KeyCode::BackTab, KeyModifiers::SHIFT), &sent);
        assert!(matches!(sent.0.borrow()[..], [Op::SetMode { .. }]));
        // End moves the cursor in a message being typed, and follows again otherwise.
        for c in "ab".chars() {
            tui.on_key(key(KeyCode::Char(c)), &sent);
        }
        tui.on_key(key(KeyCode::Home), &sent);
        tui.on_key(key(KeyCode::End), &sent);
        tui.on_key(key(KeyCode::Char('c')), &sent);
        assert_eq!(tui.draft(), "abc");
        // Esc with nothing running clears the message box.
        tui.on_key(key(KeyCode::Esc), &sent);
        assert_eq!(tui.draft(), "");
    }

    #[test]
    fn app_hands_the_session_off_and_gui_and_tui_switch() {
        let mut opts = options();
        opts.gui_available = true;
        for (line, exit) in [
            ("/app", TuiExit::HandOffToApp),
            ("/gui", TuiExit::SwitchToGui),
            ("/tui", TuiExit::SwitchToGui),
        ] {
            let mut tui = TuiSession::new(&snapshot(), opts.clone());
            tui.set_draft(line);
            tui.on_key(key(KeyCode::Enter), &Sent::default());
            assert_eq!(tui.exit(), Some(exit), "{line}");
        }
    }

    #[test]
    fn app_without_an_app_says_how_to_get_one() {
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.set_draft("/app");
        tui.on_key(key(KeyCode::Enter), &Sent::default());
        assert_eq!(tui.exit(), None);
        let mut term = Terminal::new(TestBackend::new(100, 20)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        assert!(s.contains("no LOW app was found"), "{s}");
        assert!(!s.contains("--features gui"), "{s}");
    }

    #[test]
    fn a_user_command_sends_its_text_and_a_builtin_name_wins() {
        use low_core::commands::UserCommand;
        let cmd = |name: &str, body: &str| UserCommand {
            name: name.into(),
            description: Some("review a file".into()),
            argument_hint: Some("<file>".into()),
            body: body.into(),
            file: PathBuf::new(),
        };
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.set_commands(vec![
            cmd("/review", "Review $ARGUMENTS for bugs."),
            cmd("/plan", "not the built-in"),
        ]);
        let sent = Sent::default();
        tui.set_draft("/review src/lib.rs");
        tui.on_key(key(KeyCode::Enter), &sent);
        tui.set_draft("/plan");
        tui.on_key(key(KeyCode::Enter), &sent);
        assert_eq!(
            *sent.0.borrow(),
            [
                Op::user("Review src/lib.rs for bugs."),
                Op::SetMode {
                    mode: PermissionMode::Plan
                },
            ]
        );
        // Tab completes it; help lists it.
        tui.set_draft("/rev");
        tui.on_key(key(KeyCode::Tab), &sent);
        assert_eq!(tui.draft(), "/review ");
        tui.set_draft("");
        tui.on_key(key(KeyCode::F(1)), &sent);
        let mut term = Terminal::new(TestBackend::new(90, 60)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        assert!(
            s.contains("/review <file>") && s.contains("review a file"),
            "{s}"
        );
        assert!(s.contains("Ctrl+T") && s.contains("Shift+Tab"), "{s}");
    }

    /// A session mid-turn with two messages waiting.
    fn waiting() -> TuiSession {
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.apply(&Event::TurnStarted { turn: 1 });
        tui.apply(&Event::Queued {
            messages: vec![
                low_types::QueuedMessage {
                    id: low_types::QueueId(4),
                    text: "keep it short".into(),
                },
                low_types::QueuedMessage {
                    id: low_types::QueueId(5),
                    text: "and in French".into(),
                },
            ],
        });
        tui
    }

    #[test]
    fn enter_in_an_empty_box_sends_the_oldest_waiting_message_now() {
        let mut tui = waiting();
        let mut term = Terminal::new(TestBackend::new(70, 14)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let shown = screen(&term);
        assert!(
            shown.contains("queued keep it short +1  Enter: send now"),
            "{shown}"
        );
        let sent = Sent::default();
        tui.on_key(key(KeyCode::Enter), &sent);
        assert_eq!(
            *sent.0.borrow(),
            [Op::Steer {
                text: "keep it short".into(),
                queued: Some(low_types::QueueId(4)),
            }]
        );
        // With something typed, Enter queues that instead.
        let sent = Sent::default();
        tui.on_key(key(KeyCode::Char('x')), &sent);
        tui.on_key(key(KeyCode::Enter), &sent);
        assert_eq!(*sent.0.borrow(), [Op::user("x")]);
        // Idle, an empty Enter sends nothing.
        let mut idle = TuiSession::new(&snapshot(), options());
        let sent = Sent::default();
        idle.on_key(key(KeyCode::Enter), &sent);
        assert!(sent.0.borrow().is_empty());
    }

    #[test]
    fn tab_completes_a_handle_from_the_transcript() {
        let mut tui = TuiSession::new(&snapshot(), options());
        let mut tool = low_view::Cell::new(low_view::CellKind::Tool, "");
        tool.title = "read src/lib.rs".into();
        tool.handle = Some(low_types::Handle::call(1, 2));
        tui.app.state.cells.push(tool);
        let sent = Sent::default();
        for c in "look at #1.".chars() {
            tui.on_key(key(KeyCode::Char(c)), &sent);
        }
        tui.on_key(key(KeyCode::Tab), &sent);
        assert_eq!(tui.draft(), "look at #1.2 ");
        assert!(sent.0.borrow().is_empty());
    }

    #[test]
    fn skills_lists_what_the_session_offers() {
        let mut tui = TuiSession::new(&snapshot(), options());
        let sent = Sent::default();
        let run = |tui: &mut TuiSession| {
            for c in "/skills".chars() {
                tui.on_key(key(KeyCode::Char(c)), &sent);
            }
            tui.on_key(key(KeyCode::Enter), &sent);
            tui.state().cells.last().unwrap().text.clone()
        };
        assert!(run(&mut tui).starts_with("No skills. A folder with a SKILL.md"));
        tui.app.skills = vec![low_types::SkillInfo {
            name: "release-notes".into(),
            description: "Write release notes".into(),
            source: low_types::SkillSource::User,
            path: "/x".into(),
        }];
        assert_eq!(
            run(&mut tui),
            "1 skill (the model loads one when a task matches it):\n  release-notes · Write release notes · yours"
        );
        assert!(sent.0.borrow().is_empty(), "nothing goes to the engine");
    }

    #[test]
    fn the_mode_is_a_calm_chip_and_the_todo_line_ends_with_an_ellipsis() {
        let mut snap = snapshot();
        snap.mode = PermissionMode::AcceptEdits;
        snap.todos = (1..=6)
            .map(|id| low_types::Todo {
                id,
                text: format!("a long step number {id} of the plan, with more words to cut"),
                status: match id {
                    1 | 2 => low_types::TodoStatus::Done,
                    3 => low_types::TodoStatus::InProgress,
                    _ => low_types::TodoStatus::Pending,
                },
            })
            .collect();
        let mut tui = TuiSession::new(&snap, options());
        let mut term = Terminal::new(TestBackend::new(60, 12)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let shown = screen(&term);
        let header = shown.lines().next().unwrap();
        assert!(header.ends_with(" ○ accept-edits "), "{header}");
        let buf = term.backend().buffer();
        let at = header.chars().count() as u16 - 14;
        assert!(
            !buf[(at, 0)]
                .modifier
                .contains(ratatui::style::Modifier::REVERSED),
            "no longer a loud reversed badge"
        );
        let todo = shown
            .lines()
            .find(|l| l.starts_with("  todo "))
            .unwrap_or_else(|| panic!("{shown}"));
        assert!(
            todo.starts_with("  todo 2/6 · ◐ a long step number 3 of the plan"),
            "the count, then the step in progress: {todo}"
        );
        assert!(todo.trim_end().ends_with('…'), "{todo}");
        assert!(todo.chars().count() <= 60);
    }

    // -----------------------------------------------------------------------------------
    // Sub-agents (the plan for parallel sub-agents, 4.8 and 6.6)

    const NOW: u64 = 1_795_000_000_000;

    /// A turn of `n` sub-agents started from one answer, each given by `status`.
    fn agents_turn(
        nodes: &[(low_types::AgentStatus, Option<low_types::AgentPhase>)],
    ) -> TuiSession {
        use low_types::{AgentNode, AgentPhase, AgentStatus};
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.set_clock(Some(NOW));
        tui.apply(&Event::TurnStarted { turn: 1 });
        let calls: Vec<String> = (0..nodes.len()).map(|k| format!("toolu_{k}")).collect();
        let content = calls
            .iter()
            .enumerate()
            .map(|(k, c)| ContentBlock::ToolUse {
                id: c.clone(),
                name: "task".into(),
                input: serde_json::json!({"description": format!("Task {k}"), "prompt": "Look."}),
                raw: None,
            })
            .collect();
        tui.apply(&Event::ItemCommitted(item(
            Origin::Assistant,
            Message::new(Role::Assistant, content),
        )));
        for (k, c) in calls.iter().enumerate() {
            tui.apply(&Event::ToolStarted {
                call: c.clone(),
                name: "task".into(),
                title: format!("task Task {k}"),
                label: None,
            });
        }
        for (k, ((status, phase), c)) in nodes.iter().zip(&calls).enumerate() {
            let started = (*status != AgentStatus::Queued).then_some(NOW - 42_000);
            tui.apply(&Event::Agent(AgentNode {
                status: *status,
                phase: *phase,
                step: (*phase == Some(AgentPhase::Tool)).then(|| "grep parse src".into()),
                started_ms: started,
                retry_at_ms: (*phase == Some(AgentPhase::Retry)).then_some(NOW + 8000),
                ..AgentNode::queued(c.clone(), 1, format!("Task {k}"))
            }));
            if *status == AgentStatus::Waiting {
                tui.apply(&Event::ApprovalRequested(low_types::ApprovalRequest {
                    agent: Some(format!("Task {k}")),
                    call: low_types::ToolCall {
                        id: c.clone(),
                        name: "bash".into(),
                        input: Default::default(),
                    },
                    ..match approval(10 + k as u64, Vec::new(), &[], None) {
                        Event::ApprovalRequested(r) => r,
                        _ => unreachable!(),
                    }
                }));
            }
        }
        tui
    }

    fn activity(tui: &mut TuiSession, w: u16) -> String {
        let mut term = Terminal::new(TestBackend::new(w, 24)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        let lines: Vec<&str> = s.lines().collect();
        // The row above the message box.
        let at = lines
            .iter()
            .rposition(|l| l.starts_with('┌'))
            .unwrap_or_else(|| panic!("{s}"));
        lines[at - 1].trim_end().to_string()
    }

    /// T1: every line of the activity line while sub-agents are live, and the hint to the
    /// screen goes first when it does not fit.
    #[test]
    fn the_activity_line_counts_the_sub_agents() {
        use low_types::{AgentPhase as P, AgentStatus as S};
        let run = (S::Running, Some(P::Model));
        let tool = (S::Running, Some(P::Tool));
        let queued = (S::Queued, None);
        let waits = (S::Waiting, Some(P::Tool));
        let retry = (S::Running, Some(P::Retry));
        type Case<'a> = (&'a [(S, Option<P>)], &'a str);
        let cases: &[Case] = &[
            (
                &[run, run, run],
                "3 sub-agents working · 42s   esc to stop · ctrl+g agents",
            ),
            (
                &[run, run, run, run, queued, queued],
                "4 sub-agents working · 2 queued · 42s   esc to stop · ctrl+g agents",
            ),
            (
                &[tool],
                "1 sub-agent working · grep parse src · 42s   esc to stop · ctrl+g agents",
            ),
            (
                &[run, run, run, waits],
                "◆ 3 sub-agents working · 1 waiting for you   ctrl+g agents",
            ),
            (
                &[waits, waits],
                "◆ 2 sub-agents waiting for you   ctrl+g agents",
            ),
            (
                &[run, run, retry, retry],
                "2 sub-agents working · 2 waiting to retry · 42s   esc to stop · ctrl+g agents",
            ),
        ];
        for (nodes, want) in cases {
            let mut tui = agents_turn(nodes);
            let line = activity(&mut tui, 120);
            assert!(line.ends_with(want), "{line:?} should end with {want:?}");
        }
        // Narrow: the hint to the screen goes first, then "esc to stop".
        let mut tui = agents_turn(&[run, run, run]);
        let line = activity(&mut tui, 50);
        assert!(
            line.ends_with("3 sub-agents working · 42s   esc to stop"),
            "{line:?}"
        );
        let line = activity(&mut tui, 36);
        assert!(line.ends_with("3 sub-agents working · 42s"), "{line:?}");
    }

    /// T3: a live batch's lines (always shown while it is live), its time on its line, and
    /// the ASCII forms.
    #[test]
    fn a_live_batch_has_a_line_for_each_sub_agent() {
        use low_types::{AgentPhase as P, AgentStatus as S};
        let mut tui = agents_turn(&[
            (S::Running, Some(P::Tool)),
            (S::Running, Some(P::Thinking)),
            (S::Running, Some(P::Retry)),
            (S::Queued, None),
        ]);
        let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        assert!(s.contains("  ● 4 sub-agents"), "{s}");
        assert!(s.contains("live · 0:42"), "{s}");
        assert!(s.contains("  │ ⣾ Task 0 · grep parse src · 0:42"), "{s}");
        assert!(s.contains("  │ ⣾ Task 1 · thinking · 0:42"), "{s}");
        assert!(s.contains("  │ ⣾ Task 2 · waiting to retry · 0:08"), "{s}");
        assert!(s.contains("  │ ◷ Task 3 · queued"), "{s}");
        tui.set_ascii(true);
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        assert!(s.contains("  | ~ Task 0 - grep parse src - 0:42"), "{s}");
        assert!(s.contains("  | . Task 3 - queued"), "{s}");
    }

    #[test]
    fn ctrl_g_and_slash_agents_open_the_screen_and_esc_closes_it() {
        let none = |_: Op| {};
        let mut tui = TuiSession::new(&snapshot(), options());
        tui.on_key(ctrl('g'), &none);
        assert!(tui.agents_open());
        let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(screen(&term).contains("No sub-agents yet"));
        tui.on_key(key(KeyCode::Esc), &none);
        assert!(!tui.agents_open());
        tui.on_paste("/agents");
        tui.on_key(key(KeyCode::Enter), &none);
        assert!(tui.agents_open(), "{:?}", tui.draft());
        tui.on_key(key(KeyCode::Char('q')), &none);
        assert!(!tui.agents_open());
        // Nothing is live: the screen open never ticks by itself.
        tui.on_key(ctrl('g'), &none);
        assert!(!tui.tick());
    }

    /// `s` stops the selected sub-agent (only a live one) and says so; `c` closes the
    /// screen with the transcript at its step.
    #[test]
    fn s_stops_the_selected_sub_agent_and_c_shows_it_in_the_chat() {
        use low_types::{AgentPhase as P, AgentStatus as S};
        let mut tui = agents_turn(&[(S::Running, Some(P::Tool)), (S::Running, Some(P::Thinking))]);
        // Enough before it that the batch is out of sight.
        for i in 0..40 {
            tui.app
                .state
                .note(low_types::Level::Info, format!("line {i}"));
        }
        let sent = Sent::default();
        tui.on_key(ctrl('g'), &sent);
        tui.on_key(key(KeyCode::Down), &sent);
        tui.on_key(key(KeyCode::Char('s')), &sent);
        assert_eq!(
            sent.0.borrow().as_slice(),
            &[Op::StopAgent {
                call: "toolu_1".into()
            }]
        );
        let mut term = Terminal::new(TestBackend::new(100, 24)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        assert!(
            s.lines().last().unwrap().starts_with(" Stopped Task 1."),
            "{s}"
        );
        // `c`: the chat, held at the batch's line.
        tui.on_key(key(KeyCode::Char('c')), &sent);
        assert!(!tui.agents_open());
        let head = tui
            .app
            .state
            .cells
            .iter()
            .position(|c| c.call.as_deref() == Some("toolu_0"))
            .unwrap();
        assert_eq!(tui.app.view.top, (head, 0));
        assert!(!tui.app.view.follow);
        term.draw(|f| tui.draw(f)).unwrap();
        assert!(
            screen(&term).contains("● 2 sub-agents"),
            "{}",
            screen(&term)
        );
    }

    /// `NO_COLOR`: no colour anywhere on the screen, every state still a glyph and a word.
    #[test]
    fn the_agents_screen_without_colour() {
        use low_types::{AgentPhase as P, AgentStatus as S};
        let mut tui = agents_turn(&[(S::Running, Some(P::Tool)), (S::Queued, None)]);
        tui.app.pal = crate::style::Palette::new(low_view::theme::mono());
        tui.on_key(ctrl('g'), &|_: Op| {});
        let mut term = Terminal::new(TestBackend::new(100, 24)).unwrap();
        term.draw(|f| tui.draw(f)).unwrap();
        let s = screen(&term);
        assert!(s.contains("● Task 0 · grep parse src"), "{s}");
        assert!(s.contains("◷ Task 1 · queued"), "{s}");
        let buf = term.backend().buffer();
        for y in 0..24 {
            for x in 0..100 {
                let c = &buf[(x, y)];
                assert!(
                    c.fg == ratatui::style::Color::Reset && c.bg == ratatui::style::Color::Reset,
                    "({x}, {y}) {c:?}\n{s}"
                );
            }
        }
    }
}
