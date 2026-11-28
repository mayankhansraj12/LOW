//! The Usage screen (ui-spec.md 6.13): the page head with the range, then in one 880
//! column the totals card, the chart, the filters, the grouped table and the foot; or a
//! session's drill-down in their place. States: loading (skeleton rows after 150 ms,
//! "Loading" in low-memory mode), empty, importing (a banner above the rest) and failed.
//!
//! [`usage_page`] draws [`low_view::app::usage::UsageModel`] and reports what the user did
//! as [`UiAction::Usage`]; it never changes the model. The route that shows it, and the keys
//! that open and leave it, belong to the shell.
//!
//! Cheap by rule (10): nothing here asks for a frame. The chart's geometry is cached (see
//! [`crate::ui::widgets::bars`]); text is laid out by egui's galley cache.

mod prices;
mod session;
mod table;
mod totals;

use crate::ui::UiCache;
use crate::ui::a11y::names;
use crate::ui::icons::Icon;
use crate::ui::pages::models::text;
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::widgets::bars::BarChart;
use crate::ui::widgets::{
    Banner, BannerKind, Button, EmptyState, IconButton, MenuEntry, Picker, Popover, ProgressBar,
    Segmented, Skeleton, Toggle, scroll,
};
use egui::{Frame, Margin, Response, Role, Stroke, Ui, WidgetInfo};
use low_types::{ExportFormat, ExportWhat, UsageGroup, UsageKind, UsageRange};
use low_view::app::usage::{UsageAction, UsageModel};
use low_view::app::{AppModel, UiAction};
use low_view::usage::{self as words, ChartMetric};

/// The empty state's words (6.13).
pub const EMPTY: &str = "No usage yet";
pub const EMPTY_NOTE: &str = "The tokens and cost of every request appear here.";
/// The accessible names of the page's groups and controls (6.13, outline-usage.txt).
pub const RANGE: &str = "Range";
pub const CHART: &str = "Chart";
pub const GROUP_BY: &str = "Group by";
pub const TOTALS: &str = "Totals";
pub const TABLE: &str = "Usage";
pub const CURRENT_PRICES: &str = "Current prices";
pub const REFRESH: &str = "Refresh";
pub const EXPORT: &str = "Export\u{2026}";
pub const PRICES: &str = "Prices\u{2026}";
pub const OPEN_FOLDER: &str = "Open folder";
pub const TRY_AGAIN: &str = "Try again";

/// The range control's segments, in order.
pub const RANGES: [(UsageRange, &str); 5] = [
    (UsageRange::Day, "Today"),
    (UsageRange::Week, "7 days"),
    (UsageRange::Month, "30 days"),
    (UsageRange::Year, "Year"),
    (UsageRange::All, "All"),
];

/// The table's groupings, in order.
pub const GROUPS: [(UsageGroup, &str); 5] = [
    (UsageGroup::Model, "Model"),
    (UsageGroup::Project, "Project"),
    (UsageGroup::Provider, "Provider"),
    (UsageGroup::Day, "Day"),
    (UsageGroup::Session, "Session"),
];

/// The kinds a request can be of, as the kinds picker lists them.
const KINDS: [UsageKind; 5] = [
    UsageKind::Turn,
    UsageKind::SubAgent,
    UsageKind::Compaction,
    UsageKind::Prewarm,
    UsageKind::Bench,
];

/// The page body's padding and the gap between blocks (6.13, as 6.5).
const BODY_PAD: f32 = 24.0;
const BLOCK_GAP: f32 = 16.0;
/// The chart: 120 high, its bars 96.
const BARS_H: f32 = 96.0;

/// The page.
pub fn usage_page(ui: &mut Ui, model: &AppModel, _cache: &mut UiCache, out: &mut Vec<UiAction>) {
    let u = &model.usage;
    // Shown without having been asked (a restored route): ask once.
    if u.summary.is_none() && !u.loading && u.error.is_none() {
        out.push(UiAction::Usage(UsageAction::Refresh));
    }
    let look = look(ui);
    let c = look.colors();
    egui::Panel::top("usage-head")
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
            scroll::show(ui, scroll::vertical("usage-body"), |ui| {
                column(ui, |ui| body(ui, model, out));
            });
        });
    prices::dialog(ui.ctx(), model, out);
}

fn usage(a: UsageAction) -> UiAction {
    UiAction::Usage(a)
}

