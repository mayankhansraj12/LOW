//! Attached files (ui-spec.md 5.26): the composer's tile and the transcript's card. One
//! shape: a well with the file's picture or icon, its name, and its facts.
//!
//! - [`FileTile`]: 48 [40] high, its text plus 84 wide within 160 and 240, a well of 40
//!   [32], and a close button that is always drawn so nothing shifts. A tile that reads
//!   shows a skeleton well and, where a count exists, a 2 pt bar on its bottom edge. A tile
//!   that needs a choice has an `alert` glyph before its facts; one that cannot go, an
//!   `error` glyph, its name muted and its icon disabled. The box's outline never changes
//!   with the state: colour stays on the glyph.
//! - [`FileCard`]: 56 [48] high, 280 wide, the well 8 from its edges, no close; a gone
//!   file's icon is disabled and its facts say why.
//!
//! The words (the facts line, the short reason) come from the host (`low_view::attach`);
//! these components only draw them. Both are buttons named "{file name}, attachment" whose
//! value is the facts in words.

use super::{Preview, allocate, focus_ring, painter, sense, state, tooltip};
use crate::ui::a11y::names;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, Fit, Type, look};
use egui::{Color32, Rect, Response, Role, Sense, TextureId, Ui, WidgetInfo, pos2, vec2};
use low_types::FileKind;

/// What a tile is doing (ui-spec.md 5.26).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TileState {
    /// Being read: pages `done` of `total`, where a count exists.
    Reading {
        done: Option<u32>,
        total: Option<u32>,
    },
    /// Ready to go as its facts say.
    Ready,
    /// It waits for a choice (the choice row says which).
    Choice,
    /// It cannot go as it is.
    Refused,
}

/// What a tile's interaction gave.
pub struct TileResponse {
    /// The tile itself: a click, Space or Enter previews it.
    pub tile: Response,
    /// Its close button.
    pub remove: Response,
}

/// The inner gap between the well and the text, and the room the close takes.
const GAP: f32 = 8.0;
const CLOSE: f32 = 24.0;
const CLOSE_ICON: f32 = 12.0;
/// What a tile adds to its text's width: the well's 4 + 40 + 8, and 4 + 24 + 4 at the end.
const TILE_EXTRA: f32 = 84.0;

/// The icon for a file without a picture.
pub fn kind_icon(kind: FileKind) -> Icon {
    match kind {
        FileKind::Image => Icon::Image,
        _ => Icon::File,
    }
}

/// The composer's tile of an attached file.
pub struct FileTile<'a> {
    name: &'a str,
    facts: &'a str,
    kind: FileKind,
    thumb: Option<TextureId>,
    aspect: Option<f32>,
    id: Option<egui::Id>,
    state: TileState,
    short: Option<&'a str>,
    tooltip: Option<&'a str>,
    spoken: Option<&'a str>,
    preview: Option<Preview>,
}

impl<'a> FileTile<'a> {
    /// A ready tile: `facts` is the host's line ("PDF · 12 pages · ≈ 41K tok").
    pub fn new(name: &'a str, facts: &'a str, kind: FileKind) -> Self {
        Self {
            name,
            facts,
            kind,
            thumb: None,
            aspect: None,
            id: None,
            state: TileState::Ready,
            short: None,
            tooltip: None,
            spoken: None,
            preview: None,
        }
    }

    /// The picture in its well: the thumbnail's texture.
    pub fn thumb(mut self, texture: Option<TextureId>) -> Self {
        self.thumb = texture;
        self
    }

    /// The picture's width over its height, so the well shows its middle square.
    pub fn aspect(mut self, aspect: Option<f32>) -> Self {
        self.aspect = aspect;
        self
    }

    /// A stable id (the tray moves focus between its tiles by it).
    pub fn id(mut self, id: egui::Id) -> Self {
        self.id = Some(id);
        self
    }

    pub fn state(mut self, state: TileState) -> Self {
        self.state = state;
        self
    }

    /// The short reason a tile that waits or cannot go shows in place of its facts ("too
    /// long for this chat").
    pub fn short(mut self, short: &'a str) -> Self {
        self.short = Some(short);
        self
    }

    /// Its tooltip: the whole name and, for a converted file, why ("… sends this one as
    /// text").
    pub fn tooltip(mut self, text: &'a str) -> Self {
        self.tooltip = Some(text);
        self
    }

