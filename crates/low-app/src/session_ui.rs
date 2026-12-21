//! One session on screen: the chat area of ui-spec.md 6.1.3 and 6.1.4, composed from
//! `ui/session/*`.
//!
//! - The transcript ([`crate::ui::session::transcript`]) fills the chat area, with the card
//!   that waits for the user as its last block ([`approval_block`]).
//! - The dock below it: queued messages, the plan strip, the composer and the status line
//!   ([`SessionUi::composer_area`], `ui::session::composer::dock`). The "Jump to latest"
//!   pill floats 12 above it.
//!
//! The shell draws the header and mounts the inspector around it; what the view needs of
//! them it asks for ([`SessionRequest`]): the inspector's rewind dialog for "Rewind to
//! here" and `/rewind`, a tab of the inspector, the model manager.
//!
//! Plain egui: it runs inside the app's window, and without any window in tests. It sends
//! [`Op`]s through an [`OpSink`] (an engine handle in the app, a recorder in tests) and draws
//! only when events arrive or, during a turn, as often as the status line's spinner steps.

use crate::ui::problems::{self, ProblemAction};
use crate::ui::session::agent_sheet::{
    self, AgentSheet, AgentSource, SheetAction, SheetProps, WatchRequest,
};
use crate::ui::session::approval::{self, CardAction, CardProps};
use crate::ui::session::completion::{CommandItem, ProjectFiles};
use crate::ui::session::composer::{self, ComposerProps, DockAction};
use crate::ui::session::files::{self, Arrived, AttachHost, Picked, Tray};
use crate::ui::session::pickers::{ModelAction, ModelChoice, Place};
use crate::ui::session::transcript::{self, Action, Settings, Transcript};
use crate::ui::session::tray::TrayAction;
use crate::ui::theme::{self, Look};
use low_core::commands::{self, UserCommand};
use low_core::engine::EngineHandle;
use low_types::{Event, Level, Op, Pending, PermissionMode, Snapshot};
use low_view::app::{InspectorTab, UiAction};
use low_view::keymap::{Action as KeyAction, Keymap, Platform};
use low_view::slash::{self, UiCommand};
use low_view::{AppState, CellKind, Theme, UiPrefs};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where a session's operations go.
pub trait OpSink: Send {
    fn send(&self, op: Op);
}

impl OpSink for EngineHandle {
    fn send(&self, op: Op) {
        EngineHandle::send(self, op);
    }
}

/// A session's sink that notes when the user said something: a message, a steer, a
/// command they ran. A new session is a draft until then ([`SessionUi::talked`]); the
/// note is at once, before the engine's events come back.
struct Noting {
    inner: Box<dyn OpSink>,
    said: Arc<std::sync::atomic::AtomicBool>,
}

