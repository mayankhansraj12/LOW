//! The model manager's Library (plan-frontier 5.4, ui-spec.md 6.5): downloads in progress,
//! then the local models as cards, at least `model_card_min` (280) wide and three across
//! at 880, with an "Add a model" tile last; the folder they are kept in; then the cloud
//! providers, one line each.
//!
//! A card has one action for its state (Run, Stop, Cancel, Try again) and the rest in its
//! `more` menu (Benchmark, Make default, Details, Remove…; D2-10). Its buttons sit at its
//! foot, so the cards of a row are one height; they are read after the title and its chip,
//! before the meta line and the memory bar (the order of `outline-models.txt`). A card's
//! content height is measured as it is drawn and used from the next frame; a change draws
//! once more.

use super::{CARD_PAD, activity, fit_chip, heading, open_details, parts, sessions_using, text};
use crate::ui::UiCache;
use crate::ui::a11y::names;
use crate::ui::frame::Ask;
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::theme::{self, Fit as TextFit, Type, look};
use crate::ui::widgets::{
    Banner, BannerKind, Button, Card, Chip, EmptyState, FitBar, IconButton, LoadSequence,
    MemoryParts, Menu, MenuEntry, MenuItem, Popover,
};
use egui::{
    Align, Id, Layout, Rect, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use low_types::overview::{InstalledModel, RunningServer};
use low_view::app::settings::SettingsAction;
use low_view::app::{
    AppModel, ModelDownload, ModelState, ModelsAction, ModelsState, ModelsTab, UiAction, would_use,
};
use low_view::format;

/// The gap between cards, across and down.
const GRID_GAP: f32 = 12.0;
/// The gap between a card's parts.
const PART_GAP: f32 = 8.0;
/// A small button's height: the foot row of a card.
const BUTTON_H: f32 = 24.0;
/// "Add a model": the only tile that is not a model.
const ADD_A_MODEL: &str = crate::ui::a11y::names::ADD_A_MODEL;

pub fn show(ui: &mut Ui, model: &AppModel, cache: &mut UiCache, out: &mut Vec<UiAction>) {
    let s = &model.models;
    let look = look(ui);
    let c = look.colors();
    let active: Vec<&ModelDownload> = s.active().collect();
    if !active.is_empty() {
        activity::download_card(ui, &active, out);
    }
    let installed = s.overview.as_ref().map_or(&[][..], |o| &o.installed[..]);
    if installed.is_empty() {
        let (mut browse, mut add) = (false, false);
        ui.add(
            EmptyState::new("No local models yet")
                .icon(Icon::Chip)
                .text("Pick one from the catalog. LOW chooses the file that fits this computer.")
                .primary("Browse the catalog", &mut browse)
                .secondary("Add a .gguf file…", &mut add),
        );
        if browse {
            out.push(UiAction::Models(ModelsAction::Tab(ModelsTab::Discover)));
        }
        if add {
            out.push(UiAction::Models(ModelsAction::AddFile));
        }
    } else {
        grid(ui, model, installed, cache, out);
        if let Some(dir) = &s.models_dir {
            text(
                ui,
                &format!("Files are kept in {dir}."),
                Type::Small,
                c.text_muted,
            );
        }
    }
    cloud(ui, s);
}

/// The cards, in rows of equal height, and the "Add a model" tile.
fn grid(
    ui: &mut Ui,
    model: &AppModel,
    installed: &[InstalledModel],
    cache: &mut UiCache,
    out: &mut Vec<UiAction>,
) {
    let look = look(ui);
    let w = ui.available_width();
    let min = look.tokens().layout.model_card_min;
    let cols = (((w + GRID_GAP) / (min + GRID_GAP)).floor() as usize).clamp(1, 3);
    let cw = ((w - GRID_GAP * (cols - 1) as f32) / cols as f32).floor();
    let s = &model.models;
    let running = s.overview.as_ref().map_or(&[][..], |o| &o.running[..]);
    let low_memory = look.low_memory;
    // Every model, then the tile (`None`).
    let cells: Vec<Option<&InstalledModel>> = installed
        .iter()
        .map(Some)
        .chain(std::iter::once(None))
        .collect();
    let saved = ui.spacing().item_spacing;
    for row in cells.chunks(cols) {
        let warnings: Vec<Option<String>> = row
            .iter()
            .map(|m| m.and_then(|m| s.leaves_little(m)).filter(|_| low_memory))
            .collect();
        let banner_h: Vec<f32> = warnings
            .iter()
            .map(|w| w.as_ref().map_or(0.0, |w| banner_height(ui, w, cw)))
            .collect();
        let card_h: Vec<f32> = row
            .iter()
            .map(|m| m.map_or(0.0, |m| card_height(ui, cw, &m.id)))
            .collect();
        let row_h = banner_h
            .iter()
            .zip(&card_h)
            .map(|(b, c)| b + c)
            .fold(0.0, f32::max)
            .max(card_height(ui, cw, ""));
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing = vec2(GRID_GAP, 0.0);
            for (k, m) in row.iter().enumerate() {
                ui.allocate_ui_with_layout(vec2(cw, row_h), Layout::top_down(Align::Min), |ui| {
                    ui.set_min_size(vec2(cw, row_h));
                    ui.spacing_mut().item_spacing = saved;
                    match m {
                        Some(m) => {
                            if let Some(w) = &warnings[k] {
                                // On top of its card, no gap (10.3, 12.7).
                                ui.add(Banner::new(BannerKind::Warning, w.as_str()));
                                ui.add_space(-ui.spacing().item_spacing.y);
                            }
                            let server = running.iter().find(|r| r.model == m.id);
                            let h = row_h - banner_h[k];
                            model_card(ui, model, m, server, h, cache, out);
                        }
                        None => {
                            if add_tile(ui, row_h) {
                                super::hf::open(cache.get::<super::ModelsUi>(), true);
                            }
                        }
                    }
                });
            }
        });
        ui.add_space(GRID_GAP - saved.y);
    }
}

