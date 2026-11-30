//! Pickers and menus (ui-spec.md 5.5).
//!
//! A [`Menu`] is anchored to a control: a picker, a button or an icon button with a menu, or
//! any row for a context menu. Keyboard focus stays on the anchor while the menu is open
//! (or moves to its filter field, in a menu of more than 12 items); the menu keeps a
//! highlighted item, told to assistive technology as the anchor's active descendant.
//!
//! Keys: Space, Enter or Down on the anchor open it with the current value highlighted; Up
//! and Down move, wrapping; Home and End jump; typing letters jumps to the next item that
//! starts with them; Enter or Space chooses and closes; Esc closes without choosing, with
//! focus on the anchor; Tab closes and moves on. A context menu opens on the secondary
//! button, the menu key or Shift+F10.

use super::chip::{KeycapOn, Keys, keycaps_width, paint_keycaps};
use super::field::TextField;
use super::{
    FORM_CONTROL_W, Preview, allocate, focus_ring, painter, sense, state, text_pos, tooltip,
};
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::theme::{self, Elevation, Fit, Look, Type, look};
use egui::accesskit::HasPopup;
use egui::{
    Area, Color32, Context, EventFilter, FocusDirection, Id, Key, Margin, Modifiers, Order,
    PointerButton, Pos2, Rect, Response, Role, Sense, Stroke, Ui, UiKind, Widget, WidgetInfo, pos2,
    vec2,
};
use std::borrow::Cow;

/// What a menu item shows at its right.
#[derive(Clone, Debug, PartialEq)]
pub enum Trailing<'a> {
    Keys(Keys),
    /// A value in `small` `text_muted` ("Ready", "Stopped").
    Value(Cow<'a, str>),
}

/// An item of a menu.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem<'a> {
    pub label: Cow<'a, str>,
    /// A line under the label: the item is then 44 high.
    pub description: Option<Cow<'a, str>>,
    pub icon: Option<Icon>,
    pub trailing: Option<Trailing<'a>>,
    pub enabled: bool,
    /// Why it is disabled, at the right.
    pub reason: Option<Cow<'a, str>>,
    /// Label in `error`; last in the menu, after a separator, ending in an ellipsis.
    pub destructive: bool,
}

impl<'a> MenuItem<'a> {
    pub fn new(label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            label: label.into(),
            description: None,
            icon: None,
            trailing: None,
            enabled: true,
            reason: None,
            destructive: false,
        }
    }

    pub fn description(mut self, text: impl Into<Cow<'a, str>>) -> Self {
        self.description = Some(text.into());
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn keys(mut self, keys: impl Into<Keys>) -> Self {
        self.trailing = Some(Trailing::Keys(keys.into()));
        self
    }

    pub fn value(mut self, value: impl Into<Cow<'a, str>>) -> Self {
        self.trailing = Some(Trailing::Value(value.into()));
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Disabled, with the reason at the right.
    pub fn disabled(mut self, reason: impl Into<Cow<'a, str>>) -> Self {
        self.enabled = false;
        self.reason = Some(reason.into());
        self
    }

    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }
}

/// One line of a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuEntry<'a> {
    Item(MenuItem<'a>),
    /// A group head: 24 high, `micro`, `text_muted`.
    Head(Cow<'a, str>),
    /// A 1 pt `border_subtle` line, 4 above and below.
    Separator,
    /// A closing line in `small` `text_muted` ("Shift+Tab cycles").
    Note(Cow<'a, str>),
}

impl<'a> From<MenuItem<'a>> for MenuEntry<'a> {
    fn from(i: MenuItem<'a>) -> Self {
        MenuEntry::Item(i)
    }
}

impl<'a> MenuEntry<'a> {
    pub fn item(label: impl Into<Cow<'a, str>>) -> Self {
        MenuEntry::Item(MenuItem::new(label))
    }

    pub fn head(text: impl Into<Cow<'a, str>>) -> Self {
        MenuEntry::Head(text.into())
    }

    pub fn note(text: impl Into<Cow<'a, str>>) -> Self {
        MenuEntry::Note(text.into())
    }

    fn as_item(&self) -> Option<&MenuItem<'a>> {
        match self {
            MenuEntry::Item(i) => Some(i),
            _ => None,
        }
    }
}

/// Where a menu opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Placement {
    /// Below the anchor's left edge, 4 away; above when there is no room.
    #[default]
    Below,
    /// Always above (the composer's pickers).
    Above,
    /// At the pointer: a context menu.
    Pointer,
}

/// A menu item's description wraps to two lines at most (ui-spec.md 5.5).
const DESCRIPTION_LINES: usize = 2;
/// An item of a menu is 44 high when it has a description (ui-spec.md 5.5).
const DESCRIBED_H: f32 = 44.0;
/// A group head is 24 high.
const HEAD_H: f32 = 24.0;
/// The check column of a menu of choices.
const CHECK: f32 = 12.0;
/// A menu of more than this many items has a filter field.
const FILTER_ABOVE: usize = 12;
/// How long a run of typed letters counts as one search.
const TYPEAHEAD_S: f64 = 1.0;