impl OpSink for Noting {
    fn send(&self, op: Op) {
        let says = matches!(
            &op,
            Op::UserMessage { .. }
                | Op::Steer { .. }
                | Op::Command {
                    command: low_types::Command::RunShell { .. }
                }
        );
        self.inner.send(op);
        if says {
            self.said.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

pub struct GuiOptions {
    pub theme: Theme,
    pub themes_dir: PathBuf,
    pub prefs: UiPrefs,
    pub prefs_file: PathBuf,
    pub auto_allowed: bool,
}

/// Opens a file or folder by its full path ([`Opener::open`]).
pub type OpenFn = Arc<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;

/// How the view opens local files and folders outside LOW (a file link, a file chip, a log,
/// "Show in the file manager"): the system's own opener, never the web browser. Tests put
/// a recorder in its place ([`SessionUi::set_opener`]) so that nothing is launched.
#[derive(Clone)]
pub struct Opener {
    /// Open a file with its default application, a folder in the file manager
    /// ([`low_core::open::open_path`]).
    pub open: OpenFn,
    /// The home folder a `~/…` path is in.
    pub home: Option<PathBuf>,
}

impl Default for Opener {
    fn default() -> Self {
        Self {
            open: Arc::new(low_core::open::open_path),
            home: std::env::home_dir(),
        }
    }
}

impl Opener {
    /// Open `path` of a session whose folder is `cwd`: a relative path is in `cwd`, `~/…`
    /// in the home folder. `Err`: the toast ("Could not open out/clip.mp4: it is not there
    /// any more").
    pub fn open_in(&self, cwd: &str, path: &str) -> Result<(), String> {
        let full = low_core::open::resolve(Path::new(cwd), self.home.as_deref(), path);
        if !full.exists() {
            return Err(format!("Could not open {path}: it is not there any more"));
        }
        (self.open)(&full).map_err(|e| format!("Could not open {path}: {e}"))
    }
}

pub struct SessionUi {
    pub state: AppState,
    sink: Box<dyn OpSink>,
    /// The user said something through `sink` ([`Noting`]).
    said: Arc<std::sync::atomic::AtomicBool>,
    input: String,
    theme: Theme,
    themes: Vec<String>,
    /// The theme whose look this view applied (a window that shows only this session).
    applied: String,
    themes_dir: PathBuf,
    prefs: UiPrefs,
    prefs_file: PathBuf,
    auto_allowed: bool,
    /// The project's files for `@` completion, walked when first asked for.
    files: ProjectFiles,
    want_files: bool,
    /// Inside the app shell, which applies the look.
    embedded: bool,
    transcript: Transcript,
    settings: Settings,
    /// The model runs on the user's ChatGPT plan (the composer says so).
    plan: bool,
    /// The sandbox as Settings has it now, as the host last said: the sandbox chip's
    /// tooltip says when the session's own differs.
    sandbox_now: Option<low_types::SandboxStatus>,
    /// The models the model picker offers (`models.list`), from the shell.
    models: Vec<ModelChoice<'static>>,
    /// Its place at its local model, when it waits in line or the model is lent.
    queue: Option<low_view::app::QueueNote>,
    /// The local model's cache holds another session: what reading this one costs.
    cache_note: Option<String>,
    /// What the shell is asked to do, since it last took them.
    requests: Vec<SessionRequest>,
    /// Opens local files and folders.
    opener: Opener,
    /// The user's own commands (`<config>/commands`, and the folder's when it is trusted).
    commands: Vec<UserCommand>,
    /// The same, as `/` completion offers them.
    command_items: Vec<CommandItem>,
    /// The server log of the problem's error block is open.
    log_open: bool,
    /// The keyboard map (`[keys]`), for the session's own keys (ui-spec.md 7.1).
    keymap: Keymap,
    /// Files dragged over the chat area this frame.
    dragged: usize,
    /// What a drop of them would do ("Drop to attach 2 files"), by their names.
    drop_words: Option<String>,
    /// A drag the self-test holds over the chat area (a window cannot be dragged onto).
    held_drag: Option<Vec<Option<PathBuf>>>,
    /// The files that go with the next message (plan-attachments 7.3).
    tray: Tray,
    /// What stages and plans them: the host's store (`None`: this view cannot attach).
    attach: Option<Arc<dyn AttachHost>>,
    /// Why a file was not added, and the draft and tray it was said at: on the status line
    /// until either changes.
    refusal: Option<(String, String, usize)>,
    /// Files not added since the last toast that counted them.
    refused: u32,
    /// Where the file picker's choice arrives from its thread.
    picked: Picked,
    /// Where pasted pictures and long text are written (`<cache>/paste/`).
    paste_dir: PathBuf,
    /// Low-memory mode: no thumbnails, a text-only preview.
    low_memory: bool,
    /// The session works in a scratch folder ("No project").
    scratch: bool,
    /// The model picker's lines for the chat's files (plan 7.10), and what they were made
    /// for.
    picker_lines: (u64, std::collections::HashMap<String, String>),
    /// The preview sheet, while open (plan 7.11).
    preview: Option<crate::ui::session::preview::Preview>,
    /// "Remove from LOW…" asks first: the file it asks about.
    removing: Option<(low_types::BlobId, String)>,
    /// The Context tab's files (plan 7.12), and what they were made for.
    context_files: (u64, Option<crate::ui::inspector::context::ContextFiles>),
    /// The sub-agent (its `task` call) the user asked to see in the Agents tab, until the
    /// shell takes it ([`SessionUi::take_agent_shown`]).
    agent_shown: Option<String>,
    /// The sub-agent sheet, while open (ui-spec.md 6.18).
    agent_sheet: Option<AgentSheet>,
    /// What gets the focus back once the closed sheet's modal layer is gone (egui holds a
    /// modal's layer for a frame after it was last drawn), and the pass it closed in.
    focus_back: Option<(egui::Id, u64)>,
    /// The app's clock in Unix milliseconds, as the shell last gave it.
    clock_ms: Option<u64>,
    /// What the store said of each sent file: its thumbnail and whether it is gone.
    cards: std::collections::HashMap<
        low_types::BlobId,
        (Option<String>, Option<low_types::FileState>),
    >,
}

/// What the session view asks of the shell around it.
#[derive(Clone, Debug, PartialEq)]
pub enum SessionRequest {
    /// An action for the app's reducer: `/help`'s list of shortcuts, `/quit`, the terminal
    /// view for `/tui`, the inspector on a tab.
    Ui(low_view::app::UiAction),
    /// The model picker's "Manage models": the model manager.
    ManageModels,
    /// "Rewind to here" or `/rewind [n]`: the rewind dialog (ui-spec.md 6.10) of the
    /// session's inspector, on this user message and its text.
    Rewind { to: low_types::ItemId, text: String },
    /// A button of the problem's error block at the end of the transcript (6.11).
    Problem(ProblemAction),
    /// A toast: "3 files were left out" after a drop of more than ten.
    Toast(String),
    /// "Fork from here" on a transcript item, or `/fork` (all of it: `None`): a new
    /// session from this one's log up to and including `item`.
    Fork { item: Option<low_types::ItemId> },
}

impl SessionUi {
    /// The view of a session from its snapshot, replayed here. The app's shell builds the
    /// state off the UI thread instead ([`SessionUi::with_state`]).
    pub fn new(snapshot: &Snapshot, sink: Box<dyn OpSink>, opts: GuiOptions) -> Self {
        let state = AppState::new(snapshot, opts.prefs.show_thinking);
        Self::with_state(state, sink, opts)
    }

    /// The view of a session whose state is already built: the shell replays a long
    /// session's snapshot on the runtime, so opening it does not stall the window
    /// (`effects.rs`, `OpenedView`).
    pub fn with_state(state: AppState, sink: Box<dyn OpSink>, opts: GuiOptions) -> Self {
        let said = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let files = ProjectFiles::new(&state.session.cwd);
        Self {
            state,
            sink: Box::new(Noting {
                inner: sink,
                said: said.clone(),
            }),
            said,
            input: String::new(),
            themes: low_view::theme::available(&opts.themes_dir),
            applied: String::new(),
            theme: opts.theme,
            themes_dir: opts.themes_dir,
            prefs: opts.prefs,
            prefs_file: opts.prefs_file,
            auto_allowed: opts.auto_allowed,
            files,
            want_files: false,
            embedded: false,
            transcript: Transcript::new(),
            settings: Settings::default(),
            plan: false,
            sandbox_now: None,
            scratch: false,
            models: Vec::new(),
            queue: None,
            cache_note: None,
            requests: Vec::new(),
            opener: Opener::default(),
            commands: Vec::new(),
            command_items: Vec::new(),
            log_open: false,
            keymap: Keymap::new(Platform::current()),
            dragged: 0,
            drop_words: None,
            held_drag: None,
            tray: Tray::default(),
            attach: None,
            refusal: None,
            refused: 0,
            picked: Picked::default(),
            paste_dir: files::paste_dir(),
            low_memory: false,
            picker_lines: (0, Default::default()),
            preview: None,
            removing: None,
            cards: Default::default(),
            context_files: (0, None),
            agent_shown: None,
            agent_sheet: None,
            focus_back: None,
            clock_ms: None,
        }
    }

    /// Where pasted pictures and text are written (tests keep them in a temporary folder).
    pub fn set_paste_dir(&mut self, dir: PathBuf) {
        self.paste_dir = dir;
    }

    /// What stages and plans attached files: the host's store ([`crate::fx_files`]), or a
    /// test's fake. Without one, files cannot be attached in this view.
    pub fn set_files(&mut self, host: Arc<dyn AttachHost>) {
        self.attach = Some(host);
        self.tray.replan();
    }

    /// The host of attached files, when this view has one.
    pub fn files_host(&self) -> Option<&Arc<dyn AttachHost>> {
        self.attach.as_ref()
    }

    /// Low-memory mode: no thumbnails, a text-only preview.
    pub fn set_low_memory(&mut self, on: bool) {
        self.low_memory = on;
        self.transcript.set_low_memory(on);
    }

    /// The files that go with the next message.
    pub fn tray(&self) -> &Tray {
        &self.tray
    }

    /// Put files in the tray as staging and planning answered them (the fixtures' tray,
    /// `low_view::fixtures::attach_tray`): ready at once, planned as given.
    pub fn set_tray(&mut self, files: Vec<(low_types::StagedFile, low_types::FilePlan)>) {
        self.tray.clear();
        for (f, plan) in files {
            self.tray.insert(f, Some(plan));
        }
        let room = files::room(&self.state);
        let plans: Vec<low_types::FilePlan> = self
            .tray
            .files
            .iter()
            .filter_map(|f| f.plan.clone())
            .collect();
        if !plans.is_empty() {
            self.tray.total = Some(low_attach::total(&plans, &room));
        }
    }

    /// Take these files out of the tray (the self-test's message of files).
    pub fn drop_from_tray(&mut self, tokens: &[u64]) {
        for t in tokens {
            self.tray.remove(*t);
        }
    }

    /// What the status line says of the last file not added, while it says it.
    pub fn refusal(&self) -> Option<&str> {
        self.refusal.as_ref().map(|(r, _, _)| r.as_str())
    }

    /// Say why a file was not added, until the draft or the tray changes.
    fn refuse(&mut self, why: String) {
        self.refusal = Some((why, self.input.clone(), self.tray.len()));
    }

    /// Attach files (a drop, the picker, `/attach`): the first the message has room for;
    /// a toast says how many were left out.
    pub fn attach_paths(&mut self, ctx: &egui::Context, paths: &[PathBuf]) {
        let Some(host) = self.attach.clone() else {
            self.refuse("This view cannot attach files.".into());
            ctx.request_repaint();
            return;
        };
        let room = self.tray.room_left();
        let now = ctx.input(|i| i.time);
        for p in paths.iter().take(room) {
            let opts = low_core::attach::StageOpts {
                source: Some("picker".into()),
                ..Default::default()
            };
            self.tray.add(&host, ctx, p.clone(), opts, now);
        }
        if paths.len() > room {
            let left = (paths.len() - room) as u32;
            self.requests
                .push(SessionRequest::Toast(low_view::attach::too_many(left)));
        }
        ctx.request_repaint();
    }

    /// A pasted picture: written as a PNG off the UI thread, then staged as "Pasted image";
    /// its tile is in the tray at once.
    pub fn paste_image(&mut self, ctx: &egui::Context, image: Arc<egui::ColorImage>) {
        let Some(host) = self.attach.clone() else {
            self.refuse("This view cannot attach files.".into());
            ctx.request_repaint();
            return;
        };
        if self.tray.room_left() == 0 {
            self.requests
                .push(SessionRequest::Toast(low_view::attach::too_many(1)));
            return;
        }
        let now = ctx.input(|i| i.time);
        let token = self.tray.push(files::PASTED_IMAGE.into(), None, now);
        let on = self.tray.reporter(ctx, token);
        let dir = self.paste_dir.clone();
        let _ = std::thread::Builder::new()
            .name("low-paste".into())
            .spawn(move || match files::write_pasted_image(&image, &dir) {
                Ok(path) => host.stage_as(path, paste_opts(files::PASTED_IMAGE), on),
                Err(e) => on(files::Staging::Done(Err(e))),
            });
        ctx.request_repaint();
    }

    /// Long pasted text: a "Pasted text" file whose menu can put it back as text.
    fn paste_text_file(&mut self, ctx: &egui::Context, text: String) {
        let Some(host) = self.attach.clone() else {
            let id = composer::text_id(&self.state.session.id.0);
            composer::insert_at_caret(ctx, id, &mut self.input, &text);
            return;
        };
        if self.tray.room_left() == 0 {
            self.requests
                .push(SessionRequest::Toast(low_view::attach::too_many(1)));
            return;
        }
        let now = ctx.input(|i| i.time);
        let token = self.tray.push(files::PASTED_TEXT.into(), None, now);
        if let Some(f) = self.tray.files.iter_mut().find(|f| f.token == token) {
            f.pasted = Some(text.clone());
        }
        let on = self.tray.reporter(ctx, token);
        match files::write_pasted_text(&text, &self.paste_dir) {
            Ok(path) => host.stage_as(path, paste_opts(files::PASTED_TEXT), on),
            Err(e) => on(files::Staging::Done(Err(e))),
        }
        ctx.request_repaint();
    }

    /// "Attach files…": the system's picker; its choice arrives on a later frame.
    pub fn pick_files(&mut self, ctx: &egui::Context) {
        files::pick(ctx, &self.picked);
    }

    /// Paths as if the picker gave them (the palette's own picker; tests).
    pub fn picked(&self) -> &Picked {
        &self.picked
    }

    /// The tray's work for this frame: what the picker gave, the reader's reports, and the
    /// plan for the session's model and room.
    fn files_frame(&mut self, ctx: &egui::Context) {
        let picked = self.picked.take();
        if !picked.is_empty() {
            self.attach_paths(ctx, &picked);
        }
        for a in self.tray.poll() {
            match a {
                Arrived::Ready(words) => {
                    crate::ui::a11y::announce(ctx, words, crate::ui::a11y::Urgency::WhenIdle);
                }
                Arrived::Refused(why) => {
                    self.refused += 1;
                    self.refuse(why);
                }
            }
        }
        // The others not added are counted once the reader is done with them all.
        if self.refused > 1 && !self.tray.files.iter().any(|f| f.reading()) {
            self.requests
                .push(SessionRequest::Toast(low_view::attach::left_out(
                    self.refused,
                )));
            self.refused = 0;
        } else if self.refused == 1 && !self.tray.files.iter().any(|f| f.reading()) {
            self.refused = 0;
        }
        if let Some(host) = self.attach.clone() {
            let limits = files::limits(&self.state);
            let room = files::room(&self.state);
            self.tray.plan(&*host, &limits, &room);
        }
        if self
            .refusal
            .as_ref()
            .is_some_and(|(_, draft, n)| *draft != self.input || *n != self.tray.len())
        {
            self.refusal = None;
        }
    }

    /// Carry out what was done in the tray or a choice row.
    fn tray_action(&mut self, ctx: &egui::Context, a: TrayAction) {
        match a {
            TrayAction::Remove(token) => {
                self.tray.remove(token);
            }
            TrayAction::Preview(token) => {
                let items = self.tray_items();
                let blob = self
                    .tray
                    .get(token)
                    .and_then(|f| f.staged.as_ref())
                    .map(|s| s.blob.clone());
                if let Some(blob) = blob {
                    let at = items.iter().position(|i| i.blob == blob).unwrap_or(0);
                    self.preview(ctx, items, at, 1);
                }
            }
            TrayAction::Form(token, form) => {
                if let Some(f) = self.tray.get_mut(token) {
                    f.form = form;
                }
            }
            TrayAction::Pages(token, pages) => {
                if let Some(f) = self.tray.get_mut(token) {
                    f.part = Some(crate::ui::session::tray::pages_part(pages));
                }
            }
            TrayAction::Edge(token, edge) => {
                if let Some(f) = self.tray.get_mut(token) {
                    f.edge = edge;
                }
            }
            TrayAction::Reveal(token) => {
                if let Some(dir) = self
                    .tray
                    .get(token)
                    .and_then(|f| f.origin.as_ref())
                    .and_then(|p| p.parent())
                    .map(Path::to_path_buf)
                {
                    self.open_full(&dir);
                }
            }
            TrayAction::InsertText(token) => {
                if let Some(text) = self.tray.remove(token).and_then(|f| f.pasted) {
                    let id = composer::text_id(&self.state.session.id.0);
                    composer::insert_at_caret(ctx, id, &mut self.input, &text);
                    ctx.memory_mut(|m| m.request_focus(id));
                }
            }
            TrayAction::Choice(token, offer) => {
                if self.tray.choose(token, &offer) == files::Choose::Model {
                    crate::ui::session::pickers::open_model_menu(ctx);
                }
            }
            TrayAction::FocusText | TrayAction::FocusControls => {}
        }
        ctx.request_repaint();
    }

    /// Open a file in the system's own application, under its own name.
    pub fn open_file(&mut self, ctx: &egui::Context, blob: &low_types::BlobId, name: &str) {
        let Some(host) = self.attach.clone() else {
            return;
        };
        match host.preview_path(blob, name) {
            Ok(path) => self.open_full(&path),
            Err(e) => self.state.note(Level::Warn, e),
        }
        ctx.request_repaint();
    }

    /// Preview `items[at]` in the sheet, at `page`.
    pub fn preview(
        &mut self,
        ctx: &egui::Context,
        items: Vec<crate::ui::session::preview::Item>,
        at: usize,
        page: u32,
    ) {
        if self.attach.is_none() || items.is_empty() {
            return;
        }
        // One modal at a time (4.3).
        self.close_agent_sheet(ctx);
        self.preview = Some(crate::ui::session::preview::Preview::new(
            ctx, items, at, page,
        ));
        ctx.request_repaint();
    }

    /// The preview sheet is open.
    pub fn previewing(&self) -> bool {
        self.preview.is_some()
    }

    /// The tray's files as the sheet shows them.
    fn tray_items(&self) -> Vec<crate::ui::session::preview::Item> {
        self.tray
            .files
            .iter()
            .filter_map(|f| {
                let s = f.staged.as_ref()?;
                Some(crate::ui::session::preview::Item {
                    blob: s.blob.clone(),
                    name: f.name.clone(),
                    kind: s.kind,
                    facts: f.facts(),
                    pages: s.facts.pages,
                })
            })
            .collect()
    }

    /// A sent message's files as the sheet shows them (those still in the store).
    fn cell_items(&self, cell: usize) -> Vec<(usize, crate::ui::session::preview::Item)> {
        let Some(c) = self.state.cells.get(cell) else {
            return Vec::new();
        };
        let host = self.attach.clone();
        c.files
            .iter()
            .enumerate()
            .filter(|(_, f)| f.state.is_none())
            .map(|(i, f)| {
                let pages = host
                    .as_ref()
                    .and_then(|h| h.staged(&f.blob))
                    .and_then(|s| s.facts.pages);
                (
                    i,
                    crate::ui::session::preview::Item {
                        blob: f.blob.clone(),
                        name: f.name.clone(),
                        kind: f.kind,
                        facts: f.facts.clone(),
                        pages,
                    },
                )
            })
            .collect()
    }

    /// What the store says of each sent file: its thumbnail, and whether it is gone. Asked
    /// once a file; a change makes its cell lay out again.
    fn fill_cards(&mut self) {
        let Some(host) = self.attach.clone() else {
            return;
        };
        for c in self.state.cells.iter_mut().filter(|c| !c.files.is_empty()) {
            let mut changed = false;
            for f in c.files.iter_mut() {
                let (thumb, gone) = self.cards.entry(f.blob.clone()).or_insert_with(|| {
                    let gone = host.gone(&f.blob);
                    let thumb = matches!(f.kind, low_types::FileKind::Image)
                        .then(|| host.thumb(&f.blob))
                        .flatten()
                        .map(|p| p.display().to_string());
                    (thumb, gone)
                });
                if f.thumb.is_none() && thumb.is_some() {
                    f.thumb = thumb.clone();
                }
                if f.state.is_none() && gone.is_some() {
                    f.state = *gone;
                    changed = true;
                }
            }
            if changed {
                c.version += 1;
            }
        }
    }

    /// The Context tab's files, as last made ([`Self::update_context_files`]).
    pub fn context_files(&self) -> Option<&crate::ui::inspector::context::ContextFiles> {
        self.context_files.1.as_ref()
    }

    /// Make the Context tab's list again when the messages, the model or the room changed:
    /// this epoch's files with their tokens for the model now, and the earlier epochs'.
    fn update_context_files(&mut self) {
        use crate::ui::inspector::context::{ContextFile, ContextFiles};
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.state.model.hash(&mut h);
        self.state.cells.len().hash(&mut h);
        self.state.meter.files_bytes.hash(&mut h);
        self.state.meter.free.hash(&mut h);
        for c in self.state.cells.iter().filter(|c| !c.files.is_empty()) {
            c.version.hash(&mut h);
        }
        let key = h.finish();
        if self.context_files.0 == key {
            return;
        }
        let limits = files::limits(&self.state);
        let room = files::room(&self.state);
        let host = self.attach.clone();
        // The epoch starts after the last divider (a compaction, a restart of the context).
        let start = self
            .state
            .cells
            .iter()
            .rposition(|c| c.kind == CellKind::Divider)
            .map_or(0, |i| i + 1);
        let mut out = ContextFiles::default();
        let mut secs = 0.0f32;
        for (ci, c) in self.state.cells.iter().enumerate() {
            for (fi, f) in c
                .files
                .iter()
                .enumerate()
                .filter(|(_, f)| f.state.is_none())
            {
                let mut tokens = 0;
                if let Some(h) = &host
                    && let Some(s) = h.staged(&f.blob)
                {
                    let block = low_types::FileBlock {
                        blob: s.blob,
                        name: f.name.clone(),
                        media_type: s.media_type,
                        kind: s.kind,
                        bytes: s.bytes,
                        facts: s.facts,
                        n: f.n,
                        form: low_types::FileForm::Auto,
                        part: None,
                        edge: None,
                    };
                    let p = h.plan(&block, &limits, &room);
                    tokens = p.tokens;
                    secs += p.secs.unwrap_or(0.0);
                }
                let row = ContextFile {
                    cell: ci,
                    file: fi,
                    name: f.name.clone(),
                    kind: f.kind,
                    facts: f.facts.clone(),
                    tokens,
                };
                if ci >= start {
                    out.now.push(row);
                } else {
                    out.earlier.push(row);
                }
            }
        }
        if !out.now.is_empty() {
            let m = &self.state.meter;
            // As the Mac says it: nothing about bytes when none are counted yet.
            out.note = match (room.files_room, room.read_tps) {
                (Some(of), _) => Some(format!(
                    "{} of the {} MB the ChatGPT plan route takes per request.",
                    low_view::attach::mb(m.files_bytes),
                    low_view::attach::room_mb(of)
                )),
                (None, Some(_)) if secs > 0.0 => Some(format!(
                    "Reading them again takes about {}.",
                    low_view::format::estimate(f64::from(secs))
                )),
                (None, Some(_)) => None,
                _ if m.files_bytes > 0 => Some(format!(
                    "Sent again with every request: {} MB. Cached input makes repeats cheap.",
                    low_view::attach::mb(m.files_bytes)
                )),
                _ => None,
            };
        }
        let any = !out.now.is_empty() || !out.earlier.is_empty();
        self.context_files = (key, any.then_some(out));
    }

    /// A file row of the Context tab: preview it, remove it, or attach it again.
    pub fn context_file(
        &mut self,
        ctx: &egui::Context,
        cell: usize,
        file: usize,
        what: crate::ui::inspector::context::FileAct,
    ) {
        use crate::ui::inspector::context::FileAct;
        use crate::ui::session::files_view::FilesOutcome as F;
        let o = match what {
            FileAct::Preview => F::Preview(file),
            FileAct::Remove => F::Remove(file),
            FileAct::AttachAgain => F::AttachAgain(file),
        };
        self.file_action(ctx, cell, o);
    }

    /// What was done with a sent message's files.
    fn file_action(
        &mut self,
        ctx: &egui::Context,
        cell: usize,
        o: crate::ui::session::files_view::FilesOutcome,
    ) {
        use crate::ui::session::files_view::FilesOutcome as F;
        let Some(f) = self.state.cells.get(cell).and_then(|c| match &o {
            F::Preview(i)
            | F::CopyReference(i)
            | F::Quote(i)
            | F::AttachAgain(i)
            | F::SaveCopy(i)
            | F::Remove(i) => c.files.get(*i).cloned(),
            F::ShowAll => None,
        }) else {
            return;
        };
        match o {
            F::Preview(i) => {
                let items = self.cell_items(cell);
                let at = items.iter().position(|(k, _)| *k == i).unwrap_or(0);
                let items = items.into_iter().map(|(_, it)| it).collect();
                self.preview(ctx, items, at, 1);
            }
            F::CopyReference(_) => ctx.copy_text(f.handle.to_string()),
            F::Quote(_) => self.quote(ctx, &format!("> {} ({})\n\n", f.name, f.handle)),
            F::AttachAgain(_) => {
                let Some(host) = self.attach.clone() else {
                    return;
                };
                match host.staged(&f.blob) {
                    Some(staged) if self.tray.room_left() > 0 => {
                        if !self
                            .tray
                            .files
                            .iter()
                            .any(|t| t.staged.as_ref().is_some_and(|s| s.blob == staged.blob))
                        {
                            self.tray.insert(staged, None);
                        }
                    }
                    Some(_) => self
                        .requests
                        .push(SessionRequest::Toast(low_view::attach::too_many(1))),
                    None => self.refuse(low_view::attach::missing_notice(&f.name)),
                }
            }
            F::SaveCopy(_) => self.save_copy(ctx, &f.blob, &f.name),
            F::Remove(_) => self.removing = Some((f.blob.clone(), f.name.clone())),
            F::ShowAll => {}
        }
        ctx.request_repaint();
    }

    /// "Save a copy…": the system's save dialog, then a copy of the stored file.
    fn save_copy(&mut self, _ctx: &egui::Context, blob: &low_types::BlobId, name: &str) {
        let Some(host) = self.attach.clone() else {
            return;
        };
        let src = match host.preview_path(blob, name) {
            Ok(p) => p,
            Err(e) => return self.state.note(Level::Warn, e),
        };
        #[cfg(feature = "native")]
        {
            let name = name.to_string();
            let _ = std::thread::Builder::new()
                .name("low-save-copy".into())
                .spawn(move || {
                    if let Some(to) = rfd::FileDialog::new().set_file_name(&name).save_file() {
                        let _ = std::fs::copy(&src, to);
                    }
                });
        }
        #[cfg(not(feature = "native"))]
        let _ = src;
    }

    /// The sheets and the removal's question, over everything.
    fn overlays(&mut self, ctx: &egui::Context) {
        self.agent_sheet_frame(ctx);
        if let (Some(p), Some(host)) = (self.preview.as_mut(), self.attach.clone()) {
            match p.show(ctx, &host, self.low_memory) {
                Some(crate::ui::session::preview::PreviewAction::Close) => self.preview = None,
                Some(crate::ui::session::preview::PreviewAction::Open(blob, name)) => {
                    self.open_file(ctx, &blob, &name)
                }
                None => {}
            }
        }
        if let Some((blob, name)) = self.removing.clone() {
            use crate::ui::widgets::{Dialog, DialogAction, DialogOutcome};
            let outcome = Dialog::new(("low-remove-file", blob.0.as_str()), format!("Remove {name} from LOW?"))
                .text("LOW deletes its copy. Chats that used it keep their words, and the model is told the file is gone. Your own file is not touched.")
                .destructive()
                .action(DialogAction::cancel("Cancel"))
                .action(DialogAction::main("Remove"))
                .show(ctx, |_| ());
            match outcome {
                Some(DialogOutcome::Action(_)) => {
                    self.removing = None;
                    if let Some(host) = self.attach.clone() {
                        match host.remove(&blob) {
                            Ok(()) => {
                                self.cards.remove(&blob);
                                // Its cards say "Removed" from now on.
                                for c in self.state.cells.iter_mut() {
                                    let mut hit = false;
                                    for f in c.files.iter_mut().filter(|f| f.blob == blob) {
                                        f.state = Some(low_types::FileState::Removed);
                                        hit = true;
                                    }
                                    if hit {
                                        c.version += 1;
                                    }
                                }
                            }
                            Err(e) => self.state.note(Level::Warn, e),
                        }
                    }
                }
                Some(_) => self.removing = None,
                None => {}
            }
        }
    }

    /// The keyboard map the session's own keys follow (`[keys]` of config.toml).
    pub fn set_keymap(&mut self, keymap: Keymap) {
        self.keymap = keymap;
    }

    /// Carry out a session action of the keyboard map (7.1), from its key or the palette.
    /// `false` for an action that is not the session view's.
    pub fn session_action(&mut self, ctx: &egui::Context, action: KeyAction) -> bool {
        match action {
            KeyAction::FocusComposer => self.focus_composer(ctx),
            KeyAction::StopTurn => {
                if self.state.busy {
                    self.sink.send(Op::Interrupt);
                }
            }
            // "Send now" on the first queued message: steer the running turn with it.
            KeyAction::SendQueuedNow => match self.state.queued.first() {
                Some(q) if self.state.busy => {
                    self.sink.send(crate::ui::session::queued::send_now(q))
                }
                _ => return false,
            },
            // "Attach files…", with every model.
            KeyAction::Attach => self.pick_files(ctx),
            // "Go to the attached files": the tray's first tile.
            KeyAction::GotoFiles => match self.tray.files.first() {
                Some(f) => {
                    let id = composer::text_id(&self.state.session.id.0);
                    let tile = crate::ui::session::tray::tile_id(id, f.token);
                    ctx.memory_mut(|m| m.request_focus(tile));
                }
                None => return false,
            },
            KeyAction::ToggleReasoning => self.toggle_thinking(),
            KeyAction::ToggleLastTool => self.transcript.toggle_last_tool(&self.state),
            KeyAction::JumpToLatest => self.transcript.jump(),
            KeyAction::PreviousMessage => self.transcript.to_user_message(false),
            KeyAction::NextMessage => self.transcript.to_user_message(true),
            KeyAction::CopyReply => {
                let last = self
                    .state
                    .cells
                    .iter()
                    .rev()
                    .find(|c| c.kind == CellKind::Assistant && !c.text.trim().is_empty());
                if let Some(c) = last {
                    ctx.copy_text(c.text.clone());
                }
            }
            _ => return false,
        }
        ctx.request_repaint();
        true
    }

    /// The session's own keys, through the keyboard map: taken before the composer and the
    /// transcript see them. Moving between the user's messages waits while text is being
    /// typed (Alt+Up moves the caret in it); in an empty composer it works.
    fn session_keys(&mut self, ctx: &egui::Context) {
        if ctx.memory(|m| m.top_modal_layer().is_some()) {
            return;
        }
        const KEYS: [KeyAction; 9] = [
            KeyAction::FocusComposer,
            KeyAction::Attach,
            KeyAction::GotoFiles,
            KeyAction::SendQueuedNow,
            KeyAction::ToggleReasoning,
            KeyAction::ToggleLastTool,
            KeyAction::PreviousMessage,
            KeyAction::NextMessage,
            KeyAction::CopyReply,
        ];
        let typing = ctx.text_edit_focused() && !self.input.is_empty();
        for action in KEYS {
            if typing && matches!(action, KeyAction::PreviousMessage | KeyAction::NextMessage) {
                continue;
            }
            for _ in crate::ui::palette::take_bound(ctx, &self.keymap, action) {
                self.session_action(ctx, action);
            }
        }
    }

    /// The user's own commands this session can run (`low_core::commands::for_folder`):
    /// `/name args` sends the command's text, and help lists them.
    pub fn set_commands(&mut self, commands: Vec<UserCommand>) {
        self.commands = commands
            .into_iter()
            .filter(|c| !slash::is_builtin(&c.name))
            .collect();
        self.command_items = self.commands.iter().map(CommandItem::user).collect();
    }

    /// The user's own commands, as [`set_commands`](Self::set_commands) gave them.
    pub fn commands(&self) -> &[UserCommand] {
        &self.commands
    }

    /// The models the model picker offers: every model of `models.list`, with what the
    /// picker says at the right of each.
    pub fn set_models(&mut self, models: Vec<ModelChoice<'static>>) {
        self.models = models;
    }

    /// The session's place at its local model (`low_view::app::queue_note`) and the price
    /// of the model's cache holding another session (`low_view::app::cache_note`), for the
    /// status line.
    pub fn set_queue(&mut self, queue: Option<low_view::app::QueueNote>, cache: Option<String>) {
        self.queue = queue;
        self.cache_note = cache;
    }

    /// What the view asked of the shell since the last call.
    pub fn take_requests(&mut self) -> Vec<SessionRequest> {
        std::mem::take(&mut self.requests)
    }

    /// Open local files and folders with `opener` instead of the system's.
    pub fn set_opener(&mut self, opener: Opener) {
        self.opener = opener;
    }

    /// Open `path` of the session in `cwd` ([`Opener::open_in`]); a toast says why not.
    fn open_local(&mut self, cwd: &str, path: &str) {
        if let Err(text) = self.opener.open_in(cwd, path) {
            self.requests.push(SessionRequest::Toast(text));
        }
    }

    /// Open a file or folder by its full path; a toast says why not.
    fn open_full(&mut self, path: &Path) {
        let path = path.display().to_string();
        self.open_local("", &path);
    }

    /// The session works in a scratch folder: its new-session view offers "Choose a
    /// folder…".
    pub fn set_scratch(&mut self, on: bool) {
        self.scratch = on;
    }

    /// How the session runs its commands (`Host::session_sandbox`), and the sandbox as
    /// Settings has it now: the chip beside the mode picker, the idle status line in Allow
    /// everything and the command rows say the session's own.
    pub fn set_sandbox(
        &mut self,
        own: Option<low_types::SessionSandbox>,
        now: Option<&low_types::SandboxStatus>,
    ) {
        if self.state.sandbox != own {
            self.state.set_sandbox(own);
        }
        if self.sandbox_now.as_ref() != now {
            self.sandbox_now = now.cloned();
        }
    }

    /// The session's model runs on the user's ChatGPT plan.
    pub fn set_plan(&mut self, on: bool) {
        self.plan = on;
    }

    /// Leave the look to the shell around the view (the app); a view on its own (tests)
    /// applies its theme's look itself.
    pub fn set_embedded(&mut self, on: bool) {
        self.embedded = on;
    }

    /// The settings of Settings › Appearance that change the transcript (`[app]` of
    /// `config.toml`): tool steps, wide transcript, wrap code.
    pub fn set_transcript_settings(&mut self, settings: Settings) {
        self.settings = settings;
    }

    /// The app's clock, in Unix milliseconds: the transcript's sub-agent times count on
    /// it, as the Agents tab's do.
    pub fn set_clock_ms(&mut self, ms: u64) {
        self.clock_ms = Some(ms);
        self.transcript.set_clock_ms(ms);
    }

    /// Now in Unix milliseconds: the app's clock, else the wall clock (a view on its own).
    fn now_ms(&self) -> u64 {
        self.clock_ms.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64)
        })
    }

