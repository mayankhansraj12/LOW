//! One session on screen: the chat area of ui-spec.md 6.1.3 and 6.1.4, composed from
//! `ui/session/*`.
//!
//! - The transcript ([`crate::ui::session::transcript`]) fills the chat area, with the card
//!   that waits for the user as its last block ([`approval_block`]).
//! - The dock below it holds, top to bottom, the composer area ([`SessionUi::composer_area`]:
//!   queued messages, the plan strip and the composer), the chat status line
//!   ([`SessionUi::status_area`]) and 8 of space. The "Jump to latest" pill floats 12 above
//!   it.
//!
//! The composer, status and approvals package (E4) fills `ui/session/{composer,completion,
//! pickers,plan_strip,queued,status_line,meter,approval}.rs`; until then the A1 drawing of
//! those parts lives behind the three seams named above, each called from one place. The
//! interim header ([`SessionUi::header_area`]) and side panel
//! ([`SessionUi::inspector_area`]) stay until the shell (E2) and the inspector (E5) take
//! their places, and the rewind confirmation ([`SessionUi::rewind_dialog`]) until E5's
//! dialog does.
//!
//! Plain egui: it runs inside the app's window, and without any window in tests. It sends
//! [`Op`]s through an [`OpSink`] (an engine handle in the app, a recorder in tests) and draws
//! only when events arrive or, during a turn, as often as the status line's spinner steps.

use crate::ui::session::composer;
use crate::ui::session::transcript::{self, Action, Settings, Transcript};
use crate::ui::theme::{self, Look, color};
use crate::ui::widgets::{Dialog, DialogAction, DialogOutcome, Spinner};
use egui::{RichText, Stroke};
use low_core::engine::EngineHandle;
use low_types::{
    Decision, Event, ItemId, Level, Op, Pending, PermissionMode, PreviewKind, ReasoningLevel,
    RequestId, Snapshot, TodoStatus,
};
use low_view::slash::{self, UiCommand};
use low_view::{AppState, CellKind, Phase, Theme, UiPrefs};
use std::path::PathBuf;
use std::time::Duration;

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
    /// Offer "Terminal ↩" (only when a terminal started us).
    pub can_switch_to_tui: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuiExit {
    Closed,
    SwitchToTui,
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
    exit: Option<GuiExit>,
    auto_allowed: bool,
    can_switch_to_tui: bool,
    side: bool,
    feedback: String,
    /// Inside the app shell, whose header names the project and session, and which applies
    /// the look.
    embedded: bool,
    transcript: Transcript,
    settings: Settings,
    /// "Rewind to here" was used on this message: the confirmation is open.
    rewinding: Option<ItemId>,
    /// Move focus to the composer on the next frame (a suggestion was put in it).
    focus_composer: bool,
}

/// Give a drop-down an accessible name (screen readers, and the UI tests find it by name).
fn name_combo(resp: &egui::Response, name: &str, value: &str) {
    resp.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::ComboBox, true, name);
        info.current_text_value = Some(value.to_string());
        info
    });
}

fn fmt_k(n: u32) -> String {
    if n >= 1000 {
        format!("{:.1}K", n as f32 / 1000.0)
    } else {
        n.to_string()
    }
}

