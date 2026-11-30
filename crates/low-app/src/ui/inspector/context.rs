//! The Context tab (ui-spec.md 6.1.5): what fills the model's window, and what reading it
//! costs.
//!
//! ```text
//! Context                                 Compacted 2 times
//! 18.2K of 64K tokens · 28 %                                       the total in `metric`
//! [####|###|##|#                       :       :     ]     one stacked meter, 8 high
//! Warns at 70 % · compacts at 90 %
//! #  Tool results                          9.1K   50 %     a swatch of the ink ramp
//! Cached on the server            17.9K
//! Pins
//!  1  Always run cargo fmt before finishing        [x]
//! [Compact…]  [...]                                        Clear…, Reload memory files,
//! ```                                                      Full report
//!
//! (plan-design-pass 2.3, D2-08: "epoch 0" is not shown; one soft button and a `more`
//! menu.)
//!
//! The numbers come from the session's context meter through [`ContextFacts`], whose
//! words are the macOS app's (`ContextFacts.swift`), so both apps say the same.

use super::{InspectorAction, InspectorInput, fact, heading, text};
use crate::ui::icons::Icon;
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::widgets::{Button, IconButton, Menu, MenuEntry, Popover, scroll};
use egui::{Align, Layout, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use low_types::{Categories, Command, ContextMeter, Op, Pin};
use low_view::format::{self, MeterState};

/// The tooltip of the context commands while a turn runs: they wait for it to end.
pub const WAITS_FOR_TURN: &str = "Runs when the current turn ends";
/// The question of the "Clear…" popover.
pub const CLEAR_PROMPT: &str = "Start fresh in this session? The conversation leaves the model's context. Files are not touched.";

/// The bar is 8 high (6.1.5) and its category bars 4.
const BAR_H: f32 = 8.0;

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
    /// "Compacted 2 times"; empty before the first compaction.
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
pub fn named(by: &Categories) -> [(&'static str, u32); 10] {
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
        ("Attached files", by.files),
    ]
}

/// What a Context tab file row asks of the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileAct {
    Preview,
    Remove,
    AttachAgain,
}

/// A file of the Context tab's list.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextFile {
    /// Its message's cell, and its place among the message's files.
    pub cell: usize,
    pub file: usize,
    pub name: String,
    pub kind: low_types::FileKind,
    /// "PDF · 12 pages · as text".
    pub facts: String,
    pub tokens: u32,
}

/// The files of the Context tab (plan-attachments 7.12): those of this epoch with their
/// tokens, the fact under them, and the earlier epochs' files.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContextFiles {
    pub now: Vec<ContextFile>,
    /// "Sent again with every request: 2.1 MB. Cached input makes repeats cheap."
    pub note: Option<String>,
    pub earlier: Vec<ContextFile>,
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
            epoch: compacted(m.epoch),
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

/// "Compacted 2 times", "Compacted once"; nothing before the first (no "epoch 0").
pub fn compacted(epoch: u32) -> String {
    match epoch {
        0 => String::new(),
        1 => "Compacted once".to_string(),
        n => format!("Compacted {n} times"),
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
                // The heading, and the compactions at its right.
                ui.horizontal(|ui| {
                    heading(ui, "Context", Type::UiStrong, c.text_strong);
                    if !facts.epoch.is_empty() {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let f = look.numbers_format(Type::Small, c.text_muted);
                            super::text_in(ui, &facts.epoch, f, Fit::Extend);
                        });
                    }
                });
                total(ui, &state.meter, &facts);
                bar(ui, &facts);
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
                if let Some(f) = input.files {
                    files(ui, f, out);
                }
                pins(ui, &state.pins, out);
                ui.add_space(t.space.sp8);
                commands(ui, &facts, state.busy, out);
            });
        });
        ui.add_space(pad);
    });
}

/// The total in `metric` ("18.2K"), then " of 64K tokens · 28 %" in `small`; read as one
/// label, the usage line.
fn total(ui: &mut Ui, m: &ContextMeter, facts: &ContextFacts) {
    let look = look(ui);
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let used = format::tokens(m.used);
    let rest = facts
        .usage
        .strip_prefix(used.as_str())
        .unwrap_or(&facts.usage)
        .to_string();
    let big = look.layout_numbers(&ctx, used, Type::Metric, c.text_strong, Fit::Extend);
    let small = look.layout_numbers(&ctx, rest, Type::Small, c.text_muted, Fit::Extend);
    let h = big.size().y;
    let w = big.size().x + small.size().x;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.galley(rect.min, big.clone(), c.text_strong);
        // On the metric's baseline, near enough: the bottoms of the two lines.
        let y = rect.bottom() - small.size().y - 3.0;
        p.galley(pos2(rect.left() + big.size().x, y), small, c.text_muted);
    }
    let label = facts.usage.clone();
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &label));
}