    /// The transcript's settings in use.
    pub fn transcript_settings(&self) -> Settings {
        self.settings
    }

    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// Switch to a theme another view chose (it is applied on the next frame).
    pub fn use_theme(&mut self, theme: Theme) {
        if theme.name != self.theme.name {
            self.theme = theme;
            self.applied.clear();
        }
    }

    pub fn apply(&mut self, event: &Event) {
        self.state.apply(event);
    }

    /// The transcript, for tests and measurements.
    pub fn transcript(&self) -> &Transcript {
        &self.transcript
    }

    /// The transcript, to scroll it as the self-test's `history` case does.
    pub fn transcript_mut(&mut self) -> &mut Transcript {
        &mut self.transcript
    }

    /// The composer's draft.
    pub fn draft(&self) -> &str {
        &self.input
    }

    /// Replace the composer's draft, the caret at its end: the terminal view hands back
    /// what was typed in its prompt (ui-spec.md 6.2).
    pub fn set_draft(&mut self, ctx: &egui::Context, text: &str) {
        let id = composer::text_id(&self.state.session.id.0);
        self.input = text.to_string();
        composer::set_caret(ctx, id, self.input.chars().count());
    }

    /// Move the focus to the composer (back from the terminal view, ui-spec.md 7.2).
    pub fn focus_composer(&self, ctx: &egui::Context) {
        let id = composer::text_id(&self.state.session.id.0);
        ctx.memory_mut(|m| m.request_focus(id));
    }

