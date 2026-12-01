//! Onboarding's model step (ui-spec.md 6.3, mockups A to D): three radio cards for where
//! the model runs, and the detail of the chosen one.
//!
//! - On this computer: a card with this computer and llama.cpp (found, or how to get it),
//!   a card of models with their size, fit and context, and the download's card.
//! - Cloud API key: the providers, the key with "Test", the model, and where to get a key;
//!   for the ChatGPT plan, "Continue with ChatGPT", the wait for the browser, the account
//!   and the plan's models.
//! - A server I already run: presets, the address and key, "Detect", its models, and the
//!   context window.

use super::{
    A, Item, cell, heading, left_centered, line_at, numbers_at, paint_card, radio_group,
    right_centered, row_corners, send, state_line, text,
};
use crate::ui::a11y::names;
use crate::ui::icons::{self, Glyph, Icon, Mark};
use crate::ui::theme::{Colors32, Fit, Type, look};
use crate::ui::widgets::{
    self, Banner, BannerKind, Button, Card, Chip, FitChip, MenuEntry, NumberField, Picker,
    ProgressBar, Skeleton, TextField, toggle,
};
use egui::{
    Align, Color32, CursorIcon, Layout, OpenUrl, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2,
    vec2,
};
use low_view::app::{
    self as app, ApiKey, AppModel, BarTone, Check, CloudForm, CloudProvider, DownloadButton,
    KEEP_GOING, LineMark, LocalChoice, LocalForm, LocalInfo, Onboarding, Preset, ServerForm,
    Source, UiAction, chatgpt, context_label,
};
use low_view::format;

pub const TITLE: &str = "Where should the model run?";
pub const LINE: &str = "You can change this later in Settings.";
/// The radio group of the three cards, and of the local models.
pub const WHERE: &str = "Where the model runs";
pub const PROVIDER: &str = "Provider";
pub const OTHER: &str = "Other: a Hugging Face repository or a .gguf file";
pub const REPOSITORY: &str = "Hugging Face repository";
pub const NO_CONNECTION: &str = "No connection. Models cannot be downloaded now.";
pub const LLAMA_MISSING: &str = "llama.cpp was not found.";
pub const LLAMA_NEEDED: &str = "Local models need its llama-server program.";
/// The line under the key field, naming the store used (plan-tui-settings 4.3).
pub fn key_help(ctx: &egui::Context, model: &AppModel) -> &'static str {
    low_view::app::settings::key_help(crate::ui::pages::settings::keys_in_file(
        ctx,
        &model.settings,
    ))
}
pub const WHERE_KEY: &str = "Where do I get a key?";
pub const WINDOW_HELP: &str = "Used when the server does not report it.";

/// Rows of a list card: one line 40, two lines 48 (ui-spec.md 5.13, 6.3).
const ROW_H: f32 = 40.0;
const MODEL_ROW_H: f32 = 48.0;
/// The columns of a model row: size 56, fit 72, context 72 (ui-spec.md 6.3).
const SIZE_W: f32 = 56.0;
const FIT_W: f32 = 72.0;
const CTX_W: f32 = 72.0;
/// Between the parts of a list row (ui-spec.md 5.13 gives 10).
const ROW_GAP: f32 = 10.0;
/// The provider's name column (mockup B).
const NAME_W: f32 = 120.0;
/// The cloud model picker (ui-spec.md 6.3) and the server's key field (mockup C).
const PICKER_W: f32 = 320.0;
const SERVER_KEY_W: f32 = 240.0;
/// The context window field (mockup C).
const WINDOW_W: f32 = 160.0;
/// The widest the result beside "Test" gets before it is cut.
const RESULT_MAX_W: f32 = 260.0;

pub fn page(ui: &mut Ui, model: &AppModel, window_w: f32, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let o = &model.onboarding;
    heading(ui, TITLE, LINE);
    ui.add_space(t.space.sp8 + t.space.sp12);
    let stack = window_w < t.layout.onboarding_stack_below;
    sources(ui, o, stack, out);
    ui.add_space(t.space.sp16);
    match o.source {
        Source::Local => local(ui, model, out),
        Source::Cloud => cloud(ui, &o.cloud, key_help(ui.ctx(), model), out),
        Source::Server => server(ui, &o.server, out),
    }
    if let Some(e) = &o.error {
        ui.add_space(t.space.sp12);
        ui.add(Banner::new(BannerKind::Error, e.as_str()));
    }
}

// ---------------------------------------------------------------------------------------
// Where the model runs

/// The three radio cards: in one row, equal widths, 12 apart, growing together; stacked
/// below 720 of width.
fn sources(ui: &mut Ui, o: &Onboarding, stack: bool, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let pad = t.space.sp12;
    let gap = t.space.sp12;
    let icon = t.size.fixed.icon;
    let title_h = look.line(Type::UiStrong);
    let small_h = look.line(Type::Small);
    let n = Source::ALL.len() as f32;
    let card_w = if stack { w } else { (w - gap * (n - 1.0)) / n };
    // Stacked, a card is icon, text and radio side by side (ui-spec.md 5.7); in a row, the
    // icon and radio share the top line and the text is below (mockup A).
    let text_w = if stack {
        card_w - 2.0 * pad - icon - 2.0 * 10.0 - toggle::BOX
    } else {
        card_w - 2.0 * pad
    };
    let descs: Vec<_> = Source::ALL
        .iter()
        .map(|s| {
            look.layout(
                ui.ctx(),
                s.about(),
                Type::Small,
                c.text_muted,
                Fit::Wrap(text_w),
            )
        })
        .collect();
    let desc_h = descs
        .iter()
        .map(|d| d.size().y.max(small_h))
        .fold(0.0, f32::max);
    let card_h = if stack {
        2.0 * pad + title_h + t.space.sp2 + desc_h
    } else {
        2.0 * pad + icon + t.space.sp8 + title_h + t.space.sp2 + desc_h
    };
    let total_h = if stack {
        n * card_h + (n - 1.0) * gap
    } else {
        card_h
    };
    let (rect, resp) = widgets::allocate(
        ui,
        vec2(w, total_h),
        widgets::sense(true),
        Some(ui.scope_id().with("sources")),
    );
    let items: Vec<Item> = Source::ALL
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let r = if stack {
                Rect::from_min_size(
                    pos2(rect.left(), rect.top() + i as f32 * (card_h + gap)),
                    vec2(w, card_h),
                )
            } else {
                Rect::from_min_size(
                    pos2(rect.left() + i as f32 * (card_w + gap), rect.top()),
                    vec2(card_w, card_h),
                )
            };
            Item {
                rect: r,
                enabled: true,
                name: s.title().to_string(),
                description: s.about().to_string(),
            }
        })
        .collect();
    let value = Source::ALL.iter().position(|s| *s == o.source);
    let g = radio_group(ui, WHERE, rect, &resp, &items, value);
    let icons_of = [Icon::Laptop, Icon::Cloud, Icon::Server];
    for (i, (s, desc)) in Source::ALL.iter().zip(descs).enumerate() {
        let r = items[i].rect;
        let selected = value == Some(i);
        let hovered = g.items[i].hovered();
        paint_card(ui, r, selected, hovered, g.ring);
        let p = widgets::painter(ui);
        let top = r.top() + pad;
        let (icon_at, radio_at, text_at) = if stack {
            (
                pos2(r.left() + pad + icon / 2.0, top + title_h / 2.0),
                pos2(r.right() - pad - toggle::BOX / 2.0, top + title_h / 2.0),
                pos2(r.left() + pad + icon + 10.0, top),
            )
        } else {
            (
                pos2(r.left() + pad + icon / 2.0, top + icon / 2.0),
                pos2(r.right() - pad - toggle::BOX / 2.0, top + icon / 2.0),
                pos2(r.left() + pad, top + icon + t.space.sp8),
            )
        };
        icons::paint(&p, icons_of[i], icon_at, icon, c.text);
        toggle::paint_radio(&p, &c, radio_at, selected, true, hovered);
        let g = look.layout(
            ui.ctx(),
            s.title(),
            Type::UiStrong,
            c.text_strong,
            Fit::Truncate(text_w),
        );
        p.galley(text_at, g, c.text_strong);
        p.galley(
            pos2(text_at.x, text_at.y + title_h + t.space.sp2),
            desc,
            c.text_muted,
        );
    }
    if let Some(i) = g.chosen {
        send(out, A::Source(Source::ALL[i]));
    }
}

