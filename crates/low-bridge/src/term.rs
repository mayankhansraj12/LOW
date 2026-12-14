//! `term.*` and `term.frame` (package R3): a session shown through the terminal interface.
//!
//! `term.open` attaches to the session's engine a second time and builds a [`TuiSession`]
//! (the same code as `low` in a terminal) with a ratatui [`TestBackend`] the size of the
//! app's grid. One task per open view then folds in the engine's events and the user's
//! input, draws when the session, the size or the input changed, at most 25 times a second
//! (the spinner moves at most 8 times a second, and only while a turn runs), and sends the
//! rows that differ from the last frame sent. With nothing happening it never wakes. Like a
//! session view it reserves a writer slot before it draws, so a slow client gets the latest
//! picture once instead of a backlog, and while the window is hidden it sends nothing.
//!
//! While a terminal view is open, the session's rich view holds back its cell patches and
//! keeps sending status, pending, todos and changes, so the sidebar and the inspector stay
//! live; the cells catch up when the view closes. When the terminal program ends (`/gui`,
//! `/quit`, Ctrl+D, Ctrl+C on an empty prompt) the host closes the view and sends
//! `term.exit`, so the app shows the rich view (proposed in `docs/bridge-protocol.md`).
//!
//! The Agents screen's page of one sub-agent (`t` on its row, ui-spec.md 6.18) is fed here,
//! as `low` in a terminal feeds it: when the interface asks for a sub-agent, the view finds
//! it with the session's engine (`low_core::subagent::watch`: the running child's own
//! engine, else its log), hands it over, and while it runs passes its events on, until the
//! page closes. Nothing is watched while no page is open.
//!
//! A frame row is a list of runs: cells with one style, left to right. Blank cells that
//! paint nothing are left out, or join the words on either side of them; a wide glyph, or
//! a grapheme of more than one character, is a run of its own, so columns cannot drift.
//! Colours equal to the theme's text and background (as the view opened) are left out:
//! the app paints those itself.

use crate::dispatch::{Ctx, Reply, unknown_session};
use crate::session_view::Views;
use crate::stdio::{Out, Reserve};
use crate::wire::{
    self, Envelope, ErrorKind, Notification, Request, RpcError, SendAction, SendResult, TermFrame,
    TermInput, TermInputParams, TermKey, TermLine, TermRun, TermSize, attr,
};
use low_core::engine::EngineHandle;
use low_core::subagent::Watch;
use low_tui::{
    AgentSource, KeyCode, KeyEvent, KeyModifiers, TuiExit, TuiOptions, TuiSession, UiPrefs,
};
use low_types::{Decision, Event, Op, SessionId, Snapshot};
use low_view::{Phase, Theme};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::{Buffer, Cell, CellWidth};
use ratatui::style::{Color, Modifier};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

/// At most one frame this often: 25 a second.
const FRAME_INTERVAL: Duration = Duration::from_millis(40);
/// The spinner moves this often while a turn runs (8 times a second)...
const SPINNER_INTERVAL: Duration = Duration::from_millis(125);
/// ...and this often while a local model reads the prompt, which can take minutes.
const READING_SPINNER_INTERVAL: Duration = Duration::from_millis(250);
/// The largest grid: room for a 4K screen at a small font size.
const MAX_COLS: u16 = 1000;
const MAX_ROWS: u16 = 500;
/// Lines one `term.input` scrolls at most.
const MAX_SCROLL: i32 = 3000;
/// Events folded in before the task looks at its other inputs again.
const DRAIN: usize = 512;
/// [`TermRun::a`] bit for crossed-out text (proposed: `wire::attr` has the others).
const STRIKE: u8 = 32;
/// Attributes that show on a blank cell, besides its background.
const SHOWS_ON_BLANK: u8 = attr::UNDERLINE | attr::REVERSE | STRIKE;

/// Package R3: `term.open`, `term.input`, `term.resize` and `term.close`.
pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply> {
    Some(match req {
        Request::TermOpen(p) => open(ctx, p).await,
        Request::TermInput(p) => input(ctx, p).await,
        Request::TermResize(p) => resize(ctx, p).await,
        Request::TermClose(p) => close(ctx, &p.id),
        _ => return None,
    })
}

/// Whether the session's terminal view is open: a rich view attached meanwhile holds back
/// its cell patches too.
pub(crate) fn is_open(ctx: &Ctx, id: &SessionId) -> bool {
    ctx.state::<Terms>().sender(id).is_some()
}

fn not_open(id: &SessionId) -> Reply {
    Reply::error(
        ErrorKind::NotAttached,
        format!("session {id} has no terminal view open (term.open first)"),
    )
}

fn check_size(method: &str, cols: u16, rows: u16) -> Result<(), Reply> {
    if (1..=MAX_COLS).contains(&cols) && (1..=MAX_ROWS).contains(&rows) {
        return Ok(());
    }
    Err(Reply::err(RpcError::bad_params(format!(
        "{method}: cols must be 1 to {MAX_COLS} and rows 1 to {MAX_ROWS}"
    ))))
}

async fn open(ctx: &Arc<Ctx>, p: &TermSize) -> Reply {
    if let Err(r) = check_size("term.open", p.cols, p.rows) {
        return r;
    }
    let engine = match ctx.engine(&p.id) {
        Ok(e) => e,
        Err(r) => return r,
    };
    let Some((snap, events)) = engine.attach().await else {
        return unknown_session(&p.id);
    };
    let mut view = TermView::new(ctx, &snap, engine, p.cols, p.rows);
    if intro_due(ctx, p.intro) {
        view.start_intro(&ctx.host.paths().state.join("ui.toml"));
    }
    view.draw();
    let frame = view.frame().expect("the first frame is full");
    let terms = ctx.state::<Terms>();
    let (tx, cmds) = mpsc::unbounded_channel();
    let generation = terms.insert(p.id.clone(), tx.clone());
    // The rich view holds back its cell patches meanwhile; the inspector stays live.
    ctx.views.set_paused(&p.id, true);
    let task = ViewTask {
        view,
        events,
        cmds,
        out: ctx.out.clone(),
        visible: ctx.visible(),
    };
    let (id, views) = (p.id.clone(), ctx.views.clone());
    tokio::spawn(async move {
        task.run().await;
        // Ended on its own (the terminal program quit, the engine stopped, the client went
        // away), not replaced or closed: the rich view resumes.
        if terms.remove_if(&id, generation) {
            views.set_paused(&id, false);
        }
    });
    Reply::ok(&frame).then(move || {
        let _ = tx.send(Cmd::Start);
    })
}

async fn input(ctx: &Arc<Ctx>, p: &TermInputParams) -> Reply {
    let input = match Input::from_wire(&p.input) {
        Ok(i) => i,
        Err(e) => return Reply::err(RpcError::bad_params(format!("term.input: {e}"))),
    };
    let Some(tx) = ctx.state::<Terms>().sender(&p.id) else {
        return not_open(&p.id);
    };
    let (answer, answered) = oneshot::channel();
    let (queued, hold) = oneshot::channel();
    let cmd = Cmd::Input {
        input,
        answer,
        queued: hold,
    };
    if tx.send(cmd).is_err() {
        return not_open(&p.id);
    }
    let Ok(Answer { exit, link }) = answered.await else {
        return not_open(&p.id);
    };
    // A page of the app's the input asked for, in `session.send`'s shape; `{}` otherwise.
    let reply = match &link {
        Some(link) => Reply::ok(link),
        None => Reply::empty(),
    };
    match exit {
        None => reply.then(move || drop(queued)),
        // The terminal program ended and its view closed: the app shows the rich view.
        Some(exit) => {
            let (out, line) = (ctx.out.clone(), exit_line(&p.id, exit));
            reply.then(move || {
                tokio::spawn(async move { out.send(line).await });
            })
        }
    }
}