    /// Scroll the transcript to cell `cell` on the next frame (a Plan row's step).
    pub fn reveal(&mut self, cell: usize) {
        self.transcript.reveal(cell);
    }

    /// Scroll the transcript to the block a handle names (`#6.3`, a link's `at`,
    /// `AppModel.reveal`). `false` when no cell has it.
    pub fn reveal_handle(&mut self, handle: &str) -> bool {
        match crate::ui::session::transcript::cell_of(&self.state, handle) {
            Some(cell) => {
                self.transcript.reveal(cell);
                true
            }
            None => false,
        }
    }

    /// Put a reference (`@src/lexer.rs:40-49`) at the composer's caret and move the focus
    /// there, leaving the sentence to the user (the inspector's "Comment to the agent").
    pub fn mention(&mut self, ctx: &egui::Context, reference: &str) {
        let id = composer::text_id(&self.state.session.id.0);
        composer::insert_at_caret(ctx, id, &mut self.input, reference);
        ctx.memory_mut(|m| m.request_focus(id));
    }

    /// "Quote in reply": the quote on lines of its own at the end of the draft, the caret
    /// after it.
    pub fn quote(&mut self, ctx: &egui::Context, quote: &str) {
        let id = composer::text_id(&self.state.session.id.0);
        if !self.input.is_empty() && !self.input.ends_with('\n') {
            self.input.push('\n');
        }
        self.input.push_str(quote);
        composer::set_caret(ctx, id, self.input.chars().count());
        ctx.memory_mut(|m| m.request_focus(id));
    }

