//! The app shell: the model, one view per open session, and the frame loop.
//!
//! One frame: drain the inbox (host events, effect results, opened sessions) into the
//! reducer, hand each session view its events, draw with [`crate::ui::frame`], reduce the
//! UI's actions, and run the effects. Plain egui, so tests drive it without a window.

use crate::bus::{Bus, Feed, Inbound, OpenedView};
use crate::effects::{Executor, Picker};
use crate::persist::Persister;
use crate::session_ui::{GuiOptions, SessionUi, transcript_settings};
use crate::setup::Setup;
use crate::term::TuiOptions;
use crate::ui::UiCache;
use crate::ui::frame::OnScreen;
use crate::ui::inspector::{InspectorAction, InspectorUi};
use crate::ui::session::terminal::TerminalSlot;
use crate::ui::theme::{self, Look};
use low_core::config;
use low_core::engine::EngineHandle;
use low_core::host::Host;
use low_types::{AppEvent, SessionId};
use low_view::app::settings::{self, SettingsAction, SettingsOutcome};
use low_view::app::{
    AppAction, AppModel, Effect, ModelsAction, Outcome, Request, Route, SavedState, SessionFacts,
    ToastAction, UiAction, ViewMode, reduce,
};
use low_view::group::Pane;
use low_view::keymap::Action;
use low_view::slash::{self, UiCommand};
use low_view::{CellKind, Theme, UiPrefs};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

/// The lines of a local model's server log the Model tab shows (ui-spec.md 6.1.5).
const LOG_LINES: usize = 50;

/// The toast over a kept draft after a rewind (ui-spec.md 6.10), as the Mac app says it.
const DRAFT_KEPT: &str = "Your draft was kept";
const INSERT_OLD_MESSAGE: &str = "Insert the old message";
/// Why "Restart now" did not restart.
pub const UNSENT_KEEPS_OPEN: &str =
    "A message is not sent yet. Send it or clear it, then restart to update.";

/// What session views are created with.
#[derive(Clone)]
pub struct ShellOptions {
    pub theme: Theme,
    pub themes_dir: PathBuf,
    pub prefs: UiPrefs,
    pub prefs_file: PathBuf,
    pub auto_allowed: bool,
    /// Play the launch animation from the first frame (ui-spec.md 6.14): the caller
    /// decides with [`crate::ui::intro::due`]; low-memory mode leaves it out.
    pub intro: bool,
}

/// Everything the shell runs against.
pub struct ShellParts {
    pub host: Host,
    pub host_events: UnboundedReceiver<AppEvent>,
    pub rt: tokio::runtime::Handle,
    pub setup: Arc<Setup>,
    pub picker: Arc<dyn Picker>,
    pub options: ShellOptions,
    /// Where `app.toml` is written (`None`: nowhere).
    pub state_file: Option<PathBuf>,
}

struct View {
    ui: SessionUi,
    /// What the session's inspector keeps between frames.
    inspector: InspectorUi,
    /// Its terminal view, while its view mode is Terminal (ui-spec.md 6.2).
    term: TerminalSlot,
    /// The session's engine, for the inspector's operations (the view keeps its own).
    engine: EngineHandle,
    feed: Arc<Feed>,
    /// The sidebar has its title (from the first message).
    titled: bool,
    /// The model the ChatGPT plan badge was decided for; a switch decides again.
    plan_for: String,
    /// Its local model's server log as last read, and when (the egui clock), for the
    /// inspector's Model tab.
    log: Option<(f64, Vec<String>)>,
}

/// The computer's memory in MiB, which decides `low_memory = "auto"` (ui-spec.md 10.3).
#[cfg(feature = "native")]
fn total_ram_mib() -> Option<u64> {
    use sysinfo::{MemoryRefreshKind, RefreshKind, System};
    static TOTAL: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *TOTAL.get_or_init(|| {
        let ram = RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram());
        System::new_with_specifics(ram)
            .ok()
            .map(|sys| sys.total_memory() / (1024 * 1024))
            .filter(|&mib| mib > 0)
    })
}

/// Unknown without the window's dependencies, so `auto` leaves low-memory mode off.
#[cfg(not(feature = "native"))]
fn total_ram_mib() -> Option<u64> {
    None
}

/// A session's title as the saved list will have it: the first line of the first message.
fn first_message_title(ui: &SessionUi) -> Option<String> {
    let cell = ui.state.cells.iter().find(|c| c.kind == CellKind::User)?;
    let line: String = cell.text.lines().next()?.chars().take(60).collect();
    (!line.trim().is_empty()).then_some(line)
}

/// A sub-agent's or a command's log as the inspector names it: `~/…` is in the home folder.
fn log_path(path: &str) -> std::path::PathBuf {
    low_core::open::resolve(
        std::path::Path::new(""),
        std::env::home_dir().as_deref(),
        path,
    )
}

pub struct Shell {
    model: AppModel,
    /// What the screens keep between frames.
    cache: UiCache,
    views: HashMap<SessionId, View>,
    inbox: mpsc::Receiver<Inbound>,
    bus: Bus,
    exec: Executor,
    persister: Option<Persister>,
    options: ShellOptions,
    theme: Theme,
    /// Effects from start-up, run on the first frame (when the window exists).
    queued: Vec<Effect>,
    started: bool,
    /// The window title last set.
    title: String,
    /// The theme of Settings › Appearance last followed.
    followed_theme: String,
    /// The launch animation while it runs, over everything else.
    intro: Option<crate::ui::intro::Intro>,
    /// A theme change cross-fading the whole window (plan-frontier 1.7 #19): the palette
    /// it fades from, and how many fades there were (each one's own tween).
    theme_fade: Option<low_view::tokens::Palette>,
    theme_fades: u32,
    /// Attached files over the host's store (plan-attachments 4.3), for every view.
    files: Arc<crate::fx_files::HostFiles>,
    /// The store's usage is being read, or swept, for Settings › General.
    storage_busy: Arc<std::sync::atomic::AtomicBool>,
    /// "Forget confirmations" was under way at the last frame: once it ends, the count of
    /// confirmed projects is read again.
    acks_forgetting: bool,
    /// The first terminal view shown in this run may play the terminal's launch
    /// ([`Shell::allow_terminal_intro`]); cleared once one was built with it.
    terminal_intro: bool,
    /// Finished sub-agents' steps read from their logs off the UI thread (the Agents tab's
    /// `ReadAgent`): the session, the sub-agent's call, and its steps (`None`: its log is
    /// gone).
    traces: AgentTraces,
    /// The update as it was last seen ready, for when a restart to it is declined.
    ready_update: Option<low_view::app::settings::UpdatePhase>,
    /// Closing the window while background commands run asks first (plan-windows-shell
    /// 2.3): how many ran when it was asked; `None`: not asking.
    quit_asked: Option<usize>,
    /// The user chose Close and stop: the next close goes through.
    quit_ok: bool,
}

