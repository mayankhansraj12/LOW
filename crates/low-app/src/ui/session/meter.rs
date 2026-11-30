//! The context meter and its popover (ui-spec.md 5.18).
//!
//! A button 20 high at the right of the chat status line: a bar 56 x 6 filled up to
//! `used / window` in `meter_ok`, `meter_warn` from `warn_at` and `meter_crit` from
//! `compact_at`, with 1 pt marks at both; then the label of `low_view::format::meter`. From
//! `warn_at` an `alert` glyph comes first and the label is in `text`. A click or Enter opens
//! the context popover: the breakdown by category, what is cached, what re-reading costs,
//! and "Compact…" (which asks first) and "Open the Context tab".

use crate::OpSink;
use crate::ui::a11y::names;
use crate::ui::icons::{self, Icon};
use crate::ui::motion::Motion;
use crate::ui::theme::{self, Fit, Look, Type, look};
use crate::ui::widgets::{Button, Popover, focus_ring, painter, state, tooltip};
use egui::{
    Id, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use low_types::{Categories, Command, ContextMeter, Op};
use low_view::format::{self, Meter, MeterState};
use low_view::motion::{Curve, Settle, Spring};

/// The meter button is 20 high (ui-spec.md 5.18; not a token).
const HEIGHT: f32 = 20.0;
/// The bar's radius.
const BAR_RADIUS: f32 = 3.0;
/// The category bars of the popover are 4 high.
const CATEGORY_BAR_H: f32 = 4.0;

/// What the meter draws from.
#[derive(Clone, Copy, Debug)]
pub struct MeterProps<'a> {
    pub meter: &'a ContextMeter,
    /// The model runs on this computer: re-reading the context costs time worth stating.
    pub local: bool,
    /// `context.auto_compact` is on.
    pub auto_compact: bool,
    /// The window is compact: the bar only, the numbers in its tooltip (ui-spec.md 4.5).
    pub bar_only: bool,
    /// What the files in the tray add to the next request (plan-attachments 7.7): a share
    /// after the used fill, and "18.2K + 45K / 1M".
    pub pending: u32,
}

/// What the user asked for in the popover that the session carries out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeterAction {
    /// "Open the Context tab" of the inspector.
    OpenContext,
}

impl MeterProps<'_> {
    fn view(&self) -> Meter {
        let mut m = format::meter(self.meter, self.local, self.auto_compact);
        if self.pending > 0 {
            let cm = self.meter;
            let (used, add, window) = (
                format::tokens(cm.used),
                format::tokens(self.pending),
                format::tokens(cm.window),
            );
            let first = if self.compacts_first() {
                " · compacts first"
            } else {
                ""
            };
            m.label = format!("{used} + {add} / {window}{first}");
            m.spoken = format!("{}, the attached files add {add}", m.spoken);
        }
        m
    }

    /// Used and pending reach `compact_at`: the files' share is `meter_warn`.
    fn compacts_first(&self) -> bool {
        let m = self.meter;
        m.compact_at > 0 && m.used.saturating_add(self.pending) >= m.compact_at
    }

    /// The pending share as a part of the bar, 0 to what is left of it.
    fn pending_fill(&self) -> f32 {
        let m = self.meter;
        if m.window == 0 {
            return 0.0;
        }
        let used = (m.used as f32 / m.window as f32).clamp(0.0, 1.0);
        (self.pending as f32 / m.window as f32).clamp(0.0, 1.0 - used)
    }
}

/// The non-zero categories of a context, largest first, by their names in the popover.
pub fn categories(by: &Categories) -> Vec<(&'static str, u32)> {
    let mut rows: Vec<(&'static str, u32)> = [
        ("Tool results", by.tool_results),
        ("Replies", by.assistant),
        ("Tool definitions", by.tools),
        ("System prompt", by.system),
        ("Memory and summary", by.memory),
        ("Your messages", by.user),
        ("Pinned notes", by.pins),
        ("Reasoning", by.thinking),
        ("Images", by.images),
        ("Attached files", by.files),
    ]
    .into_iter()
    .filter(|(_, n)| *n > 0)
    .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    rows
}

