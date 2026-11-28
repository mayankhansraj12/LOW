//! One session in a window: transcript, composer, context panel and approvals.
//!
//! Plain egui: it runs inside the app's window, and without any window in tests. It sends
//! [`Op`]s through an [`OpSink`] (an engine handle in the app, a recorder in tests) and
//! repaints only when events arrive or, during a turn, a few times a second for the timer.

use crate::ui::session::approval::{self, CardAction, CardProps};
use crate::ui::session::completion::ProjectFiles;
use crate::ui::session::composer::{self, ComposerProps, DockAction};
use egui::{Color32, FontId, RichText, Stroke, text::LayoutJob};
use low_core::engine::EngineHandle;
use low_types::{Event, Level, Op, Pending, RequestId, Snapshot, TodoStatus};
use low_view::markdown::{BlockKind, MdBlock};
use low_view::slash::{self, UiCommand};
use low_view::{AppState, CellKind, Phase, Rgb, Theme, UiPrefs};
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

fn c(rgb: Rgb) -> Color32 {
    Color32::from_rgb(rgb.0, rgb.1, rgb.2)
}

pub fn apply_theme(ctx: &egui::Context, t: &Theme) {
    let k = &t.colors;
    let mut v = if t.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    if !t.terminal_default {
        v.panel_fill = c(k.background);
        v.window_fill = c(k.surface);
        v.extreme_bg_color = c(k.surface);
        v.faint_bg_color = c(k.surface);
        v.code_bg_color = c(k.surface);
        v.override_text_color = Some(c(k.text));
        v.hyperlink_color = c(k.accent);
        v.selection.bg_fill = c(k.selection);
        v.selection.stroke = Stroke::new(1.0, c(k.accent));
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, c(k.border));
        v.widgets.noninteractive.bg_fill = c(k.surface);
        v.warn_fg_color = c(k.warning);
        v.error_fg_color = c(k.error);
    }
    ctx.set_visuals(v);
}

pub struct SessionUi {
    pub state: AppState,
    sink: Box<dyn OpSink>,
    input: String,
    theme: Theme,
    themes: Vec<String>,
    applied: String,
    themes_dir: PathBuf,
    prefs: UiPrefs,
    prefs_file: PathBuf,
    exit: Option<GuiExit>,
    auto_allowed: bool,
    can_switch_to_tui: bool,
    side: bool,
    /// The project's files for `@` completion, walked when first asked for.
    files: ProjectFiles,
    want_files: bool,
    /// Inside the app shell, whose header names the project and session.
    embedded: bool,
}