#[derive(Clone, Debug, Default)]
struct MenuState {
    open: bool,
    highlight: Option<usize>,
    /// Where a context menu opened.
    at: Option<Pos2>,
    opened_at: f64,
    typed: String,
    typed_at: f64,
    filter: String,
    focus_filter: bool,
    /// The highlight moved by keyboard this frame: scroll it into view.
    scroll: bool,
    /// Asked to open on its next frame ([`Menu::request_open`]).
    requested: bool,
}

/// A menu of entries, anchored to a control.
pub struct Menu<'a> {
    entries: &'a [MenuEntry<'a>],
    current: Option<usize>,
    /// Entries that are switched on or off, with whether each is on.
    checks: Vec<(usize, bool)>,
    placement: Placement,
    name: Option<Cow<'a, str>>,
    /// A fixed width (the mode picker's `picker_w`), else as wide as its contents.
    width: Option<f32>,
}

impl<'a> Menu<'a> {
    pub fn new(entries: &'a [MenuEntry<'a>]) -> Self {
        Self {
            entries,
            current: None,
            checks: Vec::new(),
            placement: Placement::Below,
            name: None,
            width: None,
        }
    }

    /// The menu is this wide whatever its contents: descriptions wrap to two lines in it
    /// (the composer's pickers are `picker_w`, 320, ui-spec.md 5.5).
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    /// Entry `k` switches something on or off: a `check` marks it while `on`, and it reads
    /// as a checkbox item ("Show archived").
    pub fn checked(mut self, k: usize, on: bool) -> Self {
        self.checks.push((k, on));
        self
    }

    /// The entry that is the current value: a `check` marks it, and the menu opens on it.
    pub fn current(mut self, index: Option<usize>) -> Self {
        self.current = index;
        self
    }

    pub fn placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// Always above the anchor.
    pub fn above(self) -> Self {
        self.placement(Placement::Above)
    }

    /// The menu's name for assistive technology (by default its anchor's).
    pub fn name(mut self, name: impl Into<Cow<'a, str>>) -> Self {
        self.name = Some(name.into());
        self
    }

    fn state_id(anchor: Id) -> Id {
        anchor.with("low-menu")
    }

    fn load(ctx: &Context, anchor: Id) -> MenuState {
        ctx.data(|d| d.get_temp::<MenuState>(Self::state_id(anchor)))
            .unwrap_or_default()
    }

    fn store(ctx: &Context, anchor: Id, st: MenuState) {
        ctx.data_mut(|d| d.insert_temp(Self::state_id(anchor), st));
    }

    /// Whether the menu of an anchor is open.
    pub fn is_open(ctx: &Context, anchor: Id) -> bool {
        Self::load(ctx, anchor).open
    }

    /// The highlighted entry of an open menu.
    pub fn highlighted(ctx: &Context, anchor: Id) -> Option<usize> {
        let st = Self::load(ctx, anchor);
        st.open.then_some(st.highlight).flatten()
    }

    /// Whether any menu is open (Esc closes it before anything else, ui-spec.md 4.3).
    pub fn any_open(ctx: &Context) -> bool {
        ctx.data(|d| d.get_temp::<Id>(open_menu_id()))
            .is_some_and(|anchor| Self::is_open(ctx, anchor))
    }

    /// Close an anchor's menu.
    pub fn close(ctx: &Context, anchor: Id) {
        let mut st = Self::load(ctx, anchor);
        st.open = false;
        Self::store(ctx, anchor, st);
    }

    /// Open an anchor's menu on its next frame, as a click would ("Choose another model"
    /// opens the model picker).
    pub fn request_open(ctx: &Context, anchor: Id) {
        let mut st = Self::load(ctx, anchor);
        st.requested = true;
        Self::store(ctx, anchor, st);
        ctx.request_repaint();
    }

    /// Open an anchor's context menu at a point, as Shift+F10 on a list's selected row does.
    pub fn open_at(ctx: &Context, anchor: Id, at: Pos2) {
        let mut st = Self::load(ctx, anchor);
        st.open = true;
        st.at = Some(at);
        st.opened_at = ctx.input(|i| i.time);
        Self::store(ctx, anchor, st);
        ctx.data_mut(|d| d.insert_temp(open_menu_id(), anchor));
    }

    fn items(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.as_item().is_some())
            .count()
    }

    fn filtered(&self) -> bool {
        self.items() > FILTER_ABOVE
    }

    /// The entries shown with a filter: items whose label contains it, and the lines around
    /// them only when there is no filter.
    fn shown(&self, filter: &str) -> Vec<usize> {
        let f = filter.trim().to_lowercase();
        (0..self.entries.len())
            .filter(|&k| match &self.entries[k] {
                MenuEntry::Item(i) => f.is_empty() || i.label.to_lowercase().contains(&f),
                _ => f.is_empty(),
            })
            .collect()
    }

    fn selectable(&self, shown: &[usize]) -> Vec<usize> {
        shown
            .iter()
            .copied()
            .filter(|&k| self.entries[k].as_item().is_some_and(|i| i.enabled))
            .collect()
    }

    /// Show the menu of `anchor` (a picker, a button or an icon button): it opens on a
    /// click, Space, Enter or Down. Returns the entry chosen this frame.
    pub fn show(self, ui: &mut Ui, anchor: &Response) -> Option<usize> {
        self.run(ui, anchor, false)
    }

    /// Show `anchor`'s context menu: it opens at the pointer on the secondary button, or by
    /// the menu key or Shift+F10 while the anchor has focus.
    pub fn context(mut self, ui: &mut Ui, anchor: &Response) -> Option<usize> {
        self.placement = Placement::Pointer;
        self.run(ui, anchor, true)
    }

    fn open(&self, ctx: &Context, anchor: &Response, st: &mut MenuState, at: Option<Pos2>) {
        let shown = self.shown("");
        let selectable = self.selectable(&shown);
        st.open = true;
        st.at = at;
        st.highlight = self
            .current
            .filter(|c| selectable.contains(c))
            .or_else(|| selectable.first().copied());
        st.opened_at = ctx.input(|i| i.time);
        st.typed.clear();
        st.filter.clear();
        st.focus_filter = self.filtered();
        if !self.filtered() {
            ctx.memory_mut(|m| m.request_focus(anchor.id));
        }
        ctx.data_mut(|d| d.insert_temp(open_menu_id(), anchor.id));
    }

    fn run(self, ui: &mut Ui, anchor: &Response, context: bool) -> Option<usize> {
        let ctx = ui.ctx().clone();
        let look = look(ui);
        let mut st = Self::load(&ctx, anchor.id);
        let filter_id = Self::state_id(anchor.id).with("filter");
        let filtered = self.filtered();
        let mut chosen = None;
        st.scroll = false;

        if st.open {
            let focused = anchor.has_focus() || ctx.memory(|m| m.has_focus(filter_id));
            // The focus went elsewhere (F6, a shortcut): the menu goes with it. A press or a
            // click is left to the popup, which knows whether it landed inside.
            let pointer = ctx.input(|i| i.pointer.any_pressed() || i.pointer.any_released());
            if !focused && anchor.sense.is_focusable() && !st.focus_filter && !pointer {
                st.open = false;
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                st.open = false;
                ctx.memory_mut(|m| m.request_focus(anchor.id));
            } else if ctx.input(|i| i.key_pressed(Key::Tab)) {
                // Tab closes and moves on; egui moves the focus.
                st.open = false;
            } else if focused {
                chosen = self.keys(&ctx, anchor, &mut st);
            }
            if anchor.clicked_by(PointerButton::Primary) {
                st.open = false;
            }
        } else if context {
            let keyboard = anchor.has_focus()
                && ctx.input_mut(|i| {
                    i.consume_key(Modifiers::NONE, Key::Menu)
                        || i.consume_key(Modifiers::SHIFT, Key::F10)
                });
            if anchor.secondary_clicked() {
                let at = ctx.input(|i| i.pointer.interact_pos());
                self.open(&ctx, anchor, &mut st, at);
            } else if keyboard {
                self.open(&ctx, anchor, &mut st, Some(anchor.rect.left_bottom()));
            }
        } else {
            let down = anchor.has_focus()
                && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown));
            if down {
                ctx.memory_mut(|m| m.move_focus(FocusDirection::None));
            }
            if anchor.clicked() || down || st.requested {
                st.requested = false;
                self.open(&ctx, anchor, &mut st, None);
            }
        }

        if st.open {
            if let Some(k) = self.popup(ui, &look, anchor, &mut st, filter_id) {
                chosen = Some(k);
                st.open = false;
                ctx.memory_mut(|m| m.request_focus(anchor.id));
            }
        } else if filtered && ctx.memory(|m| m.has_focus(filter_id)) {
            ctx.memory_mut(|m| m.request_focus(anchor.id));
        }

        let open = st.open;
        let active = st.highlight.filter(|_| open);
        let anchor_id = anchor.id;
        Self::store(&ctx, anchor.id, st);
        ctx.accesskit_node_builder(anchor_id, |n| {
            n.set_has_popup(HasPopup::Menu);
            n.set_expanded(open);
            match active {
                Some(k) => n.set_active_descendant(item_id(anchor_id, k).accesskit_id()),
                None => n.clear_active_descendant(),
            }
        });
        chosen
    }

    /// The keys of an open menu whose anchor (or filter) has the focus. Returns the entry
    /// chosen with Enter or Space.
    fn keys(&self, ctx: &Context, anchor: &Response, st: &mut MenuState) -> Option<usize> {
        let filtered = self.filtered();
        if anchor.has_focus() {
            // Arrows and Esc stay with the anchor instead of moving the focus.
            ctx.memory_mut(|m| {
                m.set_focus_lock_filter(
                    anchor.id,
                    EventFilter {
                        vertical_arrows: true,
                        horizontal_arrows: true,
                        escape: true,
                        tab: false,
                    },
                )
            });
        }
        let shown = self.shown(&st.filter);
        let selectable = self.selectable(&shown);
        let (down, up, home, end, enter, space) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::Home),
                i.consume_key(Modifiers::NONE, Key::End),
                i.consume_key(Modifiers::NONE, Key::Enter),
                !filtered && i.consume_key(Modifiers::NONE, Key::Space),
            )
        });
        if down || up {
            ctx.memory_mut(|m| m.move_focus(FocusDirection::None));
        }
        let n = selectable.len();
        if n == 0 {
            st.highlight = None;
            return None;
        }
        let at = st
            .highlight
            .and_then(|h| selectable.iter().position(|&k| k == h));
        let pick = |i: usize| Some(selectable[i]);
        if down {
            st.highlight = pick(at.map_or(0, |a| (a + 1) % n));
        }
        if up {
            st.highlight = pick(at.map_or(n - 1, |a| (a + n - 1) % n));
        }
        if home {
            st.highlight = pick(0);
        }
        if end {
            st.highlight = pick(n - 1);
        }
        st.scroll |= down || up || home || end;
        if enter || space {
            let chosen = st.highlight.filter(|h| selectable.contains(h));
            if chosen.is_some() {
                st.open = false;
            }
            return chosen;
        }
        if !filtered {
            self.typeahead(ctx, st, &selectable);
        }
        None
    }

    /// Jump to the next item that starts with the letters typed in the last second.
    fn typeahead(&self, ctx: &Context, st: &mut MenuState, selectable: &[usize]) {
        let typed: String = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Text(t) => Some(t.as_str()),
                    _ => None,
                })
                .collect::<String>()
        });
        let typed: String = typed.chars().filter(|c| !c.is_whitespace()).collect();
        if typed.is_empty() || selectable.is_empty() {
            return;
        }
        let now = ctx.input(|i| i.time);
        if now - st.typed_at > TYPEAHEAD_S {
            st.typed.clear();
        }
        st.typed.push_str(&typed.to_lowercase());
        st.typed_at = now;
        let label = |k: usize| {
            self.entries[k]
                .as_item()
                .map(|i| i.label.to_lowercase())
                .unwrap_or_default()
        };
        let start = st
            .highlight
            .and_then(|h| selectable.iter().position(|&k| k == h))
            .unwrap_or(0);
        let n = selectable.len();
        // A run of one letter cycles through the items that start with it.
        let same = st.typed.chars().all(|c| st.typed.starts_with(c));
        let needle = if same && st.typed.chars().count() > 1 {
            st.typed.chars().take(1).collect::<String>()
        } else {
            st.typed.clone()
        };
        let from = if needle.chars().count() == 1 { 1 } else { 0 };
        for off in from..n + from {
            let k = selectable[(start + off) % n];
            if label(k).starts_with(&needle) {
                st.highlight = Some(k);
                st.scroll = true;
                return;
            }
        }
    }

    fn lead(&self) -> f32 {
        let any_icon = self
            .entries
            .iter()
            .any(|e| e.as_item().is_some_and(|i| i.icon.is_some()));
        if any_icon {
            look_icon()
        } else if self.current.is_some() || !self.checks.is_empty() {
            CHECK
        } else {
            0.0
        }
    }

    /// The room an item's label and description have in a menu `w` wide inside.
    fn text_room(&self, look: &Look, ui: &Ui, item: &MenuItem<'_>, w: f32) -> f32 {
        let pad = look.tokens().space.sp8;
        let lead = self.lead();
        let lead = if lead > 0.0 { lead + pad } else { 0.0 };
        let tw = self.trailing_width(look, ui, item);
        let trail = if tw > 0.0 { pad + tw } else { 0.0 };
        (w - 2.0 * pad - lead - trail).max(0.0)
    }

    /// How many lines an item's description takes in a menu `w` wide inside: two at most,
    /// then an ellipsis (ui-spec.md 5.5).
    fn description_lines(&self, look: &Look, ui: &Ui, item: &MenuItem<'_>, w: f32) -> usize {
        let Some(d) = &item.description else {
            return 0;
        };
        let room = self.text_room(look, ui, item, w);
        let g = look.layout(
            ui.ctx(),
            d.as_ref(),
            Type::Small,
            Color32::PLACEHOLDER,
            Fit::Lines(room, DESCRIPTION_LINES),
        );
        g.rows.len().clamp(1, DESCRIPTION_LINES)
    }

    fn entry_height(&self, look: &Look, ui: &Ui, entry: &MenuEntry<'_>, w: f32) -> f32 {
        let t = look.tokens();
        match entry {
            MenuEntry::Item(i) if i.description.is_some() => {
                let extra = self.description_lines(look, ui, i, w).saturating_sub(1);
                DESCRIBED_H + extra as f32 * look.line(Type::Small)
            }
            MenuEntry::Item(_) => look.size.row,
            MenuEntry::Head(_) | MenuEntry::Note(_) => HEAD_H,
            MenuEntry::Separator => 2.0 * t.space.sp4 + t.stroke.hairline,
        }
    }

    fn trailing_width(&self, look: &Look, ui: &Ui, item: &MenuItem<'_>) -> f32 {
        let t = &item.trailing;
        let reason = item.reason.as_deref().filter(|_| !item.enabled);
        if let Some(r) = reason {
            return look.text_width(ui.ctx(), r, Type::Small);
        }
        match t {
            Some(Trailing::Keys(k)) => keycaps_width(look, ui, k),
            Some(Trailing::Value(v)) => look.text_width(ui.ctx(), v, Type::Small),
            None => 0.0,
        }
    }

    /// The width of the menu's contents.
    fn content_width(&self, look: &Look, ui: &Ui) -> f32 {
        let t = look.tokens();
        let pad = t.space.sp8;
        let lead = self.lead();
        let lead = if lead > 0.0 { lead + pad } else { 0.0 };
        self.entries
            .iter()
            .map(|e| match e {
                MenuEntry::Item(i) => {
                    let mut text = look.text_width(ui.ctx(), &i.label, Type::Ui);
                    if let Some(d) = &i.description {
                        text = text.max(look.text_width(ui.ctx(), d, Type::Small));
                    }
                    let tw = self.trailing_width(look, ui, i);
                    let trail = if tw > 0.0 { pad + tw } else { 0.0 };
                    2.0 * pad + lead + text + trail
                }
                MenuEntry::Head(h) => 2.0 * pad + look.text_width(ui.ctx(), h, Type::Micro),
                MenuEntry::Note(n) => 2.0 * pad + look.text_width(ui.ctx(), n, Type::Small),
                MenuEntry::Separator => 0.0,
            })
            .fold(0.0, f32::max)
    }

    /// Draw the open menu. Returns the entry clicked.
    fn popup(
        &self,
        ui: &Ui,
        look: &Look,
        anchor: &Response,
        st: &mut MenuState,
        filter_id: Id,
    ) -> Option<usize> {
        let ctx = ui.ctx().clone();
        let t = look.tokens();
        let pad = t.space.sp4;
        let border = t.stroke.hairline;
        let chrome = 2.0 * (pad + border);
        let filtered = self.filtered();
        let shown = self.shown(&st.filter);
        let filter_h = if filtered {
            look.size.control + t.space.sp4
        } else {
            0.0
        };
        let max_w = t.layout.menu_max_w.max(anchor.rect.width());
        let w = match self.width {
            Some(w) => w.max(anchor.rect.width()),
            None => (self.content_width(look, ui) + chrome)
                .max(anchor.rect.width())
                .clamp(t.layout.menu_min_w, max_w),
        };
        let entries_h: f32 = shown
            .iter()
            .map(|&k| self.entry_height(look, ui, &self.entries[k], w - chrome))
            .sum();
        let screen = ctx.content_rect();
        let margin = t.space.sp8;
        let max_h = (screen.height() - 2.0 * margin).max(look.size.row);
        let body_h = (filter_h + entries_h).min(max_h - chrome);
        let h = body_h + chrome;
        let gap = t.space.sp4;
        let a = anchor.rect;
        let (mut pos, towards) = match self.placement {
            Placement::Pointer => {
                let at = st.at.unwrap_or(a.left_bottom());
                let y = if at.y + h > screen.bottom() - margin {
                    (at.y - h).max(screen.top())
                } else {
                    at.y
                };
                (pos2(at.x, y), -1.0)
            }
            Placement::Above => (pos2(a.left(), a.top() - gap - h), 1.0),
            Placement::Below => {
                let below = a.bottom() + gap;
                if below + h > screen.bottom() - margin && a.top() - gap - h >= screen.top() {
                    (pos2(a.left(), a.top() - gap - h), 1.0)
                } else {
                    (pos2(a.left(), below), -1.0)
                }
            }
        };
        pos.x = pos.x.min(screen.right() - margin - w).max(screen.left());
        // 4 pt of travel towards the anchor as it appears (ui-spec.md 3.8).
        let base = look.duration(t.motion.base_ms);
        let age = (ctx.input(|i| i.time) - st.opened_at) as f32;
        if base > 0.0 && age < base {
            let k = egui::emath::easing::cubic_out((age / base).clamp(0.0, 1.0));
            pos.y -= towards * t.space.sp4 * (1.0 - k);
            ctx.request_repaint();
        }
        let name = self
            .name
            .as_deref()
            .map(str::to_owned)
            .unwrap_or_else(|| "Menu".to_owned());
        let frame = look.floating_frame(Elevation::Overlay, t.radius.lg, Margin::same(pad as i8));
        let mut clicked = None;
        let area = Area::new(Self::state_id(anchor.id).with("area"))
            .kind(UiKind::Menu)
            .order(Order::Foreground)
            .fixed_pos(pos)
            .interactable(true)
            .accessibility_parent(anchor.id)
            .accessible_name(name);
        let inner_w = w - chrome;
        let shown_area = area.show(&ctx, |ui| {
            frame.show(ui, |ui| {
                ui.set_width(inner_w);
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                if filtered {
                    if st.focus_filter && !ui.is_sizing_pass() {
                        ui.memory_mut(|m| m.request_focus(filter_id));
                        st.focus_filter = false;
                    }
                    let before = st.filter.clone();
                    ui.add(
                        TextField::new(&mut st.filter, "Filter")
                            .search()
                            .placeholder("Filter")
                            .small()
                            .id(filter_id)
                            .full_width(),
                    );
                    if st.filter != before {
                        let sel = self.selectable(&self.shown(&st.filter));
                        st.highlight = sel.first().copied();
                    }
                    ui.add_space(t.space.sp4);
                }
                let mut list = |ui: &mut Ui| {
                    for &k in &shown {
                        if let Some(k) = self.entry(ui, look, anchor.id, k, inner_w, st) {
                            clicked = Some(k);
                        }
                    }
                };
                if filter_h + entries_h > body_h {
                    let area = egui::ScrollArea::vertical()
                        .max_height(body_h - filter_h)
                        .auto_shrink([false, true]);
                    super::scroll::show(ui, area, list);
                } else {
                    list(ui);
                }
            });
        });
        // A press outside the menu and its anchor closes it; one inside keeps the focus
        // where the menu's keys are read.
        let rect = shown_area.response.rect;
        let (press, release) = ctx.input(|i| {
            let at = i.pointer.interact_pos();
            (
                i.pointer.any_pressed().then_some(at).flatten(),
                i.pointer.any_released().then_some(at).flatten(),
            )
        });
        match press.or(release) {
            Some(p) if press.is_some() && !rect.contains(p) && !a.contains(p) => st.open = false,
            Some(p) if rect.contains(p) && clicked.is_none() => {
                let keep = if filtered { filter_id } else { anchor.id };
                ctx.memory_mut(|m| m.request_focus(keep));
            }
            _ => {}
        }
        clicked
    }

    /// Draw one entry. Returns its index when it was clicked.
    fn entry(
        &self,
        ui: &mut Ui,
        look: &Look,
        anchor: Id,
        k: usize,
        w: f32,
        st: &mut MenuState,
    ) -> Option<usize> {
        let t = look.tokens();
        let c = look.colors();
        let pad = t.space.sp8;
        let h = self.entry_height(look, ui, &self.entries[k], w);
        match &self.entries[k] {
            MenuEntry::Separator => {
                let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                ui.painter().hline(
                    rect.x_range(),
                    rect.center().y,
                    Stroke::new(t.stroke.hairline, c.border_subtle),
                );
                None
            }
            MenuEntry::Head(text) | MenuEntry::Note(text) => {
                let ty = if matches!(self.entries[k], MenuEntry::Head(_)) {
                    Type::Micro
                } else {
                    Type::Small
                };
                let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                let g = look.layout(
                    ui.ctx(),
                    text.as_ref(),
                    ty,
                    c.text_muted,
                    Fit::Truncate(w - 2.0 * pad),
                );
                ui.painter().galley(
                    text_pos(rect.left() + pad, rect.center().y, g.size().y),
                    g,
                    c.text_muted,
                );
                let text = text.to_string();
                resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
                None
            }
            MenuEntry::Item(item) => {
                let id = item_id(anchor, k);
                let (_, rect) = ui.allocate_space(vec2(w, h));
                let rect = Rect::from_min_size(rect.min, vec2(w, h));
                let sense = if item.enabled {
                    Sense::CLICK
                } else {
                    Sense::hover()
                };
                let resp = ui.interact(rect, id, sense);
                let moved =
                    ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO || i.pointer.is_moving());
                if resp.hovered() && item.enabled && moved {
                    st.highlight = Some(k);
                }
                let highlighted = st.highlight == Some(k) && item.enabled;
                if highlighted && st.scroll {
                    ui.scroll_to_rect(rect, None);
                }
                let p = ui.painter();
                if highlighted {
                    p.rect_filled(rect, theme::corner(t.radius.sm), c.hover);
                }
                let ink = if !item.enabled {
                    c.text_disabled
                } else if item.destructive {
                    c.error
                } else {
                    c.text
                };
                let mut x = rect.left() + pad;
                let lead = self.lead();
                // A described item: label and description centred together in its 44 (or
                // more, for a description on two lines).
                let line = look.line(Type::Ui);
                let small = look.line(Type::Small);
                let lines = self.description_lines(look, ui, item, w).max(1) as f32;
                let top = rect.top() + (h - line - small * lines) / 2.0;
                let label_y = if item.description.is_some() {
                    top + line / 2.0
                } else {
                    rect.center().y
                };
                let icon_size = t.size.fixed.icon;
                if let Some(icon) = item.icon {
                    icons::paint(p, icon, pos2(x + icon_size / 2.0, label_y), icon_size, ink);
                } else if self.current == Some(k) || self.checks.contains(&(k, true)) {
                    let check = if item.enabled {
                        c.accent
                    } else {
                        c.text_disabled
                    };
                    icons::paint(
                        p,
                        Glyph::Check,
                        pos2(x + CHECK / 2.0, label_y),
                        CHECK,
                        check,
                    );
                }
                if lead > 0.0 {
                    x += lead + pad;
                }
                let tw = self.trailing_width(look, ui, item);
                let room =
                    (rect.right() - pad - x - if tw > 0.0 { pad + tw } else { 0.0 }).max(0.0);
                let g = look.layout(
                    ui.ctx(),
                    item.label.as_ref(),
                    Type::Ui,
                    ink,
                    Fit::Truncate(room),
                );
                p.galley(text_pos(x, label_y, g.size().y), g, ink);
                if let Some(d) = &item.description {
                    let g = look.layout(
                        ui.ctx(),
                        d.as_ref(),
                        Type::Small,
                        c.text_muted,
                        Fit::Lines(room, DESCRIPTION_LINES),
                    );
                    p.galley(
                        pos2(x, top + line + (small * lines - g.size().y) / 2.0),
                        g,
                        c.text_muted,
                    );
                }
                let right = rect.right() - pad;
                if let Some(reason) = item.reason.as_deref().filter(|_| !item.enabled) {
                    let g = look.layout(ui.ctx(), reason, Type::Small, c.text_muted, Fit::Extend);
                    p.galley(
                        text_pos(right - g.size().x, label_y, g.size().y),
                        g,
                        c.text_muted,
                    );
                } else {
                    match &item.trailing {
                        Some(Trailing::Keys(keys)) => {
                            let kw = keycaps_width(look, ui, keys);
                            paint_keycaps(
                                ui,
                                p,
                                look,
                                keys,
                                right - kw,
                                label_y,
                                KeycapOn::Surface,
                            );
                        }
                        Some(Trailing::Value(v)) => {
                            let g = look.layout(
                                ui.ctx(),
                                v.as_ref(),
                                Type::Small,
                                c.text_muted,
                                Fit::Extend,
                            );
                            p.galley(
                                text_pos(right - g.size().x, label_y, g.size().y),
                                g,
                                c.text_muted,
                            );
                        }
                        None => {}
                    }
                }
                let label = item.label.to_string();
                let enabled = item.enabled;
                let choice = self.current.map(|c| c == k);
                let check = self.checks.iter().find(|(i, _)| *i == k).map(|c| c.1);
                resp.widget_info(|| match (check, choice) {
                    (Some(on), _) => {
                        WidgetInfo::selected(Role::MenuItemCheckBox, enabled, on, &label)
                    }
                    (None, Some(on)) => {
                        WidgetInfo::selected(Role::MenuItemRadio, enabled, on, &label)
                    }
                    (None, None) => WidgetInfo::labeled(Role::MenuItem, enabled, &label),
                });
                if let Some(d) = &item.description {
                    let d = d.to_string();
                    ui.ctx()
                        .accesskit_node_builder(id, |n| n.set_description(d));
                }
                (resp.clicked() && item.enabled).then_some(k)
            }
        }
    }
}