/// What one input did: how it ended the terminal program, if it did, and the page of the
/// app's it asked for, if it did.
struct Answer {
    exit: Option<TuiExit>,
    link: Option<SendResult>,
}

/// The app's page a link asks for, as `session.send` answers the same command in the rich
/// view (plan-tui-settings 5.7): the terminal view here has no settings area of its own.
fn link_result(link: low_tui::Link) -> SendResult {
    use low_tui::Link;
    let (action, arg) = match link {
        Link::Settings(words) => (SendAction::Settings, words.filter(|w| !w.is_empty())),
        Link::Models => (SendAction::Models, None),
        Link::Usage(range) => (SendAction::Usage, range),
        Link::Skills => (SendAction::Skills, None),
    };
    SendResult { action, arg }
}

async fn resize(ctx: &Arc<Ctx>, p: &TermSize) -> Reply {
    if let Err(r) = check_size("term.resize", p.cols, p.rows) {
        return r;
    }
    let Some(tx) = ctx.state::<Terms>().sender(&p.id) else {
        return not_open(&p.id);
    };
    let (done, resized) = oneshot::channel();
    let (queued, hold) = oneshot::channel();
    let cmd = Cmd::Resize {
        cols: p.cols,
        rows: p.rows,
        done,
        queued: hold,
    };
    if tx.send(cmd).is_err() || resized.await.is_err() {
        return not_open(&p.id);
    }
    Reply::empty().then(move || drop(queued))
}

/// Closing a view that is not open is not an error.
fn close(ctx: &Ctx, id: &SessionId) -> Reply {
    if ctx.state::<Terms>().remove(id) {
        ctx.views.set_paused(id, false);
    }
    Reply::empty()
}

/// Whether the view `term.open` opens plays the terminal's launch animation (ui-spec.md
/// 6.14): the client offers it (`intro`: its reduce motion is off, it is not a scripted
/// run), only the first view the client offers it for in this host run, and `[ui] intro`
/// with `ui.toml`'s `intro_seen` says it is due; never with `LOW_INTRO=0` or the app's
/// reduced motion. The view checks the grid's size itself.
fn intro_due(ctx: &Ctx, offered: bool) -> bool {
    if !offered || ctx.state::<IntroOffered>().0.swap(true, Ordering::Relaxed) {
        return false;
    }
    let cfg = ctx.host.config();
    let off = std::env::var("LOW_INTRO").is_ok_and(|v| v.trim() == "0")
        || cfg.app.reduce_motion
        || cfg.app.motion == low_types::MotionSetting::Reduced;
    let prefs = UiPrefs::load(&ctx.host.paths().state.join("ui.toml"));
    !off && prefs.intro_due(cfg.ui.intro, env!("CARGO_PKG_VERSION"))
}

/// A view was offered the launch animation in this host run.
#[derive(Default)]
struct IntroOffered(std::sync::atomic::AtomicBool);

/// `term.exit` (proposed): the terminal program ended, `gui` for `/gui` or `/tui` and
/// `quit` for `/quit`, Ctrl+D and Ctrl+C on an empty prompt.
fn exit_line(id: &SessionId, exit: TuiExit) -> String {
    let reason = match exit {
        TuiExit::SwitchToGui | TuiExit::HandOffToApp => "gui",
        TuiExit::Quit | TuiExit::Restart => "quit",
    };
    let params = serde_json::json!({"id": id, "reason": reason});
    Envelope::notification("term.exit", params).to_line()
}

/// The options `low` gives the terminal interface, from the same files: the theme and
/// preferences in effect (as `hello` reports them), and `/gui` to switch back.
fn options(ctx: &Ctx) -> TuiOptions {
    let cfg = ctx.host.config();
    let paths = ctx.host.paths();
    let prefs_file = paths.state.join("ui.toml");
    let mut prefs = UiPrefs::load(&prefs_file);
    if !UiPrefs::sets_thinking(&prefs_file) {
        prefs.show_thinking = cfg.ui.show_thinking;
    }
    let name = prefs.theme.clone().unwrap_or_else(|| cfg.ui.theme.clone());
    let theme = low_view::theme::load(&paths.themes_dir(), &name)
        .unwrap_or_else(|_| low_view::theme::low_dark());
    TuiOptions {
        theme,
        themes_dir: paths.themes_dir(),
        prefs,
        prefs_file,
        auto_allowed: ctx.auto_allowed(),
        gui_available: true,
        intro: false,
    }
}

// ---------------------------------------------------------------------------------------
// The open views
// ---------------------------------------------------------------------------------------

#[derive(Default)]
struct Terms {
    map: Mutex<HashMap<SessionId, Entry>>,
    generation: AtomicU64,
}

struct Entry {
    generation: u64,
    tx: mpsc::UnboundedSender<Cmd>,
}

impl Terms {
    fn sender(&self, id: &SessionId) -> Option<mpsc::UnboundedSender<Cmd>> {
        self.map.lock().unwrap().get(id).map(|e| e.tx.clone())
    }

    /// Register the view of `id`, stopping the one it replaces; returns its generation.
    fn insert(&self, id: SessionId, tx: mpsc::UnboundedSender<Cmd>) -> u64 {
        let generation = self.generation.fetch_add(1, Ordering::Relaxed);
        let old = self
            .map
            .lock()
            .unwrap()
            .insert(id, Entry { generation, tx });
        if let Some(old) = old {
            let _ = old.tx.send(Cmd::Stop);
        }
        generation
    }

    /// Stop the view of `id`. False when none was open.
    fn remove(&self, id: &SessionId) -> bool {
        match self.map.lock().unwrap().remove(id) {
            Some(e) => {
                let _ = e.tx.send(Cmd::Stop);
                true
            }
            None => false,
        }
    }

    /// Forget the view of `id` if it is still the one of `generation`.
    fn remove_if(&self, id: &SessionId, generation: u64) -> bool {
        let mut map = self.map.lock().unwrap();
        if map.get(id).is_some_and(|e| e.generation == generation) {
            map.remove(id);
            return true;
        }
        false
    }
}

/// What a view's task is asked to do. `queued` resolves once the request's reply is
/// queued; no frame goes out before that, so the rows it changed follow the reply.
enum Cmd {
    /// The `term.open` reply is queued: frames may follow.
    Start,
    /// Answered with how the terminal program ended, if this ended it, and the app's page
    /// it asked for.
    Input {
        input: Input,
        answer: oneshot::Sender<Answer>,
        queued: oneshot::Receiver<()>,
    },
    Resize {
        cols: u16,
        rows: u16,
        done: oneshot::Sender<()>,
        queued: oneshot::Receiver<()>,
    },
    Stop,
}

// ---------------------------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------------------------

/// What the user did, as the terminal interface takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Input {
    Key(KeyEvent),
    Paste(String),
    /// Lines up (negative: down).
    Scroll(i32),
    /// A click on a cell: it ends the launch.
    Click,
    Nothing,
}

impl Input {
    fn from_wire(input: &TermInput) -> Result<Self, String> {
        Ok(match input {
            TermInput::Key(k) => Input::Key(key_event(k)?),
            // One character is typed (a dead key); more is inserted at once (an input
            // method's commit), as a paste.
            TermInput::Text(text) => {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (None, _) => Input::Nothing,
                    (Some(c), None) => typed(c).map_or(Input::Nothing, Input::Key),
                    _ => Input::Paste(text.clone()),
                }
            }
            TermInput::Paste(text) => Input::Paste(text.clone()),
            TermInput::Scroll(lines) => Input::Scroll(*lines),
            TermInput::Click(_) => Input::Click,
        })
    }
}

