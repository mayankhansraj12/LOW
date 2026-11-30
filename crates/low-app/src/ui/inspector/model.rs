//! The Model tab (ui-spec.md 6.1.5): what the session runs on, and its totals.
//!
//! A card "Model": the name, a quiet chip with the provider, the effort; for a local model
//! its state, port and context, its memory, its speeds and the ways to the model manager;
//! for a cloud model where its key comes from, the window LOW uses and who pays. Then
//! "Server log" for a local model, and a card "This session" with "Open in Usage". The
//! words are the macOS app's (`ModelFacts.swift`), and those of cost are
//! `low_view::usage::session_cost`.
//!
//! `AppState` keeps neither the server nor the model overview: what the shell knows of
//! them comes in [`InspectorInput`]. The memory-fit bar, the KV cache type and who waits
//! come from the running server of the session's model in `models.overview` (11.4 D8,
//! 12.7) as a [`ServerMemory`]; without a running server there is no bar.

use super::{InspectorAction, InspectorInput, fact, heading, text};
use crate::ui::a11y::names;
use crate::ui::icons::{Glyph, Icon};
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::widgets::{
    Button, Card, Chip, Disclosure, FitBar, IconButton, MemoryParts, Popover, StatTile, scroll,
};
use egui::{Align, Layout, Rect, Sense, Ui, pos2, vec2};
use low_types::{ReasoningLevel, ServerStatus};
use low_view::AppState;
use low_view::app::usage::UsageAction;
use low_view::app::{ModelsState, UiAction};
use low_view::{format, usage};

/// The "This session" card's way to its drill-down on the Usage screen.
pub const OPEN_IN_USAGE: &str = "Open in Usage";

/// The server log shows its last 50 lines, at most 240 high (6.1.5).
const LOG_LINES: usize = 50;
const LOG_MAX_H: f32 = 240.0;

/// A local server's state, as its chip says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerState {
    Loading,
    Ready,
    Stopped,
    Failed,
}

impl ServerState {
    pub fn word(self) -> &'static str {
        match self {
            ServerState::Loading => "Loading",
            ServerState::Ready => "Ready",
            ServerState::Stopped => "Stopped",
            ServerState::Failed => "Could not load",
        }
    }
}

/// The local server behind the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerInfo {
    pub state: ServerState,
    pub port: u16,
    pub ctx: u32,
}

impl From<&ServerStatus> for ServerInfo {
    /// A status says ready or not; not ready is loading (`Event::Server` tells more).
    fn from(s: &ServerStatus) -> Self {
        ServerInfo {
            state: if s.ready {
                ServerState::Ready
            } else {
                ServerState::Loading
            },
            port: s.port,
            ctx: s.ctx,
        }
    }
}

/// What the model overview says about the memory of the local server behind the session
/// (ui-spec.md 11.4 D8): the plan's parts (weights, KV cache, compute, budget), its KV
/// cache type and how many other sessions wait for the model. A shell that knows only the
/// total leaves `parts` and `waiting` out, and the tab shows 11.4's fallback: "Total only;
/// no session list" ([`memory_view`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerMemory {
    /// What the model takes, and the budget (memory free for models), in MiB.
    pub used_mib: u64,
    pub budget_mib: u64,
    /// D8: the plan's parts.
    pub parts: Option<MemoryParts>,
    /// The KV cache type, `q8_0`.
    pub kv: Option<String>,
    /// D8: how many other sessions wait for this model.
    pub waiting: Option<usize>,
}

/// How the tab draws a server's memory with what is known of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryView {
    /// The memory-fit bar (5.10), from D8's parts.
    Bar(MemoryParts),
    /// 11.4's fallback without D8: "Memory 7.9 of 10.6 GB", no bar parts.
    TotalOnly { used_mib: u64, budget_mib: u64 },
}

/// The view of a server's memory: its parts when the overview has them, else the total.
pub fn memory_view(m: &ServerMemory) -> MemoryView {
    match m.parts {
        Some(p) => MemoryView::Bar(p),
        None => MemoryView::TotalOnly {
            used_mib: m.used_mib,
            budget_mib: m.budget_mib,
        },
    }
}

/// "1 other session is waiting for this model"; nothing when none waits, or when it is
/// not known (no session list without D8).
pub fn waiting_line(m: &ServerMemory) -> Option<String> {
    match m.waiting? {
        0 => None,
        1 => Some("1 other session is waiting for this model".into()),
        n => Some(format!("{n} other sessions are waiting for this model")),
    }
}