/// The facts under the categories: what is cached, what re-reading costs, what is free.
pub fn facts(m: &ContextMeter, local: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut cache = Vec::new();
    if m.cached_prefix > 0 {
        cache.push(format!(
            "Cached on the server {}",
            format::tokens(m.cached_prefix)
        ));
    }
    if local && m.read_tps > 0.0 {
        let reads = format!("reads {}", format::speed(m.read_tps));
        cache.push(if cache.is_empty() {
            capitalized(&reads)
        } else {
            reads
        });
    }
    if !cache.is_empty() {
        out.push(cache.join(" · "));
    }
    if local && m.read_tps > 0.0 && m.full_reread_secs > 0.0 {
        out.push(format!(
            "Re-reading everything: about {}",
            format::estimate(f64::from(m.full_reread_secs))
        ));
    }
    out.push(format!(
        "{} free, {} of it kept for the reply",
        format::tokens(m.free),
        format::tokens(m.reserved_output)
    ));
    out
}

/// What "Compact…" asks before compacting (ui-spec.md 6.1.5); the sentence about time only
/// for a local model whose reading speed is known.
pub fn compact_question(m: &ContextMeter, local: bool) -> String {
    let mut s =
        String::from("Compact the conversation? LOW writes a summary and carries on from it.");
    if local && m.read_tps > 0.0 && m.full_reread_secs > 0.0 {
        s += &format!(
            " Re-reading everything now would take about {}; after compacting it takes less.",
            format::estimate(f64::from(m.full_reread_secs))
        );
    }
    s
}

fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// The width the meter takes.
pub fn width(ui: &Ui, props: &MeterProps<'_>) -> f32 {
    let look = look(ui);
    let t = look.tokens();
    let m = props.view();
    let gap = t.space.sp6;
    let glyph = if m.state == MeterState::Ok {
        0.0
    } else {
        t.size.fixed.status_glyph + gap
    };
    let label = if props.bar_only {
        0.0
    } else {
        gap + look.numbers_width(ui.ctx(), &m.label, Type::Small)
    };
    2.0 * t.space.sp6 + glyph + t.size.fixed.meter_bar_w + label
}

/// The popover's own state: whether "Compact…" asks.
#[derive(Clone, Copy, Debug, Default)]
struct PopoverState {
    confirm: bool,
}

/// Draw the meter; a click or Enter opens its popover.
pub fn meter(
    ui: &mut Ui,
    props: &MeterProps<'_>,
    sink: &dyn OpSink,
    out: &mut Vec<MeterAction>,
) -> Response {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let mut m = props.view();
    let w = width(ui, props);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, HEIGHT), Sense::click());
    let st = state(ui, &resp, true, None);
    let warn = m.state != MeterState::Ok;
    // The fill glides to a new value on `smooth`; crossing a mark upwards pulses the bar
    // once (plan-frontier 1.7 #16).
    let ctx = ui.ctx().clone();
    let id = resp.id.with("low-meter");
    m.fill = Motion::spring(
        &ctx,
        id.with("fill"),
        m.fill,
        Spring::smooth(),
        Settle::UNIT,
    )
    .clamp(0.0, 1.0);
    let pulse = pulse(&ctx, id, m.state, t.motion.slow_ms);
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        if st.hovered || Popover::is_open(ui.ctx(), resp.id) {
            p.rect_filled(rect, theme::corner(t.radius.xs), c.hover);
        }
        let gap = t.space.sp6;
        let y = rect.center().y;
        let mut x = rect.left() + t.space.sp6;
        if warn {
            let glyph = t.size.fixed.status_glyph;
            let color = if m.state == MeterState::Critical {
                c.error
            } else {
                c.warning
            };
            icons::paint(&p, Icon::Alert, pos2(x + glyph / 2.0, y), glyph, color);
            x += glyph + gap;
        }
        let bar = Rect::from_min_size(
            pos2(x, y - t.size.fixed.meter_bar_h / 2.0),
            vec2(t.size.fixed.meter_bar_w, t.size.fixed.meter_bar_h),
        );
        paint_bar(&p, &look, bar, &m);
        // The files in the tray: the same colour at 40 % after the used fill (stripes in
        // the high-contrast profile), `meter_warn` when they would make it compact first;
        // it comes and goes on `smooth`.
        let share = Motion::spring(
            &ctx,
            id.with("pending"),
            props.pending_fill(),
            Spring::smooth(),
            Settle::UNIT,
        )
        .max(0.0);
        if share > 0.0005 {
            let base = match (props.compacts_first(), m.state) {
                (true, _) => c.meter_warn,
                (_, MeterState::Ok) => c.meter_ok,
                (_, MeterState::Warning) => c.meter_warn,
                (_, MeterState::Critical) => c.meter_crit,
            };
            let x0 = bar.left() + (m.fill * bar.width()).round();
            let w = (share * bar.width()).round().max(1.0);
            let r = Rect::from_min_size(
                pos2(x0, bar.top()),
                vec2(w.min(bar.right() - x0), bar.height()),
            );
            if look.palette.high_contrast {
                let mut x = r.left();
                while x < r.right() {
                    p.vline(x + 0.5, r.y_range(), Stroke::new(1.0, base));
                    x += 2.0;
                }
            } else {
                p.rect_filled(r, theme::corner(BAR_RADIUS), base.gamma_multiply(0.4));
            }
        }
        if pulse > 0.0 {
            let color = match m.state {
                MeterState::Critical => c.meter_crit,
                _ => c.meter_warn,
            };
            p.rect_stroke(
                bar.expand(1.0 + 3.0 * (1.0 - pulse)),
                theme::corner(BAR_RADIUS + 2.0),
                Stroke::new(1.5, color.gamma_multiply(pulse)),
                StrokeKind::Outside,
            );
        }
        if !props.bar_only {
            let ink = if warn { c.text } else { c.text_muted };
            let g = look.layout_numbers(ui.ctx(), &m.label, Type::Small, ink, Fit::Extend);
            p.galley(pos2(bar.right() + gap, y - g.size().y / 2.0), g, ink);
        }
        if st.ring {
            focus_ring(&p, rect, t.radius.xs, &look);
        }
    }
    let spoken = m.spoken.clone();
    resp.widget_info(|| WidgetInfo {
        label: Some(names::CONTEXT.to_string()),
        current_text_value: Some(spoken.clone()),
        ..WidgetInfo::new(Role::Button)
    });
    if props.bar_only && !Popover::is_open(ui.ctx(), resp.id) {
        tooltip::show(&resp, &m.label, None);
    }
    popover(ui, &resp, props, &m, sink, out);
    resp
}