fn head(ui: &mut Ui, model: &AppModel, out: &mut Vec<UiAction>) {
    let u = &model.usage;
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
            names::USAGE,
            Type::Subheading,
            look.colors().text_strong,
        );
        title.widget_info(|| WidgetInfo::labeled(Role::Heading, true, names::USAGE));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let current = u
                .range()
                .and_then(|r| RANGES.iter().position(|(x, _)| *x == r))
                .unwrap_or(RANGES.len());
            let mut i = current;
            ui.add(Segmented::new(
                RANGE,
                &mut i,
                RANGES.iter().map(|(_, l)| *l),
            ));
            if i != current
                && let Some((r, _)) = RANGES.get(i)
            {
                out.push(usage(UsageAction::Range(*r)));
            }
        });
    });
}

/// The 880 column, centred, with the body's padding.
fn column(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let look = look(ui);
    let width = look.tokens().layout.page_column;
    let w = ui.available_width();
    let inner = (w - 2.0 * BODY_PAD).clamp(0.0, width);
    let side = ((w - inner) / 2.0).max(0.0);
    let gap_x = ui.spacing().item_spacing.x;
    Frame::new()
        .inner_margin(Margin::symmetric(0, BODY_PAD as i8))
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(side);
                ui.vertical(|ui| {
                    ui.set_width(inner);
                    ui.spacing_mut().item_spacing.x = gap_x;
                    ui.spacing_mut().item_spacing.y = BLOCK_GAP;
                    add(ui);
                });
            });
        });
}

fn body(ui: &mut Ui, model: &AppModel, out: &mut Vec<UiAction>) {
    let u = &model.usage;
    import_banner(ui, u, out);
    if let Some(e) = &u.error {
        let mut again = false;
        ui.add(Banner::new(BannerKind::Error, words::FAILED).button(TRY_AGAIN, &mut again));
        if again {
            out.push(usage(UsageAction::Refresh));
        }
        let look = look(ui);
        text(ui, e, Type::Small, look.colors().text_muted);
        return;
    }
    if u.session.is_some() {
        session::show(ui, model, out);
        return;
    }
    let Some(s) = &u.summary else {
        loading(ui);
        return;
    };
    let filtered = u.query.project.is_some()
        || u.query.model.is_some()
        || u.query.provider.is_some()
        || u.query.kind.is_some();
    if u.empty() && !filtered && u.import.is_none() {
        empty(ui);
        return;
    }
    totals::card(ui, s, u.query.reprice, out);
    chart(ui, u, out);
    filters(ui, model, out);
    table::show(ui, model, out);
    foot(ui, u, out);
}

/// "Reading 212 older sessions · 64 %": the import job's banner, with Cancel and a thin
/// bar under it.
fn import_banner(ui: &mut Ui, u: &UsageModel, out: &mut Vec<UiAction>) {
    let Some(i) = &u.import else {
        return;
    };
    let mut cancel = false;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.add(Banner::new(BannerKind::Neutral, i.words()).button("Cancel", &mut cancel));
        ui.add(ProgressBar::new("Reading older sessions", i.fraction()).thin());
    });
    if cancel {
        out.push(usage(UsageAction::CancelImport));
    }
}

/// Loading: skeleton rows once it has taken 150 ms, or the word in low-memory mode.
fn loading(ui: &mut Ui) {
    let look = look(ui);
    if look.low_memory {
        text(ui, "Loading", Type::Ui, look.colors().text_muted);
        return;
    }
    // When loading started, in egui's time: kept while the page loads.
    let id = ui.scope_id().with("usage-loading-since");
    let now = ui.input(|i| i.time);
    let since = ui
        .ctx()
        .data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
    ui.add(Skeleton::lines(6).after(since));
}

fn empty(ui: &mut Ui) {
    ui.add_space(ui.available_height().min(240.0) / 2.0);
    ui.add(EmptyState::new(EMPTY).icon(Icon::Usage).text(EMPTY_NOTE));
}