fn banner_height(ui: &Ui, words: &str, w: f32) -> f32 {
    // A warning banner: its words wrapped inside the padding, at least one control high.
    let look = look(ui);
    let g = look.layout(
        ui.ctx(),
        words,
        Type::Ui,
        look.colors().text,
        TextFit::Wrap((w - 56.0).max(40.0)),
    );
    (g.size().y + 2.0 * look.tokens().space.sp12).max(look.size.control)
        - ui.spacing().item_spacing.y
}

/// The id under which a card's measured content height is kept.
fn measure_id(id: &str) -> Id {
    Id::unique(("low-model-card-content", id))
}

/// A card's height: its padding, the title row, the content as measured last frame (a
/// guess before), and the foot row of buttons. With an empty id, the least a card is.
fn card_height(ui: &Ui, _w: f32, id: &str) -> f32 {
    let look = look(ui);
    let title = look
        .line(Type::Subheading)
        .max(look.tokens().size.fixed.chip);
    let guess = look.line(Type::Small) + PART_GAP + 3.0 * look.line(Type::Small);
    let content: f32 = if id.is_empty() {
        guess
    } else {
        ui.ctx()
            .data(|d| d.get_temp(measure_id(id)))
            .unwrap_or(guess)
    };
    2.0 * CARD_PAD + title + PART_GAP + content + PART_GAP + BUTTON_H
}

/// The one action of a card's state, and the rest in its menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Do {
    Run,
    Stop,
    Cancel,
    TryAgain,
    Benchmark,
    MakeDefault,
    Details,
    Remove,
}

impl Do {
    fn label(self) -> &'static str {
        match self {
            Do::Run => "Run",
            Do::Stop => "Stop",
            Do::Cancel => "Cancel",
            Do::TryAgain => "Try again",
            Do::Benchmark => "Benchmark",
            Do::MakeDefault => "Make default",
            Do::Details => "Details",
            Do::Remove => "Remove\u{2026}",
        }
    }
}

