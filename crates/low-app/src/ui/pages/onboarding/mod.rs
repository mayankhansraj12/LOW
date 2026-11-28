//! First run (ui-spec.md 6.3): a top band with the mark, the stepper and "Skip for now";
//! the step's page in a column 640 wide; and, after the welcome, a bottom band with "Back"
//! and the main button. Enter presses the main button and Esc goes back, unless a control
//! has focus. No sidebar.
//!
//! The pages draw from [`AppModel::onboarding`] and report what the user did as
//! [`OnboardingAction`]s; every decision (what is enabled, what a download shows) is in
//! `low_view::app`.

pub mod model;
pub mod project;
pub mod welcome;

use crate::ui::UiCache;
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::theme::{self, Fit, Look, Type, look};
use crate::ui::widgets::{self, Button, Menu};
use egui::{
    Align, Color32, CornerRadius, Frame, Key, Layout, Modifiers, Rect, Response, Role, Sense,
    Stroke, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};
use low_view::Theme;
use low_view::app::{AppModel, OnboardingAction as A, Step, UiAction};

/// The bottom band's height (ui-spec.md 4.4; no token).
const FOOT_H: f32 = 56.0;
/// A step's circle in the stepper, and the line between two steps (ui-spec.md 6.3).
const STEP_DOT: f32 = 18.0;
const STEP_LINE: f32 = 24.0;

fn send(out: &mut Vec<UiAction>, a: A) {
    out.push(UiAction::Onboarding(a));
}

/// The onboarding route, as the A1 frame calls it.
pub fn show(root: &mut Ui, model: &AppModel, step: Step, _theme: &Theme, out: &mut Vec<UiAction>) {
    page(root, model, step, out);
}

/// The onboarding route in the form of ui-spec.md 12.3, for the shell's frame.
pub fn screen(root: &mut Ui, model: &AppModel, _cache: &mut UiCache, out: &mut Vec<UiAction>) {
    if let low_view::app::Route::Onboarding(step) = model.route {
        page(root, model, step, out);
    }
}

/// One step of onboarding, filling `root`.
pub fn page(root: &mut Ui, model: &AppModel, step: Step, out: &mut Vec<UiAction>) {
    let look = look(root);
    let c = look.colors();
    // Enter and Esc belong to the page only while no control has focus (7.2: focus starts
    // nowhere on onboarding).
    let free_keys = root.ctx().memory(|m| m.focused().is_none());
    let width = root.max_rect().width();
    let mut acted = Vec::new();
    top_band(root, step, &mut acted);
    if step != Step::Welcome {
        bottom_band(root, model, step, &mut acted);
    }
    egui::CentralPanel::default()
        .frame(Frame::new().fill(c.background))
        .show(root, |ui| match step {
            Step::Welcome => welcome::page(ui, &mut acted),
            Step::Models => column(ui, |ui| {
                model::page(ui, model, width, &mut acted);
            }),
            Step::Project => column(ui, |ui| project::page(ui, model, &mut acted)),
        });
    if free_keys && !Menu::any_open(root.ctx()) {
        keys(root.ctx(), model, step, &mut acted);
    }
    out.extend(acted);
}

/// Enter presses the main button; Esc goes back.
fn keys(ctx: &egui::Context, model: &AppModel, step: Step, out: &mut Vec<UiAction>) {
    let (enter, esc) = ctx.input_mut(|i| {
        (
            i.consume_key(Modifiers::NONE, Key::Enter),
            i.consume_key(Modifiers::NONE, Key::Escape),
        )
    });
    let o = &model.onboarding;
    if enter {
        match step {
            Step::Welcome => send(out, A::Start),
            Step::Models if o.can_continue() => send(out, A::Continue),
            Step::Project if o.can_start() => send(out, A::Finish),
            _ => {}
        }
    }
    if esc && step != Step::Welcome {
        send(out, A::Back);
    }
}

