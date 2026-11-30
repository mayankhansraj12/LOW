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
use crate::ui::session::approval::{self, CardAction, CardProps};
use crate::ui::session::completion::{CommandItem, ProjectFiles};
use crate::ui::session::composer::{self, ComposerProps, DockAction};
use crate::ui::session::images;
use crate::ui::session::pickers::{ModelAction, ModelChoice, Place};
use crate::ui::session::transcript::{self, Action, Settings, Transcript};
use crate::ui::theme::{self, Look};
use low_core::commands::{self, UserCommand};
use low_core::engine::EngineHandle;
use low_types::{Event, Level, Op, Pending, PermissionMode, Snapshot};
use low_view::app::{InspectorTab, UiAction};
use low_view::keymap::{Action as KeyAction, Keymap, Platform};
use low_view::slash::{self, UiCommand};
use low_view::{AppState, CellKind, Theme, UiPrefs};
use std::path::PathBuf;

/// Where a session's operations go.
pub trait OpSink: Send {
    fn send(&self, op: Op);
}

impl OpSink for EngineHandle {
    fn send(&self, op: Op) {
        EngineHandle::send(self, op);
    }
}

pub struct GuiOptions {
    pub theme: Theme,
    pub themes_dir: PathBuf,
    pub prefs: UiPrefs,
    pub prefs_file: PathBuf,
    pub auto_allowed: bool,
}

pub struct SessionUi {
    pub state: AppState,
    sink: Box<dyn OpSink>,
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
    /// Commands run inside the OS sandbox, as the host last said (`None`: not said); the
    /// idle status line in Allow everything says it.
    sandbox: Option<bool>,
    /// The models the model picker offers (`models.list`), from the shell.
    models: Vec<ModelChoice<'static>>,
    /// Its place at its local model, when it waits in line or the model is lent.
    queue: Option<low_view::app::QueueNote>,
    /// The local model's cache holds another session: what reading this one costs.
    cache_note: Option<String>,
    /// What the shell is asked to do, since it last took them.
    requests: Vec<SessionRequest>,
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
    /// The images attached to the message being written (ui-spec.md 5.17).
    images: Vec<images::Attached>,
    /// Why an image was refused, and the draft it was refused at: said on the status line
    /// until the draft changes or another image comes.
    refusal: Option<(String, String)>,
    /// Where picked and pasted images arrive from their threads.
    inbox: images::Inbox,
    /// Where pasted images are written (`<cache>/paste/`).
    paste_dir: PathBuf,
    /// The profiles a new session may start in (`profiles.list`) and the default's id; the
    /// built-in ones until the shell says.
    profiles: Vec<low_types::ProfileInfo>,
    default_profile: String,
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
    pub fn new(snapshot: &Snapshot, sink: Box<dyn OpSink>, opts: GuiOptions) -> Self {
        Self {
            state: AppState::new(snapshot, opts.prefs.show_thinking),
            sink,
            input: String::new(),
            themes: low_view::theme::available(&opts.themes_dir),
            applied: String::new(),
            theme: opts.theme,
            themes_dir: opts.themes_dir,
            prefs: opts.prefs,
            prefs_file: opts.prefs_file,
            auto_allowed: opts.auto_allowed,
            files: ProjectFiles::new(&snapshot.session.cwd),
            want_files: false,
            embedded: false,
            transcript: Transcript::new(),
            settings: Settings::default(),
            plan: false,
            sandbox: None,
            models: Vec::new(),
            queue: None,
            cache_note: None,
            requests: Vec::new(),
            commands: Vec::new(),
            command_items: Vec::new(),
            log_open: false,
            keymap: Keymap::new(Platform::current()),
            dragged: 0,
            images: Vec::new(),
            refusal: None,
            inbox: images::Inbox::default(),
            paste_dir: images::paste_dir(),
            profiles: low_core::profiles::builtin()
                .into_iter()
                .map(|p| p.info)
                .collect(),
            default_profile: low_core::profiles::DEFAULT.to_string(),
        }
    }

