//! A spinner that redraws a few times a second.
//!
//! egui's own spinner asks for a repaint on every frame, which keeps the GPU drawing at the
//! display's refresh rate for as long as it is visible: through a multi-minute local read,
//! that is minutes of wasted power on exactly the machines LOW is for.

use std::f32::consts::TAU;
use std::time::Duration;

pub struct Spinner {
    size: f32,
    fps: f32,
}

impl Default for Spinner {
    fn default() -> Self {
        Self::new()
    }
}

impl Spinner {
    pub fn new() -> Self {
        Self {
            size: 14.0,
            fps: 8.0,
        }
    }

    /// Redraws per second (and positions per revolution).
    pub fn fps(mut self, fps: f32) -> Self {
        self.fps = fps.clamp(1.0, 30.0);
        self
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
}

impl egui::Widget for Spinner {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let (rect, resp) =
            ui.allocate_exact_size(egui::vec2(self.size, self.size), egui::Sense::hover());
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, "Working")
        });
        if ui.is_rect_visible(rect) {
            let now = ui.input(|i| i.time);
            let fps = self.fps as f64;
            let step = (now * fps).floor();
            let start = (step as f32 / self.fps) * TAU;
            let radius = rect.height() / 2.0 - 1.5;
            let points: Vec<egui::Pos2> = (0..=24)
                .map(|i| {
                    let a = start + (i as f32 / 24.0) * TAU * 0.75;
                    rect.center() + radius * egui::vec2(a.cos(), a.sin())
                })
                .collect();
            let color = ui.visuals().strong_text_color();
            ui.painter()
                .add(egui::Shape::line(points, egui::Stroke::new(1.5, color)));
            let next = ((step + 1.0) / fps - now).max(0.005);
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64(next));
        }
        resp
    }
}