/// The page's column: 640 wide (less on a narrow window), centred, 32 below the band,
/// scrolling when it is longer than the window.
fn column(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let look = look(ui);
    let t = look.tokens();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let w = ui.available_width();
            let col = column_width(w, &look);
            ui.horizontal_top(|ui| {
                ui.add_space(((w - col) / 2.0).max(0.0));
                ui.vertical(|ui| {
                    ui.set_width(col);
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.add_space(t.space.sp32);
                    add(ui);
                    ui.add_space(t.space.sp32);
                });
            });
        });
}

fn column_width(w: f32, look: &Look) -> f32 {
    let t = look.tokens();
    t.layout
        .onboarding_column
        .min(w - 2.0 * t.space.sp16)
        .max(0.0)
}

/// The top band: the mark and "LOW", the stepper centred, "Skip for now" at the right.
fn top_band(root: &mut Ui, step: Step, out: &mut Vec<UiAction>) {
    let look = look(root);
    let t = look.tokens();
    let c = look.colors();
    egui::Panel::top("onboarding-top")
        .exact_size(look.size.header)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().fill(c.background))
        .show(root, |ui| {
            let band = ui.max_rect();
            ui.painter().hline(
                band.x_range(),
                band.bottom() - 0.5,
                Stroke::new(t.stroke.hairline, c.border_subtle),
            );
            // The mark and the name.
            let y = band.center().y;
            let icon = t.size.fixed.icon;
            let x = band.left() + t.space.sp16;
            icons::paint(
                ui.painter(),
                Icon::Logo,
                pos2(x + icon / 2.0, y),
                icon,
                c.accent,
            );
            let g = look.layout(ui.ctx(), "LOW", Type::UiStrong, c.text_strong, Fit::Extend);
            ui.painter().galley(
                widgets::text_pos(x + icon + t.space.sp8, y, g.size().y),
                g,
                c.text_strong,
            );
            stepper(ui, band, step, out);
            let skip = Button::new("Skip for now").ghost();
            let w = skip.width(ui);
            let h = look.size.control;
            let r = Rect::from_min_size(
                pos2(band.right() - t.space.sp8 - w, y - h / 2.0),
                vec2(w, h),
            );
            if ui.put(r, skip).clicked() {
                send(out, A::Skip);
            }
        });
}

/// The stepper: per step a circle 18 across and its label, joined by lines 24 long. Done
/// steps can be clicked to go back.
fn stepper(ui: &mut Ui, band: Rect, step: Step, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let gap = t.space.sp8;
    let label_gap = t.space.sp6;
    // Labels are `small` (the spec's weight 500 has no step of its own in the scale).
    let labels: Vec<f32> = Step::ALL
        .iter()
        .map(|s| look.text_width(ui.ctx(), s.label(), Type::Small))
        .collect();
    let widths: Vec<f32> = labels.iter().map(|l| STEP_DOT + label_gap + l).collect();
    let total = widths.iter().sum::<f32>() + (Step::ALL.len() - 1) as f32 * (2.0 * gap + STEP_LINE);
    let y = band.center().y;
    let mut x = band.center().x - total / 2.0;
    let whole = Rect::from_min_size(pos2(x, y - STEP_DOT / 2.0), vec2(total, STEP_DOT));
    let group = ui.interact(whole, ui.scope_id().with("stepper"), Sense::hover());
    let name = format!("Step {} of {}", step.number(), Step::COUNT);
    group.widget_info(|| WidgetInfo::labeled(Role::Group, true, &name));
    let child = ui.new_child(
        UiBuilder::new()
            .max_rect(whole.expand(t.space.sp4))
            .accessibility_parent(group.id),
    );
    for (i, s) in Step::ALL.into_iter().enumerate() {
        let w = widths[i];
        let r = Rect::from_min_size(pos2(x, y - STEP_DOT / 2.0), vec2(w, STEP_DOT));
        let done = s.number() < step.number();
        let current = s == step;
        let mut hovered = false;
        if done {
            let resp = child.interact(
                r.expand(t.space.sp2),
                child.scope_id().with(i),
                Sense::click(),
            );
            hovered = resp.hovered();
            if resp.clicked() {
                send(out, A::GoTo(s));
            }
            let label = s.label();
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
            if widgets::state(ui, &resp, true, None).ring {
                widgets::focus_ring(ui.painter(), r, STEP_DOT / 2.0, &look);
            }
        }
        let p = ui.painter();
        let dot = pos2(r.left() + STEP_DOT / 2.0, y);
        let radius = STEP_DOT / 2.0 - 0.5;
        let label_ink = if current {
            c.text_strong
        } else if done && hovered {
            c.text
        } else {
            c.text_muted
        };
        if current {
            p.circle_filled(dot, STEP_DOT / 2.0, c.accent);
            let g = look.layout_numbers(
                ui.ctx(),
                s.number().to_string(),
                Type::Micro,
                c.on_accent,
                Fit::Extend,
            );
            p.galley(dot - g.size() / 2.0, g, c.on_accent);
        } else if done {
            p.circle_stroke(dot, radius, Stroke::new(t.stroke.hairline, c.accent));
            icons::paint(p, Glyph::Check, dot, t.size.fixed.status_glyph, c.accent);
        } else {
            p.circle_stroke(dot, radius, Stroke::new(t.stroke.hairline, c.border_strong));
            let g = look.layout_numbers(
                ui.ctx(),
                s.number().to_string(),
                Type::Micro,
                c.text_muted,
                Fit::Extend,
            );
            p.galley(dot - g.size() / 2.0, g, c.text_muted);
        }
        let g = look.layout(ui.ctx(), s.label(), Type::Small, label_ink, Fit::Extend);
        p.galley(
            widgets::text_pos(r.left() + STEP_DOT + label_gap, y, g.size().y),
            g,
            label_ink,
        );
        x += w;
        if i + 1 < Step::ALL.len() {
            let line = Rect::from_min_size(
                pos2(x + gap, y - t.stroke.hairline / 2.0),
                vec2(STEP_LINE, t.stroke.hairline),
            );
            p.rect_filled(line, 0.0, c.border);
            x += 2.0 * gap + STEP_LINE;
        }
    }
}

