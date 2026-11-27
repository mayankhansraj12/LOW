//! Tooltips (ui-spec.md 5.11): `small` text on `overlay`, keycaps after it at 6, at most 280
//! wide, below the target and centred, flipped above when there is no room. One opens after
//! the pointer rests 600 ms, or 600 ms after keyboard focus arrives; any key closes it.
//! Nothing in a tooltip can be clicked.

use super::chip::{KEYCAP, KeycapOn, Keys, keycaps_width, paint_keycaps};
use crate::ui::theme::{self, Elevation, Fit, Type, focus_visible, look_of};
use egui::{Color32, Margin, RectAlign, Response, Sense, Tooltip, Ui, vec2};

/// Show `text` (and a shortcut's keycaps) as the tooltip of `resp`.
pub fn show(resp: &Response, text: &str, keys: Option<&Keys>) {
    let ctx = resp.ctx.clone();
    let look = look_of(&ctx);
    let t = look.tokens();
    let mut tip = if focus_due(resp) {
        Tooltip::for_widget(resp)
    } else if resp.enabled() {
        Tooltip::for_enabled(resp)
    } else {
        Tooltip::for_disabled(resp)
    };
    let padding = Margin::symmetric(t.space.sp8 as i8, t.space.sp4 as i8);
    tip.popup = tip
        .popup
        .frame(look.floating_frame(Elevation::Overlay, t.radius.sm, padding))
        .align(RectAlign::BOTTOM)
        .align_alternatives(&[RectAlign::TOP])
        .gap(t.space.sp4)
        .width(t.layout.tooltip_max_w);
    tip.show(|ui| content(ui, text, keys));
}

fn content(ui: &mut Ui, text: &str, keys: Option<&Keys>) {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let gap = t.space.sp6;
    let keys_w = keys.map_or(0.0, |k| keycaps_width(&look, ui, k) + gap);
    let max = t.layout.tooltip_max_w - 2.0 * t.space.sp8 - keys_w;
    let galley = look.layout(ui.ctx(), text, Type::Small, c.text, Fit::Wrap(max));
    let h = galley
        .size()
        .y
        .max(if keys.is_some() { KEYCAP } else { 0.0 });
    let size = vec2(galley.size().x + keys_w, h);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.galley(
        rect.left_top() + vec2(0.0, (h - galley.size().y) / 2.0),
        galley.clone(),
        Color32::PLACEHOLDER,
    );
    if let Some(keys) = keys {
        let left = rect.left() + galley.size().x + gap;
        paint_keycaps(ui, p, &look, keys, left, rect.center().y, KeycapOn::Surface);
    }
}

/// Whether the tooltip of a widget with keyboard focus is due: 600 ms after the focus
/// arrived, until a key is pressed.
fn focus_due(resp: &Response) -> bool {
    let ctx = &resp.ctx;
    if !resp.has_focus() || !focus_visible(ctx) {
        return false;
    }
    let id = resp.id.with("low-focus-tooltip");
    let now = ctx.input(|i| i.time);
    let mut since: (f64, bool) = ctx.data(|d| d.get_temp(id)).unwrap_or((now, false));
    if resp.gained_focus() {
        since = (now, false);
    } else if ctx.input(|i| {
        i.events
            .iter()
            .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
    }) {
        since.1 = true;
    }
    ctx.data_mut(|d| d.insert_temp(id, since));
    if since.1 {
        return false;
    }
    let delay = f64::from(look_of(ctx).tokens().motion.tooltip_delay_ms) / 1000.0;
    let wait = delay - (now - since.0);
    if wait > 0.0 {
        ctx.request_repaint_after_secs(wait as f32);
        false
    } else {
        true
    }
}

/// Tooltips on a response.
pub trait TooltipExt {
    /// A tooltip with text.
    fn tip(self, text: &str) -> Self;
    /// A tooltip with text and a shortcut's keycaps.
    fn tip_keys(self, text: &str, keys: &Keys) -> Self;
}

impl TooltipExt for Response {
    fn tip(self, text: &str) -> Self {
        show(&self, text, None);
        self
    }

    fn tip_keys(self, text: &str, keys: &Keys) -> Self {
        show(&self, text, Some(keys));
        self
    }
}