/// The effort as the effort picker names it (5.17): "Effort: medium", "Effort: extra high";
/// no level is the provider's default.
pub fn effort(level: Option<ReasoningLevel>) -> String {
    let word = match level {
        None => "default",
        Some(ReasoningLevel::Off) => "off",
        Some(ReasoningLevel::Low) => "low",
        Some(ReasoningLevel::Medium) => "medium",
        Some(ReasoningLevel::High) => "high",
        Some(ReasoningLevel::XHigh) => "extra high",
        Some(ReasoningLevel::Max) => "max",
    };
    format!("Effort: {word}")
}

/// The command that resumes the session in a terminal.
pub fn resume_command(state: &AppState) -> String {
    format!("low --resume {}", state.session.id)
}

/// What the Model tab says.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelFacts {
    /// The model's name without its provider, and the provider.
    pub name: String,
    pub provider: String,
    pub effort: String,
    /// A local model: "port 51234 · 64K context", then "· q8_0 KV cache" when its KV
    /// cache type is known, or the context alone without the server. A cloud model: the
    /// window LOW uses, "200K context".
    pub detail: Option<String>,
    /// A local model's last speeds: "Input 118 tok/s", "Output 12.4 tok/s".
    pub speeds: Vec<String>,
    /// Who pays and what it cost: "$0.042", "Included in your ChatGPT plan", "Local",
    /// "No price for this model" (`low_view::usage::session_cost`); `None` for a local model
    /// of a host that does not say.
    pub cost: Option<String>,
    /// The "This session" card's 2 x 2 tiles (D2-09): turns, requests, input with its
    /// cached share, output; `None` is not known ("—"), never 0.
    pub tiles: Vec<Tile>,
    /// Where the time went: reading, writing and tools, in milliseconds, with their words;
    /// `None` before the first turn.
    pub times: Option<[(&'static str, f64, String); 3]>,
    /// The card's other facts: the cost, the price, when it started and its folder.
    pub session: Vec<(&'static str, String)>,
}

/// A stat tile of the "This session" card.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub label: &'static str,
    pub value: Option<String>,
    /// Under the value: "1.8K cached" for input.
    pub note: String,
    /// The input's cached share, 0 to 1: a 4 pt bar under its value.
    pub share: Option<f32>,
}

impl ModelFacts {
    /// The facts of a session, with what the shell knows of its local server and of that
    /// server's memory (`memory`, from the overview).
    pub fn of(
        state: &AppState,
        local: bool,
        server: Option<ServerInfo>,
        memory: Option<&ServerMemory>,
    ) -> ModelFacts {
        let (provider, name) = state
            .model
            .split_once('/')
            .map_or((String::new(), state.model.clone()), |(p, m)| {
                (p.to_string(), m.to_string())
            });
        let s = &state.stats;
        let window = state.meter.window;
        let context = (window > 0).then(|| format!("{} context", format::tokens(window)));
        // Who pays, in the words of `low_view::usage::session_cost`; a local model of a host
        // that does not say has no cost row, as before.
        let words = usage::session_cost(s, state.billing, state.price.as_ref());
        let cost = if local && state.billing.is_none() {
            None
        } else {
            words.inspector
        };
        let (detail, speeds) = if local {
            let kv = memory
                .and_then(|m| m.kv.as_deref())
                .filter(|k| !k.is_empty())
                .map(|k| format!(" · {k} KV cache"));
            let detail = match server {
                Some(sv) => Some(format!(
                    "port {} · {} context{}",
                    sv.port,
                    format::tokens(sv.ctx),
                    kv.unwrap_or_default()
                )),
                None => context,
            };
            let speeds = format::speed_facts(s.last_read_tps, s.last_gen_tps)
                .into_iter()
                .map(|(k, v)| format!("{k} {v}"))
                .collect();
            (detail, speeds)
        } else {
            (context, Vec::new())
        };
        let ms = |v: f64| v.max(0.0).round() as u64;
        // Before the first turn nothing is known: "—", never a row of zeros (bug 14).
        let known = s.turns > 0 || s.requests > 0;
        let u = &s.usage;
        let input = u.prompt_total();
        let tiles = vec![
            Tile {
                label: "Turns",
                value: known.then(|| format::count(s.turns)),
                note: String::new(),
                share: None,
            },
            Tile {
                label: "Requests",
                value: known.then(|| format::count(s.requests)),
                note: String::new(),
                share: None,
            },
            Tile {
                label: "Input",
                value: known.then(|| format::tokens(input)),
                note: if known {
                    format!("{} cached", format::tokens(u.cache_read))
                } else {
                    String::new()
                },
                share: (known && input > 0)
                    .then(|| (u.cache_read as f32 / input as f32).clamp(0.0, 1.0)),
            },
            Tile {
                label: "Output",
                value: known.then(|| format::tokens(u.output)),
                note: String::new(),
                share: None,
            },
        ];
        let times = known.then(|| {
            [
                ("Time reading", s.read_ms, format::took(ms(s.read_ms))),
                ("Time writing", s.gen_ms, format::took(ms(s.gen_ms))),
                ("Time in tools", s.tool_ms as f64, format::took(s.tool_ms)),
            ]
        });
        let mut session = Vec::new();
        if u.cache_write > 0 {
            session.push(("Cache writes", format::tokens(u.cache_write)));
        } else if known && u.cache_write_reported == Some(false) {
            session.push(("Cache writes", format::UNKNOWN.to_string()));
        }
        if let Some(r) = u.reasoning.filter(|r| *r > 0) {
            session.push(("Reasoning tokens", format::tokens(r)));
        }
        if let Some(c) = &cost {
            session.push(("Cost", c.clone()));
        }
        if let Some(p) = &state.price {
            session.push(("Price", usage::rate_words(p)));
        }
        if !state.session.created.is_empty() {
            session.push(("Started", state.session.created.clone()));
        }
        if !state.session.cwd.is_empty() {
            session.push(("Folder", state.session.cwd.clone()));
        }
        ModelFacts {
            name,
            provider,
            effort: effort(state.reasoning),
            detail,
            speeds,
            cost,
            tiles,
            times,
            session,
        }
    }
}

/// The Model tab.
pub(super) fn show(
    ui: &mut Ui,
    input: &InspectorInput<'_>,
    log_open: &mut bool,
    out: &mut Vec<InspectorAction>,
) {
    let state = input.state;
    let facts = ModelFacts::of(state, input.local, input.server, input.memory.as_ref());
    scroll::show(ui, scroll::vertical("inspector-model"), |ui| {
        let t = look(ui).tokens();
        let pad = t.space.sp12;
        ui.add_space(pad);
        ui.horizontal(|ui| {
            ui.add_space(pad);
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - pad).max(0.0));
                ui.spacing_mut().item_spacing.y = pad;
                model_card(ui, input, &facts, out);
                if input.local
                    && let Some(lines) = input.server_log
                {
                    server_log(ui, lines, log_open, out);
                }
                session_card(ui, state, &facts, out);
            });
        });
        ui.add_space(pad);
    });
}

