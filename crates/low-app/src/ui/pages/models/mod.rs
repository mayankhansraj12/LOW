//! The model manager (ui-spec.md 6.5): Installed, Catalog, Downloads and Running, under a
//! page head with the four views, each starting with the machine card.
//!
//! [`models_page`] draws [`low_view::app::ModelsState`] and reports what the user did as
//! [`UiAction::Models`]; it never changes the model. The route that shows it, and the
//! keys that open and leave it, belong to the shell.

pub mod catalog;
pub mod downloads;
pub mod installed;
pub mod running;

use crate::ui::UiCache;
use crate::ui::a11y::names;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, Type, look};
use crate::ui::widgets::{
    Banner, BannerKind, Button, Chip, FitBar, FitChip, IconButton, MemoryParts, Popover, Segment,
    Segmented, Spinner, scroll,
};
use egui::{Color32, Frame, Margin, RichText, Stroke, Ui};
use low_types::overview::{Fit, InstalledModel, MemoryPlan, RunningServer};
use low_view::app::settings::SettingsAction;
use low_view::app::{
    AppModel, ModelState, ModelsAction, ModelsState, ModelsTab, UiAction, machine_line, would_use,
};
use low_view::format;

/// The accessible name of the view switch.
pub const VIEW_SWITCH: &str = names::LOCAL_MODELS_VIEW;

/// The page body's padding and the gap between blocks (6.5).
const BODY_PAD: f32 = 24.0;
const BLOCK_GAP: f32 = 16.0;
/// A model card's padding and the gap between its parts.
const CARD_PAD: f32 = 16.0;
const CARD_GAP: f32 = 12.0;

/// The model manager: the page head, then the view on screen.
pub fn models_page(ui: &mut Ui, model: &AppModel, cache: &mut UiCache, out: &mut Vec<UiAction>) {
    let s = &model.models;
    // The first time the page is drawn, it asks for what it shows.
    if s.overview.is_none() && !s.loading && s.error.is_none() {
        out.push(UiAction::Models(ModelsAction::Load));
    }
    let look = look(ui);
    let c = look.colors();
    egui::Panel::top("models-head")
        .exact_size(look.size.header)
        .frame(
            Frame::new()
                .fill(c.background)
                .inner_margin(Margin::symmetric(look.tokens().space.sp8 as i8, 0)),
        )
        .show(ui, |ui| head(ui, model, out));
    egui::CentralPanel::default()
        .frame(Frame::new().fill(c.background))
        .show(ui, |ui| {
            scroll::show(ui, scroll::vertical("models-body"), |ui| {
                body(ui, model, cache, out);
            });
        });
}

fn head(ui: &mut Ui, model: &AppModel, out: &mut Vec<UiAction>) {
    let s = &model.models;
    ui.horizontal_centered(|ui| {
        if ui
            .add(
                IconButton::new(Icon::Sidebar, names::SIDEBAR)
                    .toggled(model.layout.sidebar.visible),
            )
            .clicked()
        {
            out.push(UiAction::ToggleSidebar);
        }
        let look = look(ui);
        let title = text(
            ui,
            "Local models",
            Type::Subheading,
            look.colors().text_strong,
        );
        title.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, true, "Local models"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let counts = s.counts();
            let segments: Vec<Segment> = ModelsTab::ALL
                .iter()
                .zip(counts)
                .map(|(t, n)| match n {
                    Some(n) if *t != ModelsTab::Catalog => Segment::new(t.label()).count(n),
                    _ => Segment::new(t.label()),
                })
                .collect();
            let mut i = s.tab.index();
            ui.add(Segmented::new(VIEW_SWITCH, &mut i, segments));
            if i != s.tab.index() {
                out.push(UiAction::Models(ModelsAction::Tab(ModelsTab::from_index(
                    i,
                ))));
            }
        });
    });
}

fn body(ui: &mut Ui, model: &AppModel, cache: &mut UiCache, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let column = look.tokens().layout.page_column;
    let w = ui.available_width();
    let inner = (w - 2.0 * BODY_PAD).clamp(0.0, column);
    let side = ((w - inner) / 2.0).max(0.0);
    let gap_x = ui.spacing().item_spacing.x;
    Frame::new()
        .inner_margin(Margin::symmetric(0, BODY_PAD as i8))
        .show(ui, |ui| {
            // Centred: the margin is too wide for a frame's.
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(side);
                ui.vertical(|ui| {
                    ui.set_width(inner);
                    ui.spacing_mut().item_spacing.x = gap_x;
                    ui.spacing_mut().item_spacing.y = BLOCK_GAP;
                    machine_card(ui, &model.models, out);
                    match model.models.tab {
                        ModelsTab::Installed => installed::show(ui, model, cache, out),
                        ModelsTab::Catalog => catalog::show(ui, &model.models, out),
                        ModelsTab::Downloads => downloads::show(ui, &model.models, out),
                        ModelsTab::Running => running::show(ui, model, out),
                    }
                });
            });
        });
}