fn item_id(anchor: Id, k: usize) -> Id {
    Menu::state_id(anchor).with(("item", k))
}

fn open_menu_id() -> Id {
    Id::unique("low-open-menu")
}

/// The variants of a picker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PickerKind {
    /// In the composer: no outline, `small` label.
    #[default]
    Inline,
    /// In forms: `surface`, a `border` outline, `ui` label, `control` high.
    Outlined,
    /// Outlined, `input` high, beside text fields.
    OutlinedInput,
}

/// The colour of an inline picker's label: the mode picker tells by colour how much LOW
/// may do unasked (ui-spec.md 5.17).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Text,
    Accent,
    Warning,
    Error,
}

/// An outlined picker's left padding (ui-spec.md 5.5 gives 10, off the spacing grid).
const OUTLINED_PAD_LEFT: f32 = 10.0;
/// The chevron after a picker's label.
const CHEVRON: f32 = 12.0;

fn look_icon() -> f32 {
    low_view::tokens::Tokens::get().size.fixed.icon
}

/// A picker: the current choice of a menu, which opens below it (or above).
pub struct Picker<'a> {
    name: Cow<'a, str>,
    label: Cow<'a, str>,
    placeholder: Option<Cow<'a, str>>,
    icon: Option<Icon>,
    kind: PickerKind,
    tone: Tone,
    entries: &'a [MenuEntry<'a>],
    value: &'a mut usize,
    placement: Placement,
    enabled: bool,
    reason: Option<Cow<'a, str>>,
    full_width: bool,
    preview: Option<Preview>,
    menu_width: Option<f32>,
}