/// A typed character as the key a terminal reports.
fn typed(c: char) -> Option<KeyEvent> {
    let code = match c {
        '\n' | '\r' => KeyCode::Enter,
        '\t' => KeyCode::Tab,
        c if c.is_control() => return None,
        c => KeyCode::Char(c),
    };
    Some(KeyEvent::new(code, KeyModifiers::NONE))
}

/// A `term.input` key as crossterm reports the same key in a terminal. With Ctrl, letters
/// are lower case, as terminals send them.
fn key_event(k: &TermKey) -> Result<KeyEvent, String> {
    use wire::KeyCode as W;
    let mut mods = KeyModifiers::NONE;
    for m in &k.mods {
        mods |= match m {
            wire::KeyMod::Shift => KeyModifiers::SHIFT,
            wire::KeyMod::Ctrl => KeyModifiers::CONTROL,
            wire::KeyMod::Alt => KeyModifiers::ALT,
        };
    }
    let code = match k.code {
        W::Char => {
            let ch = k.ch.as_deref().unwrap_or_default();
            let mut chars = ch.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if !c.is_control() => {
                    KeyCode::Char(if mods.contains(KeyModifiers::CONTROL) {
                        c.to_ascii_lowercase()
                    } else {
                        c
                    })
                }
                _ => {
                    return Err(format!(
                        "`char` takes one character in `ch` (not a control character), not {ch:?}"
                    ));
                }
            }
        }
        W::Enter => KeyCode::Enter,
        W::Tab => KeyCode::Tab,
        W::BackTab => KeyCode::BackTab,
        W::Backspace => KeyCode::Backspace,
        W::Esc => KeyCode::Esc,
        W::Up => KeyCode::Up,
        W::Down => KeyCode::Down,
        W::Left => KeyCode::Left,
        W::Right => KeyCode::Right,
        W::Home => KeyCode::Home,
        W::End => KeyCode::End,
        W::PageUp => KeyCode::PageUp,
        W::PageDown => KeyCode::PageDown,
        W::Delete => KeyCode::Delete,
        W::Insert => KeyCode::Insert,
        W::F => match k.n {
            Some(n @ 1..=35) => KeyCode::F(n),
            _ => return Err("`f` takes `n` from 1 to 35".into()),
        },
    };
    Ok(KeyEvent::new(code, mods))
}

/// Allow everything in the app's terminal view: the host keeps the confirmation for the
/// session's project (`permissions.allow_all_info`, `permissions.ack_allow_all`).
struct HostAllowAll {
    host: low_core::host::Host,
    cwd: std::path::PathBuf,
}

impl HostAllowAll {
    fn project(&self) -> Result<low_types::ProjectId, String> {
        let canonical = low_types::fs::canonicalize(&self.cwd).ok();
        self.host
            .projects()
            .into_iter()
            .find(|p| {
                p.path == self.cwd
                    || (canonical.is_some()
                        && low_types::fs::canonicalize(&p.path).ok() == canonical)
            })
            .map(|p| p.id)
            .ok_or_else(|| "this session's project is not in the app's list".to_string())
    }
}

impl low_tui::AllowAll for HostAllowAll {
    fn info(&self) -> Result<low_types::AllowAllInfo, String> {
        self.host
            .allow_all_info(&self.project()?)
            .map_err(|e| e.to_string())
    }

    fn confirm(&self) -> Result<(), String> {
        self.host
            .ack_allow_all(&self.project()?)
            .map_err(|e| e.to_string())
    }
}

// ---------------------------------------------------------------------------------------
// One view
// ---------------------------------------------------------------------------------------

/// The terminal interface of one session and what the client holds of it.
struct TermView {
    id: SessionId,
    tui: TuiSession,
    terminal: Terminal<TestBackend>,
    engine: EngineHandle,
    views: Arc<Views>,
    screen: Screen,
    /// A run of text or reasoning deltas not applied yet. The interface parses an answer's
    /// markdown again on every delta, so a run is applied once, before it draws.
    deferred: Option<Event>,
    /// Woken when a file `/attach` stages has news (`TuiSession::poll_files`).
    staged: Arc<tokio::sync::Notify>,
    /// When the launch animation started, while it plays.
    intro_start: Option<Instant>,
    /// The sub-agent whose page is open, while it is being found.
    finding: Option<(String, Finding)>,
    /// The sub-agent whose page is open, while it runs: its events.
    watched: Option<(String, mpsc::UnboundedReceiver<Event>)>,
}

/// A sub-agent being found for its page.
type Finding = Pin<Box<dyn Future<Output = Watch> + Send>>;

impl TermView {
    fn new(ctx: &Ctx, snap: &Snapshot, engine: EngineHandle, cols: u16, rows: u16) -> Self {
        let opts = options(ctx);
        let defaults = Defaults::of(&opts.theme);
        let mut tui = TuiSession::new(snap, opts);
        // The user's `[keys]` and commands, as `low` in a terminal has them.
        tui.configure(ctx.host.paths(), std::path::Path::new(&snap.session.cwd));
        // The app paints the cells itself, so the theme's colours can be exact.
        tui.set_truecolor(true);
        // `/mode allow-all` confirms through the host, as the rich view's dialog does.
        tui.set_allow_all(Box::new(HostAllowAll {
            host: ctx.host.clone(),
            cwd: std::path::PathBuf::from(&snap.session.cwd),
        }));
        // `/attach` and pasted paths stage into the host's store, as the rich view does.
        let staged = Arc::new(tokio::sync::Notify::new());
        let wake = staged.clone();
        tui.set_files(Arc::new(
            low_tui::StoreFiles::new(
                ctx.host.files(),
                tokio::runtime::Handle::current(),
                "terminal",
            )
            .with_wake(Arc::new(move || wake.notify_one())),
        ));
        let Ok(terminal) = Terminal::new(TestBackend::new(cols, rows));
        Self {
            id: snap.session.id.clone(),
            tui,
            terminal,
            engine,
            views: ctx.views.clone(),
            screen: Screen::new(defaults),
            deferred: None,
            staged,
            intro_start: None,
            finding: None,
            watched: None,
        }
    }

    /// Follow the interface's sub-agent page: a page closed stops following its sub-agent
    /// (before a request, as `[` and `]` close one page and ask for the next at once); one
    /// asked for is looked up, or answered missing when the session has no such node. True
    /// when there is something new to draw.
    fn pump_agents(&mut self) -> bool {
        let mut changed = false;
        if self.tui.take_agent_closed() {
            self.finding = None;
            self.watched = None;
            changed = true;
        }
        if let Some(call) = self.tui.take_agent_request() {
            self.finding = None;
            self.watched = None;
            match self.tui.state().agents.get(&call).map(|e| e.node.clone()) {
                Some(node) => {
                    let engine = self.engine.clone();
                    let find: Finding =
                        Box::pin(async move { low_core::subagent::watch(&engine, &node).await });
                    self.finding = Some((call, find));
                }
                None => self.tui.agent_opened(&call, AgentSource::Missing),
            }
            changed = true;
        }
        changed
    }

    /// What was found for the page's sub-agent: the page shows it, and a running one's
    /// events are followed.
    fn agent_found(&mut self, call: String, found: Watch) {
        let source = match found {
            Watch::Live(snap, events) => {
                self.watched = Some((call.clone(), events));
                AgentSource::Live(snap)
            }
            Watch::Saved(snap) => AgentSource::Saved(snap),
            Watch::NotStarted => AgentSource::NotStarted,
            Watch::Missing => AgentSource::Missing,
        };
        self.tui.agent_opened(&call, source);
    }

