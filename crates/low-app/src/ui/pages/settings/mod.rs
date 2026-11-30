//! Settings (ui-spec.md 6.4): a route in the egui app, with its own navigation.
//!
//! [`settings_page`] draws the navigation (Back to sessions, search, the ten sections) and
//! the section shown, from `model.settings`; every change goes out as a
//! [`SettingsAction`]. The rows come from [`low_view::app::settings::ROWS`]; most draw
//! through [`table_row`], the rest have their section's own code. While a search stands,
//! sections without a match are drawn in `text_disabled` and matching rows sit on the
//! `accent_soft` layer. The look follows the page: a theme, density, text size, reduced
//! motion or low-memory mode chosen here is applied at once.

pub mod about;
pub mod advanced;
pub mod appearance;
pub mod context;
pub mod general;
pub mod keybindings;
pub mod local;
pub mod mcp;
pub mod permissions;
pub mod projects;
pub mod providers;

use crate::ui::UiCache;
use crate::ui::a11y::names;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, Fit, Look, Type, look};
use crate::ui::widgets::{
    Banner, BannerKind, Card, Dialog, DialogAction, DialogOutcome, KeyCap, Keys, MenuEntry,
    MenuItem, NumberField, Picker, Segmented, SettingsRow, TextField, scroll,
};
use egui::{
    Align, Color32, Key, Layout, Margin, Modifiers, Rect, Response, Role, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use low_view::app::settings::{
    Confirm, Control, Row, SearchResult, Section, Settings, SettingsAction, Store, row_note,
    rows_in, unavailable_reason,
};
use low_view::app::{AppModel, UiAction};
use serde_json::Value;

/// The navigation's padding (6.4); its width is the `settings_nav` token.
const NAV_PAD: f32 = 8.0;
/// The content's padding and the column's widest.
const CONTENT_PAD: f32 = 32.0;
const COLUMN_W: f32 = 680.0;
/// The widest a section's lines under the title run.
const INTRO_W: f32 = 560.0;

/// What the page keeps between frames.
#[derive(Default)]
pub struct SettingsCache {
    /// The appearance last applied to the look, so a change applies it once.
    applied: Option<Appearance>,
}

/// What the look is made of, from the settings.
#[derive(Clone, Debug, PartialEq)]
struct Appearance {
    theme: String,
    app: Value,
    dark: bool,
}

/// What a section's code draws with.
pub struct Page<'a> {
    pub model: &'a AppModel,
    pub s: &'a Settings,
    pub search: SearchResult,
    pub out: &'a mut Vec<UiAction>,
}

impl Page<'_> {
    pub fn send(&mut self, a: SettingsAction) {
        self.out.push(UiAction::Settings(a));
    }

    /// The row takes the highlight.
    pub fn lit(&self, id: &str) -> bool {
        self.s.highlighted(&self.search, id)
    }

    pub fn set(&mut self, key: &str, value: Value) {
        self.send(SettingsAction::Set {
            key: key.to_string(),
            value,
        });
    }
}

/// Settings, filling `ui`.
pub fn settings_page(ui: &mut Ui, model: &AppModel, cache: &mut UiCache, out: &mut Vec<UiAction>) {
    let s = &model.settings;
    follow_look(ui.ctx(), s, cache.get::<SettingsCache>());
    let typing = ui.ctx().egui_wants_keyboard_input();
    let menu_open = crate::ui::widgets::Menu::any_open(ui.ctx());
    let mut page = Page {
        model,
        s,
        search: s.search(&model.projects),
        out,
    };
    let look = look(ui);
    let c = look.colors();
    let t = look.tokens();
    egui::Panel::left("settings-nav")
        .resizable(false)
        .show_separator_line(false)
        .exact_size(t.layout.settings_nav)
        .frame(
            egui::Frame::new()
                .fill(c.sidebar)
                .inner_margin(Margin::same(NAV_PAD as i8)),
        )
        .show(ui, |ui| {
            let r = ui.max_rect().expand(NAV_PAD);
            ui.painter().vline(
                r.right() - 0.5,
                r.y_range(),
                Stroke::new(t.stroke.hairline, c.border_subtle),
            );
            nav(ui, &mut page)
        });
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(c.background))
        .show(ui, |ui| {
            scroll::show(ui, scroll::vertical("settings-content"), |ui| {
                content(ui, &mut page)
            })
        });
    confirm_dialog(ui.ctx(), &mut page);
    // Esc leaves Settings, unless it was for a field, a menu or a dialog (5.6, 7.1); then
    // it is taken here so the shell does not leave either.
    let esc = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    if esc && !typing && !menu_open && s.confirm.is_none() {
        page.send(SettingsAction::Back);
    }
}