/// The bottom band: "Back" and the main button, right-aligned to the column.
fn bottom_band(root: &mut Ui, model: &AppModel, step: Step, out: &mut Vec<UiAction>) {
    let look = look(root);
    let t = look.tokens();
    let c = look.colors();
    let o = &model.onboarding;
    egui::Panel::bottom("onboarding-foot")
        .exact_size(FOOT_H)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().fill(c.background))
        .show(root, |ui| {
            let band = ui.max_rect();
            ui.painter().hline(
                band.x_range(),
                band.top() + 0.5,
                Stroke::new(t.stroke.hairline, c.border_subtle),
            );
            let col = column_width(band.width(), &look);
            let right = band.center().x + col / 2.0;
            let (label, blocker, action) = match step {
                Step::Project => (
                    "Start",
                    (!o.can_start()).then_some("Choose or tick a folder first"),
                    A::Finish,
                ),
                _ => ("Continue", o.continue_blocker(), A::Continue),
            };
            let mut main = Button::new(label).primary().large();
            if o.saving && step == Step::Models {
                main = main.loading(true);
            } else if let Some(why) = blocker {
                main = main.disabled(why);
            }
            let back = Button::new("Back").large();
            let h = look.size.control_lg;
            let top = band.top() + t.space.sp12;
            let main_w = main.width(ui);
            let back_w = back.width(ui);
            let main_r = Rect::from_min_size(pos2(right - main_w, top), vec2(main_w, h));
            let back_r = Rect::from_min_size(
                pos2(main_r.left() - t.space.sp8 - back_w, top),
                vec2(back_w, h),
            );
            if ui.put(back_r, back).clicked() {
                send(out, A::Back);
            }
            if ui.put(main_r, main).clicked() {
                send(out, action);
            }
        });
}

// ---------------------------------------------------------------------------------------
// What the pages share

/// One run of text as a label node.
pub(super) fn text(ui: &mut Ui, text: &str, ty: Type, color: Color32, fit: Fit) -> Response {
    let look = look(ui);
    let g = look.layout(ui.ctx(), text, ty, color, fit);
    let (r, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
    let cut = g.elided;
    ui.painter().galley(r.min, g, color);
    let t = text.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &t));
    if cut { resp.on_hover_text(text) } else { resp }
}