// ---------------------------------------------------------------------------------------
// On this computer

fn local(ui: &mut Ui, model: &AppModel, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let l = &model.onboarding.local;
    if let Some(info) = &l.info
        && !info.online
    {
        ui.add(Banner::new(BannerKind::Warning, NO_CONNECTION));
        ui.add_space(t.space.sp12);
    }
    machine_card(ui, l, out);
    ui.add_space(t.space.sp12);
    models_card(ui, l, out);
    if let Some(d) = &l.download {
        ui.add_space(t.space.sp12);
        download_card(ui, d, out);
    }
    if let Some(e) = &l.error {
        ui.add_space(t.space.sp12);
        state_line(ui, Some((Icon::Error.into(), c.error)), e, c.error);
    }
}

/// A row of a list card: `h` high, a `border_subtle` line above all but the first.
fn list_row(ui: &mut Ui, h: f32, first: bool) -> Rect {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    if !first {
        ui.painter().hline(
            r.x_range(),
            r.top() + 0.5,
            Stroke::new(t.stroke.hairline, c.border_subtle),
        );
    }
    r
}

/// This computer, and llama.cpp: found, or how to get it.
fn machine_card(ui: &mut Ui, l: &LocalForm, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let pad = t.space.sp12;
    let icon = t.size.fixed.icon;
    let probing = l.probing.is_some();
    Card::new().show(ui, |ui| {
        let r = list_row(ui, ROW_H, true);
        let x = r.left() + pad + icon + ROW_GAP;
        let w = r.right() - pad - x;
        let y = r.center().y;
        match &l.info {
            None => {
                let at = pos2(r.left() + pad + icon / 2.0, y);
                icons::paint(
                    ui.painter(),
                    Glyph::Spinner,
                    at,
                    t.size.fixed.status_glyph,
                    c.text_muted,
                );
                labelled(
                    ui,
                    "Looking at this computer",
                    Type::Ui,
                    c.text_muted,
                    x,
                    y,
                    w,
                );
            }
            Some(info) => {
                icons::paint(
                    ui.painter(),
                    Icon::Chip,
                    pos2(r.left() + pad + icon / 2.0, y),
                    icon,
                    c.text_muted,
                );
                labelled(ui, &info.machine_line(), Type::Ui, c.text, x, y, w);
            }
        }
        let since = l.probing.unwrap_or(0.0);
        let Some(info) = &l.info else {
            let r = list_row(ui, ROW_H, false);
            cell(ui, r.shrink2(vec2(pad, 14.0)), left_centered(), |ui| {
                ui.add(Skeleton::lines(1).after(since));
            });
            return;
        };
        match info.server_line() {
            Some(found) => {
                let r = list_row(ui, ROW_H, false);
                let y = r.center().y;
                let at = pos2(r.left() + pad + icon / 2.0, y);
                icons::paint(
                    ui.painter(),
                    Glyph::Check,
                    at,
                    t.size.fixed.status_glyph,
                    c.success,
                );
                let again = Button::new("Check again").ghost().small().loading(probing);
                let bw = again.width(ui);
                let right = Rect::from_min_max(
                    pos2(r.right() - pad - bw, r.top()),
                    pos2(r.right() - pad, r.bottom()),
                );
                let x = r.left() + pad + icon + ROW_GAP;
                let room = right.left() - ROW_GAP - x;
                let head = format!("{found},");
                let hr = labelled(ui, &head, Type::Ui, c.text, x, y, room);
                let path = info.server.clone().unwrap_or_default();
                let px = hr.right() + t.space.sp4;
                let pw = (right.left() - ROW_GAP - px).max(0.0);
                let shown = look.elide_path(ui.ctx(), &path, Type::CodeSmall, pw);
                labelled(ui, &shown, Type::CodeSmall, c.text_muted, px, y, pw);
                if cell(ui, right, right_centered(), |ui| ui.add(again)).clicked() {
                    send(out, A::CheckAgain);
                }
            }
            None => {
                // The second row becomes a warning with the ways forward.
                let h = (look.line(Type::Ui)
                    + t.space.sp2
                    + look.line(Type::Small)
                    + 2.0 * t.space.sp6)
                    .max(ROW_H);
                let r = list_row(ui, h, false);
                let corners = row_corners(1, if l.install_open { 3 } else { 2 }, t.radius.md);
                ui.painter().rect_filled(
                    r.shrink2(vec2(0.5, 0.0)).with_min_y(r.top() + 1.0),
                    corners,
                    c.background,
                );
                ui.painter().rect_filled(
                    r.shrink2(vec2(0.5, 0.0)).with_min_y(r.top() + 1.0),
                    corners,
                    c.warning_soft,
                );
                let y = r.center().y;
                icons::paint(
                    ui.painter(),
                    Icon::Alert,
                    pos2(r.left() + pad + icon / 2.0, y),
                    icon,
                    c.warning,
                );
                let buttons = [
                    (Button::new("How to install").small(), A::HowToInstall),
                    (Button::new("Locate…").small(), A::LocateServer),
                    (
                        Button::new("Check again").small().ghost().loading(probing),
                        A::CheckAgain,
                    ),
                ];
                let bw: f32 =
                    buttons.iter().map(|(b, _)| b.width(ui)).sum::<f32>() + 2.0 * t.space.sp6;
                let right = Rect::from_min_max(
                    pos2(r.right() - pad - bw, r.top()),
                    pos2(r.right() - pad, r.bottom()),
                );
                let x = r.left() + pad + icon + ROW_GAP;
                let w = right.left() - ROW_GAP - x;
                let top = r.top()
                    + (h - look.line(Type::Ui) - t.space.sp2 - look.line(Type::Small)) / 2.0;
                labelled(
                    ui,
                    LLAMA_MISSING,
                    Type::Ui,
                    c.text,
                    x,
                    top + look.line(Type::Ui) / 2.0,
                    w,
                );
                labelled(
                    ui,
                    LLAMA_NEEDED,
                    Type::Small,
                    c.text_muted,
                    x,
                    top + look.line(Type::Ui) + t.space.sp2 + look.line(Type::Small) / 2.0,
                    w,
                );
                let pressed = cell(ui, right, left_centered(), |ui| {
                    ui.spacing_mut().item_spacing.x = t.space.sp6;
                    let mut pressed = None;
                    for (b, a) in buttons {
                        if ui.add(b).clicked() {
                            pressed = Some(a);
                        }
                    }
                    pressed
                });
                if let Some(a) = pressed {
                    send(out, a);
                }
                if l.install_open {
                    install(ui, info, out);
                }
            }
        }
    });
}