/// Apply the look the settings describe when it changes: the theme in effect (or the
/// system's light or dark one), density, text size, reduced motion, low-memory mode.
fn follow_look(ctx: &egui::Context, s: &Settings, cache: &mut SettingsCache) {
    if !s.loaded {
        return;
    }
    let dark = !matches!(ctx.system_theme(), Some(egui::Theme::Light));
    let follow = s.bool("ui.follow_system") && !s.facts.no_color;
    let theme = if s.facts.no_color {
        "mono".to_string()
    } else if follow {
        let key = if dark {
            "ui.theme_dark"
        } else {
            "ui.theme_light"
        };
        s.str(key).unwrap_or(&s.theme).to_string()
    } else {
        s.theme.clone()
    };
    let now = Appearance {
        theme,
        app: s.value("app").cloned().unwrap_or(Value::Null),
        dark: follow && dark,
    };
    match &cache.applied {
        // The first sight: the shell applied what the settings say.
        None => cache.applied = Some(now),
        Some(before) if *before == now => {}
        Some(_) => {
            let t = s
                .themes
                .iter()
                .find(|t| t.name == now.theme)
                .cloned()
                .or_else(|| low_view::theme::builtin(&now.theme))
                .unwrap_or_else(low_view::theme::low_dark);
            let app: low_core::config::AppConfig =
                serde_json::from_value(now.app.clone()).unwrap_or_default();
            theme::apply(ctx, Look::configured(&t, &app, s.facts.total_ram_mib));
            ctx.request_repaint();
            cache.applied = Some(now);
        }
    }
}

// ---------------------------------------------------------------------------------------
// Navigation
// ---------------------------------------------------------------------------------------

fn nav(ui: &mut Ui, p: &mut Page) {
    ui.spacing_mut().item_spacing.y = 0.0;
    if nav_row(
        ui,
        Icon::ChevronLeft,
        names::BACK_TO_SESSIONS,
        false,
        false,
        Some(Keys(vec![KeyCap::Word("Esc".into())])),
    )
    .clicked()
    {
        p.send(SettingsAction::Back);
    }
    ui.add_space(look(ui).tokens().space.sp8);
    let mut q = p.s.query.clone();
    let r = ui.add(
        TextField::new(&mut q, names::SEARCH_SETTINGS)
            .search()
            .placeholder(names::SEARCH_SETTINGS),
    );
    if r.changed() || q != p.s.query {
        p.send(SettingsAction::Search(q));
    }
    ui.add_space(look(ui).tokens().space.sp8);
    for section in Section::ALL {
        let icon = Icon::from_name(section.icon()).unwrap_or(Icon::Settings);
        let r = nav_row(
            ui,
            icon,
            section.title(),
            p.s.section == section,
            p.search.dimmed(section),
            None,
        );
        if r.clicked() {
            p.send(SettingsAction::Section(section));
        }
    }
}

