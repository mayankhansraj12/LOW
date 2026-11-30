//! Chips, badges and keycaps (ui-spec.md 5.8).

use super::{Preview, allocate, painter, sense, state};
use crate::ui::icons::{self, Icon, Mark};
use crate::ui::motion::{self, Motion};
use crate::ui::theme::{self, Colors32, Fit, Look, Type, look};
use egui::os::OperatingSystem;
use egui::{
    Color32, Key, KeyboardShortcut, Painter, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui,
    Vec2, Widget, WidgetInfo, pos2, vec2,
};
use std::borrow::Cow;

/// One key of a shortcut as a keycap shows it: a word, or the up or down arrow, which are
/// icons because egui's fonts lack the symbols (ui-spec.md 3.9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyCap {
    Word(Cow<'static, str>),
    Up,
    Down,
}

impl KeyCap {
    fn text(&self) -> &str {
        match self {
            KeyCap::Word(w) => w,
            KeyCap::Up => "Up",
            KeyCap::Down => "Down",
        }
    }
}

/// A shortcut, one keycap per key ("Ctrl" "K"): in the egui app keys are words on every
/// platform (ui-spec.md 5.8, 9.2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keys(pub Vec<KeyCap>);

impl Keys {
    /// Keys from their words, e.g. `Keys::words(&["Ctrl", "Enter"])`.
    pub fn words(words: &[&str]) -> Keys {
        Keys(
            words
                .iter()
                .map(|w| KeyCap::Word(Cow::Owned((*w).to_string())))
                .collect(),
        )
    }

    /// A shortcut's keys on this platform: Mod is Cmd on macOS and Ctrl elsewhere.
    pub fn of(shortcut: KeyboardShortcut) -> Keys {
        Keys::of_os(shortcut, OperatingSystem::from_target_os())
    }

    /// A shortcut's keys on a given platform.
    pub fn of_os(shortcut: KeyboardShortcut, os: OperatingSystem) -> Keys {
        let mac = os == OperatingSystem::Mac;
        let m = shortcut.modifiers;
        let mut keys = Vec::new();
        let word = |w: &'static str| KeyCap::Word(Cow::Borrowed(w));
        if mac {
            if m.ctrl {
                keys.push(word("Ctrl"));
            }
            if m.alt {
                keys.push(word("Option"));
            }
            if m.shift {
                keys.push(word("Shift"));
            }
            if m.mac_cmd || m.command {
                keys.push(word("Cmd"));
            }
        } else {
            if m.ctrl || m.command {
                keys.push(word("Ctrl"));
            }
            if m.alt {
                keys.push(word("Alt"));
            }
            if m.shift {
                keys.push(word("Shift"));
            }
        }
        keys.push(Keys::key(shortcut.logical_key));
        Keys(keys)
    }