/// Give a drop-down an accessible name (screen readers, and the UI tests find it by name).
fn name_combo(resp: &egui::Response, name: &str, value: &str) {
    resp.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::ComboBox, true, name);
        info.current_text_value = Some(value.to_string());
        info
    });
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
            files: ProjectFiles::new(&snapshot.session.cwd),
            want_files: false,
            embedded: false,
        }
    }

    /// Leave the "LOW" mark and the folder out of the top bar (the shell shows them).
    pub fn set_embedded(&mut self, on: bool) {
        self.embedded = on;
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
        if self.applied != self.theme.name {
            apply_theme(&ctx, &self.theme);
            self.applied = self.theme.name.clone();
        }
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
        self.top_bar(ui);
        self.bottom(ui);
        if self.side {
            self.side_panel(ui);
        }
        self.center(ui);
    }

    fn col(&self, rgb: Rgb) -> Color32 {
        c(rgb)
    }

    fn close(&mut self, ctx: &egui::Context, how: GuiExit) {
        self.exit = Some(how);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn submit(&mut self, ctx: &egui::Context, text: String) {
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
            Some(UiCommand::ToggleThinking) => {
                self.state.toggle_thinking();
                self.prefs.show_thinking = self.state.show_thinking;
                self.prefs.save(&self.prefs_file);
            }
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
                self.sink.send(Op::UserMessage { text });
            }
        }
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

    fn top_bar(&mut self, root: &mut egui::Ui) {
        let ctx = root.ctx().clone();
        let ctx = &ctx;
        let accent = self.col(self.theme.colors.accent);
        let muted = self.col(self.theme.colors.text_muted);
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
                });
            });
        });
    }

    /// The dock: queued messages, the plan strip, the composer and the status line
    /// (ui-spec.md 6.1.4).
    fn bottom(&mut self, root: &mut egui::Ui) {
        let ctx = root.ctx().clone();
        let files = if self.want_files {
            self.files.get(&ctx)
        } else {
            None
        };
        let mut out = Vec::new();
        egui::Panel::bottom("bottom").show(root, |ui| {
            let mut props = ComposerProps::new(&self.state);
            props.auto_allowed = self.auto_allowed;
            props.chat_height = ctx.content_rect().height();
            props.files = files.as_deref().map(Vec::as_slice);
            composer::dock(ui, &mut self.input, &props, &*self.sink, &mut out);
        });
        for a in out {
            match a {
                DockAction::Submit(text) => self.submit(&ctx, text),
                DockAction::Answered(id) => self.answered(id),
                DockAction::OpenPlan | DockAction::OpenContext => self.side = true,
                DockAction::WantFiles => self.want_files = true,
                // Changing the model is the shell's: it opens sessions.
                DockAction::Model(_) => {}
            }
        }
    }

    /// A question was answered: no event takes it out of `pending`.
    fn answered(&mut self, id: RequestId) {
        if matches!(self.state.pending.front(), Some(Pending::Ask(q)) if q.id == id) {
            self.state.pending.pop_front();
        }
    }

    fn side_panel(&mut self, root: &mut egui::Ui) {
        let muted = self.col(self.theme.colors.text_muted);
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
                                        TodoStatus::Done => "✓",
                                        TodoStatus::InProgress => "◐",
                                        TodoStatus::Pending => "○",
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

    fn md(&self, ui: &mut egui::Ui, blocks: &[MdBlock]) {
        let k = &self.theme.colors;
        let text = c(k.text);
        let strong = if self.theme.dark {
            Color32::WHITE
        } else {
            Color32::BLACK
        };
        for b in blocks {
            let size = match b.kind {
                BlockKind::Heading(1) => 20.0,
                BlockKind::Heading(2) => 18.0,
                BlockKind::Heading(_) => 16.0,
                _ => 14.0,
            };
            let mut job = LayoutJob::default();
            let prefix = match &b.kind {
                BlockKind::Item { depth, marker } => {
                    format!("{}{marker} ", "    ".repeat(*depth as usize))
                }
                BlockKind::Quote => "┃ ".to_string(),
                _ => String::new(),
            };
            if !prefix.is_empty() {
                job.append(
                    &prefix,
                    0.0,
                    egui::TextFormat {
                        font_id: FontId::proportional(size),
                        color: c(k.accent),
                        ..Default::default()
                    },
                );
            }
            match &b.kind {
                BlockKind::Code { lang } => {
                    egui::Frame::new()
                        .fill(c(k.surface))
                        .inner_margin(8.0)
                        .corner_radius(6.0)
                        .show(ui, |ui| {
                            if !lang.is_empty() {
                                ui.label(RichText::new(lang).color(c(k.text_muted)).size(11.0));
                            }
                            let code: Vec<&str> = b.spans.iter().map(|s| s.text.as_str()).collect();
                            ui.label(RichText::new(code.join("\n")).monospace().color(c(k.code)));
                        });
                    continue;
                }
                BlockKind::Rule => {
                    ui.separator();
                    continue;
                }
                _ => {}
            }
            for s in &b.spans {
                let mut fmt = egui::TextFormat {
                    font_id: if s.style.code {
                        FontId::monospace(size - 1.0)
                    } else {
                        FontId::proportional(size)
                    },
                    color: if s.style.bold || matches!(b.kind, BlockKind::Heading(_)) {
                        strong
                    } else {
                        text
                    },
                    italics: s.style.italic || matches!(b.kind, BlockKind::Quote),
                    ..Default::default()
                };
                if s.style.code {
                    fmt.background = c(k.surface);
                    fmt.color = c(k.code);
                }
                if s.style.link {
                    fmt.color = c(k.accent);
                    fmt.underline = Stroke::new(1.0, c(k.accent));
                }
                if s.style.strike {
                    fmt.strikethrough = Stroke::new(1.0, text);
                }
                job.append(&s.text, 0.0, fmt);
            }
            ui.label(job);
        }
    }

    fn center(&mut self, root: &mut egui::Ui) {
        let k = self.theme.colors.clone();
        let mut cards = Vec::new();
        egui::CentralPanel::default().show(root, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(900.0));
                if self.state.cells.is_empty() {
                    ui.add_space(40.0);
                    ui.label(RichText::new("Welcome to LOW").size(22.0).color(c(k.accent)));
                    ui.label("Ask anything about this project. Type / for commands; the side panel shows what is in the context.");
                }
                let mut toggle_tool: Option<usize> = None;
                for (i, cell) in self.state.cells.iter().enumerate() {
                    match cell.kind {
                        CellKind::User => {
                            ui.add_space(10.0);
                            egui::Frame::new().fill(c(k.surface)).inner_margin(10.0).corner_radius(8.0).show(ui, |ui| {
                                ui.label(RichText::new(&cell.text).color(c(k.user)));
                            });
                        }
                        CellKind::Assistant => {
                            ui.add_space(6.0);
                            if cell.md.is_empty() && cell.streaming {
                                ui.label(RichText::new("…").color(c(k.text_muted)));
                            } else {
                                self.md(ui, &cell.md);
                            }
                        }
                        CellKind::Thinking => {
                            let words = cell.text.split_whitespace().count();
                            let head = if cell.streaming { format!("∴ thinking… ({words} words)") } else { format!("∴ thought · {words} words") };
                            egui::CollapsingHeader::new(RichText::new(head).italics().color(c(k.thinking)))
                                .id_salt(("think", i))
                                .default_open(self.state.show_thinking)
                                .show(ui, |ui| {
                                    ui.label(RichText::new(cell.text.trim()).italics().color(c(k.thinking)));
                                });
                        }
                        CellKind::Tool => {
                            let (mark, color) = match &cell.summary {
                                Some(s) if s.ok => ("✓", c(k.success)),
                                Some(_) => ("✗", c(k.error)),
                                None => ("…", c(k.text_muted)),
                            };
                            let detail = cell
                                .summary
                                .as_ref()
                                .map(|s| {
                                    let mut d = s.detail.clone().unwrap_or_default();
                                    if s.tokens > 0 {
                                        d.push_str(&format!(" · {} tok", s.tokens));
                                    }
                                    if s.spilled.is_some() {
                                        d.push_str(" · capped");
                                    }
                                    d
                                })
                                .unwrap_or_default();
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(mark).color(color));
                                ui.label(RichText::new(&cell.title).color(c(k.tool)).monospace());
                                ui.label(RichText::new(detail).color(c(k.text_muted)).size(12.0));
                                if !cell.text.is_empty() && ui.small_button(if cell.expanded { "hide" } else { "show" }).clicked() {
                                    toggle_tool = Some(i);
                                }
                            });
                            if cell.expanded || (cell.streaming && !cell.text.is_empty()) {
                                let lines: Vec<&str> = cell.text.lines().collect();
                                let start = lines.len().saturating_sub(if cell.expanded { 200 } else { 6 });
                                egui::Frame::new().fill(c(k.surface)).inner_margin(6.0).corner_radius(4.0).show(ui, |ui| {
                                    for l in &lines[start..] {
                                        let col = if l.starts_with('+') && !l.starts_with("+++") {
                                            c(k.diff_add)
                                        } else if l.starts_with('-') && !l.starts_with("---") {
                                            c(k.diff_del)
                                        } else {
                                            c(k.text_muted)
                                        };
                                        ui.label(RichText::new(*l).monospace().size(12.0).color(col));
                                    }
                                });
                            }
                        }
                        CellKind::Notice(level) => {
                            let color = match level {
                                Level::Info => c(k.text_muted),
                                Level::Warn => c(k.warning),
                                Level::Error => c(k.error),
                            };
                            ui.label(RichText::new(&cell.text).color(color).size(12.0));
                        }
                        CellKind::Report => {
                            ui.add_space(6.0);
                            ui.label(RichText::new(&cell.title).strong().color(c(k.accent)));
                            ui.label(RichText::new(&cell.text).monospace().size(12.0));
                        }
                        CellKind::Divider => {
                            ui.add_space(6.0);
                            ui.label(RichText::new(format!("── {} ──", cell.text)).color(c(k.text_muted)).size(12.0));
                        }
                    }
                }
                if let Some(i) = toggle_tool {
                    self.state.cells[i].expanded = !self.state.cells[i].expanded;
                }
                // What waits for the user is the transcript's last block (ui-spec.md 5.21).
                let id = composer::text_id(&self.state.session.id.0);
                let mut props = CardProps::new(&self.state, id, !self.input.trim().is_empty());
                props.transcript_height = ui.clip_rect().height();
                approval::approval_block(ui, &props, &*self.sink, &mut cards);
            });
        });
        for CardAction::Answered(id) in cards {
            self.answered(id);
        }
    }
}