/// A card as the model manager's: `surface`, a hairline, radius `md`, padded by `pad`.
pub(super) fn card<R>(ui: &mut Ui, pad: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    Frame::new()
        .fill(c.surface)
        .stroke(Stroke::new(t.stroke.hairline, c.border_subtle))
        .corner_radius(theme::corner(t.radius.md))
        .inner_margin(Margin::same(pad as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// The chart card: Cost or Tokens and the max label, the bars, the first and last dates.
fn chart(ui: &mut Ui, u: &UsageModel, out: &mut Vec<UiAction>) {
    let Some(s) = &u.summary else {
        return;
    };
    let look = look(ui);
    let c = look.colors();
    let now = u.query.reprice;
    card(ui, 16.0, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.horizontal(|ui| {
            let current = ChartMetric::ALL
                .iter()
                .position(|m| *m == u.metric)
                .unwrap_or(0);
            let mut i = current;
            ui.add(Segmented::new(
                CHART,
                &mut i,
                ChartMetric::ALL.iter().map(|m| m.label()),
            ));
            if i != current {
                out.push(usage(UsageAction::Metric(ChartMetric::ALL[i])));
            }
            let b = low_view::usage::bars(&s.series, u.metric, now, 1.0, 1.0);
            if b.max > 0.0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let max = format!("{} max", words::chart_value(b.max, u.metric));
                    numbers(ui, &max, Type::Small, c.text_muted);
                });
            }
        });
        let name = words::chart_name(s, u.metric, now);
        let r = BarChart::new(&name, &s.series, s.series_unit, u.version)
            .metric(u.metric)
            .now(now)
            .height(BARS_H)
            .show(ui);
        if let Some(i) = r.chosen {
            out.push(usage(UsageAction::Bar(i)));
        }
        if let (Some(first), Some(last)) = (s.series.first(), s.series.last()) {
            ui.horizontal(|ui| {
                let unit = s.series_unit;
                numbers(
                    ui,
                    &words::bucket_label(&first.key, unit),
                    Type::Micro,
                    c.text_muted,
                );
                if s.series.len() > 1 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        numbers(
                            ui,
                            &words::bucket_label(&last.key, unit),
                            Type::Micro,
                            c.text_muted,
                        );
                    });
                }
            });
        }
    });
}

/// Tabular figures that are not read on their own (the table and the sentence carry them).
pub(super) fn numbers(ui: &mut Ui, s: &str, ty: Type, color: egui::Color32) {
    let look = look(ui);
    let g = look.layout_numbers(ui.ctx(), s, ty, color, Fit::Extend);
    let (rect, _) = ui.allocate_exact_size(g.size(), egui::Sense::hover());
    ui.painter().galley(rect.min, g, color);
}

/// The four pickers, then "Current prices", refresh and "Export…".
fn filters(ui: &mut Ui, model: &AppModel, out: &mut Vec<UiAction>) {
    let u = &model.usage;
    let q = &u.query;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.horizontal(|ui| {
            // Projects: the sidebar's, then any the history names.
            let mut projects: Vec<(String, String)> = model
                .projects
                .iter()
                .map(|p| (p.path.to_string_lossy().into_owned(), p.name.clone()))
                .collect();
            for p in &u.known.projects {
                if !projects.iter().any(|(k, _)| k == p) {
                    projects.push((p.clone(), base_name(p)));
                }
            }
            if let Some(p) = &q.project
                && !projects.iter().any(|(k, _)| k == p)
            {
                projects.push((p.clone(), base_name(p)));
            }
            if let Some(v) = pick(ui, "All projects", &projects, q.project.as_deref()) {
                out.push(usage(UsageAction::Project(v)));
            }
            let models = choices(&u.known.models, q.model.as_deref(), |k| {
                k.split_once('/').map_or(k, |(_, m)| m).to_string()
            });
            if let Some(v) = pick(ui, "All models", &models, q.model.as_deref()) {
                out.push(usage(UsageAction::Model(v)));
            }
            let providers = choices(&u.known.providers, q.provider.as_deref(), |k| k.to_string());
            if let Some(v) = pick(ui, "All providers", &providers, q.provider.as_deref()) {
                out.push(usage(UsageAction::Provider(v)));
            }
            let kinds: Vec<(String, String)> = KINDS
                .iter()
                .map(|k| (k.as_str().to_string(), words::kind_name(*k).to_string()))
                .collect();
            let kind = q.kind.map(|k| k.as_str());
            if let Some(v) = pick(ui, "All kinds", &kinds, kind) {
                let k = v.and_then(|s| KINDS.into_iter().find(|k| k.as_str() == s));
                out.push(usage(UsageAction::Kind(k)));
            }
        });
        ui.horizontal(|ui| {
            let look = look(ui);
            let room = ui.available_width();
            let mut on = q.reprice;
            let gap = ui.spacing().item_spacing.x;
            let export = Button::new(EXPORT).small();
            let w = 140.0 + look.size.control + gap * 2.0 + export.width(ui);
            ui.add_space((room - w).max(0.0));
            ui.add(Toggle::new(&mut on, CURRENT_PRICES));
            if on != q.reprice {
                out.push(usage(UsageAction::Reprice(on)));
            }
            if ui.add(IconButton::new(Icon::Refresh, REFRESH)).clicked() {
                out.push(usage(UsageAction::Refresh));
            }
            let resp = ui.add(export);
            export_menu(ui, &resp, out);
        });
    });
}