impl<'a> Picker<'a> {
    /// A picker named `name` showing `label`, over `value`: the index of the current entry.
    pub fn new(
        name: impl Into<Cow<'a, str>>,
        label: impl Into<Cow<'a, str>>,
        entries: &'a [MenuEntry<'a>],
        value: &'a mut usize,
    ) -> Self {
        Self {
            name: name.into(),
            label: label.into(),
            placeholder: None,
            icon: None,
            kind: PickerKind::Inline,
            tone: Tone::Text,
            entries,
            value,
            placement: Placement::Below,
            enabled: true,
            reason: None,
            full_width: false,
            preview: None,
            menu_width: None,
        }
    }

    /// Its menu is this wide ([`Menu::width`]).
    pub fn menu_width(mut self, w: f32) -> Self {
        self.menu_width = Some(w);
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Shown in `text_muted` while the label is empty ("Choose a model"), and the
    /// accessible value then: a picker never shows an empty label (ui-spec.md 5.5).
    pub fn placeholder(mut self, text: impl Into<Cow<'a, str>>) -> Self {
        self.placeholder = Some(text.into());
        self
    }

    /// What the picker shows: its label, or its placeholder while the label is empty.
    pub fn shown(&self) -> (&str, bool) {
        match &self.placeholder {
            Some(p) if self.label.is_empty() => (p.as_ref(), true),
            _ => (self.label.as_ref(), false),
        }
    }

    pub fn outlined(mut self) -> Self {
        self.kind = PickerKind::Outlined;
        self
    }

    /// Outlined and `input` high.
    pub fn outlined_input(mut self) -> Self {
        self.kind = PickerKind::OutlinedInput;
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    /// The menu always opens above (the composer).
    pub fn above(mut self) -> Self {
        self.placement = Placement::Above;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn disabled(mut self, reason: impl Into<Cow<'a, str>>) -> Self {
        self.enabled = false;
        self.reason = Some(reason.into());
        self
    }

    /// An outlined picker as wide as the form gives it.
    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }
}

impl Widget for Picker<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let enabled = self.enabled && ui.is_enabled();
        let inline = self.kind == PickerKind::Inline;
        let h = match self.kind {
            PickerKind::OutlinedInput => look.size.input,
            _ => look.size.control,
        };
        let (pad_l, pad_r, ty) = if inline {
            (t.space.sp8, t.space.sp6, Type::Small)
        } else {
            (OUTLINED_PAD_LEFT, t.space.sp8, Type::Ui)
        };
        let gap = t.space.sp4;
        let icon = t.size.fixed.icon_sm;
        let chevron = CHEVRON;
        let lead = if self.icon.is_some() { icon + gap } else { 0.0 };
        let (shown, is_placeholder) = self.shown();
        let (shown, is_placeholder) = (shown.to_owned(), is_placeholder);
        let label_w = look.text_width(ui.ctx(), &shown, ty);
        let w = if inline {
            (pad_l + lead + label_w + gap + chevron + pad_r).min(FORM_CONTROL_W)
        } else if self.full_width {
            ui.available_width()
        } else {
            FORM_CONTROL_W
        };
        let (rect, mut resp) = allocate(ui, vec2(w, h), sense(enabled), None);
        let open = Menu::is_open(ui.ctx(), resp.id);
        let st = state(ui, &resp, enabled, self.preview);
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let r = theme::corner(t.radius.sm);
            if !inline {
                let fill = if enabled {
                    c.surface
                } else {
                    Color32::TRANSPARENT
                };
                let outline = if !enabled {
                    c.border_subtle
                } else if st.hovered || open {
                    c.border_strong
                } else {
                    c.border
                };
                p.rect(
                    rect,
                    r,
                    fill,
                    Stroke::new(t.stroke.hairline, outline),
                    egui::StrokeKind::Inside,
                );
            } else if enabled && (st.hovered || open) {
                p.rect_filled(rect, r, c.hover);
            }
            if st.pressed {
                p.rect_filled(rect, r, c.pressed);
            }
            let y = rect.center().y;
            let mut x = rect.left() + pad_l;
            let muted = if enabled {
                c.text_muted
            } else {
                c.text_disabled
            };
            if let Some(i) = self.icon {
                icons::paint(&p, i, pos2(x + icon / 2.0, y), icon, muted);
                x += lead;
            }
            let ink = if !enabled {
                c.text_disabled
            } else if is_placeholder {
                c.text_muted
            } else {
                match self.tone {
                    Tone::Text => c.text,
                    Tone::Accent => c.accent,
                    Tone::Warning => c.warning,
                    Tone::Error => c.error,
                }
            };
            let room = (rect.right() - pad_r - chevron - gap - x).max(0.0);
            let g = look.layout(
                ui.ctx(),
                shown.as_str(),
                ty,
                Color32::PLACEHOLDER,
                Fit::Truncate(room),
            );
            p.galley(text_pos(x, y, g.size().y), g, ink);
            let cx = rect.right() - pad_r - chevron / 2.0;
            icons::paint(&p, Icon::ChevronDown, pos2(cx, y), chevron, muted);
            if st.ring {
                focus_ring(&p, rect, t.radius.sm, &look);
            }
        }
        let name = self.name.to_string();
        let label = shown;
        resp.widget_info(|| WidgetInfo {
            label: Some(name.clone()),
            current_text_value: Some(label.clone()),
            enabled,
            ..WidgetInfo::new(Role::Button)
        });
        if enabled {
            let mut menu = Menu::new(self.entries)
                .current(Some(*self.value))
                .placement(self.placement)
                .name(self.name.clone());
            if let Some(w) = self.menu_width {
                menu = menu.width(w);
            }
            let chosen = menu.show(ui, &resp);
            if let Some(k) = chosen
                && k != *self.value
            {
                *self.value = k;
                resp.mark_changed();
            }
        } else if let Some(reason) = &self.reason {
            tooltip::show(&resp, reason, None);
        }
        resp
    }
}