/// "How to install": the command, with "Copy".
fn install(ui: &mut Ui, info: &LocalInfo, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let pad = t.space.sp12;
    let r = list_row(ui, ROW_H, false);
    let copy = Button::new("Copy").small().icon(Icon::Copy);
    let bw = copy.width(ui);
    let right = Rect::from_min_max(
        pos2(r.right() - pad - bw, r.top()),
        pos2(r.right() - pad, r.bottom()),
    );
    let x = r.left() + pad + t.size.fixed.icon + ROW_GAP;
    labelled(
        ui,
        &info.install_hint,
        Type::Code,
        c.text,
        x,
        r.center().y,
        right.left() - ROW_GAP - x,
    );
    if cell(ui, right, right_centered(), |ui| ui.add(copy)).clicked() {
        send(out, A::CopyInstall);
    }
}

/// Paint one line at `x` centred on `y`, cut at `w`, with a label node (and a tooltip when
/// cut).
fn labelled(ui: &mut Ui, s: &str, ty: Type, color: Color32, x: f32, y: f32, w: f32) -> Rect {
    let look = look(ui);
    let full = look.text_width(ui.ctx(), s, ty);
    let r = line_at(ui, s, ty, color, x, y, w);
    let resp = ui.interact(r, ui.scope_id().with(("label", s)), Sense::hover());
    let name = s.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
    if full > w + 0.5 {
        resp.on_hover_text(s);
    }
    r
}

/// One row of the local model list.
struct ModelRow {
    choice: LocalChoice,
    title: String,
    suggested: bool,
    about: String,
    size: String,
    fit: Option<FitChip>,
    ctx: String,
    enabled: bool,
    /// "Download", or the `check` and "Installed".
    trailing: Trailing,
    h: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Trailing {
    None,
    Download,
    Installed,
}

fn chip_of(fit: app::Fit) -> FitChip {
    match fit {
        app::Fit::Fits => FitChip::Fits,
        app::Fit::Tight => FitChip::Tight,
        app::Fit::TooBig => FitChip::TooBig,
        app::Fit::Unknown => FitChip::Unknown,
    }
}

/// The Model picker's placeholders (bug 6): before there is a list, and with one.
pub const SIGN_IN_TO_LIST: &str = "Sign in to list models";
pub const PICK_A_MODEL: &str = "Choose a model";

/// The line a narrow row's Download takes below it.
const BUTTON_LINE: f32 = 32.0;

/// The folded row of the models too big for this computer (D2-12), as Discover has it.
pub fn too_big_words(n: usize) -> String {
    if n == 1 {
        "1 larger model needs more memory than this computer has".into()
    } else {
        format!("{n} larger models need more memory than this computer has")
    }
}

/// The rows: models set up already, the catalog (those that do not fit last, unless
/// folded), and "Other". With `fold`, the rows too big are left out and counted.
fn model_rows(l: &LocalForm, info: &LocalInfo, fold: bool) -> (Vec<ModelRow>, usize) {
    let mut folded = 0;
    let mut rows = Vec::new();
    let downloading = l.download.as_ref().map(|d| d.model.as_str());
    for m in &info.installed {
        rows.push(ModelRow {
            choice: LocalChoice::Installed(m.id.clone()),
            title: m.id.clone(),
            suggested: false,
            about: m.file.clone(),
            size: if m.bytes > 0 {
                format::bytes(m.bytes)
            } else {
                String::new()
            },
            fit: Some(chip_of(m.fit)),
            ctx: m.ctx.map(context_label).unwrap_or_default(),
            enabled: true,
            trailing: Trailing::None,
            h: MODEL_ROW_H,
        });
    }
    if !info.nothing_fits() {
        for (i, s) in info.suggestions.iter().enumerate() {
            let too_big = s.fit == app::Fit::TooBig;
            let chosen_here = s.installed.is_none()
                && l.choice.as_ref() == Some(&LocalChoice::Catalog(s.id.clone()));
            if fold && too_big && !chosen_here {
                folded += 1;
                continue;
            }
            let choice = match &s.installed {
                Some(id) => LocalChoice::Installed(id.clone()),
                None => LocalChoice::Catalog(s.id.clone()),
            };
            let chosen = l.choice.as_ref() == Some(&choice);
            let trailing = if s.installed.is_some() {
                Trailing::Installed
            } else if chosen && info.online && downloading != Some(s.id.as_str()) && !too_big {
                Trailing::Download
            } else {
                Trailing::None
            };
            let about = if too_big {
                info.too_big_line(s)
            } else if s.license.is_empty() {
                s.about.clone()
            } else {
                format!("{} · {}", capital(&s.about), s.license)
            };
            rows.push(ModelRow {
                choice,
                title: s.name.clone(),
                suggested: info.suggested == Some(i),
                about,
                size: format::bytes((s.size_gb * 1e9) as u64),
                fit: Some(if info.online {
                    chip_of(s.fit)
                } else {
                    FitChip::Unknown
                }),
                ctx: s.ctx.map(context_label).unwrap_or_default(),
                enabled: !too_big,
                trailing,
                h: MODEL_ROW_H,
            });
        }
    }
    rows.push(ModelRow {
        choice: LocalChoice::Other,
        title: OTHER.to_string(),
        suggested: false,
        about: String::new(),
        size: String::new(),
        fit: None,
        ctx: String::new(),
        enabled: true,
        trailing: Trailing::None,
        h: ROW_H,
    });
    (rows, folded)
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// The models, as radio rows 48 high, and "Other" (ui-spec.md 6.3).
fn models_card(ui: &mut Ui, l: &LocalForm, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let pad = t.space.sp12;
    Card::new().show(ui, |ui| {
        let Some(info) = &l.info else {
            let since = l.probing.unwrap_or(0.0);
            let (r, _) = ui.allocate_exact_size(
                vec2(ui.available_width(), 3.0 * MODEL_ROW_H),
                Sense::hover(),
            );
            cell(
                ui,
                r.shrink(pad + t.space.sp4),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.add(Skeleton::lines(3).after(since));
                },
            );
            return;
        };
        if info.nothing_fits() {
            let r = list_row(ui, ROW_H, true);
            let x = r.left() + pad;
            labelled(
                ui,
                &info.nothing_fits_line(),
                Type::Ui,
                c.text_muted,
                x,
                r.center().y,
                r.width() - 2.0 * pad,
            );
        }
        // The models too big for this computer: one row, until "Show".
        let fold_id = egui::Id::unique("low-onboarding-too-big");
        let unfolded: bool = ui.ctx().data(|d| d.get_temp(fold_id)).unwrap_or(false);
        let (mut rows, folded) = model_rows(l, info, !unfolded);
        let w = ui.available_width();
        // Narrow: a row's Download goes on a line of its own below (D2-12).
        let narrow = w < t.layout.suggested_wrap_below;
        for row in rows.iter_mut() {
            if narrow && row.trailing == Trailing::Download {
                row.h += BUTTON_LINE;
            }
        }
        let total: f32 = rows.iter().map(|r| r.h).sum();
        let (rect, resp) = widgets::allocate(
            ui,
            vec2(w, total),
            widgets::sense(true),
            Some(ui.scope_id().with("local-models")),
        );
        let mut y = rect.top();
        let items: Vec<Item> = rows
            .iter()
            .map(|row| {
                let r = Rect::from_min_size(pos2(rect.left(), y), vec2(w, row.h));
                y += row.h;
                Item {
                    rect: r,
                    enabled: row.enabled,
                    name: row.title.clone(),
                    description: row.about.clone(),
                }
            })
            .collect();
        // The folded row's place, under the list, taken before the rows are drawn (a row's
        // Download is put in place and moves the cursor).
        let fold_rect = (folded > 0).then(|| list_row(ui, ROW_H, false));
        let value = rows
            .iter()
            .position(|r| l.choice.as_ref() == Some(&r.choice));
        let g = radio_group(ui, names::MODEL, rect, &resp, &items, value);
        let n = rows.len() + usize::from(info.nothing_fits());
        let offset = usize::from(info.nothing_fits());
        let mut download = false;
        for (i, row) in rows.iter().enumerate() {
            let r = items[i].rect;
            let selected = value == Some(i);
            let hovered = g.items[i].hovered() && row.enabled;
            let open_other = selected && row.choice == LocalChoice::Other;
            let corners = row_corners(i + offset, if open_other { n + 1 } else { n }, t.radius.md);
            if selected {
                ui.painter().rect_filled(r, corners, c.selected);
            } else if hovered {
                ui.painter().rect_filled(r, corners, c.hover);
            }
            if i + offset > 0 {
                ui.painter().hline(
                    r.x_range(),
                    r.top() + 0.5,
                    Stroke::new(t.stroke.hairline, c.border_subtle),
                );
            }
            if selected && g.ring {
                widgets::focus_ring_inside(ui.painter(), r, 0.0, &look);
            }
            if model_row(ui, r, row, selected, hovered, narrow) {
                download = true;
            }
        }
        if let Some(r) = fold_rect {
            let mut row = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(r.shrink2(vec2(pad, 0.0)))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            let words = too_big_words(folded);
            let g = look.layout(
                row.ctx(),
                words.as_str(),
                Type::Small,
                c.text_muted,
                Fit::Truncate((r.width() - 2.0 * pad - 64.0).max(0.0)),
            );
            row.label(g);
            row.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(widgets::Button::new("Show").ghost().small())
                    .clicked()
                {
                    ui.ctx().data_mut(|d| d.insert_temp(fold_id, true));
                }
            });
            ui.advance_cursor_after_rect(r);
        }
        if let Some(i) = g.chosen {
            send(out, A::Local(rows[i].choice.clone()));
        }
        if download {
            send(out, A::Download);
        }
        if l.choice == Some(LocalChoice::Other) {
            other(ui, l, out);
        }
    });
}