    /// Put a rewound message back in the composer. `false` when a draft is there: it is
    /// kept, and the caller offers the message instead (ui-spec.md 6.10).
    pub fn restore_message(&mut self, ctx: &egui::Context, text: &str) -> bool {
        if !self.input.trim().is_empty() {
            return false;
        }
        let id = composer::text_id(&self.state.session.id.0);
        self.input = text.to_string();
        composer::set_caret(ctx, id, self.input.chars().count());
        ctx.memory_mut(|m| m.request_focus(id));
        true
    }

    /// The sub-agent the user asked to see in the Agents tab ("Show in Agents" on its row or
    /// report, the approval card's "From the sub-agent" line), by its `task` call. The
    /// session view asks the shell to show the tab at the same time
    /// (`UiAction::ShowInspector(InspectorTab::Agents)`); the tab selects the sub-agent's
    /// row (`agent/<call>`) when it takes this.
    pub fn take_agent_shown(&mut self) -> Option<String> {
        self.agent_shown.take()
    }

    /// Show a sub-agent in the Agents tab.
    fn show_agent(&mut self, ctx: &egui::Context, call: String) {
        self.agent_shown = Some(call);
        self.ask(ctx, UiAction::ShowInspector(InspectorTab::Agents));
    }

    // -----------------------------------------------------------------------------------
    // The sub-agent sheet (ui-spec.md 6.18)

    /// Open the sub-agent sheet on the sub-agent of `call` (its line in the chat, "Open
    /// transcript", `T` or a double-click in the Agents tab). The one modal: the preview
    /// sheet closes. Its watch is asked of the shell ([`SessionUi::take_agent_watch`]).
    pub fn open_agent(&mut self, ctx: &egui::Context, call: &str) {
        if self.state.agents.get(call).is_none() {
            return;
        }
        match self.agent_sheet.as_mut() {
            // Open already: the same sheet shows it, and keeps what opened it.
            Some(s) => s.go(call),
            None => {
                self.preview = None;
                self.agent_sheet = Some(AgentSheet::new(ctx, call));
            }
        }
        ctx.request_repaint();
    }

    /// The sub-agent sheet, while open.
    pub fn agent_sheet(&self) -> Option<&AgentSheet> {
        self.agent_sheet.as_ref()
    }

    /// The watch the open sheet waits for, once: the shell runs `subagent::watch` with its
    /// engine and answers with [`SessionUi::agent_opened`].
    pub fn take_agent_watch(&mut self) -> Option<WatchRequest> {
        self.agent_sheet.as_mut()?.take_watch()
    }

    /// The answer to the watch of `ticket`. `false` when no sheet waits for it (it closed,
    /// or moved to another sub-agent): the source is dropped, and with a live one's feed
    /// its subscription ends.
    pub fn agent_opened(&mut self, ticket: u64, source: AgentSource) -> bool {
        self.agent_sheet
            .as_mut()
            .is_some_and(|s| s.opened(ticket, source))
    }

    /// Close the sub-agent sheet, if open: its subscription ends and the focus returns to
    /// what opened it. The shell closes it when the session is left or the palette opens.
    pub fn close_agent_sheet(&mut self, ctx: &egui::Context) {
        let Some(sheet) = self.agent_sheet.take() else {
            return;
        };
        ctx.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
        self.focus_back = sheet.opener().map(|id| (id, ctx.cumulative_pass_nr()));
        ctx.request_repaint();
    }

    /// Give the focus back to what opened the closed sheet, once no modal holds it (7.2).
    fn return_focus(&mut self, ctx: &egui::Context) {
        let Some((id, closed)) = self.focus_back else {
            return;
        };
        if self.agent_sheet.is_some() || ctx.cumulative_pass_nr() > closed + 4 {
            self.focus_back = None;
        } else if ctx.memory(|m| m.top_modal_layer()).is_none() {
            ctx.memory_mut(|m| m.request_focus(id));
            self.focus_back = None;
        } else {
            ctx.request_repaint();
        }
    }

    /// The transcript cell of a sub-agent's `task` call.
    fn agent_cell(&self, call: &str) -> Option<usize> {
        self.state
            .agents
            .get(call)
            .and_then(|e| e.cell)
            .or_else(|| {
                self.state
                    .cells
                    .iter()
                    .rposition(|c| c.call.as_deref() == Some(call))
            })
    }

    /// Draw the sheet and carry out what was done in it.
    fn agent_sheet_frame(&mut self, ctx: &egui::Context) {
        let props = SheetProps {
            settings: self.settings,
            now_ms: self.now_ms(),
            low_memory: self.low_memory,
        };
        let Some(sheet) = self.agent_sheet.as_mut() else {
            return;
        };
        let acts = sheet.show(ctx, &self.state, &props);
        for a in acts {
            self.sheet_action(ctx, a);
        }
    }

    fn sheet_action(&mut self, ctx: &egui::Context, a: SheetAction) {
        match a {
            SheetAction::Close => self.close_agent_sheet(ctx),
            SheetAction::Stop(call) => {
                self.sink.send(Op::StopAgent { call });
                crate::ui::a11y::announce(ctx, "Stopped", crate::ui::a11y::Urgency::AtOnce);
            }
            SheetAction::ShowInChat(call) => {
                self.close_agent_sheet(ctx);
                if let Some(cell) = self.agent_cell(&call) {
                    self.transcript.reveal(cell);
                }
            }
            SheetAction::ReviewInChat { request, call } => {
                self.close_agent_sheet(ctx);
                self.state.show_pending(request);
                if let Some(cell) = self.agent_cell(&call) {
                    self.transcript.reveal(cell);
                }
            }
            SheetAction::OpenLog(path) => self.act(ctx, Action::OpenLog(path)),
            SheetAction::RevealLog(path) => {
                if let Some(dir) = Path::new(&home_path(&path)).parent() {
                    self.open_full(dir);
                }
            }
            SheetAction::Copy(text) => ctx.copy_text(text),
            SheetAction::Go(call) => {
                if let Some(s) = self.agent_sheet.as_mut() {
                    s.go(&call);
                }
            }
            // The sub-agent's own files: opened as files, never the parent's diff.
            SheetAction::Transcript(Action::OpenFile(path)) => {
                let cwd = self
                    .agent_sheet
                    .as_ref()
                    .and_then(|s| s.guest())
                    .map_or_else(|| self.state.session.cwd.clone(), |g| g.session.cwd.clone());
                self.open_local(&cwd, &path);
            }
            SheetAction::Transcript(a) if agent_sheet::carried_out(&a) => self.act(ctx, a),
            SheetAction::Transcript(_) => {}
        }
        ctx.request_repaint();
    }

