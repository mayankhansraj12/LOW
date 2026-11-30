//! The load sequence (ui-spec.md 5.10): one component for a local model that is loading,
//! in the status line, the model card, the sidebar foot and the new-session state.
//!
//! ```text
//!  Loading bonsai-2.5-27b · about 9 s left                                  [Cancel]
//!  [ Start ####|# Read ####|## Load ###......|.. Warm .... ]
//!    Start       Read        Load              Warm
//!  Memory  [##### weights ####...........|.. KV ..|c|              ]  5.1 of 7.9 GB
//! ```
//!
//! The words are `low_view::format::load_line`'s; the four segments and their fills are
//! `low_view::app::load_view`'s (the host's five stages drawn in four). Passed stages are
//! `ink`, the live one `accent` filled to its share (eased on `smooth`) or, with no
//! recorded load to measure against, filled whole in `accent_soft`; the rest `border`.
//! The memory-fit bar under it fills as the stages pass. While it shows, the words are
//! read again at most twice a second (`load_events_ms`); once the model is ready nothing
//! draws it, so no frame is asked for.
//!
//! [`LoadSequence::inline`] is the one-line form for the status line and the sidebar foot:
//! the words, then the stage bar at their right.

use super::fitbar::{FitBar, MemoryParts};
use super::{Button, painter, text_pos};
use crate::ui::motion::Motion;
use crate::ui::theme::{self, Fit, Type, look};
use egui::{Rect, Response, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use low_types::LoadStage;
use low_view::app::{LoadSegment, LoadView, SegmentFill, load_view};
use low_view::motion::{Settle, Spring};
use std::borrow::Cow;
use std::time::Duration;

/// The inline form's stage bar is this wide.
const INLINE_BAR_W: f32 = 64.0;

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
    view: Option<LoadView>,
    /// The memory-fit bar under it: the parts so far against the budget.
    memory: Option<MemoryParts>,
    inline: bool,
    /// The words leave out "Loading {model} · ": the place names the model already.
    unnamed: bool,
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
            view: None,
            memory: None,
            inline: false,
            unnamed: false,
        }
    }

    /// The sequence of a load view (`ModelsState::load_view_of`, `LoadView::of_session`).
    pub fn of(view: LoadView) -> Self {
        let mut s = Self::new(view.model.clone());
        s.stage = view.stage;
        s.progress = view.progress;
        s.eta_ms = view.eta_ms;
        s.view = Some(view);
        s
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
        self.view = None;
        self
    }

    /// The time since the load started, for the words without a record.
    pub fn elapsed(mut self, secs: f64) -> Self {
        self.elapsed_secs = secs;
        self.view = None;
        self
    }

    /// Words after the model in place of the stage's ("· needs 2.9 of 4.4 GB").
    pub fn detail(mut self, detail: impl Into<Cow<'a, str>>) -> Self {
        self.detail = detail.into();
        self
    }

    /// Shows a Cancel button at the right.
    pub fn cancellable(mut self) -> Self {
        self.cancel = true;
        self
    }

    /// The memory-fit bar under the stages: the parts loaded so far
    /// (`LoadView::filled_parts`) against the budget.
    pub fn memory(mut self, parts: MemoryParts) -> Self {
        self.memory = Some(parts);
        self
    }

    /// One line: the words, then the stage bar at their right.
    pub fn inline(mut self) -> Self {
        self.inline = true;
        self
    }

    /// Words without "Loading {model} · " ("about 9 s left"), for a place that names the
    /// model already: its card, its Activity row.
    pub fn unnamed(mut self) -> Self {
        self.unnamed = true;
        self
    }

    /// The shared view: the one it was made from, else worked out from the stage.
    fn view(&self) -> LoadView {
        self.view.clone().unwrap_or_else(|| {
            load_view(
                &self.model,
                self.stage,
                self.progress,
                self.eta_ms,
                self.elapsed_secs,
                None,
            )
        })
    }

    /// The words: the caller's detail after the model when given, else the load line
    /// ("Loading bonsai-2.5-27b · about 9 s left").
    pub fn words(&self) -> String {
        if self.detail.is_empty() {
            let v = self.view();
            if self.unnamed {
                v.short().to_string()
            } else {
                v.words
            }
        } else {
            format!("Loading {}{}", self.model, self.detail)
        }
    }

    /// How tall the block form is (the inline form is one `small` line).
    pub fn height(&self, ui: &Ui) -> f32 {
        let look = look(ui);
        let t = look.tokens();
        let line = look
            .line(Type::Small)
            .max(if self.cancel { 24.0 } else { 0.0 });
        if self.inline {
            return line;
        }
        let stages = t.size.fixed.load_label_gap
            + t.size.fixed.load_stage
            + t.space.sp4
            + look.line(Type::Micro);
        let memory = self
            .memory
            .map_or(0.0, |m| t.space.sp8 + FitBar::new(m).compact().height(ui));
        line + stages + memory
    }

    pub fn show(self, ui: &mut Ui) -> LoadOutput {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let view = self.view();
        let words = self.words();
        let gap = t.space.sp6;
        let mut cancel = false;
        let w = ui.available_width();
        let cancel_w = if self.cancel {
            Button::new("Cancel").ghost().small().width(ui) + gap
        } else {
            0.0
        };
        let line_h = look
            .line(Type::Small)
            .max(if self.cancel { 24.0 } else { 0.0 });
        let inner = ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, 0.0);
            ui.set_width(w);
            // The words, the model in `text`, the rest muted; tabular for the time.
            let bar_w = if self.inline { INLINE_BAR_W + gap } else { 0.0 };
            let room = (w - cancel_w - bar_w).max(0.0);
            let mut job = egui::text::LayoutJob::default();
            let lead = format!("Loading {}", self.model);
            let (head, rest) = match words.strip_prefix(&lead) {
                Some(rest) => (lead.as_str(), rest),
                None => ("", words.as_str()),
            };
            job.append(head, 0.0, look.numbers_format(Type::Small, c.text));
            job.append(rest, 0.0, look.numbers_format(Type::Small, c.text_muted));
            job.wrap = egui::text::TextWrapping::truncate_at_width(room);
            let g = ui.ctx().fonts_mut(|f| f.layout_job(job));
            let (row, _) = ui.allocate_exact_size(vec2(w, line_h), Sense::hover());
            if ui.is_rect_visible(row) {
                painter(ui).galley(
                    text_pos(row.left(), row.center().y, g.size().y),
                    g.clone(),
                    c.text,
                );
            }
            if self.inline {
                let x = row.left() + g.size().x.min(room) + gap;
                let bar = Rect::from_min_size(
                    pos2(x, row.center().y - t.size.fixed.load_stage / 2.0),
                    vec2(INLINE_BAR_W, t.size.fixed.load_stage),
                );
                stage_bar(ui, bar, &view, false);
            }
            if self.cancel {
                let at = Rect::from_min_size(
                    pos2(row.right() - cancel_w + gap, row.top()),
                    vec2(cancel_w - gap, line_h),
                );
                cancel = ui.put(at, Button::new("Cancel").ghost().small()).clicked();
            }
            if self.inline {
                return;
            }
            ui.add_space(t.size.fixed.load_label_gap);
            let labels = look.line(Type::Micro);
            let (rect, _) = ui.allocate_exact_size(
                vec2(w, t.size.fixed.load_stage + t.space.sp4 + labels),
                Sense::hover(),
            );
            let bar = Rect::from_min_size(rect.min, vec2(w, t.size.fixed.load_stage));
            stage_bar(ui, bar, &view, true);
            if let Some(m) = self.memory {
                ui.add_space(t.space.sp8);
                ui.add(FitBar::new(m).live(false).compact());
            }
        });
        // Read again at most twice a second while it shows and its words count down. With
        // the caller's own words nothing here moves with time: no frame is asked for.
        if self.detail.is_empty() {
            let every = look.tokens().motion.load_events_ms.max(1);
            ui.ctx()
                .request_repaint_after(Duration::from_millis(u64::from(every)));
        }
        let name = crate::ui::a11y::names::LOADING.replace("{model}", &self.model);
        let value = if self.detail.is_empty() {
            view.short().to_owned()
        } else {
            self.detail
                .trim_matches(|ch| ch == ' ' || ch == '·')
                .to_owned()
        };
        let percent = view.progress.map(|p| f64::from((p * 100.0).round()));
        inner.response.widget_info(|| WidgetInfo {
            label: Some(name.clone()),
            current_text_value: Some(value.clone()),
            value: percent,
            ..WidgetInfo::new(Role::ProgressIndicator)
        });
        LoadOutput {
            response: inner.response,
            cancel,
        }
    }
}

