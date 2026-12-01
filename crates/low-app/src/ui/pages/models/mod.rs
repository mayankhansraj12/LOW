//! The model manager (ui-spec.md 6.5, plan-frontier 5.4): Library, Discover and Activity,
//! under a page head with the three views, each starting with the machine line.
//!
//! [`models_page`] draws [`low_view::app::ModelsState`] and reports what the user did as
//! [`UiAction::Models`]; it never changes the model. What only this page knows (the open
//! detail panel, Discover's filters and search) is in its [`ModelsUi`] of the screens'
//! cache. The route that shows it, and the keys that open and leave it, belong to the
//! shell.

pub mod activity;
pub mod catalog;
pub mod detail;
pub mod hf;
pub mod library;

use crate::ui::UiCache;
use crate::ui::a11y::names;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, Type, look};
use crate::ui::widgets::fitbar::MemoryRail;
use crate::ui::widgets::{
    Banner, BannerKind, Button, FitChip, IconButton, MemoryParts, Segment, Segmented, Spinner,
    scroll,
};
use egui::{Color32, Frame, Margin, Rect, RichText, Stroke, Ui, pos2, vec2};
use low_types::overview::{Fit, MemoryPlan};
use low_view::app::{AppModel, ModelsAction, ModelsState, ModelsTab, UiAction};

/// The accessible name of the view switch.
pub const VIEW_SWITCH: &str = names::LOCAL_MODELS_VIEW;

/// The page body's padding and the gap between blocks (6.5).
const BODY_PAD: f32 = 24.0;
const BLOCK_GAP: f32 = 16.0;
/// A model card's padding and the gap between its parts.
pub(crate) const CARD_PAD: f32 = 16.0;
const CARD_GAP: f32 = 12.0;
/// The machine line's memory rail is at most this wide.
const RAIL_W: f32 = 320.0;

/// What the model manager keeps between frames that the app's model does not: the open
/// detail panel and Discover's filters and words.
#[derive(Default)]
pub struct ModelsUi {
    /// The local model whose detail panel is open.
    pub detail: Option<String>,
    /// The panel's context size once moved: the size, when it last moved (app seconds),
    /// and whether the plan was asked for it.
    pub ctx: Option<(u32, f64, bool)>,
    /// Discover's filter chips that are on, by key (`ModelsState::FILTERS`).
    pub filters: Vec<&'static str>,
    /// Discover's search field.
    pub query: String,
    /// "Add a model from Hugging Face", while it is open.
    pub hf: Option<hf::HfDialog>,
}

/// Open a local model's detail panel (a card's "Details", the captures).
pub fn open_details(cache: &mut UiCache, id: &str) {
    let ui = cache.get::<ModelsUi>();
    ui.detail = Some(ModelsState::local_id(id).to_string());
    ui.ctx = None;
}

/// The model manager: the page head, then the view on screen, and the detail panel over
/// its right side when one is open.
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
    let page = egui::CentralPanel::default()
        .frame(Frame::new().fill(c.background))
        .show(ui, |ui| {
            scroll::show(ui, scroll::vertical("models-body"), |ui| {
                body(ui, model, cache, out);
            });
            ui.max_rect()
        })
        .inner;
    detail::show(ui, page, model, cache, out);
    hf::show(ui.ctx(), model, cache, out);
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
                    Some(n) if n > 0 => Segment::new(t.label()).count(n),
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
                        ModelsTab::Library => library::show(ui, model, cache, out),
                        ModelsTab::Discover => catalog::show(ui, model, cache, out),
                        ModelsTab::Activity => activity::show(ui, model, out),
                    }
                });
            });
        });
}

/// The machine line, on every view (plan-frontier 5.4): "This computer", what it has for
/// models and the live memory rail, then the llama.cpp version and "Check again". While
/// probing, the spinner and "Looking at this computer"; with no llama.cpp, a warning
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
        let (mut install, mut locate, mut again) = (false, false, false);
        ui.add(
            Banner::new(BannerKind::Warning, crate::ui::problems::LLAMA_MISSING)
                .button("How to install", &mut install)
                .button("Locate\u{2026}", &mut locate)
                .button("Check again", &mut again),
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
        if again {
            out.push(UiAction::Models(ModelsAction::Load));
        }
        return;
    }
    card(ui, |ui| {
        let Some(o) = s.overview.as_ref().filter(|_| !s.loading) else {
            ui.horizontal(|ui| {
                icon(ui, Icon::Chip, c.text_muted);
                ui.add(Spinner::row());
                text(ui, "Looking at this computer", Type::Ui, c.text_muted);
            });
            return;
        };
        let (words, version) = ModelsState::machine_words(o);
        let line = look.line(Type::Small).max(24.0);
        ui.spacing_mut().item_spacing.y = look.tokens().space.sp8;
        // A group for its words and rail (8.3); "Check again" is read after it.
        let second = crate::ui::widgets::group(ui, names::THIS_COMPUTER, |ui| {
            ui.horizontal(|ui| {
                icon(ui, Icon::Chip, c.text_muted);
                text(ui, names::THIS_COMPUTER, Type::UiMedium, c.text_strong);
                text(ui, &words, Type::Ui, c.text_muted);
                if let Some((budget, parts)) = s.rail() {
                    let room = ui.available_width();
                    let rail_w = room.min(RAIL_W);
                    if rail_w >= 160.0 {
                        ui.add_space(room - rail_w);
                        ui.allocate_ui(vec2(rail_w, line), |ui| {
                            ui.add(MemoryRail::new(budget, &parts));
                        });
                    }
                }
            });
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), line), egui::Sense::hover());
            if let Some(v) = &version {
                let g = look.layout(ui.ctx(), v, Type::Small, c.text_muted, theme::Fit::Extend);
                let x = rect.left() + look.tokens().size.fixed.icon + ui.spacing().item_spacing.x;
                ui.painter()
                    .galley(pos2(x, rect.center().y - g.size().y / 2.0), g, c.text_muted);
            }
            rect
        });
        let b = Button::new("Check again")
            .ghost()
            .small()
            .icon(Icon::Refresh);
        let bw = b.width(ui);
        let at = Rect::from_min_size(
            pos2(second.right() - bw, second.top()),
            vec2(bw, second.height()),
        );
        if ui.put(at, b).clicked() {
            out.push(UiAction::Models(ModelsAction::Load));
        }
    });
}

/// A card padded by 16 (the machine line, Discover's search).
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

/// A heading: `subheading` in `text_strong`, read as a heading.
pub(crate) fn heading(ui: &mut Ui, s: &str) {
    let look = look(ui);
    let r = text(ui, s, Type::Subheading, look.colors().text_strong);
    let name = s.to_string();
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, true, &name));
}

/// An icon at 16, in a space of its own.
pub(crate) fn icon(ui: &mut Ui, mark: impl Into<icons::Mark>, color: Color32) {
    let look = look(ui);
    let size = look.tokens().size.fixed.icon;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    icons::paint(ui.painter(), mark, rect.center(), size, color);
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

/// The open sessions that run on a local model: live ones only.
pub(crate) fn sessions_using<'a>(model: &'a AppModel, id: &str) -> Vec<&'a low_view::app::OpenRow> {
    ModelsState::sessions_using(model, id)
}
