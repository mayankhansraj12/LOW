//! The Context tab (ui-spec.md 6.1.5): what fills the model's window, and what reading it
//! costs.
//!
//! ```text
//! Context                                         epoch 2
//! [==========|                             :       :     ]     bar 8 high
//! 18.2K of 64K tokens · 28 %
//! Warns at 70 % · compacts at 90 %
//! Tool results          9.1K  ============
//! Cached on the server            17.9K
//! Pins
//!  1  Always run cargo fmt before finishing        [x]
//! [Compact…]  [Clear…]  [Reload memory files]  [Full report]
//! ```
//!
//! The numbers come from the session's context meter through [`ContextFacts`], whose
//! words are the macOS app's (`ContextFacts.swift`), so both apps say the same.

use super::{InspectorAction, InspectorInput, fact, heading, text};
use crate::ui::icons::Icon;
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::widgets::{Button, IconButton, Popover, scroll};
use egui::{Align, Layout, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use low_types::{Categories, Command, ContextMeter, Op, Pin};
use low_view::format::{self, MeterState};

/// The tooltip of the context commands while a turn runs: they wait for it to end.
pub const WAITS_FOR_TURN: &str = "Runs when the current turn ends";
/// The question of the "Clear…" popover.
pub const CLEAR_PROMPT: &str = "Start fresh in this session? The conversation leaves the model's context. Files are not touched.";

/// The bar is 8 high (6.1.5) and its category bars 4.
const BAR_H: f32 = 8.0;
const CATEGORY_BAR_H: f32 = 4.0;

/// One category of what fills the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Category {
    pub name: &'static str,
    pub tokens: u32,
    /// "9.1K".
    pub value: String,
    /// Its share of the largest category, 0 to 1: the length of its bar.
    pub share: f32,
}

/// The numbers and words of the Context tab, from a context meter.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextFacts {
    /// "epoch 2".
    pub epoch: String,
    pub state: MeterState,
    /// `used / window`, 0 to 1, and the marks at `warn_at` and `compact_at` when known.
    pub fill: f32,
    pub warn_mark: Option<f32>,
    pub compact_mark: Option<f32>,
    /// "18.2K of 64K tokens · 28 %".
    pub usage: String,
    /// "Warns at 70 % · compacts at 90 %", when a mark is known.
    pub marks: Option<String>,
    /// The non-zero categories, largest first.
    pub categories: Vec<Category>,
    /// Cached on the server, reading speed and re-reading everything (local models only),
    /// then what is free and what is kept for the reply.
    pub facts: Vec<(&'static str, String)>,
    /// The bar's accessible value: "28 percent used, 18.2K of 64K tokens, re-reading takes
    /// about 2.5 minutes".
    pub spoken: String,
    /// What re-reading the whole context costs, "about 2.5 min", for a local model whose
    /// reading speed is known.
    pub reread: Option<String>,
}