    /// Send text as if typed in the composer and submitted.
    /// What the shell keeps of the session's state ([`SessionFacts`]): its own, and
    /// whether the user said something here, even before the engine answers.
    pub fn facts(&self) -> low_view::app::SessionFacts {
        let mut f = low_view::app::SessionFacts::of(&self.state);
        f.talked |= self.said.load(std::sync::atomic::Ordering::Relaxed);
        f
    }

    pub fn send_user_text(&mut self, text: &str) {
        self.transcript.jump();
        self.sink.send(Op::user(text.to_string()));
    }

    /// Draw one frame.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if !self.embedded && self.applied != self.theme.name {
            // A window that shows only this session takes the look of its theme; in the
            // app the shell applies the look.
            theme::apply(&ctx, Look::new(&self.theme));
            self.applied = self.theme.name.clone();
        }
        // A sub-agent the Agents tab asked to open ("Open transcript", T, a double-click).
        if let Some(call) = agent_sheet::take_asked(&ctx, &self.state.session.id) {
            self.open_agent(&ctx, &call);
        }
        self.return_focus(&ctx);
        self.session_keys(&ctx);
        self.pastes(&ctx);
        self.drops(ui);
        self.files_frame(&ctx);
        self.fill_cards();
        self.update_context_files();
        let look = theme::look(ui);
        let bg = look.colors().background;
        // The dock is laid out first, to know what is left above it; the transcript's
        // node comes first all the same, so assistive technology reads the conversation
        // before the composer (reading order, 7.2).
        let mut chat = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("chat")
                .max_rect(ui.available_rect_before_wrap()),
        );
        egui::Panel::bottom("dock")
            .frame(egui::Frame::NONE.fill(bg))
            .show_separator_line(false)
            .show(ui, |ui| self.composer_area(ui));
        let rest = ui.available_rect_before_wrap();
        ui.allocate_rect(rest, egui::Sense::hover());
        let mut area = chat.new_child(egui::UiBuilder::new().max_rect(rest));
        area.painter().rect_filled(rest, 0.0, bg);
        self.transcript_area(&mut area);
        self.overlays(&ctx);
    }

    /// What is pasted while the session is on screen (plan-attachments 7.6): a picture
    /// without text is a "Pasted image" file; file references are a drop; long text is a
    /// "Pasted text" file; the rest is the text field's.
    fn pastes(&mut self, ctx: &egui::Context) {
        enum Took {
            Image(Arc<egui::ColorImage>),
            Files(Vec<PathBuf>),
            Long(String),
        }
        let id = composer::text_id(&self.state.session.id.0);
        let into_composer = ctx.memory(|m| m.has_focus(id) || m.focused().is_none());
        let took: Vec<Took> = ctx.input_mut(|i| {
            let mut out = Vec::new();
            i.events.retain(|e| match e {
                egui::Event::PasteImage(img) => {
                    out.push(Took::Image(img.clone()));
                    false
                }
                egui::Event::Paste(text) if into_composer => match files::pasted_text(text) {
                    files::PastedText::Insert => true,
                    files::PastedText::Files(paths) => {
                        out.push(Took::Files(paths));
                        false
                    }
                    files::PastedText::File => {
                        out.push(Took::Long(text.clone()));
                        false
                    }
                },
                _ => true,
            });
            out
        });
        for t in took {
            match t {
                Took::Image(img) => self.paste_image(ctx, img),
                Took::Files(paths) => self.dropped(ctx, paths),
                Took::Long(text) => self.paste_text_file(ctx, text),
            }
        }
    }

    /// Files dragged over the chat area and dropped on it (plan-attachments 7.5): the
    /// composer is the visible target, outlined with the drop's words while they are over
    /// it; a drop attaches files and mentions a folder or a text file inside the project,
    /// ten at most.
    fn drops(&mut self, ui: &egui::Ui) {
        let ctx = ui.ctx().clone();
        let area = ui.max_rect();
        let (hovered, dropped) = ctx.input_mut(|i| {
            let here = i.pointer.latest_pos().is_none_or(|p| area.contains(p));
            if !here {
                return (Vec::new(), Vec::new());
            }
            let dropped: Vec<PathBuf> = std::mem::take(&mut i.raw.dropped_files)
                .into_iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect();
            let hovered: Vec<Option<PathBuf>> =
                i.raw.hovered_files.iter().map(|f| f.path.clone()).collect();
            (hovered, dropped)
        });
        let hovered = match (&self.held_drag, hovered.is_empty()) {
            (Some(held), true) => held.clone(),
            _ => hovered,
        };
        self.dragged = hovered.len();
        let cwd = std::path::Path::new(&self.state.session.cwd);
        self.drop_words = (!hovered.is_empty())
            .then(|| low_view::attach::drop_words(files::drop_preview(&hovered, cwd)));
        if !dropped.is_empty() {
            self.dropped(&ctx, dropped);
        }
    }

    /// Hold a drag of `paths` over the chat area, or let it go (`None`): the self-test's
    /// drag, as a window cannot be dragged onto from inside the app.
    pub fn hold_drag(&mut self, paths: Option<Vec<Option<PathBuf>>>) {
        self.held_drag = paths;
    }

    /// Dropped (or pasted) paths, by the table of 7.5.
    fn dropped(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        let cwd = std::path::PathBuf::from(&self.state.session.cwd);
        let routed = files::route_drop(&paths, &cwd, self.tray.room_left());
        if !routed.attach.is_empty() {
            self.attach_paths(ctx, &routed.attach);
        }
        if routed.left_out > 0 {
            self.requests
                .push(SessionRequest::Toast(low_view::attach::too_many(
                    routed.left_out as u32,
                )));
        }
        if !routed.mention.is_empty() {
            let mut shown = mention_paths(&routed.mention, &cwd);
            for (s, p) in shown.iter_mut().zip(&routed.mention) {
                if p.is_dir() && !s.ends_with('/') {
                    s.push('/');
                }
            }
            let id = composer::text_id(&self.state.session.id.0);
            let left = composer::insert_mentions(ctx, id, &mut self.input, &shown);
            ctx.memory_mut(|m| m.request_focus(id));
            if left > 0 {
                self.requests.push(SessionRequest::Toast(left_out(left)));
            }
        }
        ctx.request_repaint();
    }

    fn submit(&mut self, ctx: &egui::Context, text: String) {
        if text.trim().is_empty() {
            // A message of files alone.
            if !self.tray.is_empty() {
                self.send_message(text);
            }
            return;
        }
        if let Some(Pending::Ask(q)) = self.state.pending.front().cloned() {
            self.sink.send(Op::AskAnswer {
                request: q.id,
                answer: text.trim().to_string(),
            });
            self.state.pending.pop_front();
            return;
        }
        // A user command sends its text; a built-in of the same name wins.
        if !slash::is_builtin(&text)
            && let Some(expanded) = commands::expand(&self.commands, &text)
        {
            self.transcript.jump();
            self.sink.send(Op::user(expanded));
            return;
        }
        match slash::parse(&text) {
            // Allow everything asks first: its dialog, once per project (plan-frontier
            // 3.1.3). The confirmed switch comes back as the session's own `/mode allow-all`.
            Some(UiCommand::Op(Op::SetMode {
                mode: PermissionMode::AllowAll,
            })) => self.ask(ctx, allow_everything(&self.state)),
            Some(UiCommand::Op(op)) => self.sink.send(op),
            // The list of shortcuts and commands: Settings › Keyboard shortcuts.
            Some(UiCommand::Help) => self.ask(
                ctx,
                UiAction::OpenSettings(low_view::app::SettingsSection::Keybindings),
            ),
            Some(UiCommand::Quit) => self.ask(ctx, UiAction::Invoke(KeyAction::Quit)),
            // `/usage`: the Usage screen, on that range or this session's drill-down.
            Some(UiCommand::Usage(range)) => {
                self.ask(ctx, usage_action(&range, &self.state.session.id))
            }
            Some(UiCommand::ToggleThinking) => self.toggle_thinking(),
            // `/tui`, `/app`: the session's other view, the terminal one (ui-spec.md 6.2).
            Some(UiCommand::SwitchUi) => self.ask(
                ctx,
                UiAction::SetView {
                    id: self.state.session.id.clone(),
                    view: low_view::app::ViewMode::Terminal,
                },
            ),
            // The rewind dialog asks first, as "Rewind to here" does (ui-spec.md 6.10).
            Some(UiCommand::Rewind(n)) => match self.state.user_turn_back(n) {
                Some((to, text)) => {
                    self.requests.push(SessionRequest::Rewind { to, text });
                    ctx.request_repaint();
                }
                None => self.state.note(Level::Info, "nothing to rewind"),
            },
            Some(UiCommand::Theme(None)) => {
                self.state
                    .note(Level::Info, format!("themes: {}", self.themes.join(", ")));
            }
            Some(UiCommand::Theme(Some(name))) => self.set_theme(&name),
            Some(UiCommand::Note(n)) => self.state.note(Level::Info, n),
            // `/skills`: Settings where the app keeps its skills (General).
            Some(UiCommand::Skills) => {
                for a in settings_actions("skills", &self.state.session.id) {
                    self.ask(ctx, a);
                }
            }
            Some(UiCommand::Fork) => self.requests.push(SessionRequest::Fork { item: None }),
            // `/settings [words]` (and `/config`), `/models [view]`: the app's own pages.
            Some(UiCommand::Settings(words)) => {
                for a in settings_actions(&words, &self.state.session.id) {
                    self.ask(ctx, a);
                }
            }
            Some(UiCommand::Models(view)) => {
                self.ask(ctx, UiAction::OpenModels(models_view(&view)))
            }
            Some(UiCommand::Agents) => self.ask(ctx, UiAction::ShowAgents),
            // `/attach`: the paths given, or the picker; `/detach n` and `/detach all`;
            // `/files`: the Context tab's list.
            Some(UiCommand::Attach(args)) => {
                let paths = attach_args(&args, std::path::Path::new(&self.state.session.cwd));
                if paths.is_empty() {
                    self.pick_files(ctx);
                } else {
                    self.attach_paths(ctx, &paths);
                }
            }
            Some(UiCommand::Detach(n)) => match n {
                None => self.tray.clear(),
                Some(n) => {
                    if let Some(f) = self.tray.files.get(n as usize - 1) {
                        let token = f.token;
                        self.tray.remove(token);
                    }
                }
            },
            Some(UiCommand::Files) => {
                self.ask(ctx, UiAction::ShowInspector(InspectorTab::Context));
            }
            None => {
                if self.state.busy {
                    self.state.note(
                        Level::Info,
                        "queued: it will be sent when the current turn finishes",
                    );
                }
                self.send_message(text);
            }
        }
    }

    /// Send a message with the tray's files; a file still read or waiting for a choice
    /// keeps the message in the composer.
    fn send_message(&mut self, text: String) {
        if let Some(h) = self.tray.hold() {
            self.input = text;
            self.refuse(h.words);
            return;
        }
        let files = self.tray.sends();
        self.tray.clear();
        // Sending a message follows the transcript again (ui-spec.md 7.6).
        self.transcript.jump();
        self.sink.send(Op::UserMessage {
            text,
            images: Vec::new(),
            files,
        });
    }

    /// Ask the shell for an action of the app's.
    fn ask(&mut self, ctx: &egui::Context, a: UiAction) {
        self.requests.push(SessionRequest::Ui(a));
        ctx.request_repaint();
    }

    fn toggle_thinking(&mut self) {
        self.state.toggle_thinking();
        self.prefs.show_thinking = self.state.show_thinking;
        self.prefs.save(&self.prefs_file);
    }

    fn set_theme(&mut self, name: &str) {
        match low_view::theme::load(&self.themes_dir, name) {
            Ok(t) => {
                self.prefs.theme = Some(t.name.clone());
                self.prefs.save(&self.prefs_file);
                self.theme = t;
            }
            Err(e) => self.state.note(Level::Warn, e),
        }
    }

    // -----------------------------------------------------------------------------------
    // The transcript

    /// The transcript, with the card that waits for the user as its last block, and what
    /// the user did in it.
    fn transcript_area(&mut self, ui: &mut egui::Ui) {
        if self.state.cells.is_empty() {
            let since = self.state.phase_since.elapsed().as_secs_f64();
            let loading = self
                .state
                .loading
                .as_ref()
                .map(|l| crate::ui::session::new_session::Load::of(l, since));
            let folder = Some(low_core::config::Paths::pretty(std::path::Path::new(
                &self.state.session.cwd,
            )))
            .filter(|f| !f.is_empty());
            self.transcript
                .set_new_session(crate::ui::session::new_session::Extras {
                    loading,
                    folder,
                    scratch: self.scratch,
                });
        }
        let Self {
            transcript,
            state,
            settings,
            input,
            sink,
            log_open,
            ..
        } = self;
        let mut cards = Vec::new();
        let mut problem = None;
        let height = ui.available_height();
        let mut card = |ui: &mut egui::Ui| {
            let id = composer::text_id(&state.session.id.0);
            let mut props = CardProps::new(state, id, !input.trim().is_empty());
            props.transcript_height = height;
            approval::approval_block(ui, &props, &**sink, &mut cards);
            // What keeps the session from going on, as an error block (ui-spec.md 6.11).
            if let Some(b) = state.problem.as_ref().and_then(problems::block) {
                problem = problems::draw_block(ui, &b, log_open);
            }
        };
        let actions = transcript.show(ui, state, *settings, Some(&mut card));
        for a in cards {
            match a {
                CardAction::Answered(id) => self.answered(id),
                CardAction::Step { forward } => self.state.step_pending(forward),
                CardAction::ShowAgent(call) => self.show_agent(ui.ctx(), call),
                CardAction::OpenFile(path) => self.act(ui.ctx(), Action::OpenFile(path)),
            }
        }
        if let Some(a) = problem {
            self.requests.push(SessionRequest::Problem(a));
            ui.ctx().request_repaint();
        }
        for a in actions {
            self.act(ui.ctx(), a);
        }
    }

    /// A question was answered: no event takes it out of `pending`.
    fn answered(&mut self, id: low_types::RequestId) {
        // The card may show a request other than the oldest ("Next request").
        self.state
            .pending
            .retain(|p| !matches!(p, Pending::Ask(q) if q.id == id));
    }

    fn act(&mut self, ctx: &egui::Context, a: Action) {
        match a {
            Action::Compose(text) => {
                let id = composer::text_id(&self.state.session.id.0);
                self.input = text;
                composer::set_caret(ctx, id, self.input.chars().count());
                ctx.memory_mut(|m| m.request_focus(id));
            }
            Action::ChooseFolder => self.ask(ctx, UiAction::OpenFolder),
            Action::Mention(path) => self.mention(ctx, &format!("@{path} ")),
            Action::Op(op) => self.sink.send(op),
            Action::Rewind(item) => {
                if let Some(c) = self.state.cells.iter().find(|c| c.item == Some(item)) {
                    let text = c.text.clone();
                    self.requests
                        .push(SessionRequest::Rewind { to: item, text });
                }
            }
            Action::ToggleThinking => self.toggle_thinking(),
            Action::OpenFile(path) => {
                // A binary file's diff has no lines (a video, an image the session made):
                // it opens as a file.
                if self
                    .state
                    .changes
                    .iter()
                    .any(|c| c.path == path && !c.binary)
                {
                    // The inspector shows the diff the engine sends (Changes, 6.9).
                    self.sink.send(Op::FileDiff { path });
                } else {
                    // With the system's default application for it, never the browser.
                    let cwd = self.state.session.cwd.clone();
                    self.open_local(&cwd, &path);
                }
            }
            Action::Quote(text) => self.quote(ctx, &text),
            Action::Fork(item) => self.requests.push(SessionRequest::Fork { item }),
            Action::CopyLink(h) => ctx.copy_text(session_link(&self.state.session.id, &h)),
            Action::File { cell, outcome } => self.file_action(ctx, cell, outcome),
            Action::FileRef { cell, file, page } => {
                let items = self.cell_items(cell);
                if let Some(at) = items.iter().position(|(k, _)| *k == file) {
                    let items = items.into_iter().map(|(_, it)| it).collect();
                    self.preview(ctx, items, at, page.unwrap_or(1));
                }
            }
            Action::ShowAgent(call) => self.show_agent(ctx, call),
            Action::OpenAgent(call) => self.open_agent(ctx, &call),
            Action::OpenLog(path) => self.open_full(Path::new(&home_path(&path))),
            Action::RevealFile(path) => {
                let cwd = Path::new(&self.state.session.cwd);
                let full = low_core::open::resolve(cwd, self.opener.home.as_deref(), &path);
                let folder = full.parent().unwrap_or(cwd).to_path_buf();
                self.open_full(&folder);
            }
        }
        ctx.request_repaint();
    }

    // -----------------------------------------------------------------------------------
    // The dock

    /// The dock: queued messages, the plan strip, the composer and the status line
    /// (ui-spec.md 6.1.4, 5.17, 5.18), from `ui::session::composer`.
    fn composer_area(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let files = if self.want_files {
            self.files.get(&ctx)
        } else {
            None
        };
        let mut out = Vec::new();
        let choices = self.choices();
        let mut props = ComposerProps::new(&self.state);
        props.models = &choices;
        // The session says whether it offers auto mode; the app's start flag is the fallback.
        props.auto_allowed = self.state.auto_allowed.unwrap_or(self.auto_allowed);
        props.chat_height = ctx.content_rect().height();
        props.dragged_files = self.dragged;
        props.files = files.as_deref().map(Vec::as_slice);
        props.commands = &self.command_items;
        // The project's folder is gone: nothing can be sent (6.11).
        let missing = self
            .state
            .problem
            .as_ref()
            .and_then(problems::disables_composer);
        props.disabled = missing.as_deref();
        props.plan = self.plan;
        props.sandbox_now = self.sandbox_now.as_ref();
        props.activity = self.queue.as_ref().map(|q| q.activity(&self.state.meter));
        props.note = self.cache_note.as_deref();
        let hold = self.tray.hold();
        let line = (!self.tray.is_empty()).then(|| self.tray.total_line(&files::room(&self.state)));
        props.tray = Some(&self.tray);
        props.hold = hold.as_ref();
        props.files_line = line.as_deref();
        props.pending = self.tray.pending_tokens();
        props.drop_words = self.drop_words.as_deref();
        props.refusal = self.refusal.as_ref().map(|(r, _, _)| r.as_str());
        props.low_memory = self.low_memory;
        composer::dock(ui, &mut self.input, &props, &*self.sink, &mut out);
        for a in out {
            match a {
                DockAction::Submit(text) => self.submit(&ctx, text),
                DockAction::Answered(id) => self.answered(id),
                DockAction::OpenPlan => self.ask(&ctx, UiAction::ShowInspector(InspectorTab::Plan)),
                DockAction::OpenContext => {
                    self.ask(&ctx, UiAction::ShowInspector(InspectorTab::Context))
                }
                DockAction::WantFiles => self.want_files = true,
                DockAction::AllowEverything => self.ask(&ctx, allow_everything(&self.state)),
                DockAction::AttachFiles => self.pick_files(&ctx),
                DockAction::Tray(a) => self.tray_action(&ctx, a),
                DockAction::Model(ModelAction::Use { model }) => self.use_model(&model),
                DockAction::Model(ModelAction::Manage) => {
                    self.requests.push(SessionRequest::ManageModels);
                    ctx.request_repaint();
                }
            }
        }
    }

    /// The picker's models, each local one other than the current with the price of a
    /// switch once the session has had a turn: its model reads the conversation again.
    fn choices(&mut self) -> Vec<ModelChoice<'static>> {
        self.update_picker_lines();
        let has_turns = ComposerProps::new(&self.state).has_turns();
        let used = self.state.meter.used;
        self.models
            .iter()
            .map(|m| {
                let mut m = m.clone();
                if has_turns && m.place == Place::ThisComputer && m.id != self.state.model {
                    m.price = low_view::format::switch_price(used, m.read_tps).map(Into::into);
                }
                // With files in the chat, the line says what choosing it does with them.
                if let Some(line) = self.picker_lines.1.get(m.id.as_ref()) {
                    m.price = Some(line.clone().into());
                }
                m
            })
            .collect()
    }

    /// The chat's files as blocks: the conversation's that are still in the store, then
    /// the tray's staged ones.
    fn chat_files(&self, host: &dyn AttachHost) -> Vec<low_types::FileBlock> {
        let mut out = Vec::new();
        for c in self.state.cells.iter().filter(|c| !c.files.is_empty()) {
            for card in c.files.iter().filter(|f| f.state.is_none()) {
                if let Some(s) = host.staged(&card.blob) {
                    out.push(low_types::FileBlock {
                        blob: s.blob,
                        name: card.name.clone(),
                        media_type: s.media_type,
                        kind: s.kind,
                        bytes: s.bytes,
                        facts: s.facts,
                        n: card.n,
                        form: low_types::FileForm::Auto,
                        part: None,
                        edge: None,
                    });
                }
            }
        }
        for (i, f) in self.tray.files.iter().enumerate() {
            out.extend(f.block(i as u32 + 1));
        }
        out
    }

    /// Make the picker's lines again when the models, the chat's files or the model
    /// changed.
    fn update_picker_lines(&mut self) {
        use std::hash::{Hash, Hasher};
        let Some(host) = self.attach.clone() else {
            return;
        };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.state.model.hash(&mut h);
        for m in &self.models {
            m.id.hash(&mut h);
        }
        for c in self.state.cells.iter().filter(|c| !c.files.is_empty()) {
            for f in &c.files {
                f.blob.0.hash(&mut h);
            }
        }
        for f in &self.tray.files {
            f.staged.as_ref().map(|s| s.blob.0.clone()).hash(&mut h);
            format!("{:?}{:?}", f.form, f.part).hash(&mut h);
        }
        let key = h.finish();
        if self.picker_lines.0 == key {
            return;
        }
        let files = self.chat_files(&*host);
        let mut lines = std::collections::HashMap::new();
        if !files.is_empty() {
            let room = files::room(&self.state);
            let now_limits = files::limits(&self.state);
            let now: Vec<Option<low_types::FilePlan>> = files
                .iter()
                .map(|f| Some(host.plan(f, &now_limits, &room)))
                .collect();
            for m in &self.models {
                let inputs = host.model_inputs(&m.id);
                let mut r = room.clone();
                r.model = crate::ui::session::pickers::model_name(&m.id).to_string();
                if let Some((_, Some(window))) = &inputs {
                    r.free_tokens = window.saturating_sub(self.state.meter.used);
                }
                let limits = inputs.as_ref().map(|(l, _)| (l, &r));
                if let Some(line) =
                    files::picker_line(&m.id, &self.state.model, &files, limits, &now, &*host)
                {
                    lines.insert(m.id.to_string(), line);
                }
            }
        }
        self.picker_lines = (key, lines);
    }

    /// Switch the session to another model, in place (`Op::SetModel`, ui-spec.md 11.4
    /// D12). The engine answers with `ModelChanged` and a notice of what it costs.
    fn use_model(&mut self, model: &str) {
        if model == self.state.model {
            return;
        }
        match model.parse::<low_types::ModelRef>() {
            Ok(model) => self.sink.send(Op::SetModel { model }),
            Err(e) => self.state.note(Level::Warn, e),
        }
    }
}