    /// The profiles a new session may start in, and the default's id (`AppModel.profiles`,
    /// `default_profile`): the new-session state's choice.
    pub fn set_profiles(&mut self, profiles: &[low_types::ProfileInfo], default: &str) {
        // Called every frame: only a change is copied.
        if !profiles.is_empty() && self.profiles != profiles {
            self.profiles = profiles.to_vec();
        }
        if !default.is_empty() && self.default_profile != default {
            self.default_profile = default.to_string();
        }
    }

    /// Where pasted images are written (tests keep them in a temporary folder).
    pub fn set_paste_dir(&mut self, dir: PathBuf) {
        self.paste_dir = dir;
    }

    /// The images attached to the message being written.
    pub fn images(&self) -> &[images::Attached] {
        &self.images
    }

    /// What the status line says of the last image refused, while it says it.
    pub fn refusal(&self) -> Option<&str> {
        self.refusal.as_ref().map(|(r, _)| r.as_str())
    }

    /// The model reads images (`AppState.vision`).
    fn vision(&self) -> bool {
        self.state.vision == Some(true)
    }

    /// Attach images that arrived (picked, pasted, dropped), or say why one was refused.
    fn take_images(&mut self, ctx: &egui::Context, came: Vec<Result<images::Attached, String>>) {
        for r in came {
            match r {
                Ok(_) if !self.vision() => self.refuse(images::NO_VISION.to_string()),
                Ok(a) => {
                    if !self.images.iter().any(|b| b.path == a.path) {
                        self.images.push(a);
                    }
                    self.refusal = None;
                }
                Err(e) => self.refuse(e),
            }
        }
        ctx.request_repaint();
    }

    fn refuse(&mut self, why: String) {
        self.refusal = Some((why, self.input.clone()));
    }

    /// Attach image files as a drop or the file picker gives them (checked here: a PNG or
    /// JPEG of at most 5 MB).
    pub fn attach_images(&mut self, ctx: &egui::Context, paths: &[PathBuf]) {
        let came = paths.iter().map(|p| images::check(p)).collect();
        self.take_images(ctx, came);
    }