/// Paint a model row: radio, name and line, size, fit and context. Returns whether its
/// "Download" was pressed.
fn model_row(
    ui: &mut Ui,
    full: Rect,
    row: &ModelRow,
    selected: bool,
    hovered: bool,
    narrow: bool,
) -> bool {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let pad = t.space.sp12;
    // Below 560 the Download has a line of its own, under the row's own.
    let below = narrow && row.trailing == Trailing::Download;
    let r = if below {
        Rect::from_min_size(full.min, vec2(full.width(), full.height() - BUTTON_LINE))
    } else {
        full
    };
    let y = r.center().y;
    let p = widgets::painter(ui);
    toggle::paint_radio(
        &p,
        &c,
        pos2(r.left() + pad + toggle::BOX / 2.0, y),
        selected,
        row.enabled,
        hovered,
    );
    let x = r.left() + pad + toggle::BOX + ROW_GAP;
    let ink = if row.enabled { c.text } else { c.text_muted };
    if row.choice == LocalChoice::Other {
        let chevron = if selected {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        let sz = t.size.fixed.icon_sm;
        icons::paint(
            &p,
            chevron,
            pos2(r.right() - pad - sz / 2.0, y),
            sz,
            c.text_muted,
        );
        line_at(
            ui,
            &row.title,
            Type::Ui,
            ink,
            x,
            y,
            r.right() - pad - sz - ROW_GAP - x,
        );
        return false;
    }
    // The columns, from the right.
    let ctx_r = Rect::from_min_max(
        pos2(r.right() - pad - CTX_W, r.top()),
        pos2(r.right() - pad, r.bottom()),
    );
    let fit_r = Rect::from_min_max(
        pos2(ctx_r.left() - ROW_GAP - FIT_W, r.top()),
        pos2(ctx_r.left() - ROW_GAP, r.bottom()),
    );
    let size_r = Rect::from_min_max(
        pos2(fit_r.left() - ROW_GAP - SIZE_W, r.top()),
        pos2(fit_r.left() - ROW_GAP, r.bottom()),
    );
    let mut name_right = size_r.left() - ROW_GAP;
    let mut pressed = false;
    match row.trailing {
        Trailing::Download if below => {
            let b = Button::new("Download").small();
            let bw = b.width(ui);
            let x = r.left() + pad + toggle::BOX + ROW_GAP;
            let br = Rect::from_min_size(pos2(x, r.bottom()), vec2(bw, 24.0));
            pressed = ui.put(br, b).clicked();
        }
        Trailing::Download => {
            let b = Button::new("Download").small();
            let bw = b.width(ui);
            let br = Rect::from_min_size(pos2(name_right - bw, y - 12.0), vec2(bw, 24.0));
            pressed = ui.put(br, b).clicked();
            name_right = br.left() - ROW_GAP;
        }
        Trailing::Installed => {
            let g = look.layout(
                ui.ctx(),
                "Installed",
                Type::Small,
                c.text_muted,
                Fit::Extend,
            );
            let gw = t.size.fixed.status_glyph + t.space.sp4 + g.size().x;
            let gx = name_right - gw;
            icons::paint(
                &p,
                Glyph::Check,
                pos2(gx + t.size.fixed.status_glyph / 2.0, y),
                t.size.fixed.status_glyph,
                c.success,
            );
            p.galley(
                widgets::text_pos(gx + t.size.fixed.status_glyph + t.space.sp4, y, g.size().y),
                g,
                c.text_muted,
            );
            name_right = gx - ROW_GAP;
        }
        Trailing::None => {}
    }
    let line1 = look.line(Type::UiMedium);
    let line2 = look.line(Type::Small);
    let top = r.top() + (r.height() - line1 - t.space.sp2 - line2) / 2.0;
    let title_y = top + line1 / 2.0;
    let mut room = name_right - x;
    let chip_w = if row.suggested {
        2.0 * t.space.sp6 + look.text_width(ui.ctx(), "Suggested", Type::Small) + t.space.sp8
    } else {
        0.0
    };
    room -= chip_w;
    let tr = line_at(ui, &row.title, Type::UiMedium, ink, x, title_y, room);
    if row.suggested {
        let cr = Rect::from_min_size(
            pos2(tr.right() + t.space.sp8, title_y - 10.0),
            vec2(chip_w, 20.0),
        );
        cell(ui, cr, left_centered(), |ui| {
            ui.add(Chip::new("Suggested").accent())
        });
    }
    line_at(
        ui,
        &row.about,
        Type::Small,
        c.text_muted,
        x,
        top + line1 + t.space.sp2 + line2 / 2.0,
        name_right - x,
    );
    if !row.size.is_empty() {
        let g = look.layout_numbers(ui.ctx(), row.size.as_str(), Type::Ui, ink, Fit::Extend);
        p.galley(
            widgets::text_pos(size_r.right() - g.size().x, y, g.size().y),
            g,
            ink,
        );
    }
    if let Some(chip) = row.fit {
        cell(ui, fit_r, left_centered(), |ui| ui.add(chip));
    }
    if !row.ctx.is_empty() {
        let g = look.layout(
            ui.ctx(),
            row.ctx.as_str(),
            Type::Small,
            c.text_muted,
            Fit::Extend,
        );
        p.galley(
            widgets::text_pos(ctx_r.right() - g.size().x, y, g.size().y),
            g,
            c.text_muted,
        );
    }
    pressed
}

/// "Other", opened: a field for a Hugging Face repository and "Choose a file…".
fn other(ui: &mut Ui, l: &LocalForm, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let pad = t.space.sp12;
    let (r, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), look.size.input + 2.0 * pad),
        Sense::hover(),
    );
    ui.painter().hline(
        r.x_range(),
        r.top() + 0.5,
        Stroke::new(t.stroke.hairline, c.border_subtle),
    );
    let inner = r.shrink(pad);
    let inner = inner.with_min_x(inner.left() + toggle::BOX + ROW_GAP);
    cell(ui, inner, left_centered(), |ui| {
        ui.spacing_mut().item_spacing.x = t.space.sp8;
        let choose = Button::new("Choose a file…").large().loading(l.adding);
        let bw = choose.width(ui);
        let mut repo = l.repo.clone();
        let field_w = (ui.available_width() - bw - t.space.sp8).max(0.0);
        let changed = ui
            .allocate_ui(vec2(field_w, look.size.input), |ui| {
                ui.add(
                    TextField::new(&mut repo, REPOSITORY)
                        .placeholder("owner/name, or a huggingface.co link"),
                )
                .changed()
            })
            .inner;
        if changed {
            send(out, A::Repo(repo));
        }
        if ui.add(choose).clicked() {
            send(out, A::AddModelFile);
        }
    });
}

