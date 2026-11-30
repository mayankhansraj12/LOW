//! The load sequence (ui-spec.md 5.10): one component for a local model that is loading,
//! in the status line, the model card, the sidebar foot and the new-session state.
//!
//! This is the frozen signature. Until EGUI-MODELS draws the four-segment stage bar
//! (through `low_view::app::models`' stage mapping) and the words of `load-format.json`,
//! it draws today's text: "Loading {model}" and the caller's detail, with the spinner and
//! a Cancel button when asked for one.

use super::{Button, painter, text_pos};
use crate::ui::icons::{self, Glyph};
use crate::ui::theme::{Fit, Type, look};
use egui::{Response, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use low_types::LoadStage;
use std::borrow::Cow;

/// What the load sequence answered this frame.
pub struct LoadOutput {
    pub response: Response,
    /// Cancel was clicked.
    pub cancel: bool,
}

/// The load sequence of one model.
pub struct LoadSequence<'a> {
    model: Cow<'a, str>,
    stage: Option<LoadStage>,
    progress: Option<f32>,
    eta_ms: Option<u64>,
    elapsed_secs: f64,
    detail: Cow<'a, str>,
    cancel: bool,
}

impl<'a> LoadSequence<'a> {
    pub fn new(model: impl Into<Cow<'a, str>>) -> Self {
        Self {
            model: model.into(),
            stage: None,
            progress: None,
            eta_ms: None,
            elapsed_secs: 0.0,
            detail: Cow::Borrowed(""),
            cancel: false,
        }
    }

    /// The stage the host reported, with the share done and the time left against the
    /// last recorded load of the model (both `None` without one).
    pub fn stage(
        mut self,
        stage: Option<LoadStage>,
        progress: Option<f32>,
        eta_ms: Option<u64>,
    ) -> Self {
        self.stage = stage;
        self.progress = progress;
        self.eta_ms = eta_ms;
        self
    }

    /// The time since the load started, for the words without a record.
    pub fn elapsed(mut self, secs: f64) -> Self {
        self.elapsed_secs = secs;
        self
    }

    /// Words after the model today (" · needs 2.9 of 4.4 GB").
    pub fn detail(mut self, detail: impl Into<Cow<'a, str>>) -> Self {
        self.detail = detail.into();
        self
    }

    /// Shows a Cancel button at the right.
    pub fn cancellable(mut self) -> Self {
        self.cancel = true;
        self
    }

    /// The words, as today's status line writes them.
    pub fn words(&self) -> String {
        format!("Loading {}{}", self.model, self.detail)
    }

    pub fn show(self, ui: &mut Ui) -> LoadOutput {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let words = self.words();
        let icon = t.size.fixed.icon;
        let gap = t.space.sp6;
        let mut cancel = false;
        let inner = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let room = (ui.available_width() - icon - gap).max(0.0);
            let cancel_w = if self.cancel {
                Button::new("Cancel").ghost().small().width(ui) + gap
            } else {
                0.0
            };
            let g = look.layout_numbers(
                ui.ctx(),
                words.clone(),
                Type::Small,
                c.text_muted,
                Fit::Truncate((room - cancel_w).max(0.0)),
            );
            let h = g.size().y.max(icon);
            let (rect, _) =
                ui.allocate_exact_size(vec2(icon + gap + g.size().x, h), Sense::hover());
            if ui.is_rect_visible(rect) {
                let p = painter(ui);
                let y = rect.center().y;
                icons::paint(
                    &p,
                    Glyph::Spinner,
                    pos2(rect.left() + icon / 2.0, y),
                    icon,
                    c.text_muted,
                );
                p.galley(
                    text_pos(rect.left() + icon + gap, y, g.size().y),
                    g,
                    c.text_muted,
                );
            }
            if self.cancel {
                ui.add_space((ui.available_width() - cancel_w).max(0.0));
                cancel = ui.add(Button::new("Cancel").ghost().small()).clicked();
            }
        });
        let name = crate::ui::a11y::names::LOADING.replace("{model}", &self.model);
        let value = self
            .detail
            .trim_matches(|ch| ch == ' ' || ch == '·')
            .to_owned();
        inner.response.widget_info(|| WidgetInfo {
            label: Some(name.clone()),
            current_text_value: Some(value.clone()),
            ..WidgetInfo::new(Role::ProgressIndicator)
        });
        LoadOutput {
            response: inner.response,
            cancel,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn today_it_says_what_the_status_line_says() {
        let l = LoadSequence::new("bonsai-2.5-27b")
            .stage(Some(LoadStage::Weights), Some(0.4), Some(9000))
            .detail(" · needs 7.9 of 10.6 GB");
        assert_eq!(l.words(), "Loading bonsai-2.5-27b · needs 7.9 of 10.6 GB");
    }
}