/// A navigation row: `row` high, an icon 16, the label in `ui`; `text_disabled` while the
/// search has no match in it.
fn nav_row(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    selected: bool,
    dimmed: bool,
    keys: Option<Keys>,
) -> Response {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let (rect, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), look.size.row), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if selected {
            c.selected
        } else if resp.hovered() {
            c.hover
        } else {
            Color32::TRANSPARENT
        };
        p.rect_filled(rect, theme::corner(t.radius.sm), fill);
        let ink = if dimmed {
            c.text_disabled
        } else if selected {
            c.text_strong
        } else if resp.hovered() {
            c.text
        } else {
            c.text_muted
        };
        let pad = t.space.sp8;
        let size = t.size.fixed.icon;
        icons::paint(
            p,
            icon,
            pos2(rect.left() + pad + size / 2.0, rect.center().y),
            size,
            ink,
        );
        let x = rect.left() + pad + size + t.space.sp8;
        let g = look.layout(
            ui.ctx(),
            label,
            Type::Ui,
            ink,
            Fit::Truncate(rect.right() - x - pad),
        );
        p.galley(pos2(x, rect.center().y - g.size().y / 2.0), g, ink);
        if let Some(k) = &keys {
            let text = k.text();
            let g = look.layout(ui.ctx(), text, Type::Micro, c.text_muted, Fit::Extend);
            let w = g.size().x + 2.0 * t.space.sp4;
            let kr = Rect::from_center_size(
                pos2(rect.right() - pad - w / 2.0, rect.center().y),
                vec2(w, g.size().y + t.space.sp2 * 2.0),
            );
            p.rect(
                kr,
                theme::corner(t.radius.xs),
                c.surface,
                Stroke::new(t.stroke.hairline, c.border),
                StrokeKind::Inside,
            );
            p.galley(kr.center() - g.size() / 2.0, g, c.text_muted);
        }
        if resp.has_focus() && theme::focus_visible(ui.ctx()) {
            p.rect_stroke(
                rect.shrink(1.0),
                theme::corner(t.radius.sm),
                Stroke::new(t.stroke.focus, c.accent),
                StrokeKind::Inside,
            );
        }
    }
    // A navigation row (8.3): a button, selected while its section shows.
    let label = label.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    ui.ctx()
        .accesskit_node_builder(resp.id, |n| n.set_selected(selected));
    resp
}

// ---------------------------------------------------------------------------------------
// Content
// ---------------------------------------------------------------------------------------

fn content(ui: &mut Ui, p: &mut Page) {
    let look = look(ui);
    let t = look.tokens();
    let w = (ui.available_width() - 2.0 * CONTENT_PAD).clamp(0.0, COLUMN_W);
    ui.add_space(CONTENT_PAD);
    ui.horizontal(|ui| {
        ui.add_space(CONTENT_PAD);
        ui.vertical(|ui| {
            ui.set_width(w);
            ui.spacing_mut().item_spacing.y = 0.0;
            let section = p.s.section;
            let title = text(
                ui,
                section.title(),
                Type::Title,
                look.colors().text_strong,
                w,
            );
            as_heading(&title, section.title());
            if let Some(intro) = section.intro() {
                ui.add_space(t.space.sp4);
                text(
                    ui,
                    intro,
                    Type::Ui,
                    look.colors().text_muted,
                    w.min(INTRO_W),
                );
            }
            ui.add_space(t.space.sp16);
            if let Some(e) = &p.s.error {
                let mut dismiss = false;
                ui.add(Banner::new(BannerKind::Error, e.as_str()).dismiss(&mut dismiss));
                if dismiss {
                    p.send(SettingsAction::DismissError);
                }
                ui.add_space(t.space.sp16);
            }
            if let Some(e) = &p.s.parse_error {
                ui.add(Banner::new(
                    BannerKind::Warning,
                    format!("config.toml does not parse, so the defaults are shown: {e}"),
                ));
                ui.add_space(t.space.sp16);
            }
            match section {
                Section::General => general::show(ui, p),
                Section::Appearance => appearance::show(ui, p),
                Section::Providers => providers::show(ui, p),
                Section::LocalModels => local::show(ui, p),
                Section::Permissions => permissions::show(ui, p),
                Section::Mcp => mcp::show(ui, p),
                Section::Keybindings => keybindings::show(ui, p),
                Section::Context => context::show(ui, p),
                Section::Projects => projects::show(ui, p),
                Section::Advanced => advanced::show(ui, p),
                Section::About => about::show(ui, p),
            }
            ui.add_space(CONTENT_PAD);
        });
    });
}

/// A run of text, wrapped to `w`.
pub fn text(ui: &mut Ui, s: &str, ty: Type, color: Color32, w: f32) -> Response {
    let look = look(ui);
    let g = look.layout(ui.ctx(), s, ty, color, Fit::Wrap(w));
    let (rect, resp) = ui.allocate_exact_size(
        vec2(w.min(ui.available_width()), g.size().y),
        Sense::hover(),
    );
    ui.painter().galley(rect.min, g, color);
    let s = s.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &s));
    resp
}