fn muted(ui: &mut Ui, s: &str) {
    let look = look(ui);
    let w = ui.available_width();
    let f = look.numbers_format(Type::Small, look.colors().text_muted);
    super::text_in(ui, s, f, Fit::Wrap(w));
}

fn model_card(
    ui: &mut Ui,
    input: &InspectorInput<'_>,
    facts: &ModelFacts,
    out: &mut Vec<InspectorAction>,
) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    Card::new().padded().show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = t.space.sp8;
        heading(ui, "Model", Type::SmallStrong, c.text_muted);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = t.space.sp8;
            let room = (ui.available_width() * 0.6).max(0.0);
            text(
                ui,
                &facts.name,
                Type::UiStrong,
                c.text_strong,
                Fit::Truncate(room),
            );
            if !facts.provider.is_empty() {
                ui.add(Chip::new(facts.provider.as_str()).quiet());
            }
            if input.local {
                let shown = shown_state(input.server.map(|s| s.state), input.memory.is_some());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    match shown {
                        Some(st) => ui.add(state_chip(st)),
                        None => ui.add(Chip::new(format::UNKNOWN).quiet()),
                    };
                });
            }
        });
        muted(ui, &facts.effort);
        if let Some(d) = &facts.detail {
            muted(ui, d);
        }
        if input.local {
            if let Some(m) = &input.memory {
                match memory_view(m) {
                    MemoryView::Bar(parts) => {
                        ui.add(FitBar::new(parts));
                    }
                    MemoryView::TotalOnly {
                        used_mib,
                        budget_mib,
                    } => {
                        fact(ui, "Memory", &format::memory_of(used_mib, budget_mib));
                    }
                }
            }
            if !facts.speeds.is_empty() {
                muted(ui, &facts.speeds.join(" · "));
            }
            if let Some(line) = input.memory.as_ref().and_then(waiting_line) {
                muted(ui, &line);
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = t.space.sp8;
                if ui
                    .add(Button::new("Open the model manager").small())
                    .clicked()
                {
                    out.push(InspectorAction::OpenModels);
                }
                let live = input
                    .server
                    .is_some_and(|s| matches!(s.state, ServerState::Ready | ServerState::Loading));
                if live {
                    let resp = ui.add(Button::new(names::STOP_MODEL).small().ghost());
                    let model = input.state.model.clone();
                    match ModelsState::stop_question(input.sessions) {
                        None if resp.clicked() => out.push(InspectorAction::StopModel(model)),
                        None => {}
                        // Sessions use it: asks first.
                        Some(q) => {
                            Popover::new(&resp, "Stop the model").show(ui, |ui| {
                                muted(ui, &q);
                                if ui.add(Button::new("Stop").danger().small()).clicked() {
                                    out.push(InspectorAction::StopModel(model));
                                    Popover::close(ui.ctx(), resp.id);
                                }
                            });
                        }
                    }
                }
            });
        } else {
            if let Some(k) = input.key_source {
                muted(ui, k);
            }
            if let Some(cost) = &facts.cost {
                muted(ui, cost);
            }
        }
    });
}