    /// One key as a keycap shows it.
    pub fn key(key: Key) -> KeyCap {
        let word = |w: &'static str| KeyCap::Word(Cow::Borrowed(w));
        match key {
            Key::ArrowUp => KeyCap::Up,
            Key::ArrowDown => KeyCap::Down,
            Key::ArrowLeft => word("Left"),
            Key::ArrowRight => word("Right"),
            Key::Escape => word("Esc"),
            Key::Enter => word("Enter"),
            Key::Tab => word("Tab"),
            Key::Backspace => word("Backspace"),
            Key::Delete => word("Delete"),
            Key::Space => word("Space"),
            Key::PageUp => word("Page Up"),
            Key::PageDown => word("Page Down"),
            Key::Equals => word("="),
            Key::Plus => word("+"),
            Key::Minus => word("-"),
            Key::Comma => word(","),
            Key::Period => word("."),
            Key::Slash => word("/"),
            Key::OpenBracket => word("["),
            Key::CloseBracket => word("]"),
            other => KeyCap::Word(Cow::Owned(other.name().to_string())),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The keys as one string, "Ctrl+Enter": for tooltips read aloud and for the
    /// accessibility tree's keyboard shortcut.
    pub fn text(&self) -> String {
        self.0
            .iter()
            .map(KeyCap::text)
            .collect::<Vec<_>>()
            .join("+")
    }
}

impl From<KeyboardShortcut> for Keys {
    fn from(s: KeyboardShortcut) -> Self {
        Keys::of(s)
    }
}

impl From<Key> for Keys {
    fn from(k: Key) -> Self {
        Keys(vec![Keys::key(k)])
    }
}

/// How keycaps are drawn: on a surface, or inside a primary button.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum KeycapOn {
    Surface,
    /// On a filled button (ui-spec.md 5.8): no fill, the text in the button's text colour
    /// at 0.7 on a 1 pt outline of it at 0.25 (the Mac's `Keycap.onFill*`).
    Fill(Color32),
}

/// A keycap's text and outline on a filled button, as opacities of the button's text.
const ON_FILL_TEXT: f32 = 0.7;
const ON_FILL_OUTLINE: f32 = 0.25;

const ARROW: f32 = 12.0;

fn keycap_width(look: &Look, ui: &Ui, key: &KeyCap) -> f32 {
    let t = look.tokens();
    let inner = match key {
        KeyCap::Word(w) => look.text_width(ui.ctx(), w, Type::Micro),
        KeyCap::Up | KeyCap::Down => ARROW,
    };
    let h = keycap_height(look);
    (inner + 2.0 * t.space.sp4).max(h)
}

/// A keycap is 18 high and at least 18 wide (ui-spec.md 5.8; not a token).
pub(crate) const KEYCAP: f32 = 18.0;

fn keycap_height(_look: &Look) -> f32 {
    KEYCAP
}

/// The width of a run of keycaps, 2 apart.
pub(crate) fn keycaps_width(look: &Look, ui: &Ui, keys: &Keys) -> f32 {
    let gap = look.tokens().space.sp2;
    let n = keys.0.len() as f32;
    keys.0
        .iter()
        .map(|k| keycap_width(look, ui, k))
        .sum::<f32>()
        + gap * (n - 1.0).max(0.0)
}

/// Draw keycaps starting at `left`, centred on `y`. Returns their width.
pub(crate) fn paint_keycaps(
    ui: &Ui,
    painter: &Painter,
    look: &Look,
    keys: &Keys,
    left: f32,
    y: f32,
    on: KeycapOn,
) -> f32 {
    let t = look.tokens();
    let c = look.colors();
    let h = keycap_height(look);
    let (fill, outline, text) = match on {
        KeycapOn::Surface => (c.background, c.border, c.text_muted),
        KeycapOn::Fill(color) => (
            Color32::TRANSPARENT,
            color.gamma_multiply(ON_FILL_OUTLINE),
            color.gamma_multiply(ON_FILL_TEXT),
        ),
    };
    let mut x = left;
    for key in &keys.0 {
        let w = keycap_width(look, ui, key);
        let rect = Rect::from_min_size(pos2(x, y - h / 2.0), vec2(w, h));
        painter.rect(
            rect,
            theme::corner(t.radius.xs),
            fill,
            Stroke::new(t.stroke.hairline, outline),
            StrokeKind::Inside,
        );
        match key {
            KeyCap::Word(word) => {
                let g = look.layout(ui.ctx(), word.as_ref(), Type::Micro, text, Fit::Extend);
                let pos = rect.center() - g.size() / 2.0;
                painter.galley(pos, g, text);
            }
            KeyCap::Up => icons::paint(painter, Icon::ArrowUp, rect.center(), ARROW, text),
            KeyCap::Down => icons::paint(painter, Icon::ArrowDown, rect.center(), ARROW, text),
        }
        x += w + t.space.sp2;
    }
    (x - t.space.sp2 - left).max(0.0)
}

/// Keycaps on their own, e.g. "Esc" in the status line. Decorative: a shortcut is exposed on
/// the element it triggers, so keycaps have no node in the accessibility tree.
pub struct Keycap {
    keys: Keys,
}

impl Keycap {
    pub fn new(keys: impl Into<Keys>) -> Self {
        Self { keys: keys.into() }
    }
}

impl Widget for Keycap {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let w = keycaps_width(&look, ui, &self.keys);
        let h = keycap_height(&look);
        let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            paint_keycaps(
                ui,
                &p,
                &look,
                &self.keys,
                rect.left(),
                rect.center().y,
                KeycapOn::Surface,
            );
        }
        resp
    }
}