/// "Export…": what to write, then the save dialog.
fn export_menu(ui: &mut Ui, resp: &Response, out: &mut Vec<UiAction>) {
    Popover::new(resp, "Export usage").show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        for (label, what, format) in [
            ("Rows as CSV", ExportWhat::Rows, ExportFormat::Csv),
            ("Rows as JSON", ExportWhat::Rows, ExportFormat::Json),
            ("Requests as CSV", ExportWhat::Records, ExportFormat::Csv),
            ("Requests as JSON", ExportWhat::Records, ExportFormat::Json),
        ] {
            if ui.add(Button::new(label).ghost().small()).clicked() {
                out.push(usage(UsageAction::Export { what, format }));
                Popover::close(ui.ctx(), resp.id);
            }
        }
    });
}

fn base_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string())
}

fn choices(
    known: &std::collections::BTreeSet<String>,
    current: Option<&str>,
    label: impl Fn(&str) -> String,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = known.iter().map(|k| (k.clone(), label(k))).collect();
    if let Some(c) = current
        && !known.contains(c)
    {
        out.push((c.to_string(), label(c)));
    }
    out
}

/// A filter's picker: "All …" then each choice `(key, label)`. `Some(choice)` when the
/// user picked one this frame (`Some(None)`: all).
fn pick(
    ui: &mut Ui,
    all: &str,
    choices: &[(String, String)],
    current: Option<&str>,
) -> Option<Option<String>> {
    let mut entries: Vec<MenuEntry> = vec![MenuEntry::item(all)];
    entries.extend(choices.iter().map(|(_, l)| MenuEntry::item(l.as_str())));
    let at = current
        .and_then(|c| choices.iter().position(|(k, _)| k == c))
        .map_or(0, |i| i + 1);
    let label = if at == 0 {
        all.to_string()
    } else {
        choices[at - 1].1.clone()
    };
    let mut i = at;
    ui.add(Picker::new(label.clone(), label, &entries, &mut i).outlined());
    (i != at).then(|| i.checked_sub(1).map(|k| choices[k].0.clone()))
}

/// The foot: the estimate's words, then "Prices…" and "Open folder".
fn foot(ui: &mut Ui, u: &UsageModel, out: &mut Vec<UiAction>) {
    let Some(s) = &u.summary else {
        return;
    };
    let look = look(ui);
    let c = look.colors();
    let as_of = s.prices.as_of.as_deref().unwrap_or(&s.prices.version);
    ui.horizontal(|ui| {
        let gap = ui.spacing().item_spacing.x;
        let prices = Button::new(PRICES).small().ghost();
        let folder = Button::new(OPEN_FOLDER).small().ghost();
        let room = ui.available_width() - prices.width(ui) - folder.width(ui) - 3.0 * gap;
        ui.allocate_ui(egui::vec2(room.max(0.0), 0.0), |ui| {
            crate::ui::pages::models::wrapped(
                ui,
                &words::estimate_foot(as_of),
                Type::Small,
                c.text_muted,
            );
        });
        if ui.add(prices).clicked() {
            out.push(usage(UsageAction::Prices(true)));
        }
        if ui.add(folder).clicked() {
            out.push(usage(UsageAction::OpenFolder));
        }
    });
}

/// A text node named `name` with `value`, over what `resp` covers: a cell of the totals
/// card, a class line (8.3: read as "Cost, $2.45, estimate").
pub(super) fn named(ui: &Ui, resp: &Response, name: &str, value: &str) {
    let value = value.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &value));
    let name = name.to_string();
    ui.ctx()
        .accesskit_node_builder(resp.id, |n| n.set_label(name));
}