    /// Its value for assistive technology, when not the facts read aloud.
    pub fn spoken(mut self, value: &'a str) -> Self {
        self.spoken = Some(value);
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }

    /// The line under the name, as this state shows it.
    fn line(&self) -> String {
        match self.state {
            TileState::Reading { done, total } => low_view::attach::reading_facts(done, total),
            TileState::Choice | TileState::Refused => self.short.unwrap_or(self.facts).into(),
            TileState::Ready => self.facts.into(),
        }
    }

    /// The tile's width for its words (ui-spec.md 5.26): its text plus 84, within the
    /// tokens' bounds.
    pub fn width(&self, ui: &Ui) -> f32 {
        let look = look(ui);
        let f = &look.tokens().size.fixed;
        let name = look.text_width(ui.ctx(), self.name, Type::UiMedium);
        let line = look.text_width(ui.ctx(), &self.line(), Type::Small) + glyph_room(self.state);
        (name.max(line) + TILE_EXTRA).clamp(f.file_tile_min, f.file_tile_max)
    }

    pub fn show(self, ui: &mut Ui) -> TileResponse {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let height = look.size.file_tile;
        let well = look.size.file_well;
        let inset = (height - well) / 2.0;
        let size = vec2(self.width(ui), height);
        let (rect, tile) = allocate(ui, size, sense(true), self.id);
        let st = state(ui, &tile, true, self.preview);
        let close_rect = Rect::from_center_size(
            pos2(rect.right() - inset - CLOSE / 2.0, rect.center().y),
            vec2(CLOSE, CLOSE),
        );
        let remove_id = tile.id.with("remove");
        let remove = ui.interact(close_rect, remove_id, Sense::click());
        let line = self.line();
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let radius = t.radius.md;
            p.rect_filled(rect, theme::corner(radius), c.surface);
            if st.hovered || st.pressed {
                p.rect_filled(rect, theme::corner(radius), c.hover);
            }
            let outline = if st.hovered {
                c.border_strong
            } else {
                c.border_subtle
            };
            p.rect_stroke(
                rect,
                theme::corner(radius),
                egui::Stroke::new(t.stroke.hairline, outline),
                egui::StrokeKind::Inside,
            );
            let well_rect = Rect::from_min_size(
                pos2(rect.left() + inset, rect.top() + inset),
                vec2(well, well),
            );
            draw_well(
                ui,
                &p,
                well_rect,
                self.kind,
                self.thumb.map(|t| (t, self.aspect)),
                matches!(self.state, TileState::Refused),
                matches!(self.state, TileState::Reading { .. }),
            );
            let x = well_rect.right() + GAP;
            let text_w = (close_rect.left() - x - 4.0).max(0.0);
            let name_ink = if self.state == TileState::Refused {
                c.text_muted
            } else {
                c.text
            };
            let shown = fit_name(ui, self.name, text_w);
            let name_g = look.layout(ui.ctx(), shown, Type::UiMedium, name_ink, Fit::Extend);
            let line_ink = match self.state {
                TileState::Choice | TileState::Refused => c.text,
                _ => c.text_muted,
            };
            let mut lx = x;
            let glyph = match self.state {
                TileState::Choice => Some((Icon::Alert, c.warning)),
                TileState::Refused => Some((Icon::Error, c.error)),
                _ => None,
            };
            let gap = 2.0;
            let room = (text_w - glyph_room(self.state)).max(0.0);
            let line = fit_facts(ui, &line, room);
            let line_g = look.layout(ui.ctx(), line, Type::Small, line_ink, Fit::Truncate(room));
            let total = name_g.size().y + gap + line_g.size().y;
            let top = rect.center().y - total / 2.0;
            p.galley(pos2(x, top), name_g.clone(), name_ink);
            let ly = top + name_g.size().y + gap;
            if let Some((g, ink)) = glyph {
                let s = t.size.fixed.status_glyph;
                icons::paint(
                    &p,
                    g,
                    pos2(lx + s / 2.0, ly + line_g.size().y / 2.0),
                    s,
                    ink,
                );
                lx += glyph_room(self.state);
            }
            p.galley(pos2(lx, ly), line_g, line_ink);
            // The close: quiet at rest, `text` when the tile is hovered or focused.
            let close_ink = if st.hovered || st.focused || remove.hovered() {
                c.text
            } else {
                c.quiet
            };
            if remove.hovered() {
                p.rect_filled(close_rect, theme::corner(t.radius.sm), c.hover);
            }
            icons::paint(&p, Icon::Close, close_rect.center(), CLOSE_ICON, close_ink);
            if let TileState::Reading {
                done: Some(d),
                total: Some(n),
            } = self.state
                && n > 0
            {
                let done = d as f32 / n as f32;
                let track = Rect::from_min_max(
                    pos2(rect.left() + radius, rect.bottom() - 2.0),
                    pos2(rect.right() - radius, rect.bottom()),
                );
                p.rect_filled(track, 0.0, c.border);
                let mut fill = track;
                fill.set_width(track.width() * done.clamp(0.0, 1.0));
                p.rect_filled(fill, 0.0, c.accent);
            }
            if st.ring {
                focus_ring(&p, rect, radius, &look);
            }
        }
        let name = names::fill(names::FILE_TILE, &[("file name", self.name)]);
        let value = self
            .spoken
            .map(str::to_string)
            .unwrap_or_else(|| low_view::attach::spoken(&self.line()));
        tile.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
        ui.ctx()
            .accesskit_node_builder(tile.id, |n| n.set_value(value.clone()));
        let remove_name = names::fill(names::REMOVE_FILE, &[("file name", self.name)]);
        remove.widget_info(|| WidgetInfo::labeled(Role::Button, true, &remove_name));
        tooltip::show(&tile, self.tooltip.unwrap_or(self.name), None);
        tooltip::show(&remove, &remove_name, None);
        TileResponse { tile, remove }
    }
}

