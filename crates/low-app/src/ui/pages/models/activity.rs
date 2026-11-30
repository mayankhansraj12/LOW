//! The model manager's Activity (plan-frontier 5.4, ui-spec.md 6.5): downloads, loads and
//! benchmarks, the newest first, in one card.
//!
//! A download row has its file and percentage, a thin bar with the transfer rate drawn as
//! an area behind it (the last 60 samples), its line of facts ("2.1 of 3.4 GB · 14 MB/s ·
//! about 4 min left") and its buttons in a column 128 wide, so bars line up whatever the
//! buttons are. A load row has the load sequence while it loads, then how it ended; a
//! benchmark row what it measured.

use super::{buttons_right, icon, text};
use crate::ui::icons::{Glyph, Icon};
use crate::ui::theme::{Type, look};
use crate::ui::widgets::{Button, Card, EmptyState, LoadSequence, ProgressBar, Spinner};
use egui::{Align, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use low_view::app::{
    AppModel, BenchState, ModelDownload, ModelsAction, PullButton, PullState, UiAction,
};
use low_view::format;

/// Rows are 74 high with a bar (90 with the rate behind it) and 60 without; the buttons
/// sit in a column 128 wide.
const ROW_BAR: f32 = 74.0;
const ROW_RATE: f32 = 86.0;
const ROW_PLAIN: f32 = 60.0;
const BUTTONS_W: f32 = 128.0;
const PAD: f32 = 12.0;

pub fn show(ui: &mut Ui, model: &AppModel, out: &mut Vec<UiAction>) {
    let s = &model.models;
    let items = s.activity();
    if items.is_empty() {
        ui.add(
            EmptyState::new("No activity yet")
                .icon(Icon::Download)
                .text("Downloads, model loads and benchmarks appear here."),
        );
        return;
    }
    Card::new().show(ui, |ui| {
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                Card::separator(ui);
            }
            if let Some(d) = item.download {
                download_row(ui, d, out);
            } else if let Some(l) = item.load {
                let view = l
                    .is_open()
                    .then(|| s.load_view_of(&l.model, model.now))
                    .flatten();
                let words = l.words();
                event_row(ui, Icon::Chip, &l.model, words.as_deref(), view, out);
            } else if let Some((m, b)) = item.bench {
                let (words, err) = match b {
                    BenchState::Running { .. } => {
                        ("Measuring how fast it reads and writes".to_string(), false)
                    }
                    BenchState::Done { read_tps, gen_tps } => {
                        let facts: Vec<String> =
                            format::speed_facts(Some(*read_tps), Some(*gen_tps))
                                .into_iter()
                                .map(|(w, v)| format!("{w} {v}"))
                                .collect();
                        (facts.join(" · "), false)
                    }
                    BenchState::Failed(e) => (e.clone(), true),
                };
                bench_row(ui, m, &words, b.is_running(), err);
            }
        }
    });
    if s.downloads.iter().any(|d| d.is_finished())
        && ui
            .add(Button::new("Clear finished").ghost().small())
            .clicked()
    {
        out.push(UiAction::Models(ModelsAction::ClearFinished));
    }
}

/// A card of download rows (the top of the Library while downloads run).
pub(crate) fn download_card(ui: &mut Ui, rows: &[&ModelDownload], out: &mut Vec<UiAction>) {
    Card::new().show(ui, |ui| {
        for (i, d) in rows.iter().enumerate() {
            if i > 0 {
                Card::separator(ui);
            }
            download_row(ui, d, out);
        }
    });
}

fn has_bar(d: &ModelDownload) -> bool {
    !d.is_finished() && d.fraction().is_some()
}

fn has_rate(d: &ModelDownload) -> bool {
    has_bar(d) && d.state == PullState::Downloading && d.rates.len() >= 2
}

/// The left and right parts of a row `h` high.
fn split(ui: &mut Ui, h: f32) -> (Ui, Ui) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let inner = rect.shrink2(vec2(PAD, PAD));
    let left = Rect::from_min_max(
        inner.min,
        pos2(inner.right() - BUTTONS_W - PAD, inner.bottom()),
    );
    let right = Rect::from_min_max(pos2(inner.right() - BUTTONS_W, inner.top()), inner.max);
    let l = ui.new_child(
        UiBuilder::new()
            .max_rect(left)
            .layout(Layout::top_down(Align::Min)),
    );
    let r = ui.new_child(
        UiBuilder::new()
            .max_rect(right)
            .layout(Layout::left_to_right(Align::Center)),
    );
    (l, r)
}

