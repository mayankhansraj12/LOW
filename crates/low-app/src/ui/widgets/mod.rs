//! The components of ui-spec.md 5.2 to 5.16, drawn from the [`Look`].
//!
//! Each is a builder that implements [`egui::Widget`]: `ui.add(Button::new("Allow once")
//! .primary())` returns the [`egui::Response`]. Components read the look themselves and
//! take no colour or size: variants and the look decide. Containers (cards, dialogs,
//! popovers, disclosures, settings rows) take their contents as a closure instead.
//!
//! Every interactive component has an accessible role and name (ui-spec.md 8.3), is
//! reached by Tab unless disabled, shows the focus ring when focus arrived by keyboard, and
//! activates with Space and Enter. `gallery` shows every component in every state.

pub mod banner;
pub mod bars;
pub mod button;
pub mod card;
pub mod chip;
pub mod dialog;
pub mod diff;
pub mod disclosure;
pub mod empty;
pub mod field;
pub mod filetile;
pub mod fitbar;
pub mod gallery;
pub mod icon_button;
pub mod loadbar;
pub mod picker;
pub mod popover;
pub mod progress;
pub mod rows;
pub mod scroll;
pub mod segmented;
pub mod skeleton;
pub mod stat_tile;
pub mod status;
pub mod tabs;
pub mod toast;
pub mod toggle;
pub mod tooltip;
pub mod vlist;

pub use banner::{Banner, BannerKind};
pub use bars::{StackedBar, StackedPart};
pub use button::Button;
pub use card::Card;
pub use chip::{Badge, Chip, KeyCap, Keycap, Keys};
pub use dialog::{Dialog, DialogAction, DialogOutcome};
pub use disclosure::Disclosure;
pub use empty::EmptyState;
pub use field::{NumberField, ShortcutField, TextField};
pub use filetile::{FileCard, FileTile, TileResponse, TileState, cover_uv};
pub use fitbar::{FitBar, FitChip, MemoryParts};
pub use icon_button::IconButton;
pub use loadbar::LoadSequence;
pub use picker::{Menu, MenuEntry, MenuItem, Picker};
pub use popover::Popover;
pub use progress::ProgressBar;
pub use rows::{FileRow, ListRow, NavRow, ProjectRow, SessionRow, SettingsRow, ShowMoreRow};
pub use segmented::{Segment, Segmented};
pub use skeleton::Skeleton;
pub use stat_tile::StatTile;
pub use status::{SessionState, Spinner, StatusGlyph, ToolState};
pub use tabs::{Tab, Tabs};
pub use toast::{Toast, ToastKind};
pub use toggle::{Checkbox, Radio, RadioCard, RadioGroup, Toggle};
pub use vlist::VList;

use super::theme::{self, Look};
use egui::{Key, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};

/// A visual state shown without the interaction that causes it: the gallery shows hovered,
/// pressed and focused components side by side. Not for screens.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preview {
    Hover,
    Pressed,
    Focus,
}

/// The width of a control in a form: an outlined picker is 220 wide by default, and an
/// inline picker at most (ui-spec.md 5.5).
pub(crate) const FORM_CONTROL_W: f32 = 220.0;

/// The interaction state a component is drawn in (ui-spec.md 5.1).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct State {
    pub hovered: bool,
    pub pressed: bool,
    pub focused: bool,
    /// Focused, and the focus arrived by keyboard: the ring shows.
    pub ring: bool,
}

/// The state of a component from its response. Disabled components have no hover.
pub(crate) fn state(ui: &Ui, resp: &Response, enabled: bool, preview: Option<Preview>) -> State {
    let focused = resp.has_focus();
    let space_held = focused && ui.input(|i| i.key_down(Key::Space));
    let mut s = State {
        hovered: enabled && resp.hovered(),
        pressed: enabled && (resp.is_pointer_button_down_on() || space_held),
        focused,
        ring: focused && theme::focus_visible(ui.ctx()),
    };
    match preview {
        Some(Preview::Hover) => s.hovered = enabled,
        Some(Preview::Pressed) => {
            s.hovered = enabled;
            s.pressed = enabled;
        }
        Some(Preview::Focus) => {
            s.focused = true;
            s.ring = true;
        }
        None => {}
    }
    s
}