/// The kinds of chip (ui-spec.md 5.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipKind {
    /// Files and plain facts: `surface`, a `border_subtle` outline.
    Neutral,
    /// Licences, "Environment", "Default": no fill, a `border` outline, muted text.
    Quiet,
    Ok,
    Warn,
    Err,
    Accent,
}

impl ChipKind {
    /// The colour of the glyph of a status chip.
    fn glyph(self, c: &Colors32) -> Option<Color32> {
        match self {
            ChipKind::Ok => Some(c.success),
            ChipKind::Warn => Some(c.warning),
            ChipKind::Err => Some(c.error),
            ChipKind::Accent => Some(c.accent),
            ChipKind::Neutral | ChipKind::Quiet => None,
        }
    }
}

/// Preset chips in forms are 28 high in both densities (ui-spec.md 5.8).
const PRESET_H: f32 = 28.0;

/// A chip: height 20, a 12 glyph or icon, a label in `small` (file chips in `code_small`).
pub struct Chip<'a> {
    label: Cow<'a, str>,
    kind: ChipKind,
    mark: Option<Mark>,
    mono: bool,
    clickable: bool,
    selected: bool,
    preset: bool,
    enabled: bool,
    spinner: bool,
    preview: Option<Preview>,
    /// Its accessible name, when it is not the label (a chip that acts: "Stop allowing
    /// everything" on the "Allow everything" chip).
    name: Option<Cow<'a, str>>,
}

impl<'a> Chip<'a> {
    /// A neutral chip.
    pub fn new(label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            label: label.into(),
            kind: ChipKind::Neutral,
            mark: None,
            mono: false,
            clickable: false,
            selected: false,
            preset: false,
            enabled: true,
            spinner: false,
            preview: None,
            name: None,
        }
    }

    /// Its accessible name, read in place of the label.
    pub fn name(mut self, name: impl Into<Cow<'a, str>>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Its width as drawn (height 20 aside): padding 6, the 12 mark and 4 when it has one,
    /// the label.
    pub fn width(&self, ui: &Ui) -> f32 {
        let look = look(ui);
        let t = look.tokens();
        let ty = if self.mono {
            Type::CodeSmall
        } else {
            Type::Small
        };
        let lead = if self.mark.is_some() || self.spinner {
            t.size.fixed.status_glyph + t.space.sp4
        } else {
            0.0
        };
        2.0 * t.space.sp6 + lead + look.text_width(ui.ctx(), self.label.as_ref(), ty)
    }

    /// A file chip: neutral, the `file` icon and the path in the monospace face.
    pub fn file(path: impl Into<Cow<'a, str>>) -> Self {
        Self::new(path).icon(Icon::File).mono().clickable()
    }

    pub fn kind(mut self, kind: ChipKind) -> Self {
        self.kind = kind;
        self
    }

    pub fn quiet(self) -> Self {
        self.kind(ChipKind::Quiet)
    }

    pub fn ok(self) -> Self {
        self.kind(ChipKind::Ok)
    }

    pub fn warn(self) -> Self {
        self.kind(ChipKind::Warn)
    }

    pub fn err(self) -> Self {
        self.kind(ChipKind::Err)
    }

    pub fn accent(self) -> Self {
        self.kind(ChipKind::Accent)
    }

    /// A 12 glyph before the label, in the role colour of a status chip.
    pub fn glyph(mut self, glyph: icons::Glyph) -> Self {
        self.mark = Some(glyph.into());
        self
    }

    /// An icon at 12 before the label.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.mark = Some(icon.into());
        self
    }

    /// The still spinner glyph before the label ("Checking").
    pub fn spinner(mut self) -> Self {
        self.spinner = true;
        self
    }

    /// The label in `code_small`.
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    /// A chip that does something when clicked (a file chip, a preset): hover, selected and
    /// the focus ring.
    pub fn clickable(mut self) -> Self {
        self.clickable = true;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// A preset chip in a form: 28 high.
    pub fn preset(mut self) -> Self {
        self.preset = true;
        self.clickable = true;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }
}