/// The machine card, on every view: what this computer has for models, and "Check again".
/// While probing, the spinner and "Looking at this computer"; with no llama.cpp, a warning
/// banner instead.
fn machine_card(ui: &mut Ui, s: &ModelsState, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let c = look.colors();
    if let Some(e) = &s.error {
        let mut again = false;
        ui.add(
            Banner::new(
                BannerKind::Error,
                format!("Could not look at this computer: {e}"),
            )
            .button("Check again", &mut again),
        );
        if again {
            out.push(UiAction::Models(ModelsAction::Load));
        }
        return;
    }
    if let Some(o) = &s.overview
        && o.machine.server_binary.is_none()
        && !s.loading
    {
        // ui-spec.md 6.11: "How to install" copies the command onboarding shows,
        // "Locate…" picks the program; the overview is read again once it is set.
        let (mut install, mut locate) = (false, false);
        ui.add(
            Banner::new(BannerKind::Warning, crate::ui::problems::LLAMA_MISSING)
                .button("How to install", &mut install)
                .button("Locate\u{2026}", &mut locate),
        );
        if install {
            out.push(UiAction::Copy {
                text: low_core::setup::install_command().to_string(),
                said: "Copied the install command".into(),
            });
        }
        if locate {
            out.push(UiAction::Onboarding(
                low_view::app::OnboardingAction::LocateServer,
            ));
        }
        return;
    }
    card(ui, |ui| {
        ui.horizontal(|ui| {
            icon(ui, Icon::Chip, c.text_muted);
            if s.loading || s.overview.is_none() {
                ui.add(Spinner::row());
                text(ui, "Looking at this computer", Type::Ui, c.text_muted);
                return;
            }
            // A group for its words (8.3); "Check again" is read after it.
            crate::ui::widgets::group(ui, names::THIS_COMPUTER, |ui| {
                ui.horizontal(|ui| {
                    text(ui, names::THIS_COMPUTER, Type::UiMedium, c.text_strong);
                    if let Some(o) = &s.overview {
                        text(ui, &machine_line(o), Type::Ui, c.text_muted);
                    }
                });
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        Button::new("Check again")
                            .ghost()
                            .small()
                            .icon(Icon::Refresh),
                    )
                    .clicked()
                {
                    out.push(UiAction::Models(ModelsAction::Load));
                }
            });
        });
    });
}

/// A card padded by 16 (model cards, the machine card).
pub(crate) fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    Frame::new()
        .fill(c.surface)
        .stroke(Stroke::new(t.stroke.hairline, c.border_subtle))
        .corner_radius(theme::corner(t.radius.md))
        .inner_margin(Margin::same(CARD_PAD as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = CARD_GAP;
            add(ui)
        })
        .inner
}

/// Buttons at the right of a row, added in reading order so Tab and screen readers meet
/// them as they are seen.
pub(crate) fn buttons_right(ui: &mut Ui, buttons: Vec<Button<'_>>) -> Vec<egui::Response> {
    let gap = ui.spacing().item_spacing.x;
    let total = buttons.iter().map(|b| b.width(ui)).sum::<f32>()
        + gap * buttons.len().saturating_sub(1) as f32;
    let room = ui.available_width() - total;
    if room > 0.0 {
        ui.add_space(room);
    }
    buttons.into_iter().map(|b| ui.add(b)).collect()
}

/// Text in a step of the type scale.
pub(crate) fn text(ui: &mut Ui, s: &str, ty: Type, color: Color32) -> egui::Response {
    let look = look(ui);
    ui.add(
        egui::Label::new(RichText::new(s).font(look.font(ty)).color(color))
            .selectable(false)
            .truncate(),
    )
}

/// Text that wraps.
pub(crate) fn wrapped(ui: &mut Ui, s: &str, ty: Type, color: Color32) -> egui::Response {
    let look = look(ui);
    ui.add(
        egui::Label::new(RichText::new(s).font(look.font(ty)).color(color))
            .selectable(false)
            .wrap(),
    )
}

/// An icon at 16, in a space of its own.
pub(crate) fn icon(ui: &mut Ui, mark: impl Into<icons::Mark>, color: Color32) {
    let look = look(ui);
    let size = look.tokens().size.fixed.icon;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    icons::paint(ui.painter(), mark, rect.center(), size, color);
}

