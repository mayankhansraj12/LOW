//! Toasts (ui-spec.md 5.15): the model's messages at the bottom right, newest lowest, three
//! at most. One stays 5 s, longer while the pointer is on it; an error stays until closed.
//! Each is announced once when it appears (8.3), errors at once.

use super::UiCache;
use super::a11y::{self, Urgency};
use super::widgets::{Toast, ToastKind};
use low_types::Level;
use low_view::app::{AppModel, UiAction};

/// The newest toast already announced.
#[derive(Default)]
struct Announced(u64);

fn kind(level: Level) -> ToastKind {
    match level {
        Level::Info => ToastKind::Info,
        Level::Warn => ToastKind::Warning,
        Level::Error => ToastKind::Error,
    }
}

pub fn show(ui: &mut egui::Ui, model: &AppModel, cache: &mut UiCache, out: &mut Vec<UiAction>) {
    let ctx = ui.ctx().clone();
    let seen = cache.get::<Announced>();
    let last = seen.0;
    for t in model.toasts.iter().filter(|t| t.id > last) {
        let urgency = match t.level {
            Level::Error => Urgency::AtOnce,
            _ => Urgency::WhenIdle,
        };
        a11y::announce(&ctx, t.text.clone(), urgency);
        seen.0 = t.id;
    }
    if model.toasts.is_empty() {
        if model.hovered_toast.is_some() {
            out.push(UiAction::HoverToast(None));
        }
        return;
    }
    let mut hovered = None;
    Toast::stack(&ctx, |ui| {
        for t in &model.toasts {
            let mut close = false;
            let mut act = false;
            let mut toast = Toast::new(kind(t.level), t.text.as_str()).close(&mut close);
            if let Some(a) = &t.action {
                toast = toast.action(a.label.as_str(), &mut act);
            }
            let resp = ui.add(toast);
            if ui.rect_contains_pointer(resp.rect) {
                hovered = Some(t.id);
            }
            if close {
                out.push(UiAction::DismissToast(t.id));
            } else if act {
                out.push(UiAction::ToastAction(t.id));
            }
        }
    });
    if hovered != model.hovered_toast {
        out.push(UiAction::HoverToast(hovered));
    }
}
