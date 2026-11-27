//! One session in a window: transcript, composer, context panel and approvals.
//!
//! Plain egui: it runs inside the app's window, and without any window in tests. It sends
//! [`Op`]s through an [`OpSink`] (an engine handle in the app, a recorder in tests) and
//! repaints only when events arrive or, during a turn, a few times a second for the timer.

use crate::spinner::Spinner;
use egui::{Color32, FontId, RichText, Stroke, text::LayoutJob};
use low_core::engine::EngineHandle;
use low_types::{
    Decision, Event, Level, Op, Pending, PermissionMode, PreviewKind, ReasoningLevel, Snapshot,
    TodoStatus,
};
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
    feedback: String,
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

fn fmt_k(n: u32) -> String {
    if n >= 1000 {
        format!("{:.1}K", n as f32 / 1000.0)
    } else {
        n.to_string()
    }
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
        self.modals(&ctx);
    }

    fn col(&self, rgb: Rgb) -> Color32 {
        c(rgb)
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

    fn bottom(&mut self, root: &mut egui::Ui) {
        let ctx = root.ctx().clone();
        let ctx = &ctx;
        let muted = self.col(self.theme.colors.text_muted);
        let accent = self.col(self.theme.colors.accent);
        egui::Panel::bottom("bottom").show(root, |ui| {
            ui.add_space(4.0);
            // Activity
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
                    let fps = if matches!(st.phase, Phase::Reading) {
                        4.0
                    } else {
                        8.0
                    };
                    ui.add(Spinner::new().fps(fps));
                }
                ui.label(RichText::new(activity).color(muted).size(12.0));
            });
            // Composer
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
                if enter && resp.has_focus() {
                    self.submit(ctx);
                    resp.request_focus();
                }
                ui.vertical(|ui| {
                    if ui
                        .add_enabled(!self.input.trim().is_empty(), egui::Button::new("Send"))
                        .clicked()
                    {
                        self.submit(ctx);
                    }
                    if self.state.busy && ui.button("Stop").clicked() {
                        self.sink.send(Op::Interrupt);
                    }
                });
            });
            // Status
            let m = &self.state.meter;
            ui.horizontal(|ui| {
                let frac = if m.window > 0 {
                    (m.used as f32 / m.window as f32).min(1.0)
                } else {
                    0.0
                };
                let color = if m.compact_at > 0 && m.used >= m.compact_at {
                    self.col(self.theme.colors.meter_crit)
                } else if m.warn_at > 0 && m.used >= m.warn_at {
                    self.col(self.theme.colors.meter_warn)
                } else {
                    self.col(self.theme.colors.meter_ok)
                };
                ui.add(
                    egui::ProgressBar::new(frac)
                        .desired_width(160.0)
                        .fill(color)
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
            ui.add_space(2.0);
        });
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
            });
        });
    }

    fn modals(&mut self, ctx: &egui::Context) {
        let Some(p) = self.state.pending.front().cloned() else {
            return;
        };
        let k = self.theme.colors.clone();
        match p {
            Pending::Approval(r) => {
                let is_plan = r.kind == low_types::ToolKind::Meta;
                let title = if is_plan {
                    r.title.clone()
                } else {
                    format!("Allow {}?", r.title)
                };
                let mut decision: Option<Decision> = None;
                let mut stop = false;
                egui::Window::new(title)
                    .collapsible(false)
                    .resizable(true)
                    .default_width(640.0)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        for risk in &r.risk {
                            ui.label(RichText::new(format!("! {risk}")).color(c(k.warning)));
                        }
                        if let Some(prev) = &r.preview {
                            egui::ScrollArea::vertical()
                                .max_height(360.0)
                                .show(ui, |ui| {
                                    for l in prev.lines() {
                                        let col = match r.preview_kind {
                                            PreviewKind::Diff
                                                if l.starts_with('+') && !l.starts_with("+++") =>
                                            {
                                                c(k.diff_add)
                                            }
                                            PreviewKind::Diff
                                                if l.starts_with('-') && !l.starts_with("---") =>
                                            {
                                                c(k.diff_del)
                                            }
                                            PreviewKind::Command => c(k.code),
                                            _ => c(k.text),
                                        };
                                        ui.label(RichText::new(l).monospace().color(col));
                                    }
                                });
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            if is_plan {
                                if ui.button("Approve, allow edits").clicked() {
                                    decision = Some(Decision::AllowSession);
                                }
                                if ui.button("Approve, ask per edit").clicked() {
                                    decision = Some(Decision::AllowOnce);
                                }
                                if ui.button("Keep planning").clicked() {
                                    decision = Some(Decision::Deny {
                                        feedback: (!self.feedback.trim().is_empty())
                                            .then(|| self.feedback.clone()),
                                    });
                                }
                            } else {
                                if ui.button("Allow once").clicked() {
                                    decision = Some(Decision::AllowOnce);
                                }
                                let always = r
                                    .suggested_rule
                                    .as_ref()
                                    .map(|x| format!("Always ({x})"))
                                    .unwrap_or_else(|| "Allow for this session".into());
                                if ui.button(always).clicked() {
                                    decision = Some(Decision::AllowSession);
                                }
                                if ui.button("Deny").clicked() {
                                    decision = Some(Decision::Deny {
                                        feedback: (!self.feedback.trim().is_empty())
                                            .then(|| self.feedback.clone()),
                                    });
                                }
                            }
                            if ui.button("Stop turn").clicked() {
                                stop = true;
                            }
                        });
                        ui.add(
                            egui::TextEdit::singleline(&mut self.feedback)
                                .hint_text("optional note for the model if you deny"),
                        );
                    });
                if let Some(d) = decision {
                    self.sink.send(Op::Approval {
                        request: r.id,
                        decision: d,
                    });
                    self.state.pending.pop_front();
                    self.feedback.clear();
                } else if stop {
                    self.sink.send(Op::Interrupt);
                    self.state.pending.pop_front();
                }
            }
            Pending::Ask(q) => {
                let mut answer: Option<String> = None;
                egui::Window::new("Question")
                    .collapsible(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.label(&q.question);
                        for o in &q.options {
                            if ui.button(o).clicked() {
                                answer = Some(o.clone());
                            }
                        }
                        ui.label(
                            RichText::new("Or type an answer in the message box and press Enter.")
                                .color(c(k.text_muted))
                                .size(12.0),
                        );
                    });
                if let Some(a) = answer {
                    self.sink.send(Op::AskAnswer {
                        request: q.id,
                        answer: a,
                    });
                    self.state.pending.pop_front();
                }
            }
        }
    }
}