/// Paint one line of text at `x`, centred on `y`, cut to `max_w`.
pub(super) fn line_at(
    ui: &mut Ui,
    s: &str,
    ty: Type,
    color: Color32,
    x: f32,
    y: f32,
    max_w: f32,
) -> Rect {
    let look = look(ui);
    let g = look.layout(ui.ctx(), s, ty, color, Fit::Truncate(max_w.max(0.0)));
    paint_galley(ui, g, color, x, y)
}

/// [`line_at`] for numbers that change in place, in tabular figures.
pub(super) fn numbers_at(
    ui: &mut Ui,
    s: &str,
    ty: Type,
    color: Color32,
    x: f32,
    y: f32,
    max_w: f32,
) -> Rect {
    let look = look(ui);
    let g = look.layout_numbers(ui.ctx(), s, ty, color, Fit::Truncate(max_w.max(0.0)));
    paint_galley(ui, g, color, x, y)
}

fn paint_galley(ui: &Ui, g: std::sync::Arc<egui::Galley>, color: Color32, x: f32, y: f32) -> Rect {
    let r = Rect::from_min_size(widgets::text_pos(x, y, g.size().y), g.size());
    ui.painter().galley(r.min, g, color);
    r
}

/// The page's title in `title` type, and one line of `ui` `text_muted` under it.
pub(super) fn heading(ui: &mut Ui, title: &str, line: &str) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let g = look.layout(ui.ctx(), title, Type::Title, c.text_strong, Fit::Wrap(w));
    let (r, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(r.min, g, c.text_strong);
    let name = title.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &name));
    ui.add_space(t.space.sp4);
    text(ui, line, Type::Ui, c.text_muted, Fit::Wrap(w));
}

/// A section's heading in `subheading`, with a line in `small` `text_muted` after it.
pub(super) fn section(ui: &mut Ui, title: &str, line: Option<&str>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = t.space.sp8;
        let g = look.layout(
            ui.ctx(),
            title,
            Type::Subheading,
            c.text_strong,
            Fit::Extend,
        );
        let (r, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
        ui.painter().galley(r.min, g, c.text_strong);
        let name = title.to_string();
        resp.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &name));
        if let Some(l) = line {
            text(ui, l, Type::Small, c.text_muted, Fit::Extend);
        }
    });
}

/// A glyph or icon and a line of text: a check's result, a download's state.
pub(super) fn state_line(
    ui: &mut Ui,
    mark: Option<(icons::Mark, Color32)>,
    s: &str,
    color: Color32,
) {
    let look = look(ui);
    let t = look.tokens();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = t.space.sp6;
        if let Some((m, tint)) = mark {
            let sz = match m {
                icons::Mark::Glyph(_) => t.size.fixed.status_glyph,
                icons::Mark::Icon(_) => t.size.fixed.icon_sm,
            };
            let h = look.line(Type::Ui);
            let (r, _) = ui.allocate_exact_size(vec2(sz, h), Sense::hover());
            icons::paint(ui.painter(), m, r.center(), sz, tint);
        }
        text(ui, s, Type::Ui, color, Fit::Truncate(ui.available_width()));
    });
}

/// The corners of row `i` of `n` in a card: the first and last take the card's radius.
pub(super) fn row_corners(i: usize, n: usize, radius: f32) -> CornerRadius {
    let r = radius.round().clamp(0.0, 255.0) as u8;
    CornerRadius {
        nw: if i == 0 { r } else { 0 },
        ne: if i == 0 { r } else { 0 },
        sw: if i + 1 == n { r } else { 0 },
        se: if i + 1 == n { r } else { 0 },
    }
}

/// Lay out `add` inside `rect` with `layout`.
pub(super) fn cell<R>(
    ui: &mut Ui,
    rect: Rect,
    layout: Layout,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    ui.scope_builder(UiBuilder::new().max_rect(rect).layout(layout), add)
        .inner
}

pub(super) fn right_centered() -> Layout {
    Layout::right_to_left(Align::Center)
}