/// The link to a block of a session (F5-11): `low://session/<id>#6.3`, which opens the
/// session and scrolls to the block.
pub fn session_link(id: &low_types::SessionId, handle: &low_types::Handle) -> String {
    format!("low://session/{}{handle}", id.0)
}

/// Dropped paths as mentions name them: relative to `cwd` when inside it, else absolute,
/// with `/` separators.
pub fn mention_paths(paths: &[PathBuf], cwd: &std::path::Path) -> Vec<String> {
    paths
        .iter()
        .map(|p| {
            let shown = match p.strip_prefix(cwd) {
                Ok(rel) if !rel.as_os_str().is_empty() => rel,
                _ => p.as_path(),
            };
            shown.display().to_string().replace('\\', "/")
        })
        .collect()
}

/// The paths `/attach` names: words split at spaces (quotes and `\\ ` keep them), `~`
/// expanded, relative to `cwd`; flags are left out.
pub fn attach_args(args: &str, cwd: &std::path::Path) -> Vec<PathBuf> {
    let mut words = Vec::new();
    let (mut cur, mut quote, mut escaped, mut any) = (String::new(), None::<char>, false, false);
    for ch in args.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        match (ch, quote) {
            ('\\', _) => escaped = true,
            ('"' | '\'', None) => {
                quote = Some(ch);
                any = true;
            }
            (c, Some(q)) if c == q => quote = None,
            (c, None) if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    words.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            (c, _) => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        words.push(cur);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    words
        .into_iter()
        .filter(|w| !w.starts_with("--") && !w.is_empty())
        .map(|w| match (w.strip_prefix("~/"), &home) {
            (Some(rest), Some(h)) => h.join(rest),
            _ => {
                let p = PathBuf::from(&w);
                if p.is_absolute() { p } else { cwd.join(p) }
            }
        })
        .collect()
}

/// How a paste is staged: under its own name, as LOW's temporary copy.
fn paste_opts(name: &str) -> low_core::attach::StageOpts {
    low_core::attach::StageOpts {
        name: Some(name.to_string()),
        temp: true,
        source: Some("paste".into()),
    }
}

/// "3 files were left out" (more than ten were dropped at once).
pub fn left_out(n: usize) -> String {
    if n == 1 {
        "1 file was left out".to_string()
    } else {
        format!("{n} files were left out")
    }
}

/// A path with a leading `~/` made the home folder's.
fn home_path(path: &str) -> String {
    match (path.strip_prefix("~/"), std::env::var("HOME")) {
        (Some(rest), Ok(home)) => format!("{home}/{rest}"),
        _ => path.to_string(),
    }
}

/// The transcript's settings from `[app]`, for the shell to hand on.
pub fn transcript_settings(app: &low_core::config::AppConfig) -> Settings {
    transcript::Settings::of(app)
}

/// What `/settings [words]` (and `/config`) opens in the app (plan-tui-settings 2.2): no
/// words, Settings; a section's name or the start of one (`prov`, `mcp`, `keys`), that
/// section; the Skills page, General (where the app keeps its skills); the model manager
/// or Usage, those screens; a row's id, the row's section; anything else, Settings
/// searching for the words. The terminal view's links come here too.
pub fn settings_actions(words: &str, session: &low_types::SessionId) -> Vec<UiAction> {
    use low_view::app::SettingsSection;
    use low_view::app::settings::SettingsAction;
    use low_view::app::settings::Target;
    use low_view::app::terminal::{self, Page};
    let w = words.trim();
    let open = |s| UiAction::OpenSettings(s);
    let search = |s, q: &str| {
        vec![
            open(s),
            UiAction::Settings(SettingsAction::Search(q.into())),
        ]
    };
    let page = if w.is_empty() {
        Some(Page::Section(SettingsSection::General))
    } else if let Some(p) = Page::find(w) {
        Some(p)
    } else if let Some(Page::Section(section)) = terminal::page_of(w) {
        // A row's id: its section, the row highlighted.
        let target = Target {
            section,
            row: Some(w.to_string()),
        };
        return vec![UiAction::Settings(SettingsAction::Open(Some(target)))];
    } else {
        terminal::page_of(w)
    };
    match page {
        Some(Page::Section(s)) => vec![open(s)],
        Some(Page::Skills) => vec![open(SettingsSection::General)],
        Some(Page::Models(view)) => vec![UiAction::OpenModels(view)],
        Some(Page::Usage) => vec![usage_action("", session)],
        // Hooks and the terminal's Desktop app page: the app's rows that mention them.
        Some(p @ (Page::Hooks | Page::DesktopApp)) => search(SettingsSection::General, p.title()),
        None => search(SettingsSection::General, w),
    }
}

/// `/models [discover|activity]`: the model manager on that view (the library otherwise).
pub fn models_view(word: &str) -> low_view::app::ModelsView {
    use low_view::app::ModelsView as V;
    match word.trim() {
        "discover" => V::Discover,
        "activity" => V::Activity,
        _ => V::Library,
    }
}

/// `/usage [range|session]`: the Usage screen on that range, or this session's requests.
pub fn usage_action(range: &str, session: &low_types::SessionId) -> UiAction {
    let range = range.trim();
    let session = (range == "session").then(|| session.clone());
    UiAction::Usage(low_view::app::usage::UsageAction::Open {
        range: low_types::UsageRange::parse(range),
        session,
    })
}

/// The mode picker's Allow everything for this session: its confirmation first.
fn allow_everything(state: &AppState) -> UiAction {
    UiAction::Permissions(low_view::app::permissions::PermissionsAction::Choose {
        session: state.session.id.clone(),
    })
}