/// A section heading of the Running view.
pub(crate) fn heading(ui: &mut Ui, s: &str) {
    let look = look(ui);
    text(ui, s, Type::Subheading, look.colors().text_strong);
}

/// The fit planner's verdict as a chip (5.10).
pub fn fit_chip(fit: Fit) -> FitChip {
    match fit {
        Fit::Fits => FitChip::Fits,
        Fit::Tight => FitChip::Tight,
        Fit::NoFit => FitChip::TooBig,
        Fit::Unknown => FitChip::Unknown,
    }
}

/// A plan's parts for the fit bar.
pub fn parts(p: &MemoryPlan) -> MemoryParts {
    MemoryParts {
        weights: p.weights_mib,
        kv_cache: p.kv_mib,
        compute: p.compute_mib,
        budget: p.budget_mib,
    }
}

/// The open sessions that run on a local model: `(project, id)`, live ones only.
pub(crate) fn sessions_using<'a>(model: &'a AppModel, id: &str) -> Vec<&'a low_view::app::OpenRow> {
    ModelsState::sessions_using(model, id)
}

/// A local model's card (Installed and Running): title row with chips and buttons, the
/// meta line, the fit bar, and for a running model what it is doing. It is a group named
/// by the model's id (8.3), and reads the chips, the memory bar, then the buttons.
/// Returns whether "Remove…" was pressed: the caller asks first.
pub(crate) fn model_card(
    ui: &mut Ui,
    model: &AppModel,
    m: &InstalledModel,
    server: Option<&RunningServer>,
    details: bool,
    out: &mut Vec<UiAction>,
) -> bool {
    crate::ui::widgets::group(ui, &m.id, |ui| {
        model_card_body(ui, model, m, server, details, out)
    })
}