/// A finished sub-agent's steps, read from its log: the session, its call and its steps.
type AgentTrace = (SessionId, String, Option<low_types::AgentTrace>);

/// Where the reader threads send what they read, and where the frame loop takes it.
struct AgentTraces {
    tx: mpsc::Sender<AgentTrace>,
    rx: mpsc::Receiver<AgentTrace>,
}

impl Default for AgentTraces {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        AgentTraces { tx, rx }
    }
}

impl Shell {
    pub fn new(mut model: AppModel, saved: &SavedState, parts: ShellParts) -> Self {
        let (bus, inbox) = Bus::new();
        bus.forward_host(&parts.rt, parts.host_events);
        let exec = Executor::new(parts.host, parts.rt, bus.clone(), parts.setup, parts.picker);
        model.default_view = match exec.host().config().app.default_view {
            low_core::config::DefaultView::Rich => ViewMode::Rich,
            low_core::config::DefaultView::Terminal => ViewMode::Terminal,
        };
        // `[keys]` of config.toml over the defaults: the keys the app starts on.
        let platform = low_view::keymap::Platform::current();
        model.keymap =
            low_view::keymap::Keymap::from_config(platform, &exec.host().config().keys).0;
        // config.toml did not read at start: the banner says so from the first frame.
        model.config_problem = exec.host().config_problem();
        // The sandbox as last checked, for Settings and the sandbox chip's tooltip (its
        // `sandbox` events keep it current).
        model.settings.facts.sandbox = Some(exec.host().sandbox_status());
        let queued = model.start(saved);
        let intro = parts.options.intro.then(crate::ui::intro::Intro::new);
        let files = crate::fx_files::HostFiles::new(exec.host(), exec.runtime().clone());
        Self {
            model,
            cache: UiCache::default(),
            views: HashMap::new(),
            inbox,
            bus,
            exec,
            persister: parts
                .state_file
                .map(|f| Persister::start(f, Persister::INTERVAL)),
            theme: parts.options.theme.clone(),
            options: parts.options,
            queued,
            started: false,
            title: String::new(),
            followed_theme: String::new(),
            intro,
            theme_fade: None,
            theme_fades: 0,
            files,
            storage_busy: Arc::default(),
            acks_forgetting: false,
            terminal_intro: false,
            traces: AgentTraces::default(),
            ready_update: None,
            quit_asked: None,
            quit_ok: false,
        }
    }

    /// Let the first terminal view of this run play the terminal's launch animation when
    /// `[ui] intro` says it is due (ui-spec.md 6.14). The app turns it on; the self-test
    /// and the tests leave it off.
    pub fn allow_terminal_intro(&mut self, on: bool) {
        self.terminal_intro = on;
    }

    /// Settings › General's "Storage": the attached-files store's size, read off the UI
    /// thread when the page shows, and its sweep once "Clean up…" is confirmed.
    fn storage(&mut self, ctx: &egui::Context) {
        use crate::ui::pages::settings::general::Storage;
        use std::sync::atomic::Ordering;
        let mut st = Storage::of(ctx);
        let on_page = matches!(self.model.route, Route::Settings(_));
        if !on_page {
            if st.read {
                st.read = false;
                Storage::put(ctx, st);
            }
            return;
        }
        if (st.read && !st.sweep) || self.storage_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let (host, busy, ctx) = (
            self.exec.host().clone(),
            self.storage_busy.clone(),
            ctx.clone(),
        );
        let sweep = st.sweep;
        let _ = std::thread::Builder::new()
            .name("low-files-usage".into())
            .spawn(move || {
                if sweep {
                    host.sweep_files();
                }
                let usage = host.files_usage();
                Storage::put(
                    &ctx,
                    Storage {
                        usage,
                        sweep: false,
                        read: true,
                    },
                );
                busy.store(false, Ordering::SeqCst);
                ctx.request_repaint();
            });
    }

    /// Settings › Permissions' "Forget confirmations": how many projects are confirmed,
    /// read when Settings opens and again after a forget (`Host::acks_count`, a small
    /// file).
    fn acks(&mut self, ctx: &egui::Context) {
        use crate::ui::pages::settings::permissions::Acks;
        let forgetting = self.model.permissions.forgetting;
        let ended = std::mem::replace(&mut self.acks_forgetting, forgetting) && !forgetting;
        let on_page = matches!(self.model.route, Route::Settings(_));
        let known = Acks::of(ctx).count.is_some();
        if !on_page {
            if known {
                Acks::put(ctx, Acks::default());
            }
            return;
        }
        if !known || ended {
            Acks::put(
                ctx,
                Acks {
                    count: Some(self.exec.host().acks_count()),
                },
            );
        }
    }

    pub fn model(&self) -> &AppModel {
        &self.model
    }

    pub fn host(&self) -> &Host {
        self.exec.host()
    }

    /// Where work outside the frame loop sends its actions (the app's socket, `fx_ipc`).
    pub fn bus(&self) -> Bus {
        self.bus.clone()
    }

    /// The view of the session on screen.
    pub fn active_view(&mut self) -> Option<&mut SessionUi> {
        let id = self.model.active.clone()?;
        self.views.get_mut(&id).map(|v| &mut v.ui)
    }

    pub fn view(&mut self, id: &SessionId) -> Option<&mut SessionUi> {
        self.views.get_mut(id).map(|v| &mut v.ui)
    }

    /// What a session's inspector keeps (the self-test selects a sub-agent with it).
    pub fn inspector(&mut self, id: &SessionId) -> Option<&mut InspectorUi> {
        self.views.get_mut(id).map(|v| &mut v.inspector)
    }

    /// Sessions with a view (open and running).
    pub fn view_count(&self) -> usize {
        self.views.len()
    }

    /// The launch animation runs (the self-test's `launch` case reads it).
    pub fn intro_live(&self) -> bool {
        self.intro.is_some()
    }

    /// Start the launch animation on the next frame, as a cold launch does (the
    /// self-test's `launch` case).
    pub fn start_intro(&mut self) {
        self.intro = Some(crate::ui::intro::Intro::new());
        self.bus.waker().now();
    }

    /// Open and show files and folders with `files` instead of the system's (tests).
    pub fn set_files(&mut self, files: crate::effects::Files) {
        self.exec.set_files(files);
    }