/// A group's title, in `subheading`, with the space below it.
pub fn subheading(ui: &mut Ui, title: &str) {
    let look = look(ui);
    let w = ui.available_width();
    let r = text(ui, title, Type::Subheading, look.colors().text_strong, w);
    as_heading(&r, title);
    ui.add_space(look.tokens().space.sp8);
}

/// A title read as a heading (8.3).
fn as_heading(r: &Response, title: &str) {
    let title = title.to_string();
    r.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &title));
}

/// A line in `small` `text_muted`.
pub fn small(ui: &mut Ui, s: &str) {
    let look = look(ui);
    let w = ui.available_width();
    text(ui, s, Type::Small, look.colors().text_muted, w);
}

/// The space between blocks.
pub fn gap(ui: &mut Ui) {
    ui.add_space(look(ui).tokens().space.sp16);
}

/// `add` on the `accent_soft` layer when `on`.
pub fn lit<R>(ui: &mut Ui, on: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    let at = ui.painter().add(egui::Shape::Noop);
    let top = ui.cursor().top();
    let r = add(ui);
    if on {
        let rect = Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.min_rect().bottom());
        let look = look(ui);
        ui.painter().set(
            at,
            egui::epaint::RectShape::filled(
                rect,
                theme::corner(look.tokens().radius.md),
                look.colors().accent_soft,
            ),
        );
    }
    r
}

/// A card of the section's table rows from `first` on, while they share its group.
pub fn table_card<'r>(ui: &mut Ui, p: &mut Page, rows: impl IntoIterator<Item = &'r Row>) {
    let rows: Vec<&Row> = rows.into_iter().collect();
    Card::new().show(ui, |ui| {
        for (i, row) in rows.iter().enumerate() {
            if i > 0 {
                Card::separator(ui);
            }
            table_row(ui, p, row);
        }
    });
}

/// The rows of a section with these ids, in table order.
pub fn rows_of(section: Section, ids: &[&str]) -> Vec<&'static Row> {
    rows_in(section).filter(|r| ids.contains(&r.id)).collect()
}

/// The description a row shows: its detail, or why it cannot be changed.
fn described<'a>(row: &'a Row, reason: Option<&'a str>) -> SettingsRow<'a> {
    let r = SettingsRow::new(row.label);
    match (row.detail, reason) {
        (Some(d), Some(why)) => r.description(format!("{d} {why}")),
        (Some(d), None) => r.description(d),
        (None, Some(why)) => r.description(why),
        (None, None) => r,
    }
}

/// A row with a control beside it: its one-line note (D2-11), and the rest of a long one
/// behind an `info` button, returned to be added beside the control.
fn noted<'a>(row: &'a Row, reason: Option<&'a str>) -> (SettingsRow<'a>, Option<&'static str>) {
    let (line, more) = row_note(row);
    let r = SettingsRow::new(row.label);
    let r = match (line, reason) {
        (Some(d), Some(why)) => r.description(format!("{d} {why}")),
        (Some(d), None) => r.description(d),
        (None, Some(why)) => r.description(why),
        (None, None) => r,
    };
    (r, more)
}

/// The `info` button of a row whose note is long, and the popover with all of it.
fn info(ui: &mut Ui, label: &str, more: Option<&str>) {
    let Some(text) = more else {
        return;
    };
    let name = crate::ui::a11y::names::fill(crate::ui::a11y::names::ABOUT_ROW, &[("label", label)]);
    let resp = ui.add(crate::ui::widgets::IconButton::new(Icon::Info, name.as_str()).small());
    crate::ui::widgets::Popover::new(&resp, &name).show(ui, |ui| {
        let look = look(ui);
        let w = ui.available_width();
        text_block(ui, text, look.colors().text, w);
    });
}

/// A paragraph in `ui` type.
fn text_block(ui: &mut Ui, s: &str, color: Color32, w: f32) {
    text(ui, s, Type::Ui, color, w);
}

/// A picker's entries for a row's choices, each disabled when it cannot be chosen.
fn entries<'a>(p: &Page, row: &'a Row) -> Vec<MenuEntry<'a>> {
    row.choices()
        .iter()
        .map(|c| {
            let item = MenuItem::new(c.label);
            MenuEntry::Item(match p.s.choice_reason(row, c) {
                Some(why) => item.disabled(why),
                None => item,
            })
        })
        .collect()
}