/// What a component senses: clicks and keyboard focus, or only hover when disabled (so Tab
/// skips it and a tooltip can still say why).
pub(crate) fn sense(enabled: bool) -> Sense {
    if enabled {
        Sense::click()
    } else {
        Sense::hover()
    }
}

/// Space for a component, with an id of its own when given one (for state that must
/// survive a change of the layout before it).
pub(crate) fn allocate(
    ui: &mut Ui,
    size: Vec2,
    sense: Sense,
    id: Option<egui::Id>,
) -> (Rect, Response) {
    let (auto, rect) = ui.allocate_space(size);
    let rect = Rect::from_min_size(rect.min, size);
    (rect, ui.interact(rect, id.unwrap_or(auto), sense))
}

/// The painter of a component. In a `Ui` an ancestor disabled, egui fades everything;
/// components draw their own disabled colours, so the fade is taken back once.
pub(crate) fn painter(ui: &Ui) -> Painter {
    let mut p = ui.painter().clone();
    if !ui.is_enabled() {
        let alpha = ui.visuals().disabled_alpha();
        if alpha > 0.0 {
            p.set_opacity((p.opacity() / alpha).min(1.0));
        }
    }
    p
}

/// The focus ring: 2 pt of `accent`, 1 pt outside the element, at its radius plus 3
/// (ui-spec.md 3.6).
pub(crate) fn focus_ring(painter: &Painter, rect: Rect, radius: f32, look: &Look) {
    let t = look.tokens();
    let half = t.stroke.focus / 2.0;
    painter.rect_stroke(
        rect.expand(t.stroke.focus_offset + half),
        theme::corner(radius + t.stroke.focus_offset + half),
        Stroke::new(t.stroke.focus, theme::color(look.palette.base.accent)),
        StrokeKind::Middle,
    );
}

/// The focus ring of a row in a scrolling list: 1 pt inside its edge, so it is never
/// clipped (ui-spec.md 5.1).
pub(crate) fn focus_ring_inside(painter: &Painter, rect: Rect, radius: f32, look: &Look) {
    let t = look.tokens();
    let inset = t.stroke.focus_offset;
    painter.rect_stroke(
        rect.shrink(inset),
        theme::corner((radius - inset).max(0.0)),
        Stroke::new(t.stroke.focus, theme::color(look.palette.base.accent)),
        StrokeKind::Inside,
    );
}

/// The point to draw a galley of `height` at so it is centred on `y`, starting at `x`.
pub(crate) fn text_pos(x: f32, y: f32, height: f32) -> Pos2 {
    Pos2::new(x, y - height / 2.0)
}

/// Rounds a length to whole points (bars gain a point at a time, ui-spec.md 5.10).
pub(crate) fn whole(v: f32) -> f32 {
    v.round()
}

/// Controls at the right of a row, added in reading order (left to right), so Tab and
/// screen readers meet them as they are seen (7.2): what they took last frame decides where
/// they start. A change of width draws once more.
pub fn trailing<R>(
    ui: &mut Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let id = ui.scope_id().with(("low-trailing", salt));
    let w: f32 = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(0.0);
    let avail = ui.available_rect_before_wrap();
    let left = (avail.right() - w).max(avail.left());
    let rect = Rect::from_min_max(egui::pos2(left, avail.top()), avail.max);
    let inner = ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        add,
    );
    let used = inner.response.rect.width();
    if (used - w).abs() > 0.5 {
        ui.ctx().data_mut(|d| d.insert_temp(id, used));
        ui.ctx().request_repaint();
    }
    inner.inner
}

/// A group for assistive technology (8.3: a card, a provider): what `add` draws is read
/// inside it, under `name`.
pub fn group<R>(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope_builder(
        egui::UiBuilder::new()
            .accessibility_role(egui::accesskit::Role::Group)
            .accessibility_label(name),
        add,
    )
    .inner
}