    /// The page's sub-agent's event `first` and those queued after it, up to [`DRAIN`], a
    /// run of deltas joined into one. `None` closed its stream: what the page shows stays.
    fn agent_events(&mut self, first: Option<Event>) {
        let Some((call, events)) = self.watched.as_mut() else {
            return;
        };
        let Some(first) = first else {
            self.watched = None;
            return;
        };
        let mut run: Vec<Event> = vec![first];
        for _ in 0..DRAIN {
            match events.try_recv() {
                Ok(e) => match (run.last_mut(), &e) {
                    (
                        Some(Event::TextDelta { index: i, text: t }),
                        Event::TextDelta { index, text },
                    )
                    | (
                        Some(Event::ThinkingDelta { index: i, text: t }),
                        Event::ThinkingDelta { index, text },
                    ) if i == index => t.push_str(text),
                    _ => run.push(e),
                },
                Err(_) => break,
            }
        }
        for e in &run {
            self.tui.agent_event(call, e);
        }
    }

    /// Start the launch animation for the grid's size, and note in `ui.toml` that it
    /// played (the whole launch from 64 x 20, the mini form from 40 x 12, else none).
    fn start_intro(&mut self, prefs_file: &std::path::Path) {
        let area = self.terminal.backend().buffer().area;
        if self.tui.start_intro(area.width, area.height) {
            self.intro_start = Some(Instant::now());
            let _ = UiPrefs::mark_intro_seen(prefs_file, env!("CARGO_PKG_VERSION"));
        }
    }

    /// The launch animation plays.
    fn intro_live(&self) -> bool {
        self.intro_start.is_some() && self.tui.intro_live()
    }

    /// Move the launch to the frame due now; true when there is something new to draw.
    fn intro_tick(&mut self) -> bool {
        let Some(start) = self.intro_start else {
            return false;
        };
        if !self.tui.intro_at(start.elapsed()) {
            self.intro_start = None;
        }
        true
    }

    /// End the launch at once: the next drawing is the interface.
    fn end_intro(&mut self) {
        if self.intro_start.take().is_some() {
            self.tui.end_intro();
        }
    }

    /// Take what staging files reported; true when there is something new to draw.
    fn poll_files(&mut self) -> bool {
        self.flush();
        self.tui.poll_files()
    }

    fn apply(&mut self, ev: Event) {
        match (&ev, &mut self.deferred) {
            (
                Event::TextDelta { index, text },
                Some(Event::TextDelta {
                    index: i,
                    text: run,
                }),
            )
            | (
                Event::ThinkingDelta { index, text },
                Some(Event::ThinkingDelta {
                    index: i,
                    text: run,
                }),
            ) if index == i => {
                run.push_str(text);
                return;
            }
            _ => {}
        }
        self.flush();
        if matches!(ev, Event::TextDelta { .. } | Event::ThinkingDelta { .. }) {
            self.deferred = Some(ev);
        } else {
            self.tui.apply(&ev);
        }
    }

    fn flush(&mut self) {
        if let Some(e) = self.deferred.take() {
            self.tui.apply(&e);
        }
    }

    /// Hand the input to the terminal interface; returns how it ended, if it did, and the
    /// app's page it asked for.
    fn input(&mut self, input: Input) -> Answer {
        self.flush();
        match input {
            Input::Key(key) => self.key(key),
            Input::Paste(text) => self.tui.on_paste(&text),
            // Lines up on the wire; the interface counts toward the end. It holds the
            // window while lines arrive, and never touches the message box (plan 4.1).
            // A click or the wheel ends the launch, and does nothing else.
            Input::Scroll(_) | Input::Click if self.intro_live() => self.end_intro(),
            Input::Scroll(lines) => self.tui.on_scroll(-lines.clamp(-MAX_SCROLL, MAX_SCROLL)),
            Input::Click | Input::Nothing => {}
        }
        // A key or a paste ended it.
        if !self.tui.intro_live() {
            self.intro_start = None;
        }
        Answer {
            exit: self.tui.exit(),
            link: self.links(),
        }
    }

    /// The last of the app's pages the terminal interface asked for (`/settings`,
    /// `/config`, `/models`, the keymap's Settings, Model manager and Usage). Its other
    /// requests come only from a settings area, which it never opens here: no host is set.
    fn links(&mut self) -> Option<SendResult> {
        let mut link = None;
        while let Some(r) = self.tui.take_request() {
            if let low_tui::Request::Link(l) = r {
                link = Some(link_result(l));
            }
        }
        link
    }

    fn key(&mut self, key: KeyEvent) {
        let (engine, views, id) = (&self.engine, &self.views, &self.id);
        let send = |op: Op| {
            // An answer leaves the rich view's `pending` at once, and an allowed call shows
            // as running, as with `session.op`.
            match &op {
                Op::Approval { request, decision } => {
                    let allowed = !matches!(decision, Decision::Deny { .. });
                    views.decided(id, *request, allowed);
                }
                Op::AskAnswer { request, .. } => views.answered(id, *request),
                _ => {}
            }
            engine.send(op);
        };
        self.tui.on_key(key, &send);
    }

    fn resize(&mut self, cols: u16, rows: u16) {
        self.terminal.backend_mut().resize(cols, rows);
        self.screen.full = true;
        // The launch goes on at the new size from where it was; a size too small for it
        // ends it.
        if self.intro_live() && !self.tui.start_intro(cols, rows) {
            self.intro_start = None;
        } else if let Some(start) = self.intro_start {
            self.tui.intro_at(start.elapsed());
        }
    }

    /// A turn runs, or the header's mark moves after the launch: the view ticks.
    fn busy(&self) -> bool {
        self.tui.state().busy || self.tui.animating()
    }

    fn tick_interval(&self) -> Duration {
        if let Some(every) = self
            .intro_live()
            .then(|| self.tui.intro_interval())
            .flatten()
        {
            every
        } else if self.tui.state().phase == Phase::Reading {
            READING_SPINNER_INTERVAL
        } else {
            SPINNER_INTERVAL
        }
    }

    /// Move the launch, or the spinner; true when there is something new to draw.
    fn tick(&mut self) -> bool {
        self.flush();
        if self.intro_start.is_some() {
            return self.intro_tick();
        }
        self.tui.tick()
    }

    fn draw(&mut self) {
        self.flush();
        let tui = &mut self.tui;
        let Ok(_) = self.terminal.draw(|frame| tui.draw(frame));
    }

    /// The frame from what the client holds to the last drawing, `None` when nothing it
    /// shows changed.
    fn frame(&mut self) -> Option<TermFrame> {
        let backend = self.terminal.backend();
        let area = backend.buffer().area;
        let at = backend.cursor_position();
        let cursor = (backend.cursor_visible() && area.contains(at)).then_some([at.x, at.y]);
        self.screen.frame(&self.id, backend.buffer(), cursor)
    }
}

// ---------------------------------------------------------------------------------------
// Frames
// ---------------------------------------------------------------------------------------

/// The colours runs leave out: the theme's text and background as the view opened (the
/// app paints those), or none for a theme that uses the terminal's own colours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Defaults {
    fg: Option<[u8; 3]>,
    bg: Option<[u8; 3]>,
}

impl Defaults {
    fn of(theme: &Theme) -> Self {
        if theme.terminal_default {
            return Self::default();
        }
        let (t, b) = (theme.colors.text, theme.colors.background);
        Self {
            fg: Some([t.0, t.1, t.2]),
            bg: Some([b.0, b.1, b.2]),
        }
    }
}