/// How far the meter's one pulse has to go, 1 to 0 over `ms`: it starts when the state
/// rises across a mark (ok to warning, warning to critical), never on the first frame or
/// on the way down.
fn pulse(ctx: &egui::Context, id: Id, now: MeterState, ms: u32) -> f32 {
    let rank = |s: MeterState| match s {
        MeterState::Ok => 0u8,
        MeterState::Warning => 1,
        MeterState::Critical => 2,
    };
    let key = id.with("state");
    let (was, mut pulses) = ctx
        .data(|d| d.get_temp::<(u8, u32)>(key))
        .unwrap_or((rank(now), 0));
    if rank(now) > was {
        pulses += 1;
    }
    ctx.data_mut(|d| d.insert_temp(key, (rank(now), pulses)));
    if pulses == 0 {
        return 0.0;
    }
    Motion::tween_from(
        ctx,
        id.with("pulse").with(pulses),
        Some(1.0),
        0.0,
        ms,
        Curve::exit(),
    )
}

/// The bar: track, fill and the two marks (ui-spec.md 5.18).
pub fn paint_bar(p: &egui::Painter, look: &Look, bar: Rect, m: &Meter) {
    let t = look.tokens();
    let c = look.colors();
    let r = theme::corner(BAR_RADIUS);
    if look.palette.high_contrast {
        p.rect_stroke(
            bar,
            r,
            Stroke::new(t.stroke.hairline, c.border),
            StrokeKind::Inside,
        );
    } else {
        p.rect_filled(bar, r, c.border);
    }
    let fill = match m.state {
        MeterState::Ok => c.meter_ok,
        MeterState::Warning => c.meter_warn,
        MeterState::Critical => c.meter_crit,
    };
    let filled = (m.fill * bar.width()).round();
    if filled > 0.0 {
        p.rect_filled(
            Rect::from_min_size(bar.min, vec2(filled, bar.height())),
            r,
            fill,
        );
    }
    for mark in [m.warn_mark, m.compact_mark].into_iter().flatten() {
        let x = (bar.left() + mark * bar.width()).round() + 0.5;
        p.vline(
            x,
            bar.y_range(),
            Stroke::new(t.stroke.hairline, c.text_disabled),
        );
    }
}