/// A local model's state as the tab says it: the server's, else the model overview's (a
/// running server there is Ready), else not known ("—", never "Stopped"; bug 14).
pub fn shown_state(server: Option<ServerState>, overview_runs: bool) -> Option<ServerState> {
    server.or(overview_runs.then_some(ServerState::Ready))
}

/// A local model's state as a chip, as the model manager draws its states (6.5).
fn state_chip(s: ServerState) -> Chip<'static> {
    let chip = Chip::new(s.word());
    match s {
        ServerState::Ready => chip.ok().glyph(Glyph::RingDot),
        ServerState::Loading => chip.accent().glyph(Glyph::HalfRing),
        ServerState::Failed => chip.err().glyph(Glyph::Cross),
        ServerState::Stopped => chip.quiet(),
    }
}

/// "Server log": its last 50 lines in `code_small` `text_muted` on a `surface` card at most
/// 240 high, and a ghost "Open the log file".
fn server_log(ui: &mut Ui, lines: &[String], open: &mut bool, out: &mut Vec<InspectorAction>) {
    let look = look(ui);
    let c = look.colors();
    let t = look.tokens();
    let (_, shown) = Disclosure::new("Server log", open).show(ui, |ui| {
        let from = lines.len().saturating_sub(LOG_LINES);
        Card::new().padded().show(ui, |ui| {
            let area = egui::ScrollArea::both()
                .id_salt("inspector-server-log")
                .max_height(LOG_MAX_H)
                .stick_to_bottom(true);
            scroll::show(ui, area, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for l in &lines[from..] {
                    text(ui, l, Type::CodeSmall, c.text_muted, Fit::Extend);
                }
            });
        });
        ui.add_space(t.space.sp4);
        ui.add(
            Button::new("Open the log file")
                .small()
                .ghost()
                .icon(Icon::External),
        )
        .clicked()
    });
    if shown == Some(true) {
        out.push(InspectorAction::OpenServerLog);
    }
}

fn session_card(ui: &mut Ui, state: &AppState, facts: &ModelFacts, out: &mut Vec<InspectorAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    Card::new().padded().show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = t.space.sp6;
        heading(ui, "This session", Type::SmallStrong, c.text_muted);
        // Four stat tiles, two by two.
        let gap = t.space.sp8;
        let w = ((ui.available_width() - gap) / 2.0).floor();
        for pair in facts.tiles.chunks(2) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for tile in pair {
                    let resp = ui.add(
                        StatTile::new(tile.label, tile.value.as_deref())
                            .note(tile.note.as_str(), "")
                            .width(w),
                    );
                    if let Some(share) = tile.share {
                        // The cached share: a 4 pt bar in the note's second line.
                        let r = resp.rect.shrink(t.space.sp12);
                        let bar = Rect::from_min_size(
                            pos2(r.left(), r.bottom() - 6.0),
                            vec2(r.width(), 4.0),
                        );
                        let p = ui.painter();
                        p.rect_filled(bar, theme::corner(2.0), c.border);
                        p.rect_filled(
                            Rect::from_min_size(bar.min, vec2(bar.width() * share, 4.0)),
                            theme::corner(2.0),
                            c.ink,
                        );
                    }
                }
            });
        }
        if let Some(times) = &facts.times {
            ui.add_space(t.space.sp4);
            time_bar(ui, times);
        }
        for (label, value) in &facts.session {
            fact(ui, label, value);
        }
        let id = state.session.id.to_string();
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 24.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = t.space.sp8;
                text(ui, "Session id", Type::Small, c.text_muted, Fit::Extend);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(IconButton::new(Icon::Copy, "Copy session id").small())
                        .clicked()
                    {
                        out.push(InspectorAction::Copy(id.clone()));
                    }
                    let room = ui.available_width();
                    text(ui, &id, Type::CodeSmall, c.text, Fit::Truncate(room));
                });
            },
        );
        // Both actions are ghost buttons of the same shape (D2-09).
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = t.space.sp8;
            if ui
                .add(Button::new("Copy resume command").small().ghost())
                .clicked()
            {
                out.push(InspectorAction::Ui(UiAction::CopyResumeCommand(
                    state.session.id.clone(),
                )));
            }
            // This session's drill-down on the Usage screen (6.13).
            if ui.add(Button::new(OPEN_IN_USAGE).small().ghost()).clicked() {
                out.push(InspectorAction::Ui(UiAction::Usage(UsageAction::Open {
                    range: None,
                    session: Some(state.session.id.clone()),
                })));
            }
        });
    });
}