/// What the client holds of the grid, and the next frame.
struct Screen {
    defaults: Defaults,
    /// Each row as last sent.
    sent: Vec<Vec<TermRun>>,
    sent_cols: u16,
    sent_cursor: Option<[u16; 2]>,
    seq: u64,
    /// The next frame clears the grid (the first one, and the one after a resize).
    full: bool,
}

impl Screen {
    fn new(defaults: Defaults) -> Self {
        Self {
            defaults,
            sent: Vec::new(),
            sent_cols: 0,
            sent_cursor: None,
            seq: 0,
            full: true,
        }
    }

    /// The rows of `buf` that differ from what the client holds (all of them, in a full
    /// frame), or `None` when neither they nor the cursor changed.
    fn frame(
        &mut self,
        id: &SessionId,
        buf: &Buffer,
        cursor: Option<[u16; 2]>,
    ) -> Option<TermFrame> {
        let (cols, rows) = (buf.area.width, buf.area.height);
        let full = self.full || cols != self.sent_cols || self.sent.len() != usize::from(rows);
        if full {
            self.sent = vec![Vec::new(); usize::from(rows)];
        }
        let mut lines = Vec::new();
        for y in 0..rows {
            let runs = encode_row(buf, y, self.defaults);
            let held = &mut self.sent[usize::from(y)];
            if *held != runs {
                lines.push(TermLine {
                    y,
                    runs: runs.clone(),
                });
                *held = runs;
            }
        }
        if !full && lines.is_empty() && cursor == self.sent_cursor {
            return None;
        }
        self.full = false;
        self.sent_cols = cols;
        self.sent_cursor = cursor;
        self.seq += 1;
        Some(TermFrame {
            id: id.clone(),
            seq: self.seq,
            cols,
            rows,
            cursor,
            full,
            lines,
        })
    }
}

/// A cell's colours and attributes, as a run carries them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    fg: Option<[u8; 3]>,
    bg: Option<[u8; 3]>,
    a: u8,
}

impl Look {
    fn of(cell: &Cell, d: Defaults) -> Self {
        Self {
            fg: colour(cell.fg, d.fg),
            bg: colour(cell.bg, d.bg),
            a: attributes(cell.modifier),
        }
    }

    /// A blank cell with this look paints nothing: the theme's background, no line under
    /// or through it, colours not swapped.
    fn invisible_when_blank(&self) -> bool {
        self.bg.is_none() && self.a & SHOWS_ON_BLANK == 0
    }
}

/// A run being built.
struct Building {
    x: u16,
    text: String,
    look: Look,
}

impl Building {
    /// Whether the next cell, `blank` or not, continues this run.
    fn takes(&self, look: &Look, blank: bool) -> bool {
        *look == self.look
            // A blank's text colour does not show, nor do bold, dim or italic.
            || (blank
                && look.bg == self.look.bg
                && look.a & SHOWS_ON_BLANK == 0
                && self.look.a & SHOWS_ON_BLANK == 0)
    }
}

fn run(x: u16, text: String, look: Look) -> TermRun {
    let hex = |c: Option<[u8; 3]>| c.map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"));
    TermRun {
        x,
        t: text,
        fg: hex(look.fg),
        bg: hex(look.bg),
        a: look.a,
    }
}

/// One row of a frame.
#[derive(Default)]
struct Row {
    runs: Vec<TermRun>,
    building: Option<Building>,
    /// Blanks that paint nothing after `building`: kept only if the run goes on.
    gap: usize,
}

impl Row {
    fn cell(&mut self, x: u16, symbol: &str, width: u16, look: Look) {
        let blank = symbol.bytes().all(|b| b == b' ');
        if blank && look.invisible_when_blank() {
            match &self.building {
                Some(b) if width == 1 && b.look.invisible_when_blank() => self.gap += 1,
                _ => self.end(),
            }
            return;
        }
        if width > 1 || symbol.chars().nth(1).is_some() {
            // Wide, or more than one character: alone, so columns cannot drift.
            self.end();
            self.runs.push(run(x, symbol.to_string(), look));
            return;
        }
        let symbol = if blank { " " } else { symbol };
        if let Some(b) = &mut self.building
            && b.takes(&look, blank)
        {
            b.text.extend(std::iter::repeat_n(' ', self.gap));
            b.text.push_str(symbol);
            self.gap = 0;
            return;
        }
        self.end();
        self.building = Some(Building {
            x,
            text: symbol.to_string(),
            look,
        });
    }

    fn end(&mut self) {
        if let Some(b) = self.building.take() {
            self.runs.push(run(b.x, b.text, b.look));
        }
        self.gap = 0;
    }

    fn finish(mut self) -> Vec<TermRun> {
        self.end();
        self.runs
    }
}

/// Row `y` of `buf` as runs.
fn encode_row(buf: &Buffer, y: u16, defaults: Defaults) -> Vec<TermRun> {
    let area = buf.area;
    let mut row = Row::default();
    let mut x = 0;
    while x < area.width {
        let cell = &buf[(area.x + x, area.y + y)];
        // A wide glyph covers the cells after it: they are not drawn.
        let width = cell.cell_width().clamp(1, area.width - x);
        let symbol = if cell.modifier.contains(Modifier::HIDDEN) {
            " "
        } else {
            cell.symbol()
        };
        row.cell(x, symbol, width, Look::of(cell, defaults));
        x += width;
    }
    row.finish()
}

fn attributes(m: Modifier) -> u8 {
    [
        (Modifier::BOLD, attr::BOLD),
        (Modifier::DIM, attr::DIM),
        (Modifier::ITALIC, attr::ITALIC),
        (Modifier::UNDERLINED, attr::UNDERLINE),
        (Modifier::REVERSED, attr::REVERSE),
        (Modifier::CROSSED_OUT, STRIKE),
    ]
    .into_iter()
    .filter(|(m2, _)| m.contains(*m2))
    .fold(0, |a, (_, bit)| a | bit)
}

/// The 16 ANSI colours, as xterm draws them.
const ANSI: [[u8; 3]; 16] = [
    [0, 0, 0],
    [205, 0, 0],
    [0, 205, 0],
    [205, 205, 0],
    [0, 0, 238],
    [205, 0, 205],
    [0, 205, 205],
    [229, 229, 229],
    [127, 127, 127],
    [255, 0, 0],
    [0, 255, 0],
    [255, 255, 0],
    [92, 92, 255],
    [255, 0, 255],
    [0, 255, 255],
    [255, 255, 255],
];

/// xterm's 256-colour palette.
fn indexed(i: u8) -> [u8; 3] {
    match i {
        0..=15 => ANSI[usize::from(i)],
        16..=231 => {
            let i = i - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
            [level(i / 36), level(i / 6 % 6), level(i % 6)]
        }
        _ => {
            let v = 8 + 10 * (i - 232);
            [v, v, v]
        }
    }
}

/// A cell colour as `#rrggbb` digits, `None` for the terminal's default and for `default`.
fn colour(c: Color, default: Option<[u8; 3]>) -> Option<[u8; 3]> {
    let rgb = match c {
        Color::Reset => return None,
        Color::Rgb(r, g, b) => [r, g, b],
        Color::Indexed(i) => indexed(i),
        Color::Black => ANSI[0],
        Color::Red => ANSI[1],
        Color::Green => ANSI[2],
        Color::Yellow => ANSI[3],
        Color::Blue => ANSI[4],
        Color::Magenta => ANSI[5],
        Color::Cyan => ANSI[6],
        Color::Gray => ANSI[7],
        Color::DarkGray => ANSI[8],
        Color::LightRed => ANSI[9],
        Color::LightGreen => ANSI[10],
        Color::LightYellow => ANSI[11],
        Color::LightBlue => ANSI[12],
        Color::LightMagenta => ANSI[13],
        Color::LightCyan => ANSI[14],
        Color::White => ANSI[15],
    };
    (Some(rgb) != default).then_some(rgb)
}