pub(super) fn left_centered() -> Layout {
    Layout::left_to_right(Align::Center)
}

/// One option of a radio group: where it is, whether it can be chosen, and its name and
/// description for assistive technology.
pub(super) struct Item {
    pub rect: Rect,
    pub enabled: bool,
    pub name: String,
    pub description: String,
}

/// What a radio group's options did this frame.
pub(super) struct Group {
    pub items: Vec<Response>,
    /// An option clicked, or moved to with the arrow keys (not the current one).
    pub chosen: Option<usize>,
    /// The focus ring shows, on the current option.
    pub ring: bool,
}

/// A radio group over the options `items` laid out in `rect` (allocated as `resp`): one Tab
/// stop, the arrow keys move and choose, a click chooses (ui-spec.md 5.7, 7.2).
pub(super) fn radio_group(
    ui: &mut Ui,
    name: &str,
    rect: Rect,
    resp: &Response,
    items: &[Item],
    value: Option<usize>,
) -> Group {
    let enabled = ui.is_enabled() && items.iter().any(|i| i.enabled);
    let flags: Vec<bool> = items.iter().map(|i| i.enabled && enabled).collect();
    let mut chosen = arrow_choice(ui, resp, value, &flags);
    let ring = widgets::state(ui, resp, enabled, None).ring;
    let child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .accessibility_parent(resp.id),
    );
    let mut out = Vec::with_capacity(items.len());
    for (i, it) in items.iter().enumerate() {
        let live = flags[i];
        let r = child.interact(
            it.rect,
            resp.id.with(i),
            if live { Sense::CLICK } else { Sense::hover() },
        );
        if r.clicked() && live {
            chosen = Some(i);
        }
        let selected = value == Some(i);
        let (n, d) = (it.name.clone(), it.description.clone());
        r.widget_info(|| WidgetInfo::selected(Role::RadioButton, live, selected, &n));
        if !d.is_empty() {
            ui.ctx()
                .accesskit_node_builder(r.id, |node| node.set_description(d));
        }
        out.push(r);
    }
    let name = name.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::RadioGroup, enabled, &name));
    Group {
        items: out,
        chosen: chosen.filter(|c| Some(*c) != value),
        ring,
    }
}

/// The arrow keys of a radio group with focus: the option they move to, if any.
fn arrow_choice(ui: &Ui, resp: &Response, value: Option<usize>, enabled: &[bool]) -> Option<usize> {
    if !resp.has_focus() || enabled.is_empty() {
        return None;
    }
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            resp.id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        )
    });
    let (back, fwd) = ui.input_mut(|i| {
        let back = i.consume_key(Modifiers::NONE, Key::ArrowUp)
            | i.consume_key(Modifiers::NONE, Key::ArrowLeft);
        let fwd = i.consume_key(Modifiers::NONE, Key::ArrowDown)
            | i.consume_key(Modifiers::NONE, Key::ArrowRight);
        (back, fwd)
    });
    if !(back || fwd) {
        return None;
    }
    let n = enabled.len();
    let mut i = value.unwrap_or(if fwd { n - 1 } else { 0 }).min(n - 1);
    for _ in 0..n {
        i = if fwd { (i + 1) % n } else { (i + n - 1) % n };
        if enabled[i] {
            return Some(i);
        }
    }
    None
}

/// The fill and outline of a radio card (ui-spec.md 5.7).
pub(super) fn paint_card(ui: &Ui, r: Rect, selected: bool, hovered: bool, ring: bool) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let p = widgets::painter(ui);
    let radius = theme::corner(t.radius.md);
    p.rect_filled(r, radius, c.surface);
    let outline = if selected {
        p.rect_filled(r, radius, c.accent_soft);
        c.accent
    } else if hovered {
        c.border_strong
    } else {
        c.border
    };
    p.rect_stroke(
        r,
        radius,
        Stroke::new(t.stroke.hairline, outline),
        egui::StrokeKind::Inside,
    );
    if selected && ring {
        widgets::focus_ring(&p, r, t.radius.md, &look);
    }
}