/// The categories of `ContextMeter.by` with the names the tab shows, in the order of
/// their fields; ties in size keep this order.
pub fn named(by: &Categories) -> [(&'static str, u32); 9] {
    [
        ("System prompt", by.system),
        ("Tool definitions", by.tools),
        ("Memory and summary", by.memory),
        ("Pinned notes", by.pins),
        ("Your messages", by.user),
        ("Replies", by.assistant),
        ("Reasoning", by.thinking),
        ("Tool results", by.tool_results),
        ("Images", by.images),
    ]
}

impl ContextFacts {
    /// `local`: the model runs on this computer, so reading costs are stated.
    pub fn of(m: &ContextMeter, local: bool) -> ContextFacts {
        let frac = |n: u32| (m.window > 0).then(|| (n as f32 / m.window as f32).clamp(0.0, 1.0));
        let pct = |n: u32| format::percent(f64::from(n), f64::from(m.window));
        let known = local && m.read_tps > 0.0 && m.full_reread_secs > 0.0;
        let (used, window) = (format::tokens(m.used), format::tokens(m.window));
        let mut marks = Vec::new();
        if m.warn_at > 0 {
            marks.push(format!("warns at {}", pct(m.warn_at)));
        }
        if m.compact_at > 0 {
            marks.push(format!("compacts at {}", pct(m.compact_at)));
        }
        let marks = (!marks.is_empty()).then(|| capitalized(&marks.join(" · ")));
        let mut named: Vec<(usize, (&'static str, u32))> = named(&m.by)
            .into_iter()
            .enumerate()
            .filter(|(_, (_, n))| *n > 0)
            .collect();
        named.sort_by(|(i, (_, a)), (j, (_, b))| b.cmp(a).then(i.cmp(j)));
        let largest = named.first().map_or(0, |(_, (_, n))| *n);
        let categories = named
            .into_iter()
            .map(|(_, (name, tokens))| Category {
                name,
                tokens,
                value: format::tokens(tokens),
                share: if largest > 0 {
                    tokens as f32 / largest as f32
                } else {
                    0.0
                },
            })
            .collect();
        let reread =
            known.then(|| format!("about {}", format::estimate(f64::from(m.full_reread_secs))));
        let mut facts = Vec::new();
        if local {
            facts.push(("Cached on the server", format::tokens(m.cached_prefix)));
            if m.read_tps > 0.0 {
                facts.push(("Reading speed", format::speed(m.read_tps)));
            }
            if let Some(r) = &reread {
                facts.push(("Re-reading everything", r.clone()));
            }
        }
        facts.push(("Free", format::tokens(m.free)));
        facts.push(("Kept for the reply", format::tokens(m.reserved_output)));
        let state = format::meter_state(m);
        let mut spoken = format!(
            "{} percent used, {used} of {window} tokens",
            format::percent_value(f64::from(m.used), f64::from(m.window))
        );
        match state {
            MeterState::Ok if known => {
                spoken += &format!(
                    ", re-reading takes about {}",
                    format::estimate_spoken(f64::from(m.full_reread_secs))
                )
            }
            MeterState::Warning => {
                spoken += &format!(", compacts at {}", format::tokens(m.compact_at))
            }
            _ => {}
        }
        ContextFacts {
            epoch: format!("epoch {}", m.epoch),
            state,
            fill: frac(m.used).unwrap_or(0.0),
            warn_mark: frac(m.warn_at).filter(|_| m.warn_at > 0),
            compact_mark: frac(m.compact_at).filter(|_| m.compact_at > 0),
            usage: format!("{used} of {window} tokens · {}", pct(m.used)),
            marks,
            categories,
            facts,
            spoken,
            reread,
        }
    }
}

fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// The question of the "Compact…" popover, with the price when it is known: "Re-reading
/// everything now would take about 2.5 min; after compacting it takes less." For a cloud
/// model, or a local one whose speed is not known, the sentence about time is left out.
pub fn compact_prompt(reread: Option<&str>) -> String {
    let mut text =
        "Compact the conversation? LOW writes a summary and carries on from it.".to_string();
    if let Some(r) = reread {
        text +=
            &format!(" Re-reading everything now would take {r}; after compacting it takes less.");
    }
    text
}

/// The Context tab.
pub(super) fn show(ui: &mut Ui, input: &InspectorInput<'_>, out: &mut Vec<InspectorAction>) {
    let state = input.state;
    let facts = ContextFacts::of(&state.meter, input.local);
    scroll::show(ui, scroll::vertical("inspector-context"), |ui| {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let pad = t.space.sp12;
        ui.add_space(pad);
        ui.horizontal(|ui| {
            ui.add_space(pad);
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - pad).max(0.0));
                ui.spacing_mut().item_spacing.y = t.space.sp6;
                let w = ui.available_width();
                // The heading, and the epoch at its right.
                ui.horizontal(|ui| {
                    heading(ui, "Context", Type::UiStrong, c.text_strong);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let f = look.numbers_format(Type::Small, c.text_muted);
                        super::text_in(ui, &facts.epoch, f, Fit::Extend);
                    });
                });
                bar(ui, &facts);
                let f = look.numbers_format(Type::Small, c.text);
                super::text_in(ui, &facts.usage, f, Fit::Truncate(w));
                if let Some(marks) = &facts.marks {
                    let f = look.numbers_format(Type::Small, c.text_muted);
                    super::text_in(ui, marks, f, Fit::Truncate(w));
                }
                if !facts.categories.is_empty() {
                    ui.add_space(t.space.sp8);
                    categories(ui, &facts.categories);
                }
                ui.add_space(t.space.sp8);
                for (label, value) in &facts.facts {
                    fact(ui, label, value);
                }
                pins(ui, &state.pins, out);
                ui.add_space(t.space.sp8);
                commands(ui, &facts, state.busy, out);
            });
        });
        ui.add_space(pad);
    });
}

/// The context meter at full width (6.1.5): 8 high, track `border` (an outline in the
/// high-contrast profile), the fill in `meter_ok`, `meter_warn` or `meter_crit`, and 1 pt
/// marks in `text_disabled` at `warn_at` and `compact_at`.
fn bar(ui: &mut Ui, facts: &ContextFacts) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, BAR_H), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let r = theme::corner(BAR_H / 2.0);
        if look.palette.high_contrast {
            p.rect_stroke(
                rect,
                r,
                Stroke::new(t.stroke.hairline, c.border),
                StrokeKind::Inside,
            );
        } else {
            p.rect_filled(rect, r, c.border);
        }
        let fill = match facts.state {
            MeterState::Ok => c.meter_ok,
            MeterState::Warning => c.meter_warn,
            MeterState::Critical => c.meter_crit,
        };
        let fw = (facts.fill * w).round();
        if fw > 0.0 {
            p.rect_filled(Rect::from_min_size(rect.min, vec2(fw, BAR_H)), r, fill);
        }
        for m in [facts.warn_mark, facts.compact_mark].into_iter().flatten() {
            let x = (rect.left() + (m * w).round()).min(rect.right() - t.stroke.hairline);
            p.rect_filled(
                Rect::from_min_size(pos2(x, rect.top()), vec2(t.stroke.hairline, BAR_H)),
                0.0,
                c.text_disabled,
            );
        }
    }
    let spoken = facts.spoken.clone();
    resp.widget_info(|| WidgetInfo {
        label: Some(crate::ui::a11y::names::CONTEXT.to_string()),
        current_text_value: Some(spoken.clone()),
        ..WidgetInfo::new(Role::Meter)
    });
}