/// What a card offers in each state (D2-10): the button, then the menu.
fn actions(state: &ModelState, default: bool) -> (Do, Vec<Do>) {
    let make_default = (!default).then_some(Do::MakeDefault);
    match state {
        ModelState::Running => (
            Do::Stop,
            [Some(Do::Benchmark), Some(Do::Details), make_default]
                .into_iter()
                .flatten()
                .collect(),
        ),
        ModelState::Stopped => (
            Do::Run,
            [
                Some(Do::Benchmark),
                make_default,
                Some(Do::Details),
                Some(Do::Remove),
            ]
            .into_iter()
            .flatten()
            .collect(),
        ),
        ModelState::Loading => (Do::Cancel, vec![Do::Details]),
        ModelState::Failed(_) => (Do::TryAgain, vec![Do::Details, Do::Remove]),
    }
}

/// A local model's card, `h` high: a group named by the model's id (8.3).
fn model_card(
    ui: &mut Ui,
    model: &AppModel,
    m: &InstalledModel,
    server: Option<&RunningServer>,
    h: f32,
    cache: &mut UiCache,
    out: &mut Vec<UiAction>,
) {
    crate::ui::widgets::group(ui, &m.id, |ui| {
        card_body(ui, model, m, server, h, cache, out);
    });
}

fn card_body(
    ui: &mut Ui,
    model: &AppModel,
    m: &InstalledModel,
    server: Option<&RunningServer>,
    h: f32,
    cache: &mut UiCache,
    out: &mut Vec<UiAction>,
) {
    let s = &model.models;
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    ui.painter().rect(
        rect,
        theme::corner(t.radius.md),
        c.surface,
        Stroke::new(t.stroke.hairline, c.border_subtle),
        StrokeKind::Inside,
    );
    let inner = rect.shrink(CARD_PAD);
    let state = s.state_of(&m.id);
    let users = sessions_using(model, &m.id);
    let default = s.is_default(m);

    // The title row: the id, and the state's chip (a stopped model's fit).
    let title_h = look
        .line(Type::Subheading)
        .max(look.tokens().size.fixed.chip);
    let title = Rect::from_min_size(inner.min, vec2(inner.width(), title_h));
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(title)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            text(ui, &m.id, Type::Subheading, c.text_strong);
            match &state {
                ModelState::Running => {
                    ui.add(Chip::new("Running").ok().glyph(Glyph::RingDot));
                }
                ModelState::Loading => {
                    ui.add(Chip::new("Loading").accent().glyph(Glyph::HalfRing));
                }
                ModelState::Failed(_) => {
                    ui.add(Chip::new("Could not load").err());
                }
                ModelState::Stopped => {
                    ui.add(fit_chip(m.fit));
                }
            }
        },
    );

    // The foot row: the state's action and the menu, read before the content.
    let foot = Rect::from_min_max(pos2(inner.left(), inner.bottom() - BUTTON_H), inner.max);
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(foot)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| buttons(ui, model, m, &state, default, users.len(), cache, out),
    );

    // The content: the meta line, the bar, what it is doing.
    let content = Rect::from_min_max(
        pos2(inner.left(), title.bottom() + PART_GAP),
        pos2(inner.right(), foot.top() - PART_GAP),
    );
    let used = ui
        .scope_builder(
            UiBuilder::new()
                .max_rect(content)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                ui.spacing_mut().item_spacing.y = PART_GAP;
                ui.set_width(content.width());
                card_content(ui, model, m, server, &state, default, users.len());
            },
        )
        .response
        .rect
        .height();
    let id = measure_id(&m.id);
    let was: Option<f32> = ui.ctx().data(|d| d.get_temp(id));
    if was.is_none_or(|h| (h - used).abs() > 0.5) {
        ui.ctx().data_mut(|d| d.insert_temp(id, used));
        ui.ctx().request_repaint();
    }
}