fn popover(
    ui: &mut Ui,
    anchor: &Response,
    props: &MeterProps<'_>,
    m: &Meter,
    sink: &dyn OpSink,
    out: &mut Vec<MeterAction>,
) {
    let id: Id = anchor.id.with("low-context-popover");
    let mut st: PopoverState = ui.ctx().data(|d| d.get_temp(id)).unwrap_or_default();
    if !Popover::is_open(ui.ctx(), anchor.id) && !anchor.clicked() {
        st.confirm = false;
    }
    let mut close = false;
    Popover::new(anchor, names::CONTEXT).show(ui, |ui| {
        let look = look(ui);
        if st.confirm {
            close = confirm(ui, &look, props, sink, &mut st);
        } else {
            close = breakdown(ui, &look, props, m, &mut st, out);
        }
    });
    if close {
        Popover::close(ui.ctx(), anchor.id);
        st.confirm = false;
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, st));
}

/// The breakdown. Returns whether the popover closes.
fn breakdown(
    ui: &mut Ui,
    look: &Look,
    props: &MeterProps<'_>,
    m: &Meter,
    st: &mut PopoverState,
    out: &mut Vec<MeterAction>,
) -> bool {
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let cm = props.meter;
    let w = ui.available_width();
    ui.spacing_mut().item_spacing.y = t.space.sp6;
    // "Context" and the epoch.
    let line = look.line(Type::UiStrong);
    let (head, _) = ui.allocate_exact_size(vec2(w, line), Sense::hover());
    let g = look.layout(&ctx, "Context", Type::UiStrong, c.text_strong, Fit::Extend);
    ui.painter().galley(
        pos2(head.left(), head.center().y - g.size().y / 2.0),
        g,
        c.text_strong,
    );
    let epoch = format!("epoch {}", cm.epoch);
    let g = look.layout_numbers(&ctx, epoch, Type::Small, c.text_muted, Fit::Extend);
    ui.painter().galley(
        pos2(
            head.right() - g.size().x,
            head.center().y - g.size().y / 2.0,
        ),
        g,
        c.text_muted,
    );
    // The bar at full width, and the total.
    let (bar, _) = ui.allocate_exact_size(vec2(w, t.size.fixed.meter_bar_h), Sense::hover());
    paint_bar(ui.painter(), look, bar, m);
    let total = format!(
        "{} of {} tokens · {}",
        format::tokens(cm.used),
        format::tokens(cm.window),
        format::percent(f64::from(cm.used), f64::from(cm.window))
    );
    small(ui, look, &total, c.text);
    // The categories, largest first, each with a bar as long as its share of the largest.
    let rows = categories(&cm.by);
    let largest = rows.first().map_or(1, |r| r.1.max(1)) as f32;
    let name_w = w * 0.45;
    let num_w = w * 0.15;
    for (name, n) in &rows {
        let (row, _) = ui.allocate_exact_size(vec2(w, look.line(Type::Small)), Sense::hover());
        let y = row.center().y;
        let g = look.layout(&ctx, *name, Type::Small, c.text, Fit::Truncate(name_w));
        ui.painter()
            .galley(pos2(row.left(), y - g.size().y / 2.0), g, c.text);
        let g = look.layout_numbers(&ctx, format::tokens(*n), Type::Small, c.text, Fit::Extend);
        let num_right = row.left() + name_w + num_w;
        ui.painter().galley(
            pos2(num_right - g.size().x, y - g.size().y / 2.0),
            g,
            c.text,
        );
        let bar_left = num_right + t.space.sp8;
        let bar_w = ((row.right() - bar_left) * *n as f32 / largest)
            .round()
            .max(1.0);
        ui.painter().rect_filled(
            Rect::from_min_size(
                pos2(bar_left, y - CATEGORY_BAR_H / 2.0),
                vec2(bar_w, CATEGORY_BAR_H),
            ),
            0.0,
            c.border_strong,
        );
    }
    for f in facts(cm, props.local) {
        small(ui, look, &f, c.text_muted);
    }
    let mut close = false;
    let (row, _) = ui.allocate_exact_size(vec2(w, look.size.control), Sense::hover());
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(row)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = t.space.sp8;
    if child.add(Button::new("Compact…").small()).clicked() {
        st.confirm = true;
    }
    if child
        .add(Button::new("Open the Context tab").small())
        .clicked()
    {
        out.push(MeterAction::OpenContext);
        close = true;
    }
    close
}