// ---------------------------------------------------------------------------------------
// The task
// ---------------------------------------------------------------------------------------

struct ViewTask {
    view: TermView,
    events: mpsc::UnboundedReceiver<Event>,
    cmds: mpsc::UnboundedReceiver<Cmd>,
    out: Out,
    visible: watch::Receiver<bool>,
}

impl ViewTask {
    /// Fold in what is queued, up to [`DRAIN`] events. False once the engine is gone.
    fn drain(&mut self) -> bool {
        for _ in 0..DRAIN {
            match self.events.try_recv() {
                Ok(e) => self.view.apply(e),
                Err(mpsc::error::TryRecvError::Empty) => return true,
                Err(mpsc::error::TryRecvError::Disconnected) => return false,
            }
        }
        true
    }

    async fn run(mut self) {
        let mut started = false;
        // Something changed since the last drawing.
        let mut dirty = false;
        // The `term.open` reply carries the first drawing.
        let mut last_draw = Instant::now();
        let mut next_tick: Option<Instant> = None;
        let mut reserving: Option<Reserve> = None;
        let mut in_flight: Option<oneshot::Receiver<()>> = None;
        // The reply to the last input or resize is not queued yet.
        let mut hold: Option<oneshot::Receiver<()>> = None;
        let mut engine_open = true;
        let staged = self.view.staged.clone();
        loop {
            // The input or the session's events may have opened or closed a sub-agent's
            // page.
            dirty |= self.view.pump_agents();
            let shown = started && hold.is_none() && *self.visible.borrow();
            if !shown {
                reserving = None;
            }
            let now = Instant::now();
            // The spinner moves while a turn runs, and the launch while it plays, only while
            // they can be seen.
            if shown && (self.view.busy() || self.view.intro_live()) {
                next_tick.get_or_insert(now + self.view.tick_interval());
            } else {
                next_tick = None;
            }
            let due = (dirty && shown && in_flight.is_none() && reserving.is_none())
                .then_some(last_draw + FRAME_INTERVAL);
            if due.is_some_and(|d| d <= now) {
                reserving = Some(self.out.reserve());
            }
            let wake = [due.filter(|d| *d > now), next_tick]
                .into_iter()
                .flatten()
                .min();
            if !engine_open && in_flight.is_none() && !(shown && dirty) {
                break;
            }
            tokio::select! {
                biased;
                cmd = self.cmds.recv() => match cmd {
                    None | Some(Cmd::Stop) => break,
                    Some(Cmd::Start) => started = true,
                    Some(Cmd::Input { input, answer, queued }) => {
                        let answered = self.view.input(input);
                        let exit = answered.exit;
                        dirty = true;
                        let _ = answer.send(answered);
                        if exit.is_some() {
                            break;
                        }
                        hold = Some(queued);
                    }
                    Some(Cmd::Resize { cols, rows, done, queued }) => {
                        self.view.resize(cols, rows);
                        dirty = true;
                        let _ = done.send(());
                        hold = Some(queued);
                    }
                },
                _ = async { hold.as_mut().expect("held").await }, if hold.is_some() => {
                    hold = None;
                }
                permit = async { reserving.as_mut().expect("reserving").await }, if reserving.is_some() => {
                    reserving = None;
                    let Some(permit) = permit else { break };
                    engine_open &= self.drain();
                    self.view.draw();
                    last_draw = Instant::now();
                    dirty = false;
                    if let Some(frame) = self.view.frame() {
                        in_flight = Some(permit.send(Notification::TermFrame(frame).to_line()));
                    }
                }
                _ = async { in_flight.as_mut().expect("in flight").await }, if in_flight.is_some() => {
                    in_flight = None;
                }
                ev = self.events.recv(), if engine_open => match ev {
                    Some(e) => {
                        self.view.apply(e);
                        engine_open &= self.drain();
                        dirty = true;
                    }
                    None => engine_open = false,
                },
                changed = self.visible.changed() => {
                    if changed.is_err() {
                        break;
                    }
                }
                () = staged.notified() => {
                    dirty |= self.view.poll_files();
                }
                (call, found) = next_found(&mut self.view.finding) => {
                    self.view.finding = None;
                    self.view.agent_found(call, found);
                    dirty = true;
                }
                ev = next_watched(&mut self.view.watched) => {
                    self.view.agent_events(ev);
                    dirty = true;
                }
                _ = tokio::time::sleep_until(wake.unwrap_or(now)), if wake.is_some() => {
                    let now = Instant::now();
                    if next_tick.is_some_and(|t| t <= now) {
                        dirty |= self.view.tick();
                        next_tick = Some(now + self.view.tick_interval());
                    }
                }
            }
        }
    }
}

/// What was found for the page's sub-agent; never, while nothing is being found.
async fn next_found(finding: &mut Option<(String, Finding)>) -> (String, Watch) {
    match finding {
        Some((call, find)) => (call.clone(), find.await),
        None => std::future::pending().await,
    }
}