    /// Feed an action from outside the frame loop (start-up arguments, tests). Its effects
    /// run on the next frame.
    pub fn dispatch(&mut self, action: AppAction) {
        // A draft the user just said something in is a session before anything leaves it.
        self.note_talked();
        self.note_ready();
        let fx = reduce(&mut self.model, action);
        self.queued.extend(fx);
        self.bus.waker().now();
    }

    /// Tell the model of the drafts something was said in since the last frame.
    fn note_talked(&mut self) {
        let talked: Vec<(SessionId, SessionFacts)> = self
            .views
            .iter()
            .filter(|(id, v)| self.model.is_draft(id) && v.ui.facts().talked)
            .map(|(id, v)| (id.clone(), v.ui.facts()))
            .collect();
        for (id, facts) in talked {
            let fx = reduce(&mut self.model, AppAction::SessionFacts { id, facts });
            self.queued.extend(fx);
        }
    }

    /// Keep the update while it is ready, before an action may move it on.
    fn note_ready(&mut self) {
        use low_view::app::settings::UpdatePhase;
        match &self.model.settings.update {
            r @ UpdatePhase::Ready { .. } => self.ready_update = Some(r.clone()),
            UpdatePhase::Restarting => {}
            _ => self.ready_update = None,
        }
    }

    /// The look of the shell's theme with the `[app]` settings of `config.toml`.
    fn look(&self) -> Look {
        Look::configured(&self.theme, &self.exec.host().config().app, total_ram_mib())
    }

    /// Apply the look after a change. A new palette cross-fades the whole window from the
    /// colours on screen over `base_ms` (plan-frontier 1.7 #19): this frame keeps them, and
    /// [`Self::fade_theme`] moves every colour on from the next. At once in the reduced
    /// tier, and before the first frame.
    fn restyle(&mut self, ctx: &egui::Context) {
        let look = self.look();
        let shown = theme::look_of(ctx).palette.clone();
        if self.started && look.transitions() && shown != look.palette {
            self.theme_fades = self.theme_fades.wrapping_add(1);
            let mut kept = look;
            kept.palette = shown.clone();
            theme::apply(ctx, kept);
            self.theme_fade = Some(shown);
            crate::ui::motion::Motion::transition(ctx);
        } else {
            self.theme_fade = None;
            theme::apply(ctx, look);
        }
    }

    /// One frame of a theme cross-fade: every colour of the look moved towards the new
    /// palette, on `in_out`. Registered with the scheduler while it runs; the last frame
    /// applies the new look as it is.
    fn fade_theme(&mut self, ctx: &egui::Context) {
        let Some(from) = &self.theme_fade else {
            return;
        };
        let look = self.look();
        let t = crate::ui::motion::Motion::tween_from(
            ctx,
            egui::Id::unique("low-theme-fade").with(self.theme_fades),
            Some(0.0),
            1.0,
            look.tokens().motion.base_ms,
            low_view::motion::Curve::in_out(),
        );
        if t >= 1.0 || from == &look.palette {
            self.theme_fade = None;
            theme::apply(ctx, look);
        } else {
            let mut mixed = look;
            mixed.palette = from.mix(&mixed.palette, f64::from(t));
            theme::apply(ctx, mixed);
        }
        self.cache.clear();
    }

    /// Draw one frame.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        crate::ui::motion::Motion::begin_frame(&ctx);
        if !self.started {
            self.started = true;
            self.bus.waker().set(&ctx);
            let look = self.look();
            let low_memory = look.low_memory;
            theme::apply(&ctx, look);
            if low_memory {
                // No launch animation in low-memory mode (ui-spec.md 10.3).
                self.intro = None;
                // Told once, ever (ui-spec.md 10.3).
                let fx = self.model.tell_low_memory();
                self.queued.extend(fx);
            }
        }
        let queued = std::mem::take(&mut self.queued);
        self.run(queued, &ctx);
        let now = ctx.input(|i| i.time);
        self.apply(AppAction::Tick { now }, &ctx);
        // The wall clock for the sidebar's times, read when a frame is drawn anyway.
        let unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        if unix != self.model.clock.unix {
            // The day a date falls on is the computer's own (summer time included).
            let utc_offset = low_core::clock::utc_offset(unix);
            self.apply(AppAction::Clock { unix, utc_offset }, &ctx);
        }
        // Notifications go to the operating system only while LOW is in the background.
        let focused = ctx.input(|i| i.focused);
        if focused != self.model.notify.focused {
            self.apply(AppAction::Ui(UiAction::WindowFocus(focused)), &ctx);
        }
        self.drain(&ctx);
        self.storage(&ctx);
        self.acks(&ctx);
        let r = ctx
            .input(|i| i.viewport().inner_rect)
            .unwrap_or_else(|| ctx.content_rect());
        self.apply(
            AppAction::Ui(UiAction::WindowSize {
                width: r.width().round(),
                height: r.height().round(),
            }),
            &ctx,
        );

        self.sync_terminals(&ctx);
        self.read_server_log(now);
        self.fade_theme(&ctx);
        self.close_sheets(&ctx);
        let active = self.model.active.clone();
        let mut inspected = Vec::new();
        let view = active
            .as_ref()
            .and_then(|id| self.views.get_mut(id))
            .map(|v| OnScreen {
                view: &mut v.ui,
                term: v.term.view_mut(),
                inspector: &mut v.inspector,
                actions: &mut inspected,
                server_log: v.log.as_ref().map(|(_, l)| l.as_slice()),
            });
        let actions = crate::ui::frame(ui, &self.model, &mut self.cache, view);
        if !inspected.is_empty() {
            if let Some(id) = &active {
                self.inspected(id, inspected, &ctx);
            }
            ctx.request_repaint();
        }
        if let Some(id) = &active {
            self.watch_agent(id);
        }