/// A sent file's card in the transcript (ui-spec.md 5.26, 7.8).
pub struct FileCard<'a> {
    name: &'a str,
    facts: &'a str,
    kind: FileKind,
    thumb: Option<TextureId>,
    aspect: Option<f32>,
    id: Option<egui::Id>,
    width: Option<f32>,
    gone: Option<low_types::FileState>,
    preview: Option<Preview>,
}

impl<'a> FileCard<'a> {
    /// `facts` is the card's line ("PDF · 12 pages · as text").
    pub fn new(name: &'a str, facts: &'a str, kind: FileKind) -> Self {
        Self {
            name,
            facts,
            kind,
            thumb: None,
            aspect: None,
            id: None,
            width: None,
            gone: None,
            preview: None,
        }
    }

    pub fn thumb(mut self, texture: Option<TextureId>) -> Self {
        self.thumb = texture;
        self
    }

    /// The picture's width over its height, so the well shows its middle square.
    pub fn aspect(mut self, aspect: Option<f32>) -> Self {
        self.aspect = aspect;
        self
    }

    /// A stable id.
    pub fn id(mut self, id: egui::Id) -> Self {
        self.id = Some(id);
        self
    }

    /// Its width, within 200 and 320 (the default is `file_card_w`).
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    /// The store no longer has it: removed, or not on this computer.
    pub fn gone(mut self, state: Option<low_types::FileState>) -> Self {
        self.gone = state;
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let f = &t.size.fixed;
        let height = look.size.file_card;
        let well = look.size.file_well;
        let inset = 8.0_f32.min((height - well) / 2.0);
        let width = self
            .width
            .unwrap_or(f.file_card_w)
            .min(ui.available_width().max(200.0));
        let enabled = self.gone.is_none();
        let (rect, resp) = allocate(ui, vec2(width, height), sense(enabled), self.id);
        let st = state(ui, &resp, enabled, self.preview);
        let line = match self.gone {
            Some(s) => low_view::attach::gone(s).to_string(),
            None => self.facts.to_string(),
        };
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let radius = t.radius.md;
            p.rect_filled(rect, theme::corner(radius), c.surface);
            if st.hovered || st.pressed {
                p.rect_filled(rect, theme::corner(radius), c.hover);
            }
            let outline = if st.hovered {
                c.border_strong
            } else {
                c.border_subtle
            };
            p.rect_stroke(
                rect,
                theme::corner(radius),
                egui::Stroke::new(t.stroke.hairline, outline),
                egui::StrokeKind::Inside,
            );
            let well_rect = Rect::from_min_size(
                pos2(rect.left() + inset, rect.center().y - well / 2.0),
                vec2(well, well),
            );
            draw_well(
                ui,
                &p,
                well_rect,
                self.kind,
                self.thumb.filter(|_| enabled).map(|t| (t, self.aspect)),
                !enabled,
                false,
            );
            let x = well_rect.right() + GAP;
            let text_w = (rect.right() - inset - x).max(0.0);
            let name_ink = if enabled { c.text } else { c.text_muted };
            let name_g = look.layout(
                ui.ctx(),
                fit_name(ui, self.name, text_w),
                Type::UiMedium,
                name_ink,
                Fit::Extend,
            );
            let line_g = look.layout(
                ui.ctx(),
                fit_facts(ui, &line, text_w),
                Type::Small,
                c.text_muted,
                Fit::Truncate(text_w),
            );
            let gap = 2.0;
            let top = rect.center().y - (name_g.size().y + gap + line_g.size().y) / 2.0;
            p.galley(pos2(x, top), name_g.clone(), name_ink);
            p.galley(pos2(x, top + name_g.size().y + gap), line_g, c.text_muted);
            if st.ring {
                focus_ring(&p, rect, radius, &look);
            }
        }
        let name = names::fill(names::FILE_TILE, &[("file name", self.name)]);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &name));
        let value = low_view::attach::spoken(&line);
        ui.ctx()
            .accesskit_node_builder(resp.id, |n| n.set_value(value.clone()));
        tooltip::show(&resp, self.name, None);
        resp
    }
}