/// The download: its file, "Pause" and "Cancel", the bar, the line of facts and "You can
/// continue while it downloads" (ui-spec.md 6.3, the states of 6.5).
fn download_card(ui: &mut Ui, d: &app::Download, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let v = d.view();
    Card::new().padded().show(ui, |ui| {
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
        let y = r.center().y;
        let icon = t.size.fixed.icon;
        icons::paint(
            ui.painter(),
            Icon::Download,
            pos2(r.left() + icon / 2.0, y),
            icon,
            c.text_muted,
        );
        let buttons: Vec<(Button, DownloadButton)> = v
            .buttons
            .iter()
            .map(|b| {
                let mut button = Button::new(b.label()).small();
                button = match b {
                    DownloadButton::Pause => button.icon(Icon::Pause),
                    DownloadButton::Resume => button.icon(Icon::Play),
                    DownloadButton::Cancel | DownloadButton::Remove => button.ghost(),
                    DownloadButton::Retry => button.icon(Icon::Refresh),
                };
                if v.stopping {
                    button = button.disabled("Stopping the download");
                }
                (button, *b)
            })
            .collect();
        let bw: f32 = buttons.iter().map(|(b, _)| b.width(ui)).sum::<f32>()
            + t.space.sp6 * buttons.len().saturating_sub(1) as f32;
        let right = Rect::from_min_max(pos2(r.right() - bw, r.top()), r.right_bottom());
        let x = r.left() + icon + t.space.sp8;
        labelled(
            ui,
            d.file(),
            Type::Code,
            c.text,
            x,
            y,
            right.left() - t.space.sp8 - x,
        );
        let pressed = cell(ui, right, left_centered(), |ui| {
            ui.spacing_mut().item_spacing.x = t.space.sp6;
            let mut pressed = None;
            for (b, which) in buttons {
                if ui.add(b).clicked() {
                    pressed = Some(which);
                }
            }
            pressed
        });
        if let Some(b) = pressed {
            send(
                out,
                match b {
                    DownloadButton::Pause => A::Pause,
                    DownloadButton::Resume => A::Resume,
                    DownloadButton::Cancel => A::CancelDownload,
                    DownloadButton::Retry => A::Retry,
                    DownloadButton::Remove => A::RemoveDownload,
                },
            );
        }
        if let Some((frac, tone)) = v.bar {
            ui.add_space(t.space.sp8);
            ui.add(
                ProgressBar::new(format!("Download of {}", d.name), frac)
                    .paused(tone == BarTone::Muted)
                    .failed(tone == BarTone::Error),
            );
        }
        ui.add_space(t.space.sp8);
        let (r, _) = ui.allocate_exact_size(vec2(w, look.line(Type::Small)), Sense::hover());
        let y = r.center().y;
        let mut x = r.left();
        let hint_w = if v.keep_going {
            look.text_width(ui.ctx(), KEEP_GOING, Type::Small)
        } else {
            0.0
        };
        let (mark, ink) = match v.mark {
            Some(LineMark::Spinner) => (
                Some((Mark::from(Glyph::Spinner), c.text_muted)),
                c.text_muted,
            ),
            Some(LineMark::Error) => (Some((Mark::from(Icon::Error), c.error)), c.error),
            Some(LineMark::Check) => (Some((Mark::from(Glyph::Check), c.success)), c.text_muted),
            None => (None, c.text_muted),
        };
        if let Some((m, tint)) = mark {
            let sz = t.size.fixed.status_glyph;
            icons::paint(ui.painter(), m, pos2(x + sz / 2.0, y), sz, tint);
            x += sz + t.space.sp6;
        }
        let room = r.right()
            - x
            - if v.keep_going {
                hint_w + t.space.sp16
            } else {
                0.0
            };
        let lr = numbers_at(ui, &v.line, Type::Small, ink, x, y, room);
        let resp = ui.interact(lr, ui.scope_id().with("download-line"), Sense::hover());
        let line = v.line.clone();
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &line));
        if v.keep_going {
            labelled(
                ui,
                KEEP_GOING,
                Type::Small,
                c.text_muted,
                r.right() - hint_w,
                y,
                hint_w,
            );
        }
    });
}