        if let Some(theme) = active
            .as_ref()
            .and_then(|id| self.views.get(id))
            .map(|v| v.term.view().map_or(v.ui.theme(), |t| t.theme()))
            .filter(|t| t.name != self.theme.name)
            .cloned()
        {
            // The theme was changed in the session on screen (in either view): use it
            // everywhere.
            self.theme = theme;
            for other in self.views.values_mut() {
                other.ui.use_theme(self.theme.clone());
            }
            self.restyle(&ctx);
            self.cache.clear();
            ctx.request_repaint();
        }
        if !actions.is_empty() {
            for a in actions {
                self.apply(AppAction::Ui(a), &ctx);
            }
            // Draw the result (a different session, a new page) right away.
            ctx.request_repaint();
        }
        self.follow_settings_theme(&ctx);
        self.sync_terminals(&ctx);
        self.update_visibility();
        self.ask_before_quit(&ctx);
        if let Some(t) = self.model.next_expiry() {
            ctx.request_repaint_after(Duration::from_secs_f64((t - now).max(0.0)));
        }
        let title = self.model.window_title();
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        // The launch animation, over everything, until it ends.
        if self.intro.is_some() {
            let look = self.look();
            if let Some(intro) = self.intro.as_mut()
                && !intro.show(ui, &look)
            {
                self.intro = None;
                ctx.request_repaint();
                // A cold launch's intro played: with `[app] intro = "once"` it is not due
                // again until the next minor version (`ui.toml`'s `intro_seen`).
                if self.options.intro {
                    let app = &self.exec.host().config().app;
                    if let Err(e) = crate::ui::intro::played(app, &self.options.prefs_file) {
                        eprintln!("low-app: could not record that the launch played: {e}");
                    }
                }
            }
        }
        crate::ui::end_frame(&ctx);
        // Last: whether, and when, the next frame is drawn (ui-spec.md 3.8).
        crate::ui::motion::Motion::end_frame(&ctx);
    }

    /// Closing the window (Quit, the close button) while background commands run: the
    /// close waits for "This session has 2 background commands running. Closing it stops
    /// them." with Close and stop and Cancel.
    fn ask_before_quit(&mut self, ctx: &egui::Context) {
        use crate::ui::widgets::{Dialog, DialogAction, DialogOutcome};
        use low_view::words;
        if !self.quit_ok && ctx.input(|i| i.viewport().close_requested()) {
            let running: usize = self
                .views
                .values()
                .map(|v| v.ui.state.running_processes())
                .sum();
            if running > 0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.quit_asked = Some(running);
            }
        }
        let Some(text) = self.quit_asked.and_then(low_view::procs::close_words) else {
            return;
        };
        let dialog = Dialog::new("quit-background-commands", text)
            .destructive()
            .action(DialogAction::cancel(words::CANCEL))
            .action(DialogAction::main(words::CLOSE_AND_STOP));
        match dialog.show(ctx, |_| ()) {
            Some(DialogOutcome::Action(1)) => {
                self.quit_asked = None;
                self.quit_ok = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Some(_) => self.quit_asked = None,
            None => {}
        }
    }

    /// The sub-agent sheet is a session's on screen only (ui-spec.md 6.18): leaving the
    /// session (another one, a page, its terminal view) closes it, and it does not reopen
    /// on return. The palette is the one modal while open (4.3).
    fn close_sheets(&mut self, ctx: &egui::Context) {
        let shown = (self.model.route == Route::Workspace)
            .then(|| self.model.active.clone())
            .flatten();
        let palette = self.model.palette.open;
        for (id, v) in self.views.iter_mut() {
            let on_screen = shown.as_ref() == Some(id) && self.model.view(id) == ViewMode::Rich;
            if v.ui.agent_sheet().is_some() && (!on_screen || palette) {
                v.ui.close_agent_sheet(ctx);
            }
        }
    }

    /// The watch the session on screen's sub-agent sheet asked for: run on the runtime with
    /// the session's engine (`effects.rs`); its answer comes back through the inbox.
    fn watch_agent(&mut self, id: &SessionId) {
        let fps = self.stream_fps();
        let show_thinking = self.options.prefs.show_thinking;
        let Some(v) = self.views.get_mut(id) else {
            return;
        };
        if let Some(req) = v.ui.take_agent_watch() {
            self.exec
                .watch_agent(id.clone(), v.engine.clone(), req, show_thinking, fps);
        }
    }

    /// The server log of the session on screen's local model, read again every 2 s while
    /// the inspector shows its Model tab (ui-spec.md 6.1.5).
    fn read_server_log(&mut self, now: f64) {
        const EVERY_S: f64 = 2.0;
        let wanted = self.model.route == Route::Workspace
            && self.model.inspector_shown() == Some(low_view::app::InspectorTab::Model);
        let Some(id) = self.model.active.clone() else {
            return;
        };
        let host = self.exec.host().clone();
        let Some(v) = self.views.get_mut(&id) else {
            return;
        };
        let Some(local) = v.ui.state.model.strip_prefix("local/").map(str::to_string) else {
            v.log = None;
            return;
        };
        if !wanted || v.log.as_ref().is_some_and(|(at, _)| now - at < EVERY_S) {
            return;
        }
        v.log = Some((now, host.server_log(&local, LOG_LINES)));
    }

    /// A file of the Review tab could not be opened: a toast says why.
    fn open_failed(&mut self, text: String, ctx: &egui::Context) {
        self.apply(
            AppAction::Host(AppEvent::Notice {
                level: low_types::Level::Warn,
                text,
            }),
            ctx,
        );
    }

    /// Carry out what the user did in the inspector of the session on screen.
    fn inspected(&mut self, id: &SessionId, actions: Vec<InspectorAction>, ctx: &egui::Context) {
        for a in actions {
            match a {
                InspectorAction::Op(op) => {
                    if let Some(v) = self.views.get(id) {
                        v.engine.send(op);
                    }
                }
                InspectorAction::Ui(a) => self.apply(AppAction::Ui(a), ctx),
                InspectorAction::Tab(t) => self.apply(
                    AppAction::Ui(UiAction::InspectorTab(crate::ui::frame::model_tab(t))),
                    ctx,
                ),
                InspectorAction::Copy(text) => ctx.copy_text(text),
                InspectorAction::Toast(text) => self.apply(
                    AppAction::Host(AppEvent::Notice {
                        level: low_types::Level::Info,
                        text,
                    }),
                    ctx,
                ),
                InspectorAction::OpenModels => self.apply(
                    AppAction::Ui(UiAction::OpenModels(low_view::app::ModelsView::Library)),
                    ctx,
                ),
                InspectorAction::Mention(reference) => {
                    if let Some(v) = self.views.get_mut(id) {
                        v.ui.mention(ctx, &reference);
                    }
                }
                InspectorAction::OldMessage(text) => {
                    let restored = self
                        .views
                        .get_mut(id)
                        .is_some_and(|v| v.ui.restore_message(ctx, &text));
                    if !restored {
                        self.offer_old_message(id, text);
                    }
                }
                // The inspector asked first when sessions use the model.
                InspectorAction::StopModel(m) => {
                    let id = low_view::app::ModelsState::local_id(&m).to_string();
                    self.apply(AppAction::Ui(UiAction::Models(ModelsAction::Stop(id))), ctx);
                }
                // The log file in the system's own viewer; without one, the model manager.
                InspectorAction::OpenServerLog => {
                    let file = self.views.get(id).and_then(|v| {
                        let local = v.ui.state.model.strip_prefix("local/")?;
                        low_core::models::server_log_file(self.exec.host().paths(), local, None)
                    });
                    match file {
                        Some(f) => {
                            if let Err(text) = self.exec.open_path(&f) {
                                self.open_failed(text, ctx);
                            }
                        }
                        None => self.apply(
                            AppAction::Ui(UiAction::OpenModels(low_view::app::ModelsView::Library)),
                            ctx,
                        ),
                    }
                }
                InspectorAction::OpenFile(path) => {
                    let failed = self.views.get(id).and_then(|v| {
                        let cwd = std::path::Path::new(&v.ui.state.session.cwd);
                        let editor = self.exec.host().config().app.editor.clone();
                        crate::fx_review::open(cwd, &path, None, editor.as_deref()).err()
                    });
                    if let Some(text) = failed {
                        self.open_failed(text, ctx);
                    }
                }
                // A Plan row: the transcript scrolls to where its step ran.
                InspectorAction::Reveal(cell) => {
                    if let Some(v) = self.views.get_mut(id) {
                        v.ui.reveal(cell);
                        ctx.request_repaint();
                    }
                }
                InspectorAction::File { cell, file, what } => {
                    if let Some(v) = self.views.get_mut(id) {
                        v.ui.context_file(ctx, cell, file, what);
                    }
                }
                InspectorAction::ReadAgent { call, log } => self.read_agent(id, call, log, ctx),
                // "Review in chat": the request goes on the card, the transcript to it.
                InspectorAction::ShowRequest { request, cell } => {
                    if let Some(v) = self.views.get_mut(id) {
                        v.ui.state.show_pending(request);
                        if let Some(cell) = cell {
                            v.ui.reveal(cell);
                        }
                        ctx.request_repaint();
                    }
                }
                // In a narrow window the inspector is a drawer over the chat: it closes
                // first.
                InspectorAction::ShowInChat(cell) => {
                    if self.model.layout.drawer == Some(Pane::Inspector) {
                        self.apply(AppAction::Ui(UiAction::CloseDrawer), ctx);
                    }
                    if let Some(v) = self.views.get_mut(id) {
                        v.ui.reveal(cell);
                        ctx.request_repaint();
                    }
                }
                // With the system's own opener and file manager, never the browser.
                InspectorAction::OpenLog(path) => {
                    if let Err(text) = self.exec.open_path(&log_path(&path)) {
                        self.open_failed(text, ctx);
                    }
                }
                InspectorAction::RevealLog(path) => {
                    if let Err(text) = self.exec.reveal(&log_path(&path)) {
                        self.open_failed(text, ctx);
                    }
                }
            }
        }
    }

    /// Read a finished sub-agent's steps from its log on a thread of its own, as the
    /// bridge's `session.agent` reads them; they reach the session's tree on a later frame.
    /// Without a log, or with one that is gone, the tree says its steps are not shown.
    fn read_agent(
        &mut self,
        id: &SessionId,
        call: String,
        log: Option<String>,
        ctx: &egui::Context,
    ) {
        let Some(v) = self.views.get_mut(id) else {
            return;
        };
        let Some(log) = log else {
            v.ui.state.agents.loaded(&call, None);
            v.ui.state.generation += 1;
            return;
        };
        if let Some(e) = v.ui.state.agents.get_mut(&call) {
            e.trace = low_view::agents::Trace::Asked;
        }
        let tx = self.traces.tx.clone();
        let waker = self.bus.waker().clone();
        let id = id.clone();
        let spawned = std::thread::Builder::new()
            .name("low-agent-steps".into())
            .spawn(move || {
                let trace = low_core::subagent::read_trace(std::path::Path::new(&log)).ok();
                let _ = tx.send((id, call, trace));
                waker.now();
            });
        if spawned.is_err() {
            ctx.request_repaint();
        }
    }

    /// The draft stays in the composer; a toast offers the rewound message, "Insert the
    /// old message" putting it in beside the draft (ui-spec.md 6.10).
    fn offer_old_message(&mut self, id: &SessionId, text: String) {
        let first = text.lines().map(str::trim).find(|l| !l.is_empty());
        let shown = first.unwrap_or("").chars().take(80).collect::<String>();
        let action = ToastAction {
            label: INSERT_OLD_MESSAGE.into(),
            then: UiAction::InsertOldMessage {
                session: id.clone(),
                text,
            },
        };
        let level = low_types::Level::Info;
        if let Some(t) = self.model.toast_with(level, shown, Some(action))
            && let Some(toast) = self.model.toasts.iter_mut().find(|x| x.id == t)
        {
            toast.title = Some(DRAFT_KEPT.into());
        }
    }

    fn apply(&mut self, action: AppAction, ctx: &egui::Context) {
        // config.toml was written (by Settings, or onboarding's steps) and the host read
        // it again: the look and the transcripts may follow.
        let settings_written = matches!(
            action,
            AppAction::Done(
                Outcome::Settings(SettingsOutcome::Saved { .. })
                    | Outcome::DefaultModelSet(Ok(_))
                    | Outcome::DefaultModeSet(Ok(()))
                    | Outcome::ProviderAdded(Ok(()))
                    | Outcome::ServerBinarySet(Ok(()))
                    | Outcome::LocalAdded(Ok(_))
            )
        );
        self.note_talked();
        self.note_ready();
        let fx = reduce(&mut self.model, action);
        if settings_written {
            self.config_changed(ctx);
        }
        self.run(fx, ctx);
    }

    /// How often streamed text is drawn at most: 30 a second, 20 in low-memory mode.
    fn stream_fps(&self) -> u32 {
        let look = self.look();
        look.motion.stream_layouts_per_s(look.low_memory)
    }

    /// config.toml changed: the look of `[app]` and `[low_memory]`, and the transcripts'
    /// settings, follow.
    fn config_changed(&mut self, ctx: &egui::Context) {
        let fps = self.stream_fps();
        let settings = transcript_settings(&self.exec.host().config().app);
        for v in self.views.values_mut() {
            v.ui.set_transcript_settings(settings);
            // `[keys]` and low-memory mode may have changed too.
            v.ui.set_keymap(self.model.keymap.clone());
            v.feed.set_stream_fps(fps);
        }
        self.restyle(ctx);
        self.cache.clear();
    }

    fn drain(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.inbox.try_recv() {
            match msg {
                Inbound::Action(a) => self.apply(a, ctx),
                Inbound::Opened(v) => self.opened(*v, ctx),
                // A sub-agent sheet's transcript: for its view, if its sheet still waits
                // for it (else it is dropped, and a live one's subscription with it).
                Inbound::Agent(a) => {
                    let a = *a;
                    if let Some(v) = self.views.get_mut(&a.session)
                        && v.ui.agent_opened(a.ticket, a.source)
                    {
                        ctx.request_repaint();
                    }
                }
            }
        }
        // Sub-agents' steps read from their logs.
        while let Ok((id, call, trace)) = self.traces.rx.try_recv() {
            if let Some(v) = self.views.get_mut(&id) {
                v.ui.state.agents.loaded(&call, trace);
                v.ui.state.generation += 1;
                ctx.request_repaint();
            }
        }
        // Whether sub-agents are offered to each session's model: the Agents tab's empty
        // state says why when they are not (plan-parallel-agents 4.9).
        let agents = self.exec.host().config().agents.clone();
        for v in self.views.values_mut() {
            v.inspector.agents.off = if !agents.enabled {
                Some(crate::ui::inspector::AgentsOff::Off)
            } else if crate::ui::inspector::is_local(&v.ui.state.model) && !agents.local {
                Some(crate::ui::inspector::AgentsOff::Model)
            } else {
                None
            };
        }
        let mut titled = Vec::new();
        let mut facts = Vec::new();
        let mut switched = Vec::new();
        let mut speeds = Vec::new();
        // Each session's own sandbox, never the one Settings has now (a session keeps the
        // one it was opened with); the Allow everything dialog reads it from the model.
        let now = self.model.settings.facts.sandbox.as_ref();
        let low_memory = theme::look_of(ctx).low_memory;
        let views = &self.views;
        self.model.sandboxes.retain(|id, _| views.contains_key(id));
        for (id, v) in self.views.iter_mut() {
            let own = self.exec.host().session_sandbox(id);
            match &own {
                Some(s) if self.model.sandboxes.get(id) != Some(s) => {
                    self.model.sandboxes.insert(id.clone(), s.clone());
                }
                None => {
                    self.model.sandboxes.remove(id);
                }
                _ => {}
            }
            v.ui.set_sandbox(own, now);
            v.ui.set_low_memory(low_memory);
            let scratch = self
                .model
                .project_of(id)
                .and_then(|p| self.model.project(p))
                .is_some_and(|p| p.scratch);
            v.ui.set_scratch(scratch);
            for e in v.feed.take() {
                // A local model's turn: its reading and writing speeds join the detail
                // panel's samples.
                if let low_types::Event::TurnFinished { stats, .. } = &e
                    && v.ui.state.model.starts_with("local/")
                    && let Some(t) = &stats.timings
                {
                    speeds.push((v.ui.state.model.clone(), t.read_tps(), t.gen_tps()));
                }
                v.ui.apply(&e);
                v.term.apply(&e);
            }
            // Text or reading progress that came too soon after the last is drawn when due.
            if let Some(d) = v.feed.held() {
                ctx.request_repaint_after(d);
            }
            if v.ui.state.model != v.plan_for {
                switched.push((id.clone(), v.ui.state.model.clone()));
            }
            // The header and the inspector's badges show what the session's state says.
            let f = v.ui.facts();
            if self.model.facts.get(id) != Some(&f) {
                facts.push((id.clone(), f));
            }
            if !v.titled
                && let Some(title) = first_message_title(&v.ui)
            {
                v.titled = true;
                titled.push(AppEvent::Titled {
                    id: id.clone(),
                    title,
                });
            }
        }
        // A session switched models in place: the plan badge, and the open row's model
        // (Stop's counts, "Use in this session"), follow.
        for (id, model) in switched {
            let plan = self.on_plan(&model);
            if let Some(v) = self.views.get_mut(&id) {
                v.ui.set_plan(plan);
                v.plan_for = model.clone();
            }
            self.apply(AppAction::SessionModel { id, model }, ctx);
        }
        for e in titled {
            self.apply(AppAction::Host(e), ctx);
        }
        for (id, facts) in facts {
            self.apply(AppAction::SessionFacts { id, facts }, ctx);
        }
        for (model, read, write) in speeds {
            self.model.models.record_speeds(&model, read, write);
        }
        self.update_visibility();
    }

    /// A session finished opening: its view, on the state built off this thread
    /// (`Executor::open`); nothing here replays the snapshot.
    fn opened(&mut self, v: OpenedView, ctx: &egui::Context) {
        let OpenedView {
            request,
            id,
            project,
            model,
            engine,
            state,
            events,
        } = v;
        let plan = self.on_plan(&model);
        let plan_for = model.clone();
        self.apply(
            AppAction::Done(Outcome::Opened {
                request,
                id: id.clone(),
                project,
                model,
            }),
            ctx,
        );
        if !self.model.is_live(&id) {
            // Closed while it was opening; the reducer has stopped it.
            return;
        }
        let o = &self.options;
        let cwd = std::path::PathBuf::from(&state.session.cwd);
        let mut ui = SessionUi::with_state(
            state,
            Box::new(engine.clone()),
            GuiOptions {
                theme: self.theme.clone(),
                themes_dir: o.themes_dir.clone(),
                prefs: o.prefs.clone(),
                prefs_file: o.prefs_file.clone(),
                auto_allowed: o.auto_allowed,
            },
        );
        ui.set_embedded(true);
        ui.set_plan(plan);
        ui.set_keymap(self.model.keymap.clone());
        // Attached files: the host's store, shared by every session's view.
        ui.set_files(self.files.clone());
        // Tool steps, wide transcript and wrap code, as Settings › Appearance has them.
        ui.set_transcript_settings(transcript_settings(&self.exec.host().config().app));
        // The user's own commands, and the folder's when it is trusted.
        ui.set_commands(low_core::commands::for_folder(
            self.exec.host().paths(),
            &cwd,
        ));
        // The palette lists them too, after the built-in ones.
        let commands = ui
            .commands()
            .iter()
            .map(|c| (c.name.clone(), c.description.clone().unwrap_or_default()))
            .collect();
        self.apply(
            AppAction::SessionCommands {
                id: id.clone(),
                commands,
            },
            ctx,
        );
        // The first message, typed while the model downloaded (ui-spec.md 6.3).
        if let Some(text) = self.model.first_message.take() {
            ui.send_user_text(&text);
        }
        let feed = Feed::start(self.exec.runtime(), self.bus.waker().clone(), events);
        feed.set_stream_fps(self.stream_fps());
        self.views.insert(
            id,
            View {
                ui,
                inspector: InspectorUi::default(),
                term: TerminalSlot::default(),
                engine,
                feed,
                titled: false,
                plan_for,
                log: None,
            },
        );
    }

    /// A model of a provider that signs in to ChatGPT runs on the user's plan.
    fn on_plan(&self, model: &str) -> bool {
        model.split_once('/').is_some_and(|(p, _)| {
            low_core::settings::provider_kind(&self.exec.host().config(), p)
                == low_core::config::ProviderType::Chatgpt
        })
    }

    /// Give each session the view its view mode asks for: the session on screen gets its
    /// terminal view when it is in Terminal, and a session back in Rich loses it, its draft
    /// returning to the composer (ui-spec.md 6.2).
    fn sync_terminals(&mut self, ctx: &egui::Context) {
        let shown = (self.model.route == Route::Workspace)
            .then(|| self.model.active.clone())
            .flatten();
        let (o, theme) = (&self.options, &self.theme);
        let host = self.exec.host().clone();
        let paths = host.paths().clone();
        let rt = self.exec.runtime().clone();
        // The terminal's launch, for the first terminal view of the run, never over the
        // app's own launch.
        let mut intro = self.terminal_intro && self.intro.is_none();
        let offered = intro;
        for (id, v) in self.views.iter_mut() {
            let on_screen = shown.as_ref() == Some(id);
            let engine = &v.engine;
            v.term
                .sync(self.model.view(id), on_screen, &mut v.ui, ctx, || {
                    let options = TuiOptions {
                        theme: theme.clone(),
                        themes_dir: o.themes_dir.clone(),
                        prefs: o.prefs.clone(),
                        prefs_file: o.prefs_file.clone(),
                        auto_allowed: o.auto_allowed,
                        gui_available: true,
                        intro: std::mem::take(&mut intro)
                            && crate::term::TerminalView::intro_due(
                                host.config().ui.intro,
                                &o.prefs,
                                !theme::look_of(ctx).transitions(),
                            ),
                    };
                    let wake = ctx.clone();
                    let files = low_tui::StoreFiles::new(host.files(), rt.clone(), "terminal")
                        .with_wake(Arc::new(move || wake.request_repaint()));
                    crate::ui::session::terminal::TerminalOpen {
                        options,
                        sink: Box::new(engine.clone()),
                        paths: Some(paths.clone()),
                        host: Some(host.clone()),
                        files: Some(Arc::new(files)),
                    }
                });
        }
        if offered && !intro {
            self.terminal_intro = false;
        }
    }

    /// Only the session on screen asks for frames.
    fn update_visibility(&mut self) {
        let shown = (self.model.route == Route::Workspace)
            .then(|| self.model.active.clone())
            .flatten();
        let host = self.exec.host();
        for (id, v) in &self.views {
            let on = shown.as_ref() == Some(id);
            if v.feed.is_visible() != on {
                v.feed.set_visible(on);
                // The host hibernates sessions nobody views, and pre-warms the one shown.
                host.set_viewed(id, on);
                if on {
                    host.focus(id);
                }
            }
        }
    }

    fn run(&mut self, effects: Vec<Effect>, ctx: &egui::Context) {
        for e in effects {
            let now = match e {
                Effect::SaveState => {
                    if let Some(p) = &self.persister {
                        p.save(self.model.saved());
                    }
                    None
                }
                Effect::Close(id) => {
                    self.views.remove(&id);
                    self.exec.run(Effect::Close(id), ctx)
                }
                // The view's state is built with the user's reasoning setting, off this
                // thread.
                Effect::Open(request) => {
                    self.exec.open(request, self.options.prefs.show_thinking);
                    None
                }
                Effect::Request(r) => {
                    self.request(r, ctx);
                    None
                }
                // The Review tab's comments, as one message from the user: the engine
                // queues it during a turn.
                Effect::Review(low_view::app::review::ReviewEffect::Send { session, text }) => {
                    if let Some(v) = self.views.get_mut(&session) {
                        v.ui.send_user_text(&text);
                    }
                    None
                }
                Effect::Review(low_view::app::review::ReviewEffect::Open {
                    session,
                    path,
                    line,
                }) => {
                    if let Some(v) = self.views.get(&session) {
                        let cwd = std::path::Path::new(&v.ui.state.session.cwd);
                        let editor = self.exec.host().config().app.editor.clone();
                        if let Err(text) =
                            crate::fx_review::open(cwd, &path, line, editor.as_deref())
                        {
                            self.open_failed(text, ctx);
                        }
                    }
                    None
                }
                // "Restart now", or the update ready while nothing works: quit so that it
                // is put in place.
                Effect::Settings(settings::SettingsEffect::Restart) => {
                    self.restart_to_update(ctx);
                    None
                }
                e => self.exec.run(e, ctx),
            };
            // Answers known at once (a dialog's choice, a job's id) are reduced before any
            // event that follows from them.
            if let Some(o) = now {
                self.apply(AppAction::Done(o), ctx);
            }
        }
    }

    /// Whether a composer, of the rich view or the terminal view, holds text not sent.
    pub fn unsent_text(&self) -> bool {
        self.views.values().any(|v| {
            !v.ui.draft().trim().is_empty()
                || v.term.view().is_some_and(|t| !t.draft().trim().is_empty())
        })
    }

    /// `SettingsEffect::Restart`: tell the host to put the update in place once the app
    /// has quit, and close the window. Text not sent in a composer keeps LOW open: the
    /// update stays ready (and "Restart now" says so).
    fn restart_to_update(&mut self, ctx: &egui::Context) {
        use low_view::app::settings::UpdatePhase;
        let ready = self.ready_update.clone();
        let stay = |model: &mut AppModel| {
            if let Some(r) = ready
                && matches!(model.settings.update, UpdatePhase::Restarting)
            {
                model.settings.update = r;
            }
        };
        if self.unsent_text() {
            let asked = matches!(self.model.settings.update, UpdatePhase::Restarting);
            stay(&mut self.model);
            if asked {
                self.notice(UNSENT_KEEPS_OPEN, ctx);
            }
            return;
        }
        match self.exec.host().restart_after_update() {
            Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(e) => {
                stay(&mut self.model);
                self.notice(&format!("Could not restart to update: {e}"), ctx);
            }
        }
    }

    /// What the palette or a key asked of the frontend (`Request`).
    fn request(&mut self, r: Request, ctx: &egui::Context) {
        match r {
            // A command the session takes at once, such as `/model <id>` ("Use in this
            // session" in the toast after "Make default" switches in place).
            // One of the session's own commands, from the palette: it runs when it takes
            // no argument, or waits in the composer for one.
            Request::Slash { session, line }
                if !slash::is_builtin(&line)
                    && self
                        .views
                        .get(&session)
                        .is_some_and(|v| v.ui.commands().iter().any(|c| c.name == line.trim())) =>
            {
                if let Some(v) = self.views.get_mut(&session) {
                    let cmd = v.ui.commands().iter().find(|c| c.name == line.trim());
                    if cmd.is_some_and(|c| c.argument_hint.is_none()) {
                        if let Some(text) = low_core::commands::expand(v.ui.commands(), &line) {
                            v.ui.send_user_text(&text);
                        }
                    } else {
                        // At the caret, followed by a space for the argument.
                        v.ui.mention(ctx, line.trim());
                    }
                }
            }
            Request::Slash { session, line } => match slash::parse(&line) {
                Some(UiCommand::Op(op)) => {
                    if let Some(v) = self.views.get(&session) {
                        v.engine.send(op);
                    }
                }
                Some(UiCommand::Theme(Some(name))) => self.use_theme(&name, ctx),
                // The rest are the session view's own: they wait in its composer.
                _ => self.draft(&session, &line, ctx),
            },
            Request::Draft { session, text } => self.draft(&session, &text, ctx),
            Request::Theme(name) => self.use_theme(&name, ctx),
            Request::TextSize(percent) => {
                self.set_app("text_scale", toml::Value::Integer(percent.into()), ctx)
            }
            Request::ToggleDensity => {
                let next = match self.exec.host().config().app.density {
                    config::Density::Comfortable => "compact",
                    config::Density::Compact => "comfortable",
                };
                self.set_app("density", toml::Value::String(next.into()), ctx);
            }
            Request::Rewind(id) => {
                if let Some(v) = self.views.get_mut(&id) {
                    let last =
                        v.ui.state
                            .cells
                            .iter()
                            .rev()
                            .find(|c| c.kind == CellKind::User);
                    if let Some((item, text)) = last.and_then(|c| Some((c.item?, c.text.clone()))) {
                        v.inspector.open_rewind(item, &text);
                    }
                }
            }
            Request::Rename(id) => {
                let title = self.model.title(&id);
                crate::ui::header::rename(&mut self.cache, &id, &title);
            }
            Request::Archive(id) => {
                let mut out = Vec::new();
                crate::ui::frame::archive(&self.model, &mut self.cache, id, &mut out);
                for a in out {
                    self.apply(AppAction::Ui(a), ctx);
                }
            }
            // The palette's "Check for updates": About, with the check under way.
            Request::CheckForUpdates => {
                let about = settings::Target {
                    section: settings::Section::About,
                    row: Some("about.updates".into()),
                };
                for a in [
                    SettingsAction::Open(Some(about)),
                    SettingsAction::CheckUpdates,
                ] {
                    self.apply(AppAction::Ui(UiAction::Settings(a)), ctx);
                }
            }
            Request::Action(a) => self.action(a, ctx),
        }
    }

    /// Actions of the keyboard map the model does not carry out (`Request::Action`): the
    /// app's, and those of the session on screen (focus, the turn, the transcript), which
    /// its view carries out.
    fn action(&mut self, a: Action, ctx: &egui::Context) {
        match a {
            Action::SearchSessions => {
                if !self.model.layout.shown(Pane::Sidebar) {
                    self.apply(AppAction::Ui(UiAction::ToggleSidebar), ctx);
                }
                crate::ui::sidebar::focus_search(&mut self.cache);
            }
            Action::ZoomIn | Action::ZoomOut | Action::ZoomReset => {
                let steps = config::TextScale::STEPS;
                let now = self.exec.host().config().app.text_scale.percent();
                let at = steps.iter().position(|&s| s == now).unwrap_or(2);
                let to = match a {
                    Action::ZoomIn => steps[(at + 1).min(steps.len() - 1)],
                    Action::ZoomOut => steps[at.saturating_sub(1)],
                    _ => 100,
                };
                if to != now {
                    self.set_app("text_scale", toml::Value::Integer(to.into()), ctx);
                }
            }
            Action::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            // From the palette: the frame moves the focus on its next pass.
            Action::NextPane | Action::PreviousPane => {
                crate::ui::frame::step_pane(&mut self.cache, a == Action::NextPane);
                ctx.request_repaint();
            }
            // The session on screen's own: the composer, the turn, the transcript.
            a => {
                if let Some(v) = self.active_view() {
                    v.session_action(ctx, a);
                }
            }
        }
    }

    /// Text for the composer of a session, at its caret.
    fn draft(&mut self, session: &SessionId, text: &str, ctx: &egui::Context) {
        if let Some(v) = self.views.get_mut(session) {
            v.ui.mention(ctx, text);
        }
    }

    /// Use a theme everywhere and keep it in `ui.toml`.
    fn use_theme(&mut self, name: &str, ctx: &egui::Context) {
        if self.show_theme(name, ctx) {
            self.options.prefs.theme = Some(name.to_string());
            self.options.prefs.save(&self.options.prefs_file);
        }
    }

    /// Show a theme everywhere, in the sessions open and those opened later; `false`
    /// when it cannot be read (a notice says why).
    fn show_theme(&mut self, name: &str, ctx: &egui::Context) -> bool {
        match low_view::theme::load(&self.options.themes_dir, name) {
            Ok(theme) => {
                for v in self.views.values_mut() {
                    v.ui.use_theme(theme.clone());
                }
                self.theme = theme;
                self.restyle(ctx);
                self.cache.clear();
                true
            }
            Err(e) => {
                self.notice(&format!("Could not use the theme {name}: {e}"), ctx);
                false
            }
        }
    }

    /// The theme chosen in Settings › Appearance (which writes `ui.toml` itself) is the
    /// shell's: the sessions open now and those opened later take it.
    fn follow_settings_theme(&mut self, ctx: &egui::Context) {
        let wanted = &self.model.settings.theme;
        if wanted.is_empty() || *wanted == self.followed_theme {
            return;
        }
        let wanted = wanted.clone();
        // What Settings read first is what the shell started on (or overrides, as
        // NO_COLOR does): only a choice made since is followed.
        let first = self.followed_theme.is_empty();
        self.followed_theme = wanted.clone();
        if !first && wanted != self.theme.name {
            self.show_theme(&wanted, ctx);
            ctx.request_repaint();
        }
    }

    /// Write `[app] key = value` to config.toml and show the look it gives.
    fn set_app(&mut self, key: &str, value: toml::Value, ctx: &egui::Context) {
        let host = self.exec.host();
        let written = config::edit::set_value(host.paths(), Some("app"), key, value)
            .map_err(|e| e.to_string())
            .and_then(|()| host.reload_config().map_err(|e| e.to_string()));
        match written {
            Ok(()) => {
                self.restyle(ctx);
                self.cache.clear();
            }
            Err(e) => self.notice(&format!("Could not change {key}: {e}"), ctx),
        }
    }

    fn notice(&mut self, text: &str, ctx: &egui::Context) {
        let notice = AppEvent::Notice {
            level: low_types::Level::Info,
            text: text.to_string(),
        };
        self.apply(AppAction::Host(notice), ctx);
    }

    /// Write the final state; call once the window has closed.
    pub fn finish(&mut self) {
        if let Some(p) = self.persister.take() {
            p.finish(self.model.saved());
        }
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        self.finish();
    }
}