/// The categories, largest first: the name in `small`, the tokens tabular, and a bar 4
/// high in `border_strong` whose length is its share of the largest (5.18).
fn categories(ui: &mut Ui, categories: &[Category]) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    let gap = t.space.sp8;
    let name_w = categories
        .iter()
        .map(|k| look.text_width(&ctx, k.name, Type::Small))
        .fold(0.0, f32::max);
    let value_w = categories
        .iter()
        .map(|k| look.numbers_width(&ctx, &k.value, Type::Small))
        .fold(0.0, f32::max);
    let bar_x = name_w + gap + value_w + gap;
    let bar_w = (w - bar_x).max(0.0);
    let h = look.line(Type::Small);
    for k in categories {
        let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        if ui.is_rect_visible(rect) {
            let p = ui.painter();
            let n = look.layout(&ctx, k.name, Type::Small, c.text, Fit::Extend);
            p.galley(rect.min, n, c.text);
            let v = look.layout_numbers(&ctx, k.value.as_str(), Type::Small, c.text, Fit::Extend);
            let vx = rect.left() + name_w + gap + value_w - v.size().x;
            p.galley(pos2(vx, rect.top()), v, c.text);
            let bw = (k.share * bar_w).round().max(1.0);
            let b = Rect::from_min_size(
                pos2(rect.left() + bar_x, rect.center().y - CATEGORY_BAR_H / 2.0),
                vec2(bw, CATEGORY_BAR_H),
            );
            p.rect_filled(b, theme::corner(2.0), c.border_strong);
        }
        let (name, value) = (k.name, k.value.clone());
        resp.widget_info(|| WidgetInfo {
            label: Some(name.to_string()),
            current_text_value: Some(value.clone()),
            ..WidgetInfo::new(Role::ListItem)
        });
    }
}

/// The pinned notes: each with its number and a small `close` button, "Unpin", which sends
/// `Command::Unpin`. Without pins the section is left out.
fn pins(ui: &mut Ui, pins: &[Pin], out: &mut Vec<InspectorAction>) {
    if pins.is_empty() {
        return;
    }
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    ui.add_space(t.space.sp8);
    heading(ui, "Pins", Type::SmallStrong, c.text_muted);
    for pin in pins {
        ui.push_id(pin.id, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = t.space.sp8;
                let f = look.numbers_format(Type::Small, c.text_muted);
                super::text_in(ui, &pin.id.to_string(), f, Fit::Extend);
                let room = (ui.available_width() - 24.0 - t.space.sp8).max(0.0);
                ui.allocate_ui_with_layout(
                    vec2(room, 24.0),
                    Layout::left_to_right(Align::Center),
                    |ui| text(ui, &pin.text, Type::Small, c.text, Fit::Truncate(room)),
                );
                if ui
                    .add(IconButton::new(Icon::Close, "Unpin").small())
                    .clicked()
                {
                    out.push(InspectorAction::Op(Op::Command {
                        command: Command::Unpin { id: pin.id },
                    }));
                }
            });
        });
    }
}

/// "Compact…" and "Clear…" ask first in a popover; "Reload memory files" and "Full report"
/// send their commands. While a turn runs they wait for it, which their tooltips say.
fn commands(ui: &mut Ui, facts: &ContextFacts, busy: bool, out: &mut Vec<InspectorAction>) {
    let t = look(ui).tokens();
    let tip = |b: Button<'static>| if busy { b.tooltip(WAITS_FOR_TURN) } else { b };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(t.space.sp8, t.space.sp8);
        let compact = ui.add(tip(Button::new("Compact\u{2026}").small()));
        let prompt = compact_prompt(facts.reread.as_deref());
        if let Some(yes) = Popover::new(&compact, "Compact")
            .show(ui, |ui| ask(ui, &prompt, "Compact", false))
            .flatten()
        {
            if yes {
                out.push(command(Command::Compact));
            }
            Popover::close(ui.ctx(), compact.id);
        }
        let clear = ui.add(tip(Button::new("Clear\u{2026}").small()));
        if let Some(yes) = Popover::new(&clear, "Clear")
            .show(ui, |ui| ask(ui, CLEAR_PROMPT, "Clear", true))
            .flatten()
        {
            if yes {
                out.push(command(Command::Clear));
            }
            Popover::close(ui.ctx(), clear.id);
        }
        if ui
            .add(tip(Button::new("Reload memory files").small()))
            .clicked()
        {
            out.push(command(Command::MemoryReload));
        }
        if ui.add(tip(Button::new("Full report").small())).clicked() {
            out.push(command(Command::ContextReport));
        }
    });
}