/// "Compact…" asks first. Returns whether the popover closes.
fn confirm(
    ui: &mut Ui,
    look: &Look,
    props: &MeterProps<'_>,
    sink: &dyn OpSink,
    st: &mut PopoverState,
) -> bool {
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let text = compact_question(props.meter, props.local);
    let g = look.layout(ui.ctx(), text.as_str(), Type::Ui, c.text, Fit::Wrap(w));
    let (rect, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(rect.min, g, c.text);
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
    ui.add_space(t.space.sp12);
    let (row, _) = ui.allocate_exact_size(vec2(w, look.size.control), Sense::hover());
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(row)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing.x = t.space.sp8;
    if child.add(Button::new("Compact").primary()).clicked() {
        sink.send(Op::Command {
            command: Command::Compact,
        });
        return true;
    }
    if child.add(Button::new("Cancel")).clicked() {
        st.confirm = false;
    }
    false
}

fn small(ui: &mut Ui, look: &Look, text: &str, color: egui::Color32) {
    let w = ui.available_width();
    let g = look.layout(ui.ctx(), text, Type::Small, color, Fit::Wrap(w));
    let (rect, resp) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
    ui.painter().galley(rect.min, g, color);
    let text = text.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> ContextMeter {
        ContextMeter {
            files_bytes: 0,
            window: 64_000,
            used: 18_200,
            reserved_output: 8000,
            free: 45_800,
            by: Categories {
                system: 1600,
                tools: 2200,
                memory: 900,
                user: 500,
                assistant: 3900,
                tool_results: 9100,
                ..Default::default()
            },
            cached_prefix: 17_900,
            read_tps: 118.0,
            full_reread_secs: 150.0,
            warn_at: 44_800,
            compact_at: 57_600,
            epoch: 2,
        }
    }

    /// Crossing a mark upwards pulses once, over 320 ms; the first frame, the same state
    /// and the way down do not (plan-frontier 1.7 #16).
    #[test]
    fn crossing_a_mark_upwards_pulses_once() {
        let ctx = egui::Context::default();
        let id = Id::unique("meter");
        let frame = |state: MeterState| {
            let mut v = 0.0;
            let input = egui::RawInput {
                predicted_dt: 1.0 / 60.0,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| v = pulse(ui.ctx(), id, state, 320));
            out.textures_delta.clear();
            v
        };
        assert_eq!(frame(MeterState::Ok), 0.0, "the first frame");
        assert_eq!(frame(MeterState::Ok), 0.0);
        assert!(frame(MeterState::Warning) > 0.9, "crossing warn_at");
        let mut frames = 0;
        while frame(MeterState::Warning) > 0.0 {
            frames += 1;
            assert!(frames < 30, "still pulsing");
        }
        assert!(frames >= 15, "{frames} frames");
        assert_eq!(frame(MeterState::Ok), 0.0, "down: no pulse");
        assert!(
            frame(MeterState::Critical) > 0.9,
            "up two at once: one pulse"
        );
    }

    /// The popover of ui-spec.md 5.18, row for row.
    #[test]
    fn the_popover_lists_the_categories_and_facts_of_5_18() {
        let m = context();
        assert_eq!(
            categories(&m.by),
            [
                ("Tool results", 9100),
                ("Replies", 3900),
                ("Tool definitions", 2200),
                ("System prompt", 1600),
                ("Memory and summary", 900),
                ("Your messages", 500),
            ]
        );
        assert_eq!(
            facts(&m, true),
            [
                "Cached on the server 17.9K · reads 118 tok/s",
                "Re-reading everything: about 2.5 min",
                "45.8K free, 8K of it kept for the reply",
            ]
        );
        assert_eq!(
            facts(&m, false),
            [
                "Cached on the server 17.9K",
                "45.8K free, 8K of it kept for the reply"
            ]
        );
        assert_eq!(
            compact_question(&m, true),
            "Compact the conversation? LOW writes a summary and carries on from it. \
             Re-reading everything now would take about 2.5 min; after compacting it takes less."
        );
        assert_eq!(
            compact_question(&m, false),
            "Compact the conversation? LOW writes a summary and carries on from it."
        );
    }
}