impl Widget for Chip<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let ty = if self.mono {
            Type::CodeSmall
        } else {
            Type::Small
        };
        let enabled = self.enabled && ui.is_enabled();
        let galley = look.layout(
            ui.ctx(),
            self.label.as_ref(),
            ty,
            Color32::PLACEHOLDER,
            Fit::Extend,
        );
        let glyph = t.size.fixed.status_glyph;
        let lead = if self.mark.is_some() || self.spinner {
            glyph + t.space.sp4
        } else {
            0.0
        };
        let h = if self.preset {
            PRESET_H
        } else {
            t.size.fixed.chip
        };
        let w = 2.0 * t.space.sp6 + lead + galley.size().x;
        let sense = if self.clickable {
            sense(enabled)
        } else {
            Sense::hover()
        };
        let (rect, resp) = allocate(ui, vec2(w, h), sense, None);
        let st = state(ui, &resp, enabled && self.clickable, self.preview);
        // The hover layer in `micro_ms`, a press to 0.97 (1.7 #1).
        let press = Motion::press(ui.ctx(), resp.id, st.hovered, st.pressed);
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let r = theme::corner(t.radius.xs);
            let surface = press.rect(rect);
            let (fill, mut outline, text) = match self.kind {
                ChipKind::Neutral => (c.surface, Some(c.border_subtle), c.text),
                ChipKind::Quiet => (Color32::TRANSPARENT, Some(c.border), c.text_muted),
                ChipKind::Ok => (c.success_soft, None, c.text),
                ChipKind::Warn => (c.warning_soft, None, c.text),
                ChipKind::Err => (c.error_soft, None, c.text),
                ChipKind::Accent => (c.accent_soft, None, c.text),
            };
            let text = if enabled { text } else { c.text_disabled };
            p.rect_filled(surface, r, fill);
            if self.selected {
                p.rect_filled(surface, r, c.accent_soft);
                outline = Some(c.accent);
            } else if press.hover > 0.0 {
                p.rect_filled(surface, r, c.hover.gamma_multiply(press.hover));
                let rest = outline.unwrap_or(Color32::TRANSPARENT);
                outline = Some(motion::mix(rest, c.border_strong, press.hover));
            }
            if press.press > 0.0 {
                p.rect_filled(surface, r, c.pressed.gamma_multiply(press.press));
            }
            if let Some(o) = outline {
                p.rect_stroke(
                    surface,
                    r,
                    Stroke::new(t.stroke.hairline, o),
                    StrokeKind::Inside,
                );
            }
            let mut x = rect.left() + t.space.sp6;
            let y = rect.center().y;
            let mark_color = if enabled {
                self.kind.glyph(&c).unwrap_or(text)
            } else {
                c.text_disabled
            };
            if self.spinner {
                icons::paint(
                    &p,
                    icons::Glyph::Spinner,
                    pos2(x + glyph / 2.0, y),
                    glyph,
                    mark_color,
                );
                x += lead;
            } else if let Some(mark) = self.mark {
                icons::paint(&p, mark, pos2(x + glyph / 2.0, y), glyph, mark_color);
                x += lead;
            }
            p.galley(super::text_pos(x, y, galley.size().y), galley.clone(), text);
            motion::focus_ring(&p, resp.id, rect, t.radius.xs, &look, st.ring);
        }
        let label = self.name.unwrap_or(self.label).to_string();
        if self.clickable {
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &label));
            if self.selected {
                ui.ctx()
                    .accesskit_node_builder(resp.id, |n| n.set_selected(true));
            }
        } else {
            resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &label));
        }
        resp
    }
}