/// The part of a picture of `aspect` (width over height) that fills a box of `boxed`,
/// centred: the rest is cut.
pub fn cover_uv(aspect: f32, boxed: f32) -> Rect {
    if !(aspect > 0.0 && boxed > 0.0) {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    if aspect > boxed {
        let w = boxed / aspect;
        Rect::from_min_max(pos2(0.5 - w / 2.0, 0.0), pos2(0.5 + w / 2.0, 1.0))
    } else {
        let h = aspect / boxed;
        Rect::from_min_max(pos2(0.0, 0.5 - h / 2.0), pos2(1.0, 0.5 + h / 2.0))
    }
}

/// The room a state's glyph takes before the facts.
fn glyph_room(state: TileState) -> f32 {
    match state {
        TileState::Choice | TileState::Refused => 16.0,
        _ => 0.0,
    }
}

/// A facts line within `width`: its first parts give way, one at a time, so the last (the
/// tokens) is never cut (plan-attachments 7.3).
pub fn fit_facts(ui: &Ui, line: &str, width: f32) -> String {
    let look = look(ui);
    let sep = low_view::attach::SEP;
    let mut parts: Vec<&str> = line.split(sep).collect();
    loop {
        let s = parts.join(sep);
        if parts.len() <= 1 || look.text_width(ui.ctx(), &s, Type::Small) <= width {
            return s;
        }
        parts.remove(0);
    }
}

/// The name within `width`, with an ellipsis in the middle that keeps the extension.
fn fit_name(ui: &Ui, name: &str, width: f32) -> String {
    let look = look(ui);
    let fits = |s: &str| look.text_width(ui.ctx(), s, Type::UiMedium) <= width;
    if fits(name) {
        return name.to_string();
    }
    let (mut lo, mut hi) = (5usize, name.chars().count());
    let mut best = low_view::attach::middle(name, lo);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let s = low_view::attach::middle(name, mid);
        if fits(&s) {
            best = s;
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    best
}

/// The well: the picture scaled to fill and clipped, else the kind's icon; a skeleton
/// while the file reads.
fn draw_well(
    ui: &Ui,
    p: &egui::Painter,
    rect: Rect,
    kind: FileKind,
    thumb: Option<(TextureId, Option<f32>)>,
    disabled: bool,
    reading: bool,
) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let radius = t.radius.xs;
    p.rect_filled(rect, theme::corner(radius), c.background);
    if reading {
        p.rect_filled(rect.shrink(4.0), theme::corner(radius), c.hover);
        return;
    }
    match thumb {
        Some((id, aspect)) => {
            // Fill and clip: the texture's middle square.
            let uv = cover_uv(aspect.unwrap_or(1.0), rect.width() / rect.height().max(1.0));
            let mut shape =
                egui::epaint::RectShape::filled(rect, theme::corner(radius), Color32::WHITE);
            shape = shape.with_texture(id, uv);
            p.add(shape);
        }
        None => {
            let ink = if disabled {
                c.text_disabled
            } else {
                c.text_muted
            };
            icons::paint(p, kind_icon(kind), rect.center(), t.size.fixed.icon, ink);
        }
    }
}