#[allow(clippy::too_many_arguments)]
fn buttons(
    ui: &mut Ui,
    model: &AppModel,
    m: &InstalledModel,
    state: &ModelState,
    default: bool,
    sessions: usize,
    cache: &mut UiCache,
    out: &mut Vec<UiAction>,
) {
    let s = &model.models;
    let look = look(ui);
    let c = look.colors();
    let (main, more) = actions(state, default);
    let button = match main {
        Do::Run => Button::new(main.label()).primary().small().icon(Icon::Play),
        Do::Stop => Button::new(main.label()).small().icon(Icon::Stop),
        _ => Button::new(main.label()).small(),
    };
    let resp = ui.add(button);
    let id = m.id.clone();
    match main {
        // Stop on a model that sessions use asks first.
        Do::Stop | Do::Cancel if sessions > 0 => {
            Popover::new(&resp, "Stop the model").show(ui, |ui| {
                let q = ModelsState::stop_question(sessions).unwrap_or_default();
                super::wrapped(ui, &q, Type::Ui, c.text);
                if ui.add(Button::new("Stop").danger().small()).clicked() {
                    out.push(UiAction::Models(ModelsAction::Stop(id.clone())));
                    Popover::close(ui.ctx(), resp.id);
                }
            });
        }
        Do::Stop | Do::Cancel if resp.clicked() => {
            out.push(UiAction::Models(ModelsAction::Stop(id.clone())))
        }
        Do::Run | Do::TryAgain if resp.clicked() => {
            out.push(UiAction::Models(ModelsAction::Run(id.clone())))
        }
        _ => {}
    }
    let benching = s.benching(&m.id);
    // The menu's entries, and what each does (`None`: a separator).
    let mut entries: Vec<MenuEntry> = Vec::new();
    let mut does: Vec<Option<Do>> = Vec::new();
    for d in &more {
        if *d == Do::Remove {
            entries.push(MenuEntry::Separator);
            does.push(None);
        }
        entries.push(MenuEntry::Item(match d {
            Do::Benchmark if benching => MenuItem::new(d.label()).disabled("Measuring"),
            Do::Benchmark => MenuItem::new(d.label())
                .description("Measure how fast it reads and writes on this computer"),
            Do::Remove => MenuItem::new(d.label()).destructive(),
            _ => MenuItem::new(d.label()),
        }));
        does.push(Some(*d));
    }
    let menu = ui.add(
        IconButton::new(Icon::More, names::MORE_ACTIONS)
            .menu()
            .small(),
    );
    let chosen = Menu::new(&entries)
        .name(names::MORE_ACTIONS)
        .show(ui, &menu)
        .and_then(|k| does.get(k).copied().flatten());
    match chosen {
        Some(Do::Benchmark) => out.push(UiAction::Models(ModelsAction::bench(&m.id))),
        // Through Settings, which says what it did and offers it to the session on screen.
        Some(Do::MakeDefault) => out.push(UiAction::Settings(SettingsAction::MakeDefault(
            m.model.clone(),
        ))),
        Some(Do::Details) => open_details(cache, &m.id),
        // The confirming dialog removes it (6.5).
        Some(Do::Remove) => crate::ui::frame::ask(
            cache,
            Ask::RemoveModel {
                id: m.id.clone(),
                size: format::bytes(m.bytes),
            },
        ),
        _ => {}
    }
}

fn card_content(
    ui: &mut Ui,
    model: &AppModel,
    m: &InstalledModel,
    server: Option<&RunningServer>,
    state: &ModelState,
    default: bool,
    sessions: usize,
) {
    let s = &model.models;
    let look = look(ui);
    let c = look.colors();
    let mut meta = ModelsState::card_meta(m, server);
    if default {
        meta.push_str(" · default");
    }
    text(ui, &meta, Type::Small, c.text_muted);
    match state {
        ModelState::Loading => {
            if let Some(mut view) = s.load_view_of(&m.id, model.now) {
                let plan = m.plan.as_ref();
                if view.parts.is_none() {
                    view.parts = plan.map(|p| low_types::LoadParts {
                        weights_mib: p.weights_mib,
                        kv_mib: p.kv_mib,
                        compute_mib: p.compute_mib,
                    });
                }
                let budget = plan
                    .map(|p| p.budget_mib)
                    .or(s.overview.as_ref().map(|o| o.machine.budget_mb))
                    .unwrap_or(0);
                let filled = view.filled_parts();
                let mut l = LoadSequence::of(view).unnamed();
                if let Some(f) = filled.filter(|_| budget > 0) {
                    l = l.memory(MemoryParts {
                        weights: f.weights_mib,
                        kv_cache: f.kv_mib,
                        compute: f.compute_mib,
                        budget,
                    });
                }
                l.show(ui);
            }
        }
        ModelState::Running => {
            let plan = server.and_then(|r| r.memory.as_ref()).or(m.plan.as_ref());
            if let Some(p) = plan {
                ui.add(FitBar::new(parts(p)).compact());
            }
            for line in s.card_facts(&m.id, sessions) {
                text(ui, &line, Type::Small, c.text_muted);
            }
        }
        ModelState::Stopped => {
            // The thin plan bar, with what it would use (5.10).
            if let (Some(p), Some(words)) = (&m.plan, would_use(m)) {
                ui.add(FitBar::plan(parts(p), &words));
            }
        }
        ModelState::Failed(e) => {
            super::wrapped(ui, e, Type::Small, c.error);
        }
    }
}