/// The label of a choice as the platform writes keys (9.2): Mod is Cmd on macOS.
pub fn platform_label(label: &str) -> String {
    let m = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    label.replace("Mod", m)
}

/// A row of [`low_view::app::settings::ROWS`] with its control: a toggle, a segmented
/// control, a picker, a number field, a theme picker or the model picker.
pub fn table_row(ui: &mut Ui, p: &mut Page, row: &Row) {
    let on = p.lit(row.id);
    let reason = unavailable_reason(row);
    let enabled = reason.is_none();
    lit(ui, on, |ui| match row.control {
        Control::Toggle { on, off } => {
            let mut v = p.s.is_on(row);
            let r = ui.add_enabled_ui(enabled, |ui| {
                described(row, reason.as_deref()).toggle(ui, &mut v)
            });
            if r.inner.changed() {
                match row.store {
                    Store::PrefsShowThinking => p.send(SettingsAction::ShowThinking(v)),
                    Store::Config(key) => p.set(key, if v { on.json() } else { off.json() }),
                    _ => {}
                }
            }
        }
        Control::Segmented(choices) => {
            let mut i = p.s.choice_index(row).unwrap_or(0);
            let before = i;
            let labels: Vec<String> = choices.iter().map(|c| platform_label(c.label)).collect();
            let wide = choices.len() > 3;
            let changed = if wide {
                // Six steps do not fit beside the label: the control goes under it.
                described(row, reason.as_deref()).show(ui, |_| ());
                let look = look(ui);
                let px = look.tokens().space.sp12;
                let r = ui
                    .horizontal(|ui| {
                        ui.add_space(px);
                        ui.add(
                            Segmented::new(row.label, &mut i, labels.iter().map(String::as_str))
                                .enabled(enabled),
                        )
                    })
                    .inner;
                ui.add_space(look.tokens().space.sp8);
                r.changed()
            } else {
                let (r, more) = noted(row, reason.as_deref());
                r.show(ui, |ui| {
                    let r = ui.add(
                        Segmented::new(row.label, &mut i, labels.iter().map(String::as_str))
                            .enabled(enabled),
                    );
                    info(ui, row.label, more);
                    r
                })
                .changed()
            };
            if (changed || i != before)
                && let (Store::Config(key), Some(c)) = (row.store, choices.get(i))
            {
                p.set(key, c.value.json());
            }
        }
        Control::Picker(choices) => {
            let current = p.s.choice_index(row);
            let mut i = current.unwrap_or(usize::MAX);
            let label = choices.get(i).map_or("", |c| c.label);
            let list = entries(p, row);
            let (described, more) = noted(row, reason.as_deref());
            let r = described.show(ui, |ui| {
                let picker = Picker::new(row.label, label, &list, &mut i).outlined();
                let r = ui.add(match &reason {
                    Some(why) => picker.disabled(why.clone()),
                    None => picker,
                });
                info(ui, row.label, more);
                r
            });
            if r.changed()
                && Some(i) != current
                && let (Store::Config(key), Some(c)) = (row.store, choices.get(i))
            {
                p.set(key, c.value.json());
            }
        }
        Control::Number { unit, min, max } => {
            let Some(key) = row.key() else { return };
            let before = p.s.int(key).unwrap_or(0);
            let mut v = before;
            described(row, None).show(ui, |ui| {
                ui.set_max_width(140.0);
                ui.add(
                    NumberField::new(&mut v, row.label)
                        .unit(unit)
                        .range(min..=max),
                )
            });
            if v != before {
                p.set(key, Value::from(v));
            }
        }
        Control::ThemePicker => {
            let Some(key) = row.key() else { return };
            let names: Vec<&str> = p.s.themes.iter().map(|t| t.name.as_str()).collect();
            let current = p.s.str(key).unwrap_or("");
            let before = names.iter().position(|n| *n == current);
            let mut i = before.unwrap_or(usize::MAX);
            let list: Vec<MenuEntry> = names.iter().map(|n| MenuEntry::item(*n)).collect();
            let r = described(row, None).show(ui, |ui| {
                ui.add(Picker::new(row.label, current, &list, &mut i).outlined())
            });
            if r.changed() && Some(i) != before && i < names.len() {
                p.set(key, Value::String(names[i].to_string()));
            }
        }
        Control::Models => {
            let Some(key) = row.key() else { return };
            // The models to choose, grouped as `models.list` says (the pickers' list).
            let (app, settings) = (p.model, p.s);
            let models = &app.models;
            let groups = settings.default_model_groups(&models.rows);
            let current = settings.str(key).unwrap_or("");
            let mut list: Vec<MenuEntry> = Vec::new();
            let mut ids: Vec<Option<&str>> = Vec::new();
            for (heading, choices) in &groups {
                list.push(MenuEntry::head(heading.as_str()));
                ids.push(None);
                for (id, name) in choices {
                    list.push(MenuEntry::item(name.as_str()));
                    ids.push(Some(id.as_str()));
                }
            }
            let before = ids.iter().position(|m| *m == Some(current));
            let mut i = before.unwrap_or(usize::MAX);
            if list.is_empty() {
                list.push(MenuEntry::Item(
                    MenuItem::new("No models yet").disabled("Set up a model first"),
                ));
            }
            let shown = groups
                .iter()
                .flat_map(|(_, l)| l)
                .find(|(id, _)| id == current)
                .map_or(
                    if current.is_empty() { "None" } else { current },
                    |(_, n)| n,
                );
            let r = described(row, None).show(ui, |ui| {
                ui.add(Picker::new(row.label, shown, &list, &mut i).outlined())
            });
            if r.changed()
                && Some(i) != before
                && let Some(Some(id)) = ids.get(i)
            {
                p.set(key, Value::String(id.to_string()));
            }
            // A signed-in plan whose models could not be read: say so, with Retry.
            for (provider, heading) in settings.plans_unread(&models.rows, models.rows_read) {
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    small(ui, &low_view::app::settings::plan_unread(&heading));
                    if row_button(ui, "Retry", None) {
                        p.send(SettingsAction::RetryPlanModels(provider.clone()));
                    }
                });
            }
        }
        _ => {}
    });
}