/// The context meter at full width (6.1.5, D2-08): one stacked meter 8 high, track
/// `border` (an outline in the high-contrast profile), the categories as segments in the
/// ink ramp, largest first, 1 pt apart, and 1 pt marks in `text_disabled` at `warn_at` and
/// `compact_at`. Over the warning mark the fill is `meter_warn` or `meter_crit`.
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
        let fw = (facts.fill * w).round();
        let known: u32 = facts.categories.iter().map(|k| k.tokens).sum();
        match facts.state {
            MeterState::Ok if known > 0 => {
                // Each category its share of the fill, no segment under 2 pt.
                let mut x = rect.left();
                for (i, k) in facts.categories.iter().enumerate() {
                    let sw = (fw * k.tokens as f32 / known as f32).max(2.0);
                    let sw = sw.min(rect.left() + fw - x);
                    if sw <= 0.0 {
                        break;
                    }
                    p.rect_filled(
                        Rect::from_min_size(pos2(x, rect.top()), vec2(sw, BAR_H)),
                        r,
                        look.ink_ramp(i),
                    );
                    x += sw + 1.0;
                }
            }
            state => {
                let fill = match state {
                    MeterState::Ok => c.meter_ok,
                    MeterState::Warning => c.meter_warn,
                    MeterState::Critical => c.meter_crit,
                };
                if fw > 0.0 {
                    p.rect_filled(Rect::from_min_size(rect.min, vec2(fw, BAR_H)), r, fill);
                }
            }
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

/// The categories, largest first (D2-08): an 8 x 8 swatch (radius 2) in the ink ramp, the
/// name in `small`, then at the right the tokens and the share of what is used, tabular.
fn categories(ui: &mut Ui, categories: &[Category]) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    let gap = t.space.sp8;
    let used: u32 = categories.iter().map(|k| k.tokens).sum();
    let shares: Vec<String> = categories
        .iter()
        .map(|k| format::percent(f64::from(k.tokens), f64::from(used.max(1))))
        .collect();
    let share_w = shares
        .iter()
        .map(|s| look.numbers_width(&ctx, s, Type::Small))
        .fold(0.0, f32::max);
    let h = look.line(Type::Small);
    for (i, k) in categories.iter().enumerate() {
        let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        if ui.is_rect_visible(rect) {
            let p = ui.painter();
            let sw = Rect::from_center_size(
                pos2(rect.left() + SWATCH / 2.0, rect.center().y),
                vec2(SWATCH, SWATCH),
            );
            p.rect_filled(sw, theme::corner(2.0), look.ink_ramp(i));
            let n = look.layout(&ctx, k.name, Type::Small, c.text, Fit::Extend);
            p.galley(pos2(rect.left() + SWATCH + gap, rect.top()), n, c.text);
            let s = look.layout_numbers(
                &ctx,
                shares[i].as_str(),
                Type::Small,
                c.text_muted,
                Fit::Extend,
            );
            p.galley(pos2(rect.right() - s.size().x, rect.top()), s, c.text_muted);
            let v = look.layout_numbers(&ctx, k.value.as_str(), Type::Small, c.text, Fit::Extend);
            let vx = rect.right() - share_w - gap - v.size().x;
            p.galley(pos2(vx, rect.top()), v, c.text);
        }
        let (name, value) = (k.name, k.value.clone());
        resp.widget_info(|| WidgetInfo {
            label: Some(name.to_string()),
            current_text_value: Some(value.clone()),
            ..WidgetInfo::new(Role::ListItem)
        });
    }
}

/// A category's swatch.
const SWATCH: f32 = 8.0;

/// "Files in context": a row a file, `row` high, a button that scrolls the transcript to
/// its message; its menu Preview · Go to the message · Remove from LOW…. The fact under the
/// list; then "Earlier files", folded, each offering "Attach again".
fn files(ui: &mut Ui, f: &ContextFiles, out: &mut Vec<InspectorAction>) {
    use crate::ui::a11y::names;
    if f.now.is_empty() && f.earlier.is_empty() {
        return;
    }
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    ui.add_space(t.space.sp8);
    if !f.now.is_empty() {
        let total: u32 = f.now.iter().map(|r| r.tokens).sum();
        let (head, _) = ui.allocate_exact_size(vec2(w, look.line(Type::UiStrong)), Sense::hover());
        let g = look.layout(
            &ctx,
            names::FILES_IN_CONTEXT,
            Type::UiStrong,
            c.text_strong,
            Fit::Extend,
        );
        ui.painter().galley(head.min, g, c.text_strong);
        let g = look.layout_numbers(
            &ctx,
            format::tokens(total),
            Type::Small,
            c.text_muted,
            Fit::Extend,
        );
        ui.painter().galley(
            pos2(
                head.right() - g.size().x,
                head.center().y - g.size().y / 2.0,
            ),
            g,
            c.text_muted,
        );
        let list = ui.scope_builder(
            egui::UiBuilder::new()
                .accessibility_role(Role::List)
                .accessibility_label(names::FILES_IN_CONTEXT),
            |ui| {
                for r in &f.now {
                    file_row(ui, r, false, out);
                }
            },
        );
        let _ = list;
        if let Some(n) = &f.note {
            text(ui, n, Type::Small, c.text_muted, Fit::Wrap(w));
        }
    }
    if !f.earlier.is_empty() {
        let id = ui.scope_id().with("low-earlier-files");
        let mut open = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        let label = format!("Earlier files · {}", f.earlier.len());
        let r = crate::ui::widgets::Disclosure::new(&label, &mut open)
            .detail("not sent now")
            .show(ui, |ui| {
                for r in &f.earlier {
                    file_row(ui, r, true, out);
                }
            });
        let _ = r;
        ui.ctx().data_mut(|d| d.insert_temp(id, open));
    }
}