fn command(command: Command) -> InspectorAction {
    InspectorAction::Op(Op::Command { command })
}

/// A popover's question and its buttons, "Cancel" and the main one, at the right. Focus
/// moves to the first button inside: Cancel when the action destroys something (Clear),
/// else the action. `Some(true)` when the user said yes.
fn ask(ui: &mut Ui, question: &str, action: &str, destroys: bool) -> Option<bool> {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    text(ui, question, Type::Ui, c.text, Fit::Wrap(w));
    ui.add_space(t.space.sp12);
    let cancel = Button::new("Cancel").small();
    let main = Button::new(action).small().primary();
    let gap = t.space.sp8;
    let row_w = cancel.width(ui) + gap + main.width(ui);
    let mut answer = None;
    ui.allocate_ui_with_layout(vec2(w, 24.0), Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui.add_space((w - row_w).max(0.0));
        if destroys {
            if ui.add(cancel).clicked() {
                answer = Some(false);
            }
            if ui.add(main).clicked() {
                answer = Some(true);
            }
        } else {
            // The action first in focus order, drawn last: the main action sits at the right.
            let (rect, _) = ui.allocate_exact_size(vec2(row_w, 24.0), Sense::hover());
            let cw = Button::new("Cancel").small().width(ui);
            let mut right = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(Rect::from_min_max(
                        pos2(rect.left() + cw + gap, rect.top()),
                        rect.max,
                    ))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            if right.add(main).clicked() {
                answer = Some(true);
            }
            let mut left = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(Rect::from_min_max(
                        rect.min,
                        pos2(rect.left() + cw, rect.bottom()),
                    ))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            if left.add(cancel).clicked() {
                answer = Some(false);
            }
        }
    });
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meter(used: u32) -> ContextMeter {
        ContextMeter {
            window: 64_000,
            used,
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

    /// The example of 6.1.5.
    #[test]
    fn the_facts_follow_section_6_1_5() {
        let f = ContextFacts::of(&meter(18_200), true);
        assert_eq!(f.epoch, "epoch 2");
        assert_eq!(f.usage, "18.2K of 64K tokens · 28 %");
        assert_eq!(f.marks.as_deref(), Some("Warns at 70 % · compacts at 90 %"));
        let cats: Vec<String> = f
            .categories
            .iter()
            .map(|k| format!("{} {}", k.name, k.value))
            .collect();
        assert_eq!(
            cats,
            [
                "Tool results 9.1K",
                "Replies 3.9K",
                "Tool definitions 2.2K",
                "System prompt 1.6K",
                "Memory and summary 900",
                "Your messages 500",
            ]
            .map(String::from)
        );
        assert_eq!(f.categories[0].share, 1.0);
        let facts: Vec<String> = f.facts.iter().map(|(l, v)| format!("{l} {v}")).collect();
        assert_eq!(
            facts,
            [
                "Cached on the server 17.9K",
                "Reading speed 118 tok/s",
                "Re-reading everything about 2.5 min",
                "Free 45.8K",
                "Kept for the reply 8K",
            ]
            .map(String::from)
        );
        assert_eq!(
            f.spoken,
            "28 percent used, 18.2K of 64K tokens, re-reading takes about 2.5 minutes"
        );
        assert_eq!(
            compact_prompt(f.reread.as_deref()),
            "Compact the conversation? LOW writes a summary and carries on from it. Re-reading everything now would take about 2.5 min; after compacting it takes less."
        );
        // A cloud model states no reading costs.
        let cloud = ContextFacts::of(&meter(18_200), false);
        assert_eq!(
            cloud.facts.iter().map(|(l, _)| *l).collect::<Vec<_>>(),
            ["Free", "Kept for the reply"]
        );
        assert_eq!(
            compact_prompt(cloud.reread.as_deref()),
            "Compact the conversation? LOW writes a summary and carries on from it."
        );
        assert_eq!(
            ContextFacts::of(&meter(46_100), true).state,
            MeterState::Warning
        );
        assert_eq!(
            ContextFacts::of(&meter(58_200), true).state,
            MeterState::Critical
        );
        assert_eq!(ContextFacts::of(&ContextMeter::default(), true).marks, None);
    }
}