fn model_card_body(
    ui: &mut Ui,
    model: &AppModel,
    m: &InstalledModel,
    server: Option<&RunningServer>,
    details: bool,
    out: &mut Vec<UiAction>,
) -> bool {
    let mut remove = false;
    let s = &model.models;
    let look = look(ui);
    let c = look.colors();
    let state = s.state_of(&m.id);
    let users = sessions_using(model, &m.id);
    // "Make default" goes through Settings, which says what it did and offers it to the
    // session on screen.
    let push = |out: &mut Vec<UiAction>, a: ModelsAction| {
        out.push(match a {
            ModelsAction::MakeDefault(m) => UiAction::Settings(SettingsAction::MakeDefault(m)),
            a => UiAction::Models(a),
        })
    };
    card(ui, |ui| {
        let bar_slot = ui
            .horizontal(|ui| {
                text(ui, &m.id, Type::Subheading, c.text_strong);
                match &state {
                    ModelState::Running => {
                        ui.add(Chip::new("Running").ok().glyph(icons::Glyph::RingDot));
                    }
                    ModelState::Loading => {
                        ui.add(Chip::new("Loading").accent().glyph(icons::Glyph::HalfRing));
                    }
                    ModelState::Failed(_) => {
                        ui.add(Chip::new("Could not load").err());
                    }
                    ModelState::Stopped => {}
                }
                if s.is_default(m) {
                    ui.add(Chip::new("Default").quiet());
                }
                if state == ModelState::Stopped {
                    ui.add(fit_chip(m.fit));
                }
                // The memory bar is drawn under the row, and read before its buttons.
                let bar_slot = ui.new_child(egui::UiBuilder::new().id_salt("memory"));
                // Buttons at the right, in reading order (6.5's table). Benchmark measures
                // the model's speeds, waiting for a session's turn to end first; the button
                // shows the spinner meanwhile.
                let benching = s.benching(&m.id);
                let bench = || {
                    (
                        Button::new("Benchmark")
                            .small()
                            .loading(benching)
                            .enabled(!benching)
                            .tooltip(
                                "Measure how fast this model reads and writes on this computer",
                            ),
                        Some(ModelsAction::bench(&m.id)),
                    )
                };
                let mut buttons: Vec<(Button, Option<ModelsAction>)> = Vec::new();
                match &state {
                    ModelState::Running => {
                        let stop = users.is_empty().then(|| ModelsAction::Stop(m.id.clone()));
                        buttons.push((Button::new("Stop").small().icon(Icon::Stop), stop));
                        buttons.push(bench());
                        if details {
                            buttons.push((
                                Button::new("Details").small().icon(Icon::ChevronRight),
                                Some(ModelsAction::Tab(ModelsTab::Running)),
                            ));
                        }
                    }
                    ModelState::Stopped => {
                        buttons.push((
                            Button::new("Run").primary().small().icon(Icon::Play),
                            Some(ModelsAction::Run(m.id.clone())),
                        ));
                        buttons.push(bench());
                        if !s.is_default(m) {
                            buttons.push((
                                Button::new("Make default").ghost().small(),
                                Some(ModelsAction::MakeDefault(m.model.clone())),
                            ));
                        }
                        // The confirming dialog removes it (6.5).
                        buttons.push((
                            Button::new("Remove\u{2026}").ghost().danger().small(),
                            Some(ModelsAction::RemoveModel(m.id.clone())),
                        ));
                    }
                    ModelState::Loading => {}
                    ModelState::Failed(_) => buttons.push((
                        Button::new("Try again").small(),
                        Some(ModelsAction::Run(m.id.clone())),
                    )),
                }
                let (widgets, actions): (Vec<Button>, Vec<Option<ModelsAction>>) =
                    buttons.into_iter().unzip();
                let responses = buttons_right(ui, widgets);
                for (resp, action) in responses.iter().zip(actions) {
                    match action {
                        Some(ModelsAction::RemoveModel(_)) if resp.clicked() => remove = true,
                        Some(a) if resp.clicked() => push(out, a),
                        Some(_) => {}
                        // Stop on a model that sessions use asks first.
                        None => {
                            Popover::new(resp, "Stop the model").show(ui, |ui| {
                                let q = ModelsState::stop_question(users.len()).unwrap_or_default();
                                wrapped(ui, &q, Type::Ui, c.text);
                                if ui.add(Button::new("Stop").danger().small()).clicked() {
                                    push(out, ModelsAction::Stop(m.id.clone()));
                                    Popover::close(ui.ctx(), resp.id);
                                }
                            });
                        }
                    }
                }
                bar_slot
            })
            .inner;
        // The meta line: the file, its size on disk, then what it runs with or would use.
        let file = std::path::Path::new(&m.path)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_else(|| m.path.clone());
        let mut meta = vec![file, format!("{} on disk", format::bytes(m.bytes))];
        match (&state, server) {
            (ModelState::Running, Some(r)) => {
                meta.push(format!("port {}", r.port));
                if let Some(ctx) = r.ctx {
                    meta.push(format!("{} context", low_view::app::ctx_k(ctx)));
                }
            }
            (ModelState::Failed(e), _) => meta.push(e.clone()),
            _ => {}
        }
        text(ui, &meta.join(" · "), Type::Small, c.text_muted);
        // A stopped model's plan: the thin bar with what it would use (5.10); a running
        // model's: the memory it was started with.
        let mut bar_slot = bar_slot;
        let mut bar = |ui: &mut Ui, bar: FitBar<'_>| {
            let at = ui.available_rect_before_wrap();
            let r = bar_slot
                .new_child(egui::UiBuilder::new().max_rect(at))
                .add(bar);
            ui.allocate_exact_size(
                egui::vec2(at.width(), r.rect.height()),
                egui::Sense::hover(),
            );
        };
        let running_plan = server.and_then(|r| r.memory.as_ref()).or(m.plan.as_ref());
        if state == ModelState::Stopped
            && let (Some(p), Some(w)) = (&m.plan, would_use(m))
        {
            bar(ui, FitBar::plan(parts(p), &w));
        } else if state == ModelState::Running
            && let Some(p) = running_plan
        {
            bar(ui, FitBar::new(parts(p)));
        }
        let (reads, writes) = s.speeds(&m.id);
        if state == ModelState::Running
            && (!users.is_empty() || reads.is_some() || writes.is_some())
        {
            facts(ui, reads, writes, users.len(), s.waiting_for(&m.id));
        }
    });
    remove
}

/// A running model's facts under a line (6.5): its reading and writing speeds as
/// Benchmark measured them, and the sessions that use it and wait for it.
fn facts(ui: &mut Ui, reads: Option<f32>, writes: Option<f32>, sessions: usize, waiting: usize) {
    let look = look(ui);
    let c = look.colors();
    crate::ui::widgets::Card::separator(ui);
    let mut shown: Vec<(&str, String)> = Vec::new();
    if let Some(r) = reads {
        shown.push(("Reads", format::speed(r)));
    }
    if let Some(w) = writes {
        shown.push(("Writes", format::speed(w)));
    }
    if sessions > 0 {
        let n = match waiting {
            0 => sessions.to_string(),
            w => format!("{sessions} · {w} waiting"),
        };
        shown.push(("Sessions", n));
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = look.tokens().space.sp24;
        for (label, value) in shown {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                text(ui, label, Type::Micro, c.text_muted);
                text(ui, &value, Type::UiMedium, c.text);
            });
        }
    });
}