/// One download: the file and its percentage, the bar, the facts; the buttons at the right.
fn download_row(ui: &mut Ui, d: &ModelDownload, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let c = look.colors();
    let h = if has_rate(d) {
        ROW_RATE
    } else if has_bar(d) {
        ROW_BAR
    } else {
        ROW_PLAIN
    };
    let (mut l, mut r) = split(ui, h);
    let width = l.max_rect().width();
    l.spacing_mut().item_spacing.y = look.tokens().space.sp4;
    l.horizontal(|ui| {
        ui.set_width(width);
        text(ui, d.title(), Type::CodeSmall, c.text);
        if has_bar(d) {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                text(
                    ui,
                    &format::percent(d.percent() as f64, 100.0),
                    Type::Small,
                    c.text_muted,
                );
            });
        }
    });
    if let Some(f) = d.fraction().filter(|_| has_bar(d)) {
        let rates: Vec<u64> = d.rates.iter().copied().collect();
        let bar = ProgressBar::new(format!("Downloading {}", d.name), f)
            .paused(d.state == PullState::Paused)
            .failed(matches!(d.state, PullState::Failed(_)));
        if has_rate(d) {
            l.add(bar.rates(&rates));
        } else {
            l.add(bar);
        }
    }
    l.horizontal(|ui| {
        match &d.state {
            PullState::Verifying => {
                ui.add(Spinner::row());
            }
            PullState::Failed(_) => icon(ui, Icon::Error, c.error),
            PullState::Finished { .. } => icon(ui, Glyph::Check, c.success),
            _ => {}
        }
        let mut facts = d.facts();
        if let Some(more) = d.detail() {
            facts = format!("{facts}. {more}");
        }
        text(ui, &facts, Type::Small, c.text_muted);
    });

    let widgets = d
        .buttons()
        .iter()
        .map(|b| match b {
            PullButton::StartSession => Button::new(b.label()).ghost().small(),
            _ => Button::new(b.label()).small(),
        })
        .collect();
    let responses = buttons_right(&mut r, widgets);
    for (b, resp) in d.buttons().iter().zip(responses) {
        if !resp.clicked() {
            continue;
        }
        let spec = d.spec.clone();
        let a = match b {
            PullButton::Pause => ModelsAction::Pause(spec),
            PullButton::Resume => ModelsAction::Resume(spec),
            PullButton::Cancel => ModelsAction::Cancel(spec),
            PullButton::Retry => ModelsAction::Retry(spec),
            PullButton::Remove => ModelsAction::Remove(spec),
            PullButton::StartSession => match &d.state {
                PullState::Finished { model: Some(m) } => ModelsAction::StartSession(m.clone()),
                _ => continue,
            },
        };
        out.push(UiAction::Models(a));
    }
}

/// A load: the model, then the load sequence while it loads (and Cancel), or how it
/// ended.
fn event_row(
    ui: &mut Ui,
    mark: Icon,
    model: &str,
    words: Option<&str>,
    view: Option<low_view::app::LoadView>,
    out: &mut Vec<UiAction>,
) {
    let look = look(ui);
    let c = look.colors();
    let loading = view.is_some();
    let h = if loading {
        let seq = LoadSequence::new(model);
        (2.0 * PAD + look.line(Type::UiMedium) + look.tokens().space.sp4 + seq.height(ui))
            .max(ROW_PLAIN)
    } else {
        ROW_PLAIN
    };
    let (mut l, mut r) = split(ui, h);
    l.spacing_mut().item_spacing.y = look.tokens().space.sp4;
    l.horizontal(|ui| {
        icon(ui, mark, c.text_muted);
        text(ui, model, Type::UiMedium, c.text);
    });
    match view {
        Some(v) => {
            LoadSequence::of(v).unnamed().show(&mut l);
        }
        None => {
            let w = words.unwrap_or_default();
            let ink = if w.starts_with("Could not") {
                c.error
            } else {
                c.text_muted
            };
            text(&mut l, w, Type::Small, ink);
        }
    }
    if loading {
        let resp = buttons_right(&mut r, vec![Button::new("Cancel").small()]);
        if resp.first().is_some_and(|b| b.clicked()) {
            out.push(UiAction::Models(ModelsAction::Stop(model.to_string())));
        }
    }
}

/// A benchmark: the model, and what it measured, is measuring, or why it could not.
fn bench_row(ui: &mut Ui, model: &str, words: &str, running: bool, failed: bool) {
    let look = look(ui);
    let c = look.colors();
    let (mut l, _) = split(ui, ROW_PLAIN);
    l.spacing_mut().item_spacing.y = look.tokens().space.sp4;
    l.horizontal(|ui| {
        icon(ui, Icon::Usage, c.text_muted);
        text(ui, &format!("Benchmark of {model}"), Type::UiMedium, c.text);
    });
    l.horizontal(|ui| {
        if running {
            ui.add(Spinner::row());
        }
        let ink = if failed { c.error } else { c.text_muted };
        text(ui, words, Type::Small, ink);
    });
}
