//! Web searches in the transcript (`low_view::search`): the results an open search row
//! lists, each a link (its title in `accent`, its domain quieter beside it), and the
//! "Sources" row under an answer that cited pages, one link per domain. A click opens the
//! page in the browser; the address shows in a tooltip.

use crate::ui::theme::{self, Fit, Look, Type};
use crate::ui::widgets::tooltip;
use egui::{CursorIcon, Id, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use low_types::WebSource;
use low_view::search;

/// The height of one result's line.
pub fn result_row(look: &Look) -> f32 {
    look.size.tool_row
}

/// The height of the list of `n` results.
pub fn results_height(look: &Look, n: usize) -> f32 {
    n as f32 * result_row(look)
}

/// The height of the Sources row under an answer, with the gap above it.
pub fn sources_height(look: &Look) -> f32 {
    look.tokens().space.sp8 + look.size.tool_row
}

/// One link: `label` in `accent` at `pos` (its vertical middle at `pos.y`), at most `max`
/// wide, then `after` in `quiet`. Returns its right edge.
#[expect(clippy::too_many_arguments)]
fn link(
    ui: &mut Ui,
    pos: egui::Pos2,
    label: &str,
    after: &str,
    max: f32,
    url: &str,
    name: &str,
    id: Id,
) -> f32 {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let title = look.layout(ui.ctx(), label, Type::Small, c.accent, Fit::Truncate(max));
    let r = Rect::from_min_size(pos2(pos.x, pos.y - title.size().y / 2.0), title.size());
    let resp = ui.interact(r.expand2(vec2(2.0, 2.0)), id, Sense::click());
    let (name, url) = (name.to_string(), url.to_string());
    resp.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Link, true, &name);
        info.current_text_value = Some(url.clone());
        info
    });
    ui.painter().galley(r.min, title.clone(), c.accent);
    if resp.hovered() || resp.has_focus() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        ui.painter().hline(
            r.x_range(),
            r.bottom() - 1.0,
            Stroke::new(t.stroke.hairline, c.accent),
        );
        tooltip::show(&resp, &url, None);
    }
    let keys = resp.has_focus()
        && ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space));
    if resp.clicked() || keys {
        ui.ctx().open_url(egui::OpenUrl::new_tab(&url));
    }
    let mut x = r.right();
    if !after.is_empty() {
        x += t.space.sp8;
        let d = look.layout(ui.ctx(), after, Type::Small, c.quiet, Fit::Extend);
        ui.painter()
            .galley(pos2(x, pos.y - d.size().y / 2.0), d.clone(), c.quiet);
        x += d.size().x;
    }
    x
}

/// Draw a search's results in `rect`, one line each: the title as a link, the domain after.
pub fn paint_results(ui: &mut Ui, rect: Rect, results: &[WebSource], id: Id) {
    let look = theme::look(ui);
    let row = result_row(&look);
    for (k, r) in results.iter().enumerate() {
        let y = rect.top() + row * k as f32 + row / 2.0;
        let domain = r.domain();
        let room = (rect.width() * 0.7).max(80.0);
        link(
            ui,
            pos2(rect.left(), y),
            search::result_title(r),
            domain,
            room,
            &r.url,
            &search::a11y_result(r),
            id.with(("result", k)),
        );
    }
}

/// Draw an answer's Sources row in `rect`: "Sources", then a link per domain.
pub fn paint_sources(ui: &mut Ui, rect: Rect, sources: &[WebSource], id: Id) {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let y = rect.bottom() - look.size.tool_row / 2.0;
    let label = look.layout(
        ui.ctx(),
        search::SOURCES,
        Type::Small,
        c.text_muted,
        Fit::Extend,
    );
    let group = ui.interact(
        Rect::from_min_max(pos2(rect.left(), y - label.size().y / 2.0), rect.max),
        id.with("group"),
        Sense::hover(),
    );
    group.widget_info(|| WidgetInfo::labeled(Role::Group, true, search::A11Y_SOURCES));
    ui.painter().galley(
        pos2(rect.left(), y - label.size().y / 2.0),
        label.clone(),
        c.text_muted,
    );
    let mut x = rect.left() + label.size().x + t.space.sp12;
    for (k, (domain, s)) in search::source_domains(sources).into_iter().enumerate() {
        let room = rect.right() - x;
        if room < 40.0 {
            break;
        }
        x = link(
            ui,
            pos2(x, y),
            domain,
            "",
            room,
            &s.url,
            &search::a11y_source(s),
            id.with(("source", k)),
        ) + t.space.sp12;
    }
}