    /// A pasted image: written as a PNG off the UI thread, then attached; without vision,
    /// refused.
    pub fn paste_image(&mut self, ctx: &egui::Context, image: std::sync::Arc<egui::ColorImage>) {
        if !self.vision() {
            self.refuse(images::NO_VISION.to_string());
            ctx.request_repaint();
            return;
        }
        self.inbox.paste(ctx, image, self.paste_dir.clone());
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
            // "Attach an image…", with a model that reads them.
            KeyAction::Attach if self.vision() => self.inbox.pick(ctx),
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
        const KEYS: [KeyAction; 8] = [
            KeyAction::FocusComposer,
            KeyAction::Attach,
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

    /// Whether commands run inside the OS sandbox ([`AppModel::sandbox_on`]).
    ///
    /// [`AppModel::sandbox_on`]: low_view::app::AppModel::sandbox_on
    pub fn set_sandbox(&mut self, on: Option<bool>) {
        self.sandbox = on;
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

    /// Show `cells` more of the session's earlier cells than the transcript's window
    /// holds (a page is what "Show 100 earlier messages" adds).
    pub fn show_earlier(&mut self, cells: usize) {
        self.transcript.show_earlier(cells);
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

    /// Send text as if typed in the composer and submitted.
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
        self.session_keys(&ctx);
        let came = self.inbox.take();
        if !came.is_empty() {
            self.take_images(&ctx, came);
        }
        if self
            .refusal
            .as_ref()
            .is_some_and(|(_, draft)| *draft != self.input)
        {
            self.refusal = None;
        }
        self.pastes(&ctx);
        self.drops(ui);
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
    }

    /// An image pasted while the session is on screen (egui hands one when the clipboard
    /// holds pixels and no text).
    fn pastes(&mut self, ctx: &egui::Context) {
        let pasted: Vec<std::sync::Arc<egui::ColorImage>> = ctx.input_mut(|i| {
            let mut out = Vec::new();
            i.events.retain(|e| match e {
                egui::Event::PasteImage(img) => {
                    out.push(img.clone());
                    false
                }
                _ => true,
            });
            out
        });
        for img in pasted {
            self.paste_image(ctx, img);
        }
    }

    /// Files and folders dropped on the chat area become `@path` mentions at the caret,
    /// relative to the session's folder when inside it, ten at most (ui-spec.md 7.4); while
    /// they are dragged over it, the composer is outlined and says what a drop does. A PNG
    /// or JPEG is an image chip instead, with a model that reads images; without one it is
    /// refused ("This model does not read images").
    fn drops(&mut self, ui: &egui::Ui) {
        let ctx = ui.ctx().clone();
        let area = ui.max_rect();
        let (hovered, dropped) = ctx.input_mut(|i| {
            let here = i.pointer.latest_pos().is_none_or(|p| area.contains(p));
            if !here {
                return (0, Vec::new());
            }
            let dropped: Vec<PathBuf> = std::mem::take(&mut i.raw.dropped_files)
                .into_iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect();
            (i.raw.hovered_files.len(), dropped)
        });
        self.dragged = hovered;
        if dropped.is_empty() {
            return;
        }
        let (pictures, dropped): (Vec<PathBuf>, Vec<PathBuf>) =
            dropped.into_iter().partition(|p| images::is_image_path(p));
        if !pictures.is_empty() {
            if self.vision() {
                self.attach_images(&ctx, &pictures);
            } else {
                self.refuse(images::NO_VISION.to_string());
                ctx.request_repaint();
            }
        }
        if dropped.is_empty() {
            return;
        }
        let cwd = std::path::Path::new(&self.state.session.cwd);
        let paths = mention_paths(&dropped, cwd);
        let id = composer::text_id(&self.state.session.id.0);
        let left = composer::insert_mentions(&ctx, id, &mut self.input, &paths);
        ctx.memory_mut(|m| m.request_focus(id));
        if left > 0 {
            self.requests.push(SessionRequest::Toast(left_out(left)));
        }
        ctx.request_repaint();
    }

    fn submit(&mut self, ctx: &egui::Context, text: String) {
        if text.trim().is_empty() {
            // A message of images alone.
            if !self.images.is_empty() {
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
                let session = (range == "session").then(|| self.state.session.id.clone());
                let range = low_types::UsageRange::parse(&range);
                self.ask(
                    ctx,
                    UiAction::Usage(low_view::app::usage::UsageAction::Open { range, session }),
                )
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
            // Settings › Skills comes with the app lanes (F5-04).
            Some(UiCommand::Skills) => self.state.note(
                Level::Info,
                "the skills list is coming to Settings › Skills",
            ),
            Some(UiCommand::Fork) => self.requests.push(SessionRequest::Fork { item: None }),
            // The EGUI-DOCK lane attaches files (plan-attachments 7.2).
            Some(UiCommand::Attach(_) | UiCommand::Detach(_) | UiCommand::Files) => {
                self.state.note(
                    Level::Info,
                    "attach files from the add menu, or drop or paste them",
                )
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

    /// Send a message with the images attached, read now (a PNG or JPEG of at most 5 MB);
    /// a refusal keeps the message in the composer and says why.
    fn send_message(&mut self, text: String) {
        let mut sent = Vec::new();
        if !self.images.is_empty() && !self.vision() {
            self.input = text;
            self.refuse(images::NO_VISION.to_string());
            return;
        }
        for a in &self.images {
            match low_core::images::read(&a.path) {
                Ok(img) => sent.push(img),
                Err(e) => {
                    self.input = text;
                    self.refuse(e);
                    return;
                }
            }
        }
        self.images.clear();
        // Sending a message follows the transcript again (ui-spec.md 7.6).
        self.transcript.jump();
        self.sink.send(Op::UserMessage {
            text,
            images: sent,
            files: Vec::new(),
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
            let (profiles, chosen) = crate::ui::session::new_session::profile_choice(
                &self.profiles,
                self.state.profile.as_deref(),
                &self.default_profile,
            );
            let since = self.state.phase_since.elapsed().as_secs_f64();
            let loading = self
                .state
                .loading
                .as_ref()
                .map(|l| crate::ui::session::new_session::Load::of(l, since));
            self.transcript
                .set_new_session(crate::ui::session::new_session::Extras {
                    profiles,
                    chosen,
                    loading,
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
        for CardAction::Answered(id) in cards {
            self.answered(id);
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
        if matches!(self.state.pending.front(), Some(Pending::Ask(q)) if q.id == id) {
            self.state.pending.pop_front();
        }
    }

    fn act(&mut self, ctx: &egui::Context, a: Action) {
        match a {
            Action::Compose(text) => {
                let id = composer::text_id(&self.state.session.id.0);
                self.input = text;
                composer::set_caret(ctx, id, self.input.chars().count());
                ctx.memory_mut(|m| m.request_focus(id));
            }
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
                if self.state.changes.iter().any(|c| c.path == path) {
                    // The inspector shows the diff the engine sends (Changes, 6.9).
                    self.sink.send(Op::FileDiff { path });
                } else {
                    ctx.open_url(egui::OpenUrl::new_tab(file_url(
                        &self.state.session.cwd,
                        &path,
                    )));
                }
            }
            // Another profile for a session that has had no message: it starts over in
            // that one, and the empty session goes.
            Action::Profile(id) => {
                let old = self.state.session.id.clone();
                self.requests
                    .push(SessionRequest::Ui(UiAction::SetNewProfile(Some(id))));
                self.requests
                    .push(SessionRequest::Ui(UiAction::NewSession(None)));
                self.requests
                    .push(SessionRequest::Ui(UiAction::CloseSession(old)));
            }
            Action::Quote(text) => self.quote(ctx, &text),
            Action::Fork(item) => self.requests.push(SessionRequest::Fork { item }),
            Action::CopyLink(h) => ctx.copy_text(session_link(&self.state.session.id, &h)),
            Action::RevealFile(path) => {
                let full = std::path::Path::new(&self.state.session.cwd).join(&path);
                let folder = full
                    .parent()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| self.state.session.cwd.clone());
                ctx.open_url(egui::OpenUrl::new_tab(file_url("", &folder)));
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
        props.sandbox = self.sandbox;
        props.activity = self.queue.as_ref().map(|q| q.activity(&self.state.meter));
        props.note = self.cache_note.as_deref();
        props.images = &self.images;
        props.refusal = self.refusal.as_ref().map(|(r, _)| r.as_str());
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
                DockAction::AttachImage => self.inbox.pick(&ctx),
                DockAction::RemoveImage(k) => {
                    if k < self.images.len() {
                        self.images.remove(k);
                    }
                    self.refusal = None;
                }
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
    fn choices(&self) -> Vec<ModelChoice<'static>> {
        let has_turns = ComposerProps::new(&self.state).has_turns();
        let used = self.state.meter.used;
        self.models
            .iter()
            .map(|m| {
                let mut m = m.clone();
                if has_turns && m.place == Place::ThisComputer && m.id != self.state.model {
                    m.price = low_view::format::switch_price(used, m.read_tps).map(Into::into);
                }
                m
            })
            .collect()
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

/// "3 files were left out" (more than ten were dropped at once).
pub fn left_out(n: usize) -> String {
    if n == 1 {
        "1 file was left out".to_string()
    } else {
        format!("{n} files were left out")
    }
}

/// A `file://` address for a path, relative to `cwd` unless absolute.
fn file_url(cwd: &str, path: &str) -> String {
    let p = std::path::Path::new(path);
    let full = if p.is_absolute() || cwd.is_empty() {
        p.to_path_buf()
    } else {
        std::path::Path::new(cwd).join(p)
    };
    let s = full.display().to_string().replace('\\', "/");
    if s.starts_with('/') {
        format!("file://{s}")
    } else {
        format!("file:///{s}")
    }
}

/// The transcript's settings from `[app]`, for the shell to hand on.
pub fn transcript_settings(app: &low_core::config::AppConfig) -> Settings {
    transcript::Settings::of(app)
}

/// The mode picker's Allow everything for this session: its confirmation first.
fn allow_everything(state: &AppState) -> UiAction {
    UiAction::Permissions(low_view::app::permissions::PermissionsAction::Choose {
        session: state.session.id.clone(),
    })
}