/// What the user decided on the card that waits.
enum Decided {
    Approval(RequestId, Decision),
    Answer(RequestId, String),
    Stop,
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
            exit: None,
            auto_allowed: opts.auto_allowed,
            can_switch_to_tui: opts.can_switch_to_tui,
            side: true,
            feedback: String::new(),
            embedded: false,
            transcript: Transcript::new(),
            settings: Settings::default(),
            rewinding: None,
            focus_composer: false,
        }
    }

    /// Leave the "LOW" mark and the folder out of the top bar (the shell shows them), and
    /// leave the look to the shell.
    pub fn set_embedded(&mut self, on: bool) {
        self.embedded = on;
    }

    /// The settings of Settings › Appearance that change the transcript (`[app]` of
    /// `config.toml`): tool steps, wide transcript, wrap code.
    pub fn set_transcript_settings(&mut self, settings: Settings) {
        self.settings = settings;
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

    /// The composer's draft.
    pub fn draft(&self) -> &str {
        &self.input
    }

    /// Put a reference (`@src/lexer.rs:40-49`) at the composer's caret and move the focus
    /// there, leaving the sentence to the user (the inspector's "Comment to the agent").
    pub fn mention(&mut self, ctx: &egui::Context, reference: &str) {
        let id = composer::text_id(&self.state.session.id.0);
        composer::insert_at_caret(ctx, id, &mut self.input, reference);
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
        self.sink.send(Op::UserMessage {
            text: text.to_string(),
        });
    }

    /// Set once the user asked to close the window or switch to the terminal.
    pub fn exit(&self) -> Option<GuiExit> {
        self.exit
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
        self.header_area(ui);
        if self.side {
            self.inspector_area(ui);
        }
        let look = theme::look(ui);
        egui::Panel::bottom("dock")
            .frame(egui::Frame::NONE.fill(look.colors().background))
            .show_separator_line(false)
            .show(ui, |ui| {
                let col = column(ui, &look, self.settings.wide);
                ui.scope_builder(egui::UiBuilder::new().max_rect(col), |ui| {
                    self.composer_area(ui);
                    self.status_area(ui);
                    ui.add_space(look.tokens().space.sp8);
                });
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(look.colors().background))
            .show(ui, |ui| self.transcript_area(ui));
        self.rewind_dialog(&ctx);
    }

    fn close(&mut self, ctx: &egui::Context, how: GuiExit) {
        self.exit = Some(how);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn submit(&mut self, ctx: &egui::Context) {
        let text = std::mem::take(&mut self.input);
        if text.trim().is_empty() {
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
        match slash::parse(&text) {
            Some(UiCommand::Op(op)) => self.sink.send(op),
            Some(UiCommand::Help) => self.side = true,
            Some(UiCommand::Quit) => self.close(ctx, GuiExit::Closed),
            Some(UiCommand::ToggleThinking) => self.toggle_thinking(),
            Some(UiCommand::SwitchUi) if self.can_switch_to_tui => {
                self.close(ctx, GuiExit::SwitchToTui)
            }
            Some(UiCommand::SwitchUi) => self.state.note(
                Level::Info,
                format!(
                    "to continue in a terminal, run: low --resume {}",
                    self.state.session.id
                ),
            ),
            Some(UiCommand::Rewind(n)) => {
                if let Some((id, old)) = self.state.user_turn_back(n) {
                    self.sink.send(Op::Rewind {
                        to: id,
                        conversation: true,
                        files: true,
                    });
                    self.input = old;
                } else {
                    self.state.note(Level::Info, "nothing to rewind");
                }
            }
            Some(UiCommand::Theme(None)) => {
                self.state
                    .note(Level::Info, format!("themes: {}", self.themes.join(", ")));
            }
            Some(UiCommand::Theme(Some(name))) => self.set_theme(&name),
            Some(UiCommand::Note(n)) => self.state.note(Level::Info, n),
            None => {
                if self.state.busy {
                    self.state.note(
                        Level::Info,
                        "queued: it will be sent when the current turn finishes",
                    );
                }
                // Sending a message follows the transcript again (ui-spec.md 7.6).
                self.transcript.jump();
                self.sink.send(Op::UserMessage { text });
            }
        }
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
        let Self {
            transcript,
            state,
            settings,
            feedback,
            ..
        } = self;
        let mut decided = None;
        let mut card = |ui: &mut egui::Ui| {
            if let Some(p) = state.pending.front() {
                decided = approval_block(ui, p, feedback);
            }
        };
        let actions = transcript.show(ui, state, *settings, Some(&mut card));
        if let Some(d) = decided {
            self.decide(d);
        }
        for a in actions {
            self.act(ui.ctx(), a);
        }
    }

    fn decide(&mut self, d: Decided) {
        match d {
            Decided::Approval(request, decision) => {
                self.sink.send(Op::Approval { request, decision });
                self.state.pending.pop_front();
                self.feedback.clear();
            }
            Decided::Answer(request, answer) => {
                self.sink.send(Op::AskAnswer { request, answer });
                self.state.pending.pop_front();
            }
            Decided::Stop => {
                self.sink.send(Op::Interrupt);
                self.state.pending.pop_front();
            }
        }
    }

    fn act(&mut self, ctx: &egui::Context, a: Action) {
        match a {
            Action::Compose(text) => {
                self.input = text;
                self.focus_composer = true;
            }
            Action::Mention(path) => {
                if !self.input.is_empty() && !self.input.ends_with(char::is_whitespace) {
                    self.input.push(' ');
                }
                self.input.push_str(&format!("@{path} "));
                self.focus_composer = true;
            }
            Action::Op(op) => self.sink.send(op),
            Action::Rewind(item) => self.rewinding = Some(item),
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
    // Seams for the composer, status and approvals package (E4)

    /// The composer area: queued messages, the plan strip and the composer (ui-spec.md
    /// 5.17). E4's `ui/session/{composer,completion,pickers,plan_strip,queued}.rs` replace
    /// this; it is the A1 composer meanwhile.
    fn composer_area(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let asking = matches!(self.state.pending.front(), Some(Pending::Ask(_)));
        let enter = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        ui.horizontal(|ui| {
            let hint = if asking {
                "Type your answer…"
            } else {
                "Ask LOW anything about this project…"
            };
            let edit = egui::TextEdit::multiline(&mut self.input)
                .desired_rows(3)
                .desired_width(ui.available_width() - 90.0)
                .hint_text(hint)
                .font(egui::TextStyle::Body);
            let resp = ui.add(edit);
            if std::mem::take(&mut self.focus_composer) {
                resp.request_focus();
            }
            if enter && resp.has_focus() {
                self.submit(&ctx);
                resp.request_focus();
            }
            ui.vertical(|ui| {
                if ui
                    .add_enabled(!self.input.trim().is_empty(), egui::Button::new("Send"))
                    .clicked()
                {
                    self.submit(&ctx);
                }
                if self.state.busy && ui.button("Stop").clicked() {
                    self.sink.send(Op::Interrupt);
                }
            });
        });
    }

    /// The chat status line (ui-spec.md 5.18). E4's `ui/session/{status_line,meter}.rs`
    /// replace this; it is the A1 status line meanwhile.
    fn status_area(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let look = theme::look(ui);
        let k = &look.palette.base;
        let (muted, accent) = (color(k.text_muted), color(k.accent));
        // Nothing moves while the session waits for an answer from the user.
        let waiting = matches!(self.state.phase, Phase::Waiting);
        if self.state.busy && !waiting {
            // The elapsed-time label; slower while a local model reads (that can take minutes).
            let ms = if matches!(self.state.phase, Phase::Reading) {
                250
            } else {
                125
            };
            ctx.request_repaint_after(Duration::from_millis(ms));
        }
        let st = &self.state;
        let secs = st.phase_since.elapsed().as_secs();
        let activity = if !st.busy {
            "Enter to send · Shift+Enter for a new line · / for commands".to_string()
        } else {
            match &st.phase {
                Phase::Reading => match &st.reading {
                    Some(r) if r.total > 0 => format!(
                        "reading {}/{} tokens · {} cached · {:.0} t/s{}",
                        fmt_k(r.processed),
                        fmt_k(r.total),
                        fmt_k(r.cached),
                        r.tok_per_s,
                        st.read_eta()
                            .map(|e| format!(" · ~{e:.0}s left"))
                            .unwrap_or_default()
                    ),
                    _ => format!("reading… {secs}s"),
                },
                Phase::Thinking => format!("thinking… {secs}s"),
                Phase::Writing => format!("writing… {secs}s"),
                Phase::Tool(t) => format!("running {t} · {secs}s"),
                Phase::Waiting => "waiting for you".into(),
                Phase::Idle => String::new(),
            }
        };
        ui.horizontal(|ui| {
            if st.busy && !matches!(st.phase, Phase::Waiting) {
                let reading = matches!(st.phase, Phase::Reading);
                ui.add(Spinner::status_line().reading(reading));
            }
            ui.label(RichText::new(activity).color(muted).size(12.0));
        });
        let m = &self.state.meter;
        ui.horizontal(|ui| {
            let frac = if m.window > 0 {
                (m.used as f32 / m.window as f32).min(1.0)
            } else {
                0.0
            };
            let fill = if m.compact_at > 0 && m.used >= m.compact_at {
                color(k.meter_crit)
            } else if m.warn_at > 0 && m.used >= m.warn_at {
                color(k.meter_warn)
            } else {
                color(k.meter_ok)
            };
            ui.add(
                egui::ProgressBar::new(frac)
                    .desired_width(160.0)
                    .fill(fill)
                    .text(format!(
                        "ctx {}/{} {:.0}%",
                        fmt_k(m.used),
                        fmt_k(m.window),
                        frac * 100.0
                    )),
            );
            let mut parts = Vec::new();
            if m.cached_prefix > 0 {
                parts.push(format!("cached {}", fmt_k(m.cached_prefix)));
            }
            if let Some(t) = &self.state.last_timings {
                if let Some(r) = t.read_tps() {
                    parts.push(format!("read {r:.0} t/s"));
                }
                if let Some(g) = t.gen_tps() {
                    parts.push(format!("gen {g:.1} t/s"));
                }
            }
            if self.state.stats.cost_usd > 0.0 {
                parts.push(format!("${:.3}", self.state.stats.cost_usd));
            }
            ui.label(RichText::new(parts.join(" · ")).color(muted).size(12.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("mode {}", self.state.mode))
                        .color(accent)
                        .size(12.0),
                );
            });
        });
    }

    // -----------------------------------------------------------------------------------
    // Interim parts outside the chat area

    /// The interim top bar: the model and the mode, effort and theme pickers. In the app the
    /// shell's header (E2) and the composer's pickers (E4) take its place; a window that
    /// shows only this session (`low gui`) keeps its mark, folder and "Terminal ↩".
    fn header_area(&mut self, root: &mut egui::Ui) {
        let ctx = root.ctx().clone();
        let ctx = &ctx;
        let k = theme::look(root).palette.base.clone();
        let accent = color(k.accent);
        let muted = color(k.text_muted);
        egui::Panel::top("top").show(root, |ui| {
            ui.horizontal(|ui| {
                if !self.embedded {
                    ui.label(RichText::new("LOW").strong().color(accent).size(16.0));
                }
                ui.label(RichText::new(&self.state.model));
                if !self.embedded {
                    ui.label(RichText::new(&self.state.session.cwd).color(muted));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.can_switch_to_tui
                        && ui
                            .button("Terminal ↩")
                            .on_hover_text("Continue this session in the terminal interface")
                            .clicked()
                    {
                        self.close(ctx, GuiExit::SwitchToTui);
                    }
                    if ui.selectable_label(self.side, "Panel").clicked() {
                        self.side = !self.side;
                    }
                    let mut theme = self.theme.name.clone();
                    let r = egui::ComboBox::from_id_salt("theme")
                        .selected_text(format!("theme: {theme}"))
                        .show_ui(ui, |ui| {
                            for t in &self.themes.clone() {
                                ui.selectable_value(&mut theme, t.clone(), t);
                            }
                        });
                    name_combo(&r.response, "Theme", &theme);
                    if theme != self.theme.name {
                        self.set_theme(&theme);
                    }
                    let mut effort = self.state.reasoning;
                    let label = effort
                        .map(|e| e.to_string())
                        .unwrap_or_else(|| "default".into());
                    let r = egui::ComboBox::from_id_salt("effort")
                        .selected_text(format!("effort: {label}"))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut effort, None, "default");
                            for l in ReasoningLevel::ALL {
                                ui.selectable_value(&mut effort, Some(l), l.as_str());
                            }
                        });
                    name_combo(&r.response, "Reasoning effort", &label);
                    if effort != self.state.reasoning {
                        self.sink.send(Op::SetReasoning { level: effort });
                    }
                    let mut mode = self.state.mode;
                    let r = egui::ComboBox::from_id_salt("mode")
                        .selected_text(format!("mode: {mode}"))
                        .show_ui(ui, |ui| {
                            let mut modes = vec![
                                PermissionMode::Plan,
                                PermissionMode::Ask,
                                PermissionMode::AcceptEdits,
                            ];
                            if self.auto_allowed {
                                modes.push(PermissionMode::Auto);
                            }
                            for m in modes {
                                ui.selectable_value(&mut mode, m, m.as_str());
                            }
                        });
                    name_combo(&r.response, "Permission mode", mode.as_str());
                    if mode != self.state.mode {
                        self.sink.send(Op::SetMode { mode });
                    }
                });
            });
        });
    }

    /// The interim side panel: context, to-dos, the session and the commands. The
    /// inspector (E5, `ui/inspector/`) takes its place.
    fn inspector_area(&mut self, root: &mut egui::Ui) {
        let muted = color(theme::look(root).palette.base.text_muted);
        egui::Panel::right("side")
            .resizable(true)
            .default_size(270.0)
            .show(root, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    egui::CollapsingHeader::new("Context")
                        .default_open(true)
                        .show(ui, |ui| {
                            let m = &self.state.meter;
                            ui.label(format!(
                                "{} of {} tokens ({:.0}%)",
                                m.used,
                                m.window,
                                m.percent()
                            ));
                            let by = &m.by;
                            for (name, n) in [
                                ("system prompt", by.system),
                                ("tools", by.tools),
                                ("memory / summary", by.memory),
                                ("your messages", by.user),
                                ("replies", by.assistant),
                                ("reasoning", by.thinking),
                                ("tool results", by.tool_results),
                            ] {
                                if n > 0 {
                                    ui.label(
                                        RichText::new(format!("{name}: {n}"))
                                            .color(muted)
                                            .size(12.0),
                                    );
                                }
                            }
                            if m.cached_prefix > 0 {
                                ui.label(
                                    RichText::new(format!(
                                        "cached on the server: {}",
                                        m.cached_prefix
                                    ))
                                    .color(muted)
                                    .size(12.0),
                                );
                            }
                            if m.read_tps > 0.0 && m.read_tps < 5000.0 {
                                ui.label(
                                    RichText::new(format!(
                                        "re-reading everything: ~{:.0}s",
                                        m.full_reread_secs
                                    ))
                                    .color(muted)
                                    .size(12.0),
                                );
                            }
                            ui.horizontal(|ui| {
                                if ui.button("Report").clicked() {
                                    self.sink.send(Op::Command {
                                        command: low_types::Command::ContextReport,
                                    });
                                }
                                if ui.button("Compact").clicked() {
                                    self.sink.send(Op::Command {
                                        command: low_types::Command::Compact,
                                    });
                                }
                            });
                        });
                    if !self.state.todos.is_empty() {
                        egui::CollapsingHeader::new("Todos")
                            .default_open(true)
                            .show(ui, |ui| {
                                for t in &self.state.todos {
                                    let mark = match t.status {
                                        TodoStatus::Done => "[x]",
                                        TodoStatus::InProgress => "[~]",
                                        TodoStatus::Pending => "[ ]",
                                    };
                                    ui.label(format!("{mark} {}", t.text));
                                }
                            });
                    }
                    egui::CollapsingHeader::new("Session")
                        .default_open(false)
                        .show(ui, |ui| {
                            let s = &self.state.stats;
                            ui.label(
                                RichText::new(format!(
                                    "turns {} · requests {}",
                                    s.turns, s.requests
                                ))
                                .size(12.0),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "prompt tokens {} ({} cached)",
                                    s.usage.prompt_total(),
                                    s.usage.cache_read
                                ))
                                .size(12.0),
                            );
                            ui.label(
                                RichText::new(format!("output tokens {}", s.usage.output))
                                    .size(12.0),
                            );
                            ui.label(
                                RichText::new(format!("session {}", self.state.session.id))
                                    .color(muted)
                                    .size(11.0),
                            );
                        });
                    egui::CollapsingHeader::new("Commands")
                        .default_open(false)
                        .show(ui, |ui| {
                            for (cmd, args, desc) in slash::COMMANDS {
                                ui.label(
                                    RichText::new(format!("{cmd} {args}"))
                                        .monospace()
                                        .size(12.0),
                                );
                                ui.label(RichText::new(*desc).color(muted).size(11.0));
                            }
                        });
                });
            });
    }

    /// The interim rewind confirmation for "Rewind to here" (ui-spec.md 6.10). The
    /// inspector package's dialog (`ui/inspector/rewind.rs`, E5) takes its place.
    fn rewind_dialog(&mut self, ctx: &egui::Context) {
        let Some(item) = self.rewinding else {
            return;
        };
        let text = self
            .state
            .cells
            .iter()
            .find(|c| c.kind == CellKind::User && c.item == Some(item))
            .map(|c| c.text.lines().next().unwrap_or("").to_string());
        let Some(first_line) = text else {
            self.rewinding = None;
            return;
        };
        let outcome = Dialog::new("rewind", "Rewind to this message?")
            .text(format!(
                "\u{201c}{first_line}\u{201d}\n\nMessages after this one leave the conversation, and the files LOW changed since go back. This cannot be undone."
            ))
            .destructive()
            .action(DialogAction::cancel("Cancel"))
            .action(DialogAction::main("Rewind"))
            .show(ctx, |_| {});
        match outcome {
            Some(DialogOutcome::Action(1)) => {
                self.sink.send(Op::Rewind {
                    to: item,
                    conversation: true,
                    files: true,
                });
                if self.input.trim().is_empty()
                    && let Some(c) = self.state.cells.iter().find(|c| c.item == Some(item))
                {
                    self.input = c.text.clone();
                }
                self.rewinding = None;
                Dialog::reset(ctx, "rewind");
            }
            Some(_) => {
                self.rewinding = None;
                Dialog::reset(ctx, "rewind");
            }
            None => {}
        }
    }
}