/// "Add a model": a tile the height of its row, which opens "Add a model from Hugging
/// Face" (as the Mac app's does). True when it was clicked.
fn add_tile(ui: &mut Ui, h: f32) -> bool {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let fill = if resp.is_pointer_button_down_on() {
        c.pressed
    } else if resp.hovered() {
        c.hover
    } else {
        c.control
    };
    let r = theme::corner(t.radius.md);
    ui.painter().rect_filled(rect, r, fill);
    let icon = t.size.fixed.icon_lg;
    let g = look.layout(
        ui.ctx(),
        ADD_A_MODEL,
        Type::UiMedium,
        c.text,
        TextFit::Extend,
    );
    let total = icon + t.space.sp8 + g.size().y;
    let top = rect.center().y - total / 2.0;
    icons::paint(
        ui.painter(),
        Icon::Plus,
        pos2(rect.center().x, top + icon / 2.0),
        icon,
        c.text_muted,
    );
    ui.painter().galley(
        pos2(rect.center().x - g.size().x / 2.0, top + icon + t.space.sp8),
        g,
        c.text,
    );
    if resp.has_focus() && theme::focus_visible(ui.ctx()) {
        ui.painter().rect_stroke(
            rect.shrink(t.stroke.focus_offset),
            r,
            Stroke::new(t.stroke.focus, c.accent),
            StrokeKind::Inside,
        );
    }
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, ADD_A_MODEL));
    resp.clicked()
}

/// The cloud providers: one line each, with its default model when it is theirs.
fn cloud(ui: &mut Ui, s: &ModelsState) {
    let lines = s.cloud_lines();
    if lines.is_empty() {
        return;
    }
    let look = look(ui);
    let c = look.colors();
    heading(ui, "Cloud");
    ui.add_space(-ui.spacing().item_spacing.y / 2.0);
    Card::new().show(ui, |ui| {
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                Card::separator(ui);
            }
            crate::ui::widgets::group(ui, &line.group, |ui| {
                let row_h = look.size.row.max(36.0);
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
                let mut row = ui.new_child(
                    UiBuilder::new()
                        .max_rect(rect.shrink2(vec2(CARD_PAD, 0.0)))
                        .layout(Layout::left_to_right(Align::Center)),
                );
                super::icon(&mut row, Icon::Cloud, c.text_muted);
                text(&mut row, &line.words(), Type::Ui, c.text);
                if let Some(d) = &line.default {
                    row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        text(ui, &format!("default: {d}"), Type::Small, c.text_muted);
                    });
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_action_per_state_and_the_rest_in_the_menu() {
        let (main, more) = actions(&ModelState::Running, true);
        assert_eq!(main, Do::Stop);
        assert_eq!(more, [Do::Benchmark, Do::Details]);
        let (main, more) = actions(&ModelState::Stopped, false);
        assert_eq!(main, Do::Run);
        assert_eq!(
            more,
            [Do::Benchmark, Do::MakeDefault, Do::Details, Do::Remove]
        );
        assert_eq!(actions(&ModelState::Loading, false).0, Do::Cancel);
        let (main, more) = actions(&ModelState::Failed("x".into()), true);
        assert_eq!(main, Do::TryAgain);
        assert_eq!(more, [Do::Details, Do::Remove]);
    }
}