/// The four segments in `bar`, `load_stage_gap` apart; with `labels`, each stage's word
/// under it in `micro`, the live one in `text`.
fn stage_bar(ui: &Ui, bar: Rect, view: &LoadView, labels: bool) {
    if !ui.is_rect_visible(bar.expand(16.0)) {
        return;
    }
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let p = painter(ui);
    let gap = t.size.fixed.load_stage_gap;
    let n = LoadSegment::ALL.len() as f32;
    let seg_w = ((bar.width() - gap * (n - 1.0)) / n).max(0.0);
    let r = theme::corner(bar.height() / 2.0);
    for (seg, fill) in view.segments {
        let x = bar.left() + seg.index() as f32 * (seg_w + gap);
        let rect = Rect::from_min_size(pos2(x, bar.top()), vec2(seg_w, bar.height()));
        match fill {
            SegmentFill::Passed => {
                p.rect_filled(rect, r, c.ink);
            }
            SegmentFill::Ahead => {
                p.rect_filled(rect, r, c.border);
            }
            SegmentFill::Live(None) => {
                p.rect_filled(rect, r, c.accent_soft);
            }
            SegmentFill::Live(Some(f)) => {
                p.rect_filled(rect, r, c.border);
                let id = ui
                    .scope_id()
                    .with(("low-load-live", seg.index(), &view.model));
                let shown = if look.transitions() {
                    Motion::spring(ui.ctx(), id, f, Spring::smooth(), Settle::UNIT)
                } else {
                    f
                };
                let fw = super::whole(shown.clamp(0.0, 1.0) * seg_w);
                if fw > 0.0 {
                    p.rect_filled(
                        Rect::from_min_size(rect.min, vec2(fw, bar.height())),
                        r,
                        c.accent,
                    );
                }
            }
        }
        if labels {
            let live = matches!(fill, SegmentFill::Live(_));
            let ink = if live { c.text } else { c.text_muted };
            let g = look.layout(
                ui.ctx(),
                seg.label(),
                Type::Micro,
                ink,
                Fit::Truncate(seg_w),
            );
            p.galley(pos2(x, bar.bottom() + t.space.sp4), g, ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_detail_keeps_what_the_status_line_says() {
        let l = LoadSequence::new("bonsai-2.5-27b")
            .stage(Some(LoadStage::Weights), Some(0.4), Some(9000))
            .detail(" · needs 7.9 of 10.6 GB");
        assert_eq!(l.words(), "Loading bonsai-2.5-27b · needs 7.9 of 10.6 GB");
    }

    #[test]
    fn without_a_detail_it_says_the_load_line() {
        let l = LoadSequence::new("bonsai-2.5-27b").stage(
            Some(LoadStage::Weights),
            Some(0.4),
            Some(9000),
        );
        assert_eq!(l.words(), "Loading bonsai-2.5-27b · about 9 s left");
        let l = LoadSequence::new("bonsai-2.5-27b")
            .stage(Some(LoadStage::Read), None, None)
            .elapsed(3.0);
        assert_eq!(
            l.words(),
            "Loading bonsai-2.5-27b · reading the model · 3 s"
        );
    }
}