/// The kinds of badge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeKind {
    /// A count: the `selected` layer, `text_muted`.
    Neutral,
    Accent,
    Warning,
}

/// A count or a short state beside a label: 16 high, at least 16 wide, `micro`. Counts
/// above 99 read "99+" (ui-spec.md 5.8).
pub struct Badge {
    text: String,
    kind: BadgeKind,
}

impl Badge {
    pub fn count(n: usize) -> Self {
        Self::text(if n > 99 {
            "99+".to_string()
        } else {
            n.to_string()
        })
    }

    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            kind: BadgeKind::Neutral,
        }
    }

    pub fn accent(mut self) -> Self {
        self.kind = BadgeKind::Accent;
        self
    }

    pub fn warning(mut self) -> Self {
        self.kind = BadgeKind::Warning;
        self
    }

    pub(crate) fn size(&self, look: &Look, ui: &Ui) -> Vec2 {
        let t = look.tokens();
        let h = t.size.fixed.badge;
        let w = look.numbers_width(ui.ctx(), &self.text, Type::Micro) + 2.0 * BADGE_PAD;
        vec2(w.max(h), h)
    }

    /// Draw the badge in `rect` (of [`Badge::size`]).
    pub(crate) fn paint(&self, look: &Look, ui: &Ui, painter: &Painter, rect: Rect) {
        let c = look.colors();
        let (fill, text) = match self.kind {
            BadgeKind::Neutral => (c.selected, c.text_muted),
            BadgeKind::Accent => (c.accent_soft, c.text),
            BadgeKind::Warning => (c.warning_soft, c.text),
        };
        painter.rect_filled(rect, theme::corner(look.tokens().radius.pill), fill);
        let g = look.layout_numbers(ui.ctx(), &self.text, Type::Micro, text, Fit::Extend);
        painter.galley(rect.center() - g.size() / 2.0, g, text);
    }
}

/// The side padding of a badge (ui-spec.md 5.8 gives 5, off the spacing grid).
const BADGE_PAD: f32 = 5.0;

impl Widget for Badge {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let size = self.size(&look, ui);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
        if ui.is_rect_visible(rect) {
            self.paint(&look, ui, &painter(ui), rect);
        }
        let text = self.text.clone();
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
        resp
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Modifiers;

    #[test]
    fn shortcuts_are_words_one_keycap_per_key() {
        let send = KeyboardShortcut::new(Modifiers::COMMAND, Key::Enter);
        let win = Keys::of_os(send, OperatingSystem::Windows);
        assert_eq!(win.text(), "Ctrl+Enter");
        let mac = Keys::of_os(send, OperatingSystem::Mac);
        assert_eq!(mac.text(), "Cmd+Enter");
        let deny = KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::Backspace);
        assert_eq!(
            Keys::of_os(deny, OperatingSystem::Nix).text(),
            "Ctrl+Shift+Backspace"
        );
        assert_eq!(Keys::from(Key::ArrowUp).0, vec![KeyCap::Up]);
        assert_eq!(Keys::from(Key::Escape).text(), "Esc");
        assert_eq!(Keys::words(&["Ctrl", "K"]).0.len(), 2);
    }

    #[test]
    fn badges_cap_at_99() {
        assert_eq!(Badge::count(7).text, "7");
        assert_eq!(Badge::count(99).text, "99");
        assert_eq!(Badge::count(100).text, "99+");
    }
}