/// A small button at the right of a row; `reason` disables it.
pub fn row_button(ui: &mut Ui, label: &str, reason: Option<&str>) -> bool {
    let b = crate::ui::widgets::Button::new(label).small();
    let b = match reason {
        Some(why) => b.disabled(why.to_string()),
        None => b,
    };
    ui.add(b).clicked()
}

/// A dialog waiting for an answer.
fn confirm_dialog(ctx: &egui::Context, p: &mut Page) {
    let Some(confirm) = &p.s.confirm else {
        return;
    };
    let name = |id: &low_types::ProjectId| {
        p.model
            .project(id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "this project".into())
    };
    let dialog = match confirm {
        Confirm::Trust(id) => Dialog::new("settings-trust", format!("Trust {}?", name(id)))
            .text("The project's own rules and commands will apply.")
            .action(DialogAction::cancel("Cancel"))
            .action(DialogAction::main("Trust")),
        Confirm::RemoveProject(id) => {
            Dialog::new("settings-remove", format!("Remove {} from LOW?", name(id)))
                .text("The folder and its files are not touched.")
                .destructive()
                .action(DialogAction::cancel("Cancel"))
                .action(DialogAction::main("Remove"))
        }
        Confirm::ResetShortcuts => Dialog::new("settings-reset-keys", "Reset all shortcuts?")
            .text("Every shortcut goes back to its default.")
            .destructive()
            .action(DialogAction::cancel("Cancel"))
            .action(DialogAction::main("Reset all")),
    };
    match dialog.show(ctx, |_| ()) {
        Some(DialogOutcome::Action(1)) => p.send(SettingsAction::Confirm),
        Some(_) => p.send(SettingsAction::CancelConfirm),
        None => {}
    }
}

/// Lay out `add` at the right of the current line.
pub fn at_right<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.with_layout(Layout::right_to_left(Align::Center), add)
        .inner
}

/// A child area of `ui` for `rect`.
pub fn child(ui: &mut Ui, rect: Rect) -> Ui {
    ui.new_child(UiBuilder::new().max_rect(rect))
}