// ---------------------------------------------------------------------------------------
// Cloud API key

fn cloud(ui: &mut Ui, c: &CloudForm, key_help: &str, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let k = look.colors();
    providers(ui, c, out);
    ui.add_space(t.space.sp16);
    if c.provider.signs_in() {
        plan(ui, c, out);
        return;
    }
    field_label(ui, "API key");
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = t.space.sp8;
        let test = Button::new("Test").large().loading(c.check.is_running());
        let test_w = test.width(ui);
        let result = test_result(c, &k);
        let result_w = result.as_ref().map_or(0.0, |(_, s, _)| {
            (t.size.fixed.icon_sm
                + t.space.sp6
                + look.text_width(ui.ctx(), s, Type::Ui)
                + t.space.sp4)
                .min(RESULT_MAX_W)
        });
        let field_w = (ui.available_width()
            - test_w
            - t.space.sp8
            - if result.is_some() {
                result_w + t.space.sp8
            } else {
                0.0
            })
        .max(120.0);
        let mut enter = false;
        match c.saved_line() {
            Some(line) => {
                ui.allocate_ui_with_layout(vec2(field_w, look.size.input), left_centered(), |ui| {
                    ui.spacing_mut().item_spacing.x = t.space.sp6;
                    let sz = t.size.fixed.icon_sm;
                    let (r, _) = ui.allocate_exact_size(vec2(sz, sz), Sense::hover());
                    icons::paint(ui.painter(), Icon::Key, r.center(), sz, k.text_muted);
                    let other = Button::new("Use a different key").ghost().small();
                    let ow = other.width(ui);
                    text(
                        ui,
                        &line,
                        Type::Ui,
                        k.text_muted,
                        Fit::Truncate((ui.available_width() - ow - t.space.sp6).max(0.0)),
                    );
                    if ui.add(other).clicked() {
                        send(out, A::UseDifferentKey);
                    }
                });
            }
            None => {
                let mut key = c.key.expose().to_string();
                let resp = ui
                    .allocate_ui(vec2(field_w, look.size.input), |ui| {
                        ui.add(
                            TextField::new(&mut key, "API key")
                                .secret()
                                .placeholder("Paste your key"),
                        )
                    })
                    .inner;
                if resp.changed() {
                    send(out, A::Key(ApiKey::new(key)));
                }
                enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            }
        }
        if ui.add(test).clicked() || enter {
            send(out, A::TestKey);
        }
        if let Some((mark, s, ink)) = result {
            ui.add_space(t.space.sp4);
            ui.allocate_ui_with_layout(vec2(result_w, look.size.input), left_centered(), |ui| {
                state_line(ui, mark, &s, ink);
            });
        }
    });
    if !c.uses_saved() {
        ui.add_space(t.space.sp6);
        text(
            ui,
            key_help,
            Type::Small,
            k.text_muted,
            Fit::Wrap(ui.available_width()),
        );
    }
    ui.add_space(t.space.sp16);
    field_label(ui, names::MODEL);
    let entries: Vec<MenuEntry> = c
        .models
        .iter()
        .map(|m| MenuEntry::item(m.as_str()))
        .collect();
    let mut index = c
        .model
        .as_ref()
        .and_then(|m| c.models.iter().position(|x| x == m))
        .unwrap_or(0);
    let label = c
        .model
        .clone()
        .or_else(|| c.suggested.clone())
        .unwrap_or_default();
    let ready = c.check.passed() && !c.models.is_empty();
    let w = PICKER_W.min(ui.available_width());
    let changed = ui
        .allocate_ui(vec2(w, look.size.input), |ui| {
            let mut picker = Picker::new(names::MODEL, label, &entries, &mut index)
                .outlined_input()
                .full_width()
                .placeholder(if ready {
                    PICK_A_MODEL
                } else {
                    "Test the key to list models"
                });
            if !ready {
                picker = picker.disabled("Test the key first");
            }
            ui.add(picker).changed()
        })
        .inner;
    if changed && let Some(m) = c.models.get(index) {
        send(out, A::CloudModel(m.clone()));
    }
    if let Check::Done { note: Some(n), .. } = &c.check {
        ui.add_space(t.space.sp6);
        text(
            ui,
            n,
            Type::Small,
            k.text_muted,
            Fit::Wrap(ui.available_width()),
        );
    }
    ui.add_space(t.space.sp16);
    link(ui, WHERE_KEY, c.provider.key_url());
}