/// The next event of the page's running sub-agent; `None` once its engine stopped; never,
/// while none is followed.
async fn next_watched(
    watched: &mut Option<(String, mpsc::UnboundedReceiver<Event>)>,
) -> Option<Event> {
    match watched {
        Some((_, events)) => events.recv().await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{
        ContentBlock, ContextMeter, ItemId, Message, ModelRef, Origin, PermissionMode, Role,
        SessionInfo, SessionStats, TokenCount, TranscriptItem,
    };
    use ratatui::layout::Rect;
    use ratatui::style::Style;

    const TEXT: [u8; 3] = [200, 200, 200];
    const BACK: [u8; 3] = [10, 10, 10];
    const DEFAULTS: Defaults = Defaults {
        fg: Some(TEXT),
        bg: Some(BACK),
    };

    fn rgb(c: [u8; 3]) -> Color {
        Color::Rgb(c[0], c[1], c[2])
    }

    /// A buffer painted in the theme's text on its background, as the interface's base.
    fn buffer(width: u16, height: u16) -> Buffer {
        let mut buf = Buffer::empty(Rect::new(0, 0, width, height));
        buf.set_style(buf.area, Style::new().fg(rgb(TEXT)).bg(rgb(BACK)));
        buf
    }

    fn texts(runs: &[TermRun]) -> Vec<(u16, &str)> {
        runs.iter().map(|r| (r.x, r.t.as_str())).collect()
    }

    #[test]
    fn runs_follow_styles_and_blanks_only_join_words() {
        let mut buf = buffer(30, 1);
        let base = Style::new().fg(rgb(TEXT)).bg(rgb(BACK));
        buf.set_string(1, 0, "hello world", base);
        buf.set_string(13, 0, "red", base.fg(Color::Rgb(255, 0, 0)));
        buf.set_string(17, 0, "  x  ", base);
        let runs = encode_row(&buf, 0, DEFAULTS);
        assert_eq!(texts(&runs), [(1, "hello world"), (13, "red"), (19, "x")]);
        // The theme's own colours are left out; others are written.
        assert_eq!((runs[0].fg.as_deref(), runs[0].bg.as_deref()), (None, None));
        assert_eq!(runs[1].fg.as_deref(), Some("#ff0000"));
    }

    #[test]
    fn blanks_that_show_are_kept_and_join_their_background() {
        let mut buf = buffer(24, 1);
        let base = Style::new().fg(rgb(TEXT)).bg(rgb(BACK));
        let badge = base
            .fg(Color::Rgb(95, 191, 166))
            .add_modifier(Modifier::REVERSED);
        buf.set_string(0, 0, " ask ", badge);
        let bar = base.bg(Color::Rgb(29, 32, 38));
        buf.set_string(6, 0, " ctx  ", bar);
        buf.set_string(12, 0, "█", bar.fg(Color::Rgb(1, 2, 3)));
        buf.set_string(14, 0, "link", base.add_modifier(Modifier::UNDERLINED));
        buf.set_string(18, 0, " ", base.add_modifier(Modifier::UNDERLINED));
        let runs = encode_row(&buf, 0, DEFAULTS);
        assert_eq!(
            texts(&runs),
            [(0, " ask "), (6, " ctx  "), (12, "█"), (14, "link ")]
        );
        assert_eq!(runs[0].a, attr::REVERSE);
        assert_eq!(runs[0].fg.as_deref(), Some("#5fbfa6"));
        // A background run keeps its blanks, whatever their text colour.
        assert_eq!(runs[1].bg.as_deref(), Some("#1d2026"));
        assert_eq!(runs[3].a, attr::UNDERLINE);
    }

    #[test]
    fn wide_glyphs_and_clusters_are_runs_of_their_own() {
        let mut buf = buffer(20, 1);
        let base = Style::new().fg(rgb(TEXT)).bg(rgb(BACK));
        buf.set_string(0, 0, "ab漢字cd e\u{301}f 🦀!", base);
        let runs = encode_row(&buf, 0, DEFAULTS);
        assert_eq!(
            texts(&runs),
            [
                (0, "ab"),
                (2, "漢"),
                (4, "字"),
                (6, "cd"),
                (9, "e\u{301}"),
                (10, "f"),
                (12, "🦀"),
                (14, "!")
            ]
        );
    }

    #[test]
    fn colours_and_attributes() {
        assert_eq!(colour(Color::Reset, Some(TEXT)), None);
        assert_eq!(colour(rgb(TEXT), Some(TEXT)), None);
        assert_eq!(colour(rgb(TEXT), None), Some(TEXT));
        assert_eq!(colour(Color::Red, None), Some([205, 0, 0]));
        assert_eq!(colour(Color::Indexed(21), None), Some([0, 0, 255]));
        assert_eq!(colour(Color::Indexed(244), None), Some([128, 128, 128]));
        let all = Modifier::BOLD
            | Modifier::DIM
            | Modifier::ITALIC
            | Modifier::UNDERLINED
            | Modifier::REVERSED
            | Modifier::CROSSED_OUT
            | Modifier::SLOW_BLINK;
        assert_eq!(attributes(all), 1 | 2 | 4 | 8 | 16 | 32);
        assert_eq!(attributes(Modifier::empty()), 0);

        // Hidden text is blank; a theme with the terminal's own colours leaves out only
        // the terminal's defaults.
        let mut buf = Buffer::empty(Rect::new(0, 0, 8, 1));
        buf.set_string(0, 0, "ab", Style::new().add_modifier(Modifier::HIDDEN));
        buf.set_string(3, 0, "c", Style::new().fg(rgb(TEXT)));
        let runs = encode_row(&buf, 0, Defaults::default());
        assert_eq!(texts(&runs), [(3, "c")]);
        assert_eq!(runs[0].fg.as_deref(), Some("#c8c8c8"));
    }

    #[test]
    fn frames_carry_changed_rows_and_the_cursor() {
        let id = SessionId("s".into());
        let mut screen = Screen::new(DEFAULTS);
        let base = Style::new().fg(rgb(TEXT)).bg(rgb(BACK));
        let mut buf = buffer(10, 3);
        buf.set_string(0, 0, "one", base);
        buf.set_string(0, 2, "three", base);
        let first = screen.frame(&id, &buf, Some([1, 1])).unwrap();
        assert!(first.full);
        assert_eq!((first.seq, first.cols, first.rows), (1, 10, 3));
        // Blank rows are left out of a full frame.
        assert_eq!(first.lines.iter().map(|l| l.y).collect::<Vec<_>>(), [0, 2]);
        assert_eq!(screen.frame(&id, &buf, Some([1, 1])), None);

        // Only the changed row; a row that became blank is listed empty.
        buf.set_string(0, 0, "   ", base);
        buf.set_string(0, 1, "two", base);
        let next = screen.frame(&id, &buf, Some([3, 1])).unwrap();
        assert!(!next.full);
        assert_eq!(next.seq, 2);
        assert_eq!(next.lines.len(), 2);
        assert_eq!((next.lines[0].y, next.lines[0].runs.len()), (0, 0));
        assert_eq!(texts(&next.lines[1].runs), [(0, "two")]);
        // The cursor alone moved.
        let moved = screen.frame(&id, &buf, None).unwrap();
        assert!(moved.lines.is_empty() && moved.cursor.is_none());

        // After a resize the frame is full again.
        let bigger = buffer(12, 4);
        let full = screen.frame(&id, &bigger, None).unwrap();
        assert!(full.full && full.lines.is_empty());
        assert_eq!((full.cols, full.rows, full.seq), (12, 4, 4));
    }

    fn snapshot() -> Snapshot {
        let item = |id, origin, message| TranscriptItem {
            id: ItemId(id),
            epoch: 0,
            turn: 1,
            origin,
            message,
            tokens: TokenCount::default(),
            shown: Default::default(),
        };
        let answer = "Use `digit1`:\n\n- **漢字** take two columns\n- so does 🦀, and e\u{301} one\n\n~~struck~~ and [a link](https://example.com)";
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
            items: vec![
                item(1, Origin::User, Message::user_text("What does 漢字 mean?")),
                item(
                    2,
                    Origin::Assistant,
                    Message::new(
                        Role::Assistant,
                        vec![ContentBlock::Text {
                            text: answer.into(),
                        }],
                    ),
                ),
            ],
            live: None,
            pending: Vec::new(),
            meter: ContextMeter {
                window: 32_768,
                used: 6_100,
                ..Default::default()
            },
            todos: Vec::new(),
            changes: Vec::new(),
            pins: Vec::new(),
            queued: Vec::new(),
            mode: PermissionMode::Ask,
            model: ModelRef::new("local", "granite"),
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

    /// Each row of a buffer as a terminal shows it: the cells a wide glyph covers are not
    /// drawn.
    fn screen_text(buf: &Buffer) -> Vec<String> {
        (0..buf.area.height)
            .map(|y| {
                let mut row = String::new();
                let mut x = 0;
                while x < buf.area.width {
                    let cell = &buf[(x, y)];
                    row.push_str(cell.symbol());
                    x += cell.cell_width().max(1);
                }
                row.trim_end().to_string()
            })
            .collect()
    }

    /// The text a client builds from a full frame: each run's characters from its column
    /// on, a wide one over two columns, a combining mark on the character before it.
    fn frame_text(frame: &TermFrame) -> Vec<String> {
        let mut rows = vec![String::new(); usize::from(frame.rows)];
        for line in &frame.lines {
            let mut cells: Vec<Option<String>> = vec![Some(" ".into()); usize::from(frame.cols)];
            for run in &line.runs {
                let mut x = usize::from(run.x);
                for c in run.t.chars() {
                    let w = usize::from(c.to_string().as_str().cell_width());
                    if w == 0 {
                        cells[x - 1].as_mut().unwrap().push(c);
                        continue;
                    }
                    cells[x] = Some(c.to_string());
                    for covered in cells.iter_mut().skip(x + 1).take(w - 1) {
                        *covered = None;
                    }
                    x += w;
                }
            }
            let text: String = cells.into_iter().flatten().collect();
            rows[usize::from(line.y)] = text.trim_end().to_string();
        }
        rows
    }

    #[test]
    fn the_text_of_a_full_frame_is_the_buffer() {
        let theme = low_view::theme::low_dark();
        let opts = TuiOptions {
            theme: theme.clone(),
            themes_dir: std::env::temp_dir(),
            prefs: UiPrefs::default(),
            prefs_file: std::env::temp_dir().join("low-bridge-term-test-ui.toml"),
            auto_allowed: false,
            gui_available: true,
            intro: false,
        };
        let mut tui = TuiSession::new(&snapshot(), opts);
        tui.set_truecolor(true);
        for (w, h) in [(80, 24), (33, 12), (120, 40)] {
            let Ok(mut terminal) = Terminal::new(TestBackend::new(w, h));
            let Ok(_) = terminal.draw(|f| tui.draw(f));
            let buf = terminal.backend().buffer();
            let mut screen = Screen::new(Defaults::of(&theme));
            let frame = screen
                .frame(&SessionId("t".into()), buf, None)
                .expect("full");
            assert_eq!(frame_text(&frame), screen_text(buf), "{w}x{h}");
            let all = frame_text(&frame).join("\n");
            assert!(all.contains("漢字"), "{all}");
            assert!(all.contains("🦀"), "{all}");
        }
    }

    /// Every key the protocol names, with every set of modifiers, maps to the key a
    /// terminal reports and back.
    #[test]
    fn the_key_table_round_trips() {
        use wire::{KeyCode as W, KeyMod};
        let named = [
            (W::Enter, KeyCode::Enter),
            (W::Tab, KeyCode::Tab),
            (W::BackTab, KeyCode::BackTab),
            (W::Backspace, KeyCode::Backspace),
            (W::Esc, KeyCode::Esc),
            (W::Up, KeyCode::Up),
            (W::Down, KeyCode::Down),
            (W::Left, KeyCode::Left),
            (W::Right, KeyCode::Right),
            (W::Home, KeyCode::Home),
            (W::End, KeyCode::End),
            (W::PageUp, KeyCode::PageUp),
            (W::PageDown, KeyCode::PageDown),
            (W::Delete, KeyCode::Delete),
            (W::Insert, KeyCode::Insert),
        ];
        let key = |code, ch: Option<char>, n| TermKey {
            code,
            ch: ch.map(String::from),
            n,
            mods: Vec::new(),
        };
        let mut keys: Vec<(TermKey, KeyCode)> = named
            .iter()
            .map(|(w, c)| (key(*w, None, None), *c))
            .collect();
        for n in [1, 2, 12, 35] {
            keys.push((key(W::F, None, Some(n)), KeyCode::F(n)));
        }
        for c in ['a', 'z', 'T', '1', ' ', '/', '?', 'é', '漢'] {
            keys.push((key(W::Char, Some(c), None), KeyCode::Char(c)));
        }
        let mod_sets: [&[KeyMod]; 8] = [
            &[],
            &[KeyMod::Shift],
            &[KeyMod::Ctrl],
            &[KeyMod::Alt],
            &[KeyMod::Shift, KeyMod::Ctrl],
            &[KeyMod::Shift, KeyMod::Alt],
            &[KeyMod::Ctrl, KeyMod::Alt],
            &[KeyMod::Shift, KeyMod::Ctrl, KeyMod::Alt],
        ];
        let flags = |mods: &[KeyMod]| {
            mods.iter().fold(KeyModifiers::NONE, |m, k| {
                m | match k {
                    KeyMod::Shift => KeyModifiers::SHIFT,
                    KeyMod::Ctrl => KeyModifiers::CONTROL,
                    KeyMod::Alt => KeyModifiers::ALT,
                }
            })
        };
        for (key, code) in &keys {
            for mods in mod_sets {
                let mut k = key.clone();
                k.mods = mods.to_vec();
                // Through JSON, as the app writes it.
                let json = serde_json::to_string(&k).unwrap();
                let back: TermKey = serde_json::from_str(&json).unwrap();
                let event = key_event(&back).unwrap_or_else(|e| panic!("{json}: {e}"));
                let ctrl = mods.contains(&KeyMod::Ctrl);
                let want = match code {
                    KeyCode::Char(c) if ctrl => KeyCode::Char(c.to_ascii_lowercase()),
                    c => *c,
                };
                assert_eq!(event, KeyEvent::new(want, flags(mods)), "{json}");
                assert_eq!(wire_key(&event), {
                    let mut k = back.clone();
                    if let (true, Some(ch)) = (ctrl, &k.ch) {
                        k.ch = Some(ch.to_ascii_lowercase());
                    }
                    k
                });
            }
        }
        // What is not a key.
        for bad in [
            r#"{"code":"char","mods":[]}"#,
            r#"{"code":"char","ch":"ab","mods":[]}"#,
            r#"{"code":"char","ch":"\u0007","mods":[]}"#,
            r#"{"code":"f","mods":[]}"#,
            r#"{"code":"f","n":36,"mods":[]}"#,
            r#"{"code":"f","n":0,"mods":[]}"#,
        ] {
            let k: TermKey = serde_json::from_str(bad).unwrap();
            assert!(key_event(&k).is_err(), "{bad}");
        }
    }

    /// The wire key for a key event (the inverse of [`key_event`]).
    fn wire_key(e: &KeyEvent) -> TermKey {
        use wire::{KeyCode as W, KeyMod};
        let (code, ch, n) = match e.code {
            KeyCode::Char(c) => (W::Char, Some(c.to_string()), None),
            KeyCode::F(n) => (W::F, None, Some(n)),
            KeyCode::Enter => (W::Enter, None, None),
            KeyCode::Tab => (W::Tab, None, None),
            KeyCode::BackTab => (W::BackTab, None, None),
            KeyCode::Backspace => (W::Backspace, None, None),
            KeyCode::Esc => (W::Esc, None, None),
            KeyCode::Up => (W::Up, None, None),
            KeyCode::Down => (W::Down, None, None),
            KeyCode::Left => (W::Left, None, None),
            KeyCode::Right => (W::Right, None, None),
            KeyCode::Home => (W::Home, None, None),
            KeyCode::End => (W::End, None, None),
            KeyCode::PageUp => (W::PageUp, None, None),
            KeyCode::PageDown => (W::PageDown, None, None),
            KeyCode::Delete => (W::Delete, None, None),
            KeyCode::Insert => (W::Insert, None, None),
            other => panic!("not a protocol key: {other:?}"),
        };
        let mods = [
            (KeyModifiers::SHIFT, KeyMod::Shift),
            (KeyModifiers::CONTROL, KeyMod::Ctrl),
            (KeyModifiers::ALT, KeyMod::Alt),
        ]
        .into_iter()
        .filter(|(f, _)| e.modifiers.contains(*f))
        .map(|(_, m)| m)
        .collect();
        TermKey { code, ch, n, mods }
    }

    #[test]
    fn text_is_typed_or_pasted_and_the_rest_passes_through() {
        let text = |s: &str| Input::from_wire(&TermInput::Text(s.into())).unwrap();
        let key = |c| Input::Key(KeyEvent::new(c, KeyModifiers::NONE));
        assert_eq!(text("é"), key(KeyCode::Char('é')));
        assert_eq!(text("\n"), key(KeyCode::Enter));
        assert_eq!(text("\t"), key(KeyCode::Tab));
        assert_eq!(text("\u{7}"), Input::Nothing);
        assert_eq!(text(""), Input::Nothing);
        assert_eq!(text("漢字"), Input::Paste("漢字".into()));
        assert_eq!(
            Input::from_wire(&TermInput::Paste("a\nb".into())).unwrap(),
            Input::Paste("a\nb".into())
        );
        assert_eq!(
            Input::from_wire(&TermInput::Scroll(-3)).unwrap(),
            Input::Scroll(-3)
        );
    }
}