/// Where the time went (D2-09): one 6 pt bar split into reading, writing and tools in the
/// ink ramp, then a legend row each (a swatch, the words and the time).
fn time_bar(ui: &mut Ui, times: &[(&'static str, f64, String); 3]) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    let total: f64 = times.iter().map(|(_, ms, _)| ms.max(0.0)).sum();
    let (rect, _) = ui.allocate_exact_size(vec2(w, TIME_BAR_H), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let r = theme::corner(TIME_BAR_H / 2.0);
        p.rect_filled(rect, r, c.border);
        if total > 0.0 {
            let mut x = rect.left();
            for (i, (_, ms, _)) in times.iter().enumerate() {
                let sw = (rect.width() as f64 * ms.max(0.0) / total) as f32;
                if sw <= 0.0 {
                    continue;
                }
                let sw = sw.max(2.0).min(rect.right() - x);
                p.rect_filled(
                    Rect::from_min_size(pos2(x, rect.top()), vec2(sw, TIME_BAR_H)),
                    r,
                    look.ink_ramp(i),
                );
                x += sw + 1.0;
            }
        }
    }
    let h = look.line(Type::Small);
    for (i, (label, _, words)) in times.iter().enumerate() {
        let (row, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        if ui.is_rect_visible(row) {
            let p = ui.painter();
            let sw = Rect::from_center_size(pos2(row.left() + 4.0, row.center().y), vec2(8.0, 8.0));
            p.rect_filled(sw, theme::corner(2.0), look.ink_ramp(i));
            let n = look.layout(&ctx, *label, Type::Small, c.text_muted, Fit::Extend);
            p.galley(
                pos2(row.left() + 8.0 + t.space.sp8, row.top()),
                n,
                c.text_muted,
            );
            let v = look.layout_numbers(&ctx, words.as_str(), Type::Small, c.text, Fit::Extend);
            p.galley(pos2(row.right() - v.size().x, row.top()), v, c.text);
        }
        let (label, value) = (*label, words.clone());
        resp.widget_info(|| egui::WidgetInfo {
            label: Some(label.to_string()),
            current_text_value: Some(value.clone()),
            ..egui::WidgetInfo::new(egui::Role::ListItem)
        });
    }
}

/// The time bar is 6 high.
const TIME_BAR_H: f32 = 6.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_d8_the_memory_is_its_total_and_no_session_list() {
        let m = ServerMemory {
            used_mib: 8090,
            budget_mib: 10_854,
            parts: None,
            kv: None,
            waiting: None,
        };
        assert_eq!(
            memory_view(&m),
            MemoryView::TotalOnly {
                used_mib: 8090,
                budget_mib: 10_854
            }
        );
        assert_eq!(waiting_line(&m), None);
        let parts = MemoryParts {
            weights: 5530,
            kv_cache: 2150,
            compute: 410,
            budget: 10_854,
        };
        let d8 = ServerMemory {
            parts: Some(parts),
            waiting: Some(1),
            ..m
        };
        assert_eq!(memory_view(&d8), MemoryView::Bar(parts));
        assert_eq!(
            waiting_line(&d8).as_deref(),
            Some("1 other session is waiting for this model")
        );
        assert_eq!(effort(None), "Effort: default");
        // A state nobody reports reads "—", never "Stopped".
        assert_eq!(shown_state(None, false), None);
        assert_eq!(shown_state(None, true), Some(ServerState::Ready));
        assert_eq!(
            shown_state(Some(ServerState::Loading), true),
            Some(ServerState::Loading)
        );
        assert_eq!(effort(Some(ReasoningLevel::XHigh)), "Effort: extra high");
    }
}