/// The ChatGPT plan: the card that offers it with "Continue with ChatGPT", the wait for
/// the browser, the account once signed in, then the plan's models.
fn plan(ui: &mut Ui, c: &CloudForm, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let k = look.colors();
    let sign_in = |consent, fresh| A::SignIn { consent, fresh };
    Card::new().padded().show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = t.space.sp8;
        let w = ui.available_width();
        text(
            ui,
            chatgpt::CARD_TITLE,
            Type::UiMedium,
            k.text,
            Fit::Wrap(w),
        );
        text(
            ui,
            chatgpt::CARD_BODY,
            Type::Small,
            k.text_muted,
            Fit::Wrap(w),
        );
        ui.add_space(t.space.sp4);
        let expired = c
            .account
            .as_ref()
            .is_some_and(|a| a.state == low_types::SignInState::Expired);
        if let Some(wait) = &c.signing_in {
            state_line(
                ui,
                Some((Mark::from(Glyph::Spinner), k.text_muted)),
                chatgpt::WAITING,
                k.text,
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = t.space.sp8;
                let again = Button::new(chatgpt::OPEN_AGAIN).small();
                let again = if wait.url.is_some() && !wait.cancelling {
                    again
                } else {
                    again.disabled("The page is not ready yet")
                };
                if ui.add(again).clicked() {
                    send(out, A::OpenSignInAgain);
                }
                let cancel = Button::new("Cancel")
                    .ghost()
                    .small()
                    .loading(wait.cancelling);
                if ui.add(cancel).clicked() {
                    send(out, A::CancelSignIn);
                }
            });
        } else if c.plan_ready() {
            if let Some(line) = c.account_line() {
                state_line(
                    ui,
                    Some((Mark::from(Glyph::Check), k.success)),
                    &line,
                    k.text,
                );
            }
        } else if c.plan_off() {
            if let Some(line) = c.account_line() {
                text(ui, &line, Type::Ui, k.warning, Fit::Wrap(w));
            }
            if ui.add(Button::new(chatgpt::ENABLE).primary()).clicked() {
                send(out, sign_in(true, false));
            }
        } else {
            if expired && let Some(line) = c.account_line() {
                text(ui, &line, Type::Ui, k.error, Fit::Wrap(w));
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = t.space.sp8;
                // Text only until OpenAI's approved ChatGPT mark is in the icon set.
                if ui
                    .add(Button::new(chatgpt::CONTINUE).primary().large())
                    .clicked()
                {
                    send(out, sign_in(false, false));
                }
                if (c.plan_error.is_some() || expired)
                    && ui
                        .add(Button::new(chatgpt::REGISTER_AGAIN).ghost().large())
                        .clicked()
                {
                    send(out, sign_in(false, true));
                }
            });
        }
        if let Some(e) = &c.plan_error {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = t.space.sp6;
                let sz = t.size.fixed.icon_sm;
                let (r, _) = ui.allocate_exact_size(vec2(sz, look.line(Type::Ui)), Sense::hover());
                icons::paint(ui.painter(), Icon::Error, r.center(), sz, k.error);
                text(ui, e, Type::Ui, k.error, Fit::Wrap(ui.available_width()));
            });
        }
    });
    ui.add_space(t.space.sp16);
    field_label(ui, names::MODEL);
    let entries: Vec<MenuEntry> = c
        .models
        .iter()
        .map(|m| MenuEntry::item(c.model_name(m)))
        .collect();
    let mut index = c
        .model
        .as_ref()
        .and_then(|m| c.models.iter().position(|x| x == m))
        .unwrap_or(0);
    let label = c
        .model
        .as_deref()
        .map(|m| c.model_name(m).to_string())
        .unwrap_or_default();
    let ready = c.plan_ready() && !c.listing && !c.models.is_empty();
    let w = PICKER_W.min(ui.available_width());
    let changed = ui
        .allocate_ui(vec2(w, look.size.input), |ui| {
            let mut picker = Picker::new(names::MODEL, label, &entries, &mut index)
                .outlined_input()
                .full_width()
                .placeholder(if ready { PICK_A_MODEL } else { SIGN_IN_TO_LIST });
            if !ready {
                picker = picker.disabled(if c.listing {
                    "Listing the models"
                } else {
                    "Sign in first"
                });
            }
            ui.add(picker).changed()
        })
        .inner;
    if changed && let Some(m) = c.models.get(index) {
        send(out, A::CloudModel(m.clone()));
    }
    ui.add_space(t.space.sp16);
    link(ui, chatgpt::MANAGE_USAGE, low_types::CHATGPT_USAGE_URL);
}

/// A field's label: `small` at weight 500, 6 above it.
fn field_label(ui: &mut Ui, s: &str) {
    let look = look(ui);
    let c = look.colors();
    let g = look.layout(
        ui.ctx(),
        s,
        Type::Small,
        c.text,
        Fit::Truncate(ui.available_width()),
    );
    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(r.min, g, c.text);
    ui.add_space(look.tokens().space.sp6);
}

/// The result beside "Test": nothing; testing; it works; or the provider's answer.
/// A line with its glyph: the mark and its colour, the text and its colour.
type StateLine = (Option<(Mark, Color32)>, String, Color32);

fn test_result(c: &CloudForm, k: &Colors32) -> Option<StateLine> {
    let error = |m: String| Some((Some((Mark::from(Icon::Error), k.error)), m, k.error));
    match &c.check {
        Check::Idle => None,
        Check::Running => Some((
            Some((Mark::from(Glyph::Spinner), k.text_muted)),
            "Testing".to_string(),
            k.text_muted,
        )),
        Check::Done { verified: true, .. } => Some((
            Some((Mark::from(Glyph::Check), k.success)),
            c.passed_line(),
            k.text,
        )),
        Check::Done { .. } => error("The key could not be checked".to_string()),
        Check::Failed(m) => error(m.clone()),
    }
}

/// The providers, as radio rows: the name in a column 120 wide, what its models are.
fn providers(ui: &mut Ui, c: &CloudForm, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let k = look.colors();
    let pad = t.space.sp12;
    Card::new().show(ui, |ui| {
        let w = ui.available_width();
        let n = CloudProvider::ALL.len();
        let (rect, resp) = widgets::allocate(
            ui,
            vec2(w, n as f32 * ROW_H),
            widgets::sense(true),
            Some(ui.scope_id().with("providers")),
        );
        let items: Vec<Item> = CloudProvider::ALL
            .iter()
            .enumerate()
            .map(|(i, p)| Item {
                rect: Rect::from_min_size(
                    pos2(rect.left(), rect.top() + i as f32 * ROW_H),
                    vec2(w, ROW_H),
                ),
                enabled: true,
                name: p.name().to_string(),
                description: p.about().to_string(),
            })
            .collect();
        let value = CloudProvider::ALL.iter().position(|p| *p == c.provider);
        let g = radio_group(ui, PROVIDER, rect, &resp, &items, value);
        for (i, p) in CloudProvider::ALL.iter().enumerate() {
            let r = items[i].rect;
            let selected = value == Some(i);
            radio_row_back(ui, r, i, n, selected, g.items[i].hovered(), g.ring);
            let y = r.center().y;
            toggle::paint_radio(
                ui.painter(),
                &k,
                pos2(r.left() + pad + toggle::BOX / 2.0, y),
                selected,
                true,
                g.items[i].hovered(),
            );
            let x = r.left() + pad + toggle::BOX + ROW_GAP;
            line_at(ui, p.name(), Type::UiMedium, k.text, x, y, NAME_W);
            line_at(
                ui,
                p.about(),
                Type::Ui,
                k.text_muted,
                x + NAME_W + ROW_GAP,
                y,
                r.right() - pad - x - NAME_W - ROW_GAP,
            );
        }
        if let Some(i) = g.chosen {
            send(out, A::Provider(CloudProvider::ALL[i]));
        }
    });
}

/// The fill, line and ring of a radio row in a card.
fn radio_row_back(ui: &Ui, r: Rect, i: usize, n: usize, selected: bool, hovered: bool, ring: bool) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let corners = row_corners(i, n, t.radius.md);
    if selected {
        ui.painter().rect_filled(r, corners, c.selected);
    } else if hovered {
        ui.painter().rect_filled(r, corners, c.hover);
    }
    if i > 0 {
        ui.painter().hline(
            r.x_range(),
            r.top() + 0.5,
            Stroke::new(t.stroke.hairline, c.border_subtle),
        );
    }
    if selected && ring {
        widgets::focus_ring_inside(ui.painter(), r, 0.0, &look);
    }
}

