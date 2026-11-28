//! The model manager's Downloads view (ui-spec.md 6.5): a card of download rows, each with
//! its bar, its line of facts and its buttons.

use super::{buttons_right, icon, text};
use crate::ui::icons::{Glyph, Icon};
use crate::ui::theme::{Type, look};
use crate::ui::widgets::{Button, Card, EmptyState, ProgressBar, Spinner};
use egui::{Align, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use low_view::app::{
    DownloadButton, DownloadState, ModelDownload, ModelsAction, ModelsState, UiAction,
};
use low_view::format;

/// Rows are 74 high with a bar and 60 without; the buttons sit in a column 128 wide, so
/// bars line up whatever the buttons are.
const ROW_BAR: f32 = 74.0;
const ROW_PLAIN: f32 = 60.0;
const BUTTONS_W: f32 = 128.0;
const PAD: f32 = 12.0;

pub fn show(ui: &mut Ui, s: &ModelsState, out: &mut Vec<UiAction>) {
    if s.downloads.is_empty() {
        ui.add(
            EmptyState::new("No downloads")
                .icon(Icon::Download)
                .text("Models you download from the catalog appear here."),
        );
        return;
    }
    let rows: Vec<&ModelDownload> = s.downloads.iter().collect();
    card(ui, s, &rows, out);
    if s.downloads.iter().any(|d| d.is_finished())
        && ui
            .add(Button::new("Clear finished").ghost().small())
            .clicked()
    {
        out.push(UiAction::Models(ModelsAction::ClearFinished));
    }
}

/// A card of download rows (also the top of the Installed view).
pub(crate) fn card(
    ui: &mut Ui,
    _s: &ModelsState,
    rows: &[&ModelDownload],
    out: &mut Vec<UiAction>,
) {
    Card::new().show(ui, |ui| {
        for (i, d) in rows.iter().enumerate() {
            if i > 0 {
                Card::separator(ui);
            }
            row(ui, d, out);
        }
    });
}

fn has_bar(d: &ModelDownload) -> bool {
    !d.is_finished() && d.fraction().is_some()
}

/// One download: the file and its percentage, the bar, the facts; the buttons at the right.
fn row(ui: &mut Ui, d: &ModelDownload, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let c = look.colors();
    let w = ui.available_width();
    let h = if has_bar(d) { ROW_BAR } else { ROW_PLAIN };
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let inner = rect.shrink2(vec2(PAD, PAD));
    let left = Rect::from_min_max(
        inner.min,
        pos2(inner.right() - BUTTONS_W - PAD, inner.bottom()),
    );
    let right = Rect::from_min_max(pos2(inner.right() - BUTTONS_W, inner.top()), inner.max);

    let mut l = ui.new_child(
        UiBuilder::new()
            .max_rect(left)
            .layout(Layout::top_down(Align::Min)),
    );
    l.spacing_mut().item_spacing.y = look.tokens().space.sp4;
    l.horizontal(|ui| {
        ui.set_width(left.width());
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
        l.add(
            ProgressBar::new(format!("Downloading {}", d.name), f)
                .paused(d.state == DownloadState::Paused)
                .failed(matches!(d.state, DownloadState::Failed(_))),
        );
    }
    l.horizontal(|ui| {
        match &d.state {
            DownloadState::Verifying => {
                ui.add(Spinner::row());
            }
            DownloadState::Failed(_) => icon(ui, Icon::Error, c.error),
            DownloadState::Finished { .. } => icon(ui, Glyph::Check, c.success),
            _ => {}
        }
        let mut facts = d.facts();
        if let Some(more) = d.detail() {
            facts = format!("{facts}. {more}");
        }
        text(ui, &facts, Type::Small, c.text_muted);
    });

    let mut r = ui.new_child(
        UiBuilder::new()
            .max_rect(right)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let widgets = d
        .buttons()
        .iter()
        .map(|b| match b {
            DownloadButton::StartSession => Button::new(b.label()).ghost().small(),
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
            DownloadButton::Pause => ModelsAction::Pause(spec),
            DownloadButton::Resume => ModelsAction::Resume(spec),
            DownloadButton::Cancel => ModelsAction::Cancel(spec),
            DownloadButton::Retry => ModelsAction::Retry(spec),
            DownloadButton::Remove => ModelsAction::Remove(spec),
            DownloadButton::StartSession => match &d.state {
                DownloadState::Finished { model: Some(m) } => ModelsAction::StartSession(m.clone()),
                _ => continue,
            },
        };
        out.push(UiAction::Models(a));
    }
}