/// The transcript's column in the dock: as wide and as centred as the transcript's
/// (ui-spec.md 4.4).
fn column(ui: &egui::Ui, look: &Look, wide: bool) -> egui::Rect {
    let t = look.tokens();
    let area = ui.available_rect_before_wrap();
    let pad = if area.width() < t.layout.column_pad_narrow_below {
        t.layout.column_pad_min
    } else {
        t.layout.column_pad
    };
    let max = if wide {
        t.layout.column_wide
    } else {
        t.layout.column
    };
    let w = max.min(area.width() - 2.0 * pad).max(1.0);
    egui::Rect::from_min_size(
        egui::pos2(area.center().x - w / 2.0, area.top()),
        egui::vec2(w, area.height()),
    )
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

/// The card that waits for the user, drawn as the transcript's last block (ui-spec.md
/// 5.21). E4's `ui/session/approval.rs` replaces this; meanwhile it is the A1 approval and
/// question drawing, in place in the transcript instead of in a window.
fn approval_block(ui: &mut egui::Ui, pending: &Pending, feedback: &mut String) -> Option<Decided> {
    let look = theme::look(ui);
    let t = look.tokens();
    let k = &look.palette.base;
    let mut decided = None;
    egui::Frame::new()
        .fill(color(k.surface))
        .stroke(Stroke::new(
            t.stroke.hairline,
            color(look.palette.border_strong),
        ))
        .corner_radius(theme::corner(t.radius.lg))
        .inner_margin(egui::Margin::same(t.space.sp12 as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            match pending {
                Pending::Approval(r) => {
                    let is_plan = r.kind == low_types::ToolKind::Meta;
                    let title = if is_plan {
                        r.title.clone()
                    } else {
                        format!("Allow {}?", r.title)
                    };
                    ui.label(RichText::new(title).strong());
                    for risk in &r.risk {
                        ui.label(RichText::new(format!("! {risk}")).color(color(k.warning)));
                    }
                    if let Some(prev) = &r.preview {
                        egui::ScrollArea::vertical()
                            .id_salt("approval-preview")
                            .max_height(360.0)
                            .show(ui, |ui| {
                                for l in prev.lines() {
                                    let col = match r.preview_kind {
                                        PreviewKind::Diff
                                            if l.starts_with('+') && !l.starts_with("+++") =>
                                        {
                                            color(k.diff_add)
                                        }
                                        PreviewKind::Diff
                                            if l.starts_with('-') && !l.starts_with("---") =>
                                        {
                                            color(k.diff_del)
                                        }
                                        PreviewKind::Command => color(k.code),
                                        _ => color(k.text),
                                    };
                                    ui.label(RichText::new(l).monospace().color(col));
                                }
                            });
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        let deny = |feedback: &String| Decision::Deny {
                            feedback: (!feedback.trim().is_empty()).then(|| feedback.clone()),
                        };
                        if is_plan {
                            if ui.button("Approve, allow edits").clicked() {
                                decided = Some(Decided::Approval(r.id, Decision::AllowSession));
                            }
                            if ui.button("Approve, ask per edit").clicked() {
                                decided = Some(Decided::Approval(r.id, Decision::AllowOnce));
                            }
                            if ui.button("Keep planning").clicked() {
                                decided = Some(Decided::Approval(r.id, deny(feedback)));
                            }
                        } else {
                            if ui.button("Allow once").clicked() {
                                decided = Some(Decided::Approval(r.id, Decision::AllowOnce));
                            }
                            let always = r
                                .suggested_rule
                                .as_ref()
                                .map(|x| format!("Always ({x})"))
                                .unwrap_or_else(|| "Allow for this session".into());
                            if ui.button(always).clicked() {
                                decided = Some(Decided::Approval(r.id, Decision::AllowSession));
                            }
                            if ui.button("Deny").clicked() {
                                decided = Some(Decided::Approval(r.id, deny(feedback)));
                            }
                        }
                        if ui.button("Stop turn").clicked() {
                            decided = Some(Decided::Stop);
                        }
                    });
                    ui.add(
                        egui::TextEdit::singleline(feedback)
                            .hint_text("optional note for the model if you deny"),
                    );
                }
                Pending::Ask(q) => {
                    ui.label(RichText::new("LOW asks").strong());
                    ui.label(&q.question);
                    for o in &q.options {
                        if ui.button(o).clicked() {
                            decided = Some(Decided::Answer(q.id, o.clone()));
                        }
                    }
                    ui.label(
                        RichText::new("Or type an answer in the message box and press Enter.")
                            .color(color(k.text_muted))
                            .size(12.0),
                    );
                }
            }
        });
    decided
}

/// The transcript's settings from `[app]`, for the shell to hand on.
pub fn transcript_settings(app: &low_core::config::AppConfig) -> Settings {
    transcript::Settings::of(app)
}