/// "Where do I get a key?" with the `external` icon: opens the provider's site.
fn link(ui: &mut Ui, s: &str, url: &str) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let g = look.layout(ui.ctx(), s, Type::Small, c.text_muted, Fit::Extend);
    let sz = t.size.fixed.icon_sm;
    let size = vec2(
        g.size().x + t.space.sp4 + sz,
        g.size().y.max(t.size.fixed.hit_min),
    );
    let (r, resp) = widgets::allocate(ui, size, widgets::sense(true), None);
    let y = r.center().y;
    let ink = if resp.hovered() { c.text } else { c.text_muted };
    let tr = Rect::from_min_size(widgets::text_pos(r.left(), y, g.size().y), g.size());
    ui.painter().galley(tr.min, g, ink);
    ui.painter().hline(
        tr.x_range(),
        tr.bottom() - 1.0,
        Stroke::new(t.stroke.hairline, ink),
    );
    icons::paint(
        ui.painter(),
        Icon::External,
        pos2(tr.right() + t.space.sp4 + sz / 2.0, y),
        sz,
        ink,
    );
    if widgets::state(ui, &resp, true, None).ring {
        widgets::focus_ring(ui.painter(), r, t.radius.xs, &look);
    }
    let name = s.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Link, true, &name));
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if resp.clicked() {
        ui.ctx().open_url(OpenUrl::new_tab(url));
    }
}

// ---------------------------------------------------------------------------------------
// A server I already run

fn server(ui: &mut Ui, s: &ServerForm, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let k = look.colors();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = t.space.sp8;
        for p in Preset::ALL {
            let on = s.preset == p;
            let mut chip = Chip::new(p.chip()).preset().selected(on);
            if on {
                chip = chip.glyph(Glyph::Check);
            }
            if ui.add(chip).clicked() && !on {
                send(out, A::Preset(p));
            }
        }
    });
    ui.add_space(t.space.sp16);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = t.space.sp12;
        let key_w = SERVER_KEY_W.min(ui.available_width() / 2.0);
        let url_w = (ui.available_width() - key_w - t.space.sp12).max(0.0);
        let mut url = s.url.clone();
        let mut enter = false;
        ui.allocate_ui_with_layout(vec2(url_w, 0.0), Layout::top_down(Align::Min), |ui| {
            let r = ui.add(TextField::new(&mut url, "Server address").labelled());
            if r.changed() {
                send(out, A::ServerUrl(url.clone()));
            }
            enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        });
        let mut key = s.key.expose().to_string();
        ui.allocate_ui_with_layout(vec2(key_w, 0.0), Layout::top_down(Align::Min), |ui| {
            let r = ui.add(
                TextField::new(&mut key, "API key")
                    .labelled()
                    .secret()
                    .placeholder("Only if the server needs one"),
            );
            if r.changed() {
                send(out, A::ServerKey(ApiKey::new(key.clone())));
            }
        });
        if enter && !s.check.is_running() {
            send(out, A::TestServer);
        }
    });
    ui.add_space(t.space.sp16);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = t.space.sp12;
        let mut detect = Button::new("Detect").loading(s.check.is_running());
        if s.url.trim().is_empty() {
            detect = detect.disabled("Type the server's address first");
        }
        if ui.add(detect).clicked() {
            send(out, A::TestServer);
        }
        if let Some(line) = s.result_line() {
            let (mark, ink) = match &s.check {
                Check::Running => (
                    Some((Mark::from(Glyph::Spinner), k.text_muted)),
                    k.text_muted,
                ),
                Check::Failed(_) => (Some((Mark::from(Icon::Error), k.error)), k.error),
                _ if s.models.is_empty() => (None, k.text_muted),
                _ => (Some((Mark::from(Glyph::Check), k.success)), k.text),
            };
            state_line(ui, mark, &line, ink);
        }
    });
    if s.answered() {
        ui.add_space(t.space.sp16);
        if s.models.is_empty() {
            let mut typed = s.typed.clone();
            if ui
                .add(
                    TextField::new(&mut typed, names::MODEL)
                        .labelled()
                        .placeholder("The model's name"),
                )
                .changed()
            {
                send(out, A::ServerTyped(typed));
            }
        } else {
            server_models(ui, s, out);
        }
    }
    ui.add_space(t.space.sp16);
    let mut window = i64::from(s.window);
    ui.allocate_ui_with_layout(
        vec2(WINDOW_W.min(ui.available_width()), 0.0),
        Layout::top_down(Align::Min),
        |ui| {
            ui.add(
                NumberField::new(&mut window, "Context window")
                    .unit("tokens")
                    .range(1..=i64::from(u32::MAX))
                    .labelled(),
            );
        },
    );
    if window != i64::from(s.window)
        && let Ok(w) = u32::try_from(window)
    {
        send(out, A::ServerWindow(w));
    }
    ui.add_space(t.space.sp6);
    text(
        ui,
        WINDOW_HELP,
        Type::Small,
        k.text_muted,
        Fit::Wrap(ui.available_width()),
    );
}

/// The server's models, as radio rows.
fn server_models(ui: &mut Ui, s: &ServerForm, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let k = look.colors();
    let pad = t.space.sp12;
    Card::new().show(ui, |ui| {
        let w = ui.available_width();
        let n = s.models.len();
        let (rect, resp) = widgets::allocate(
            ui,
            vec2(w, n as f32 * ROW_H),
            widgets::sense(true),
            Some(ui.scope_id().with("server-models")),
        );
        let items: Vec<Item> = s
            .models
            .iter()
            .enumerate()
            .map(|(i, m)| Item {
                rect: Rect::from_min_size(
                    pos2(rect.left(), rect.top() + i as f32 * ROW_H),
                    vec2(w, ROW_H),
                ),
                enabled: true,
                name: m.clone(),
                description: String::new(),
            })
            .collect();
        let value = s
            .model
            .as_ref()
            .and_then(|m| s.models.iter().position(|x| x == m));
        let g = radio_group(ui, names::MODEL, rect, &resp, &items, value);
        for (i, m) in s.models.iter().enumerate() {
            let r = items[i].rect;
            let selected = value == Some(i);
            let hovered = g.items[i].hovered();
            radio_row_back(ui, r, i, n, selected, hovered, g.ring);
            let y = r.center().y;
            toggle::paint_radio(
                ui.painter(),
                &k,
                pos2(r.left() + pad + toggle::BOX / 2.0, y),
                selected,
                true,
                hovered,
            );
            let x = r.left() + pad + toggle::BOX + ROW_GAP;
            line_at(ui, m, Type::Code, k.text, x, y, r.right() - pad - x);
        }
        if let Some(i) = g.chosen {
            send(out, A::ServerModel(s.models[i].clone()));
        }
    });
}