fn file_row(ui: &mut Ui, r: &ContextFile, earlier: bool, out: &mut Vec<InspectorAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    let h = look.size.row;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(rect, theme::corner(t.radius.sm), c.hover);
        }
        let icon = crate::ui::widgets::filetile::kind_icon(r.kind);
        crate::ui::icons::paint(
            p,
            icon,
            pos2(rect.left() + 9.0, rect.center().y),
            14.0,
            c.text_muted,
        );
        let tok = look.layout_numbers(
            &ctx,
            format::tokens(r.tokens),
            Type::Small,
            c.text,
            Fit::Extend,
        );
        let x = rect.left() + 24.0;
        let room = rect.right() - tok.size().x - t.space.sp8 - x;
        let name = look.layout(
            &ctx,
            low_view::attach::middle(&r.name, 28),
            Type::Ui,
            c.text,
            Fit::Truncate(room * 0.55),
        );
        let nw = name.size().x;
        p.galley(pos2(x, rect.center().y - name.size().y / 2.0), name, c.text);
        let facts = look.layout(
            &ctx,
            r.facts.as_str(),
            Type::Small,
            c.text_muted,
            Fit::Truncate((room - nw - t.space.sp8).max(0.0)),
        );
        p.galley(
            pos2(x + nw + t.space.sp8, rect.center().y - facts.size().y / 2.0),
            facts,
            c.text_muted,
        );
        if !earlier {
            p.galley(
                pos2(
                    rect.right() - tok.size().x,
                    rect.center().y - tok.size().y / 2.0,
                ),
                tok,
                c.text,
            );
        }
    }
    let value = format!(
        "{}, {} tokens",
        low_view::attach::spoken(&r.facts),
        format::tokens(r.tokens)
    );
    let name = r.name.clone();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
    ctx.accesskit_node_builder(resp.id, |n| n.set_value(value.clone()));
    if resp.clicked() {
        out.push(InspectorAction::Reveal(r.cell));
    }
    let labels: &[&str] = if earlier {
        &["Attach again", "Go to the message"]
    } else {
        &["Preview", "Go to the message", "Remove from LOW…"]
    };
    let entries: Vec<MenuEntry> = labels.iter().map(|l| MenuEntry::item(*l)).collect();
    let chosen = Menu::new(&entries).context(ui, &resp);
    ctx.accesskit_node_builder(resp.id, |n| n.clear_has_popup());
    let (cell, file) = (r.cell, r.file);
    match (earlier, chosen) {
        (false, Some(0)) => out.push(InspectorAction::File {
            cell,
            file,
            what: FileAct::Preview,
        }),
        (false, Some(2)) => out.push(InspectorAction::File {
            cell,
            file,
            what: FileAct::Remove,
        }),
        (true, Some(0)) => out.push(InspectorAction::File {
            cell,
            file,
            what: FileAct::AttachAgain,
        }),
        (_, Some(_)) => out.push(InspectorAction::Reveal(cell)),
        _ => {}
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

/// One soft button, "Compact…", which asks first in a popover, and a `more` menu: "Clear…"
/// (which asks first too), "Reload memory files" and "Full report" (D2-08). While a turn
/// runs they wait for it, which the tooltip says.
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
        let more = ui.add(IconButton::new(Icon::More, MORE).small().menu());
        let entries = [
            MenuEntry::item("Clear\u{2026}"),
            MenuEntry::item("Reload memory files"),
            MenuEntry::item("Full report"),
        ];
        // "Clear…" asks in a popover at the menu's button; its anchor is never clicked, so
        // only the menu opens it.
        let clear = ui.interact(more.rect, more.id.with("clear"), Sense::hover());
        match Menu::new(&entries).name(MORE).show(ui, &more) {
            Some(0) => Popover::open(ui.ctx(), clear.id),
            Some(1) => out.push(command(Command::MemoryReload)),
            Some(2) => out.push(command(Command::ContextReport)),
            _ => {}
        }
        if let Some(yes) = Popover::new(&clear, "Clear")
            .show(ui, |ui| ask(ui, CLEAR_PROMPT, "Clear", true))
            .flatten()
        {
            if yes {
                out.push(command(Command::Clear));
            }
            Popover::close(ui.ctx(), clear.id);
        }
    });
}

/// The name of the Context tab's `more` button.
pub const MORE: &str = crate::ui::a11y::names::MORE_CONTEXT_ACTIONS;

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
            files_bytes: 0,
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
        assert_eq!(f.epoch, "Compacted 2 times");
        assert_eq!(compacted(0), "");
        assert_eq!(compacted(1), "Compacted once");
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
