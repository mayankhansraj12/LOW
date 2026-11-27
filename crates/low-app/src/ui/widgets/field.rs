//! Text fields (ui-spec.md 5.6): `input` high (small: `control`), side padding 10, radius
//! `r.sm`, `surface` with a 1 pt `border`; `ui` text. A label may sit above and help text
//! below, 6 away. Kinds: search, secret, number and shortcut capture.
//!
//! Keys are the platform's editing keys. In a one-line field Enter ends editing (the form
//! runs its default action when the field loses focus on Enter) and Esc restores the value
//! it had when focus arrived; Esc again leaves the field. A search field's Esc clears it.

use super::chip::{KeycapOn, Keys, paint_keycaps};
use super::icon_button::IconButton;
use super::{Preview, focus_ring, painter, state, text_pos};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, Fit, Look, Type, look};
use egui::{
    Align2, Color32, EventFilter, Frame, Id, Key, KeyboardShortcut, Margin, Modifiers, Rect,
    Response, RichText, Role, Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2, Widget,
    WidgetInfo, pos2, vec2,
};
use std::borrow::Cow;
use std::ops::RangeInclusive;

/// A field's side padding (ui-spec.md 5.6 gives 10, off the spacing grid).
const PAD: f32 = 10.0;
/// The trailing icon button of a field (clear, show).
const TRAILING: f32 = 24.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    Plain,
    Search,
    Secret,
}

/// A field's fill and outline in a state (ui-spec.md 5.6).
#[derive(Clone, Copy, Debug)]
struct FieldPaint {
    fill: Color32,
    outline: Color32,
}

fn field_paint(
    look: &Look,
    enabled: bool,
    read_only: bool,
    error: bool,
    hovered: bool,
    focused: bool,
) -> FieldPaint {
    let c = look.colors();
    if !enabled {
        return FieldPaint {
            fill: Color32::TRANSPARENT,
            outline: c.border_subtle,
        };
    }
    if read_only {
        return FieldPaint {
            fill: Color32::TRANSPARENT,
            outline: c.border_subtle,
        };
    }
    let outline = if error {
        c.error
    } else if focused {
        c.accent
    } else if hovered {
        c.border_strong
    } else {
        c.border
    };
    FieldPaint {
        fill: c.surface,
        outline,
    }
}

/// The label above a field and the help or error line below it.
fn label_above(ui: &mut Ui, look: &Look, text: &str) {
    let t = look.tokens();
    let c = look.colors();
    let g = look.layout(
        ui.ctx(),
        text,
        Type::Small,
        c.text,
        Fit::Truncate(ui.available_width()),
    );
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
    ui.painter().galley(rect.left_top(), g, c.text);
    ui.add_space(t.space.sp6 - ui.spacing().item_spacing.y);
}

fn help_below(ui: &mut Ui, look: &Look, help: Option<&str>, error: Option<&str>) {
    let t = look.tokens();
    let c = look.colors();
    let (text, color, icon) = match (error, help) {
        (Some(e), _) => (e, c.error, true),
        (None, Some(h)) => (h, c.text_muted, false),
        (None, None) => return,
    };
    ui.add_space(t.space.sp6 - ui.spacing().item_spacing.y);
    let icon_w = if icon {
        t.size.fixed.icon_sm + t.space.sp6
    } else {
        0.0
    };
    let w = ui.available_width();
    let g = look.layout(ui.ctx(), text, Type::Small, color, Fit::Wrap(w - icon_w));
    let sz = t.size.fixed.icon_sm;
    let line = look.line(Type::Small);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, g.size().y.max(line)), Sense::hover());
    if icon {
        let at = pos2(rect.left() + sz / 2.0, rect.top() + line / 2.0);
        icons::paint(ui.painter(), Icon::Error, at, sz, color);
    }
    ui.painter()
        .galley(pos2(rect.left() + icon_w, rect.top()), g, color);
    let text = text.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
}

/// A text field over a string.
pub struct TextField<'a> {
    text: &'a mut String,
    name: Cow<'a, str>,
    show_label: bool,
    placeholder: Option<Cow<'a, str>>,
    help: Option<Cow<'a, str>>,
    error: Option<Cow<'a, str>>,
    kind: Kind,
    small: bool,
    icon: Option<Icon>,
    enabled: bool,
    read_only: bool,
    rows: Option<usize>,
    id: Option<Id>,
    preview: Option<Preview>,
}

impl<'a> TextField<'a> {
    /// A field named `name` for assistive technology.
    pub fn new(text: &'a mut String, name: impl Into<Cow<'a, str>>) -> Self {
        Self {
            text,
            name: name.into(),
            show_label: false,
            placeholder: None,
            help: None,
            error: None,
            kind: Kind::Plain,
            small: false,
            icon: None,
            enabled: true,
            read_only: false,
            rows: None,
            id: None,
            preview: None,
        }
    }

    /// Show the name as a label above the field.
    pub fn labelled(mut self) -> Self {
        self.show_label = true;
        self
    }

    pub fn placeholder(mut self, text: impl Into<Cow<'a, str>>) -> Self {
        self.placeholder = Some(text.into());
        self
    }

    pub fn help(mut self, text: impl Into<Cow<'a, str>>) -> Self {
        self.help = Some(text.into());
        self
    }

    /// The error state: an `error` outline and this line below.
    pub fn error(mut self, text: Option<impl Into<Cow<'a, str>>>) -> Self {
        self.error = text.map(Into::into);
        self
    }

    /// A search field: the `search` icon, small height; Esc clears it, Esc again leaves.
    pub fn search(mut self) -> Self {
        self.kind = Kind::Search;
        self.small = true;
        self.icon = Some(Icon::Search);
        self
    }

    /// A secret (an API key): drawn as dots, shown only while the `eye` button is on, never
    /// copied while hidden.
    pub fn secret(mut self) -> Self {
        self.kind = Kind::Secret;
        self
    }

    /// `control` high.
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// An icon 14 before the text.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// The text can be selected and copied, not changed.
    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    /// A field of several lines: at least 3 lines of 18 with 8 above and below.
    pub fn multiline(mut self, rows: usize) -> Self {
        self.rows = Some(rows.max(3));
        self
    }

    /// The id of the text edit, to give it focus from outside.
    pub fn id(mut self, id: Id) -> Self {
        self.id = Some(id);
        self
    }

    /// Kept for symmetry with other components: fields fill the width they are given.
    pub fn full_width(self) -> Self {
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }
}

impl Widget for TextField<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let enabled = self.enabled && ui.is_enabled();
        let TextField {
            text,
            name,
            show_label,
            placeholder,
            help,
            error,
            kind,
            small,
            icon,
            read_only,
            rows,
            id,
            preview,
            ..
        } = self;
        let width = ui.available_width();
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if show_label {
                label_above(ui, &look, &name);
            }
            let line = look.line(Type::Ui);
            let h = match rows {
                Some(n) => n as f32 * line + 2.0 * t.space.sp8,
                None if small => look.size.control,
                None => look.size.input,
            };
            let (rect, frame_resp) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
            let edit_id = id.unwrap_or_else(|| frame_resp.id.with("edit"));
            let reveal_id = edit_id.with("reveal");
            let mut revealed = ui
                .ctx()
                .data(|d| d.get_temp::<bool>(reveal_id))
                .unwrap_or(false);
            let lead = icon.map_or(0.0, |_| t.size.fixed.icon_sm + t.space.sp6);
            let trailing = match kind {
                Kind::Secret => true,
                Kind::Search => !text.is_empty(),
                Kind::Plain => false,
            };
            let left = rect.left() + PAD + lead;
            let right = if trailing {
                rect.right() - 2.0 * t.space.sp4 - TRAILING
            } else {
                rect.right() - PAD
            };
            let pad_y = if rows.is_some() { t.space.sp8 } else { 0.0 };
            let inner = Rect::from_min_max(
                pos2(left, rect.top() + pad_y),
                pos2(right.max(left), rect.bottom() - pad_y),
            );
            // Esc restores the value focus arrived with (a search: clears), keeping focus;
            // Esc again leaves.
            let origin_id = edit_id.with("origin");
            let focused_before = ui.memory(|m| m.has_focus(edit_id));
            let origin: Option<String> = ui.ctx().data(|d| d.get_temp(origin_id));
            let esc_acts = focused_before
                && match kind {
                    Kind::Search => !text.is_empty(),
                    _ => origin.as_ref().is_some_and(|o| o != text.as_str()),
                };
            if esc_acts && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                match kind {
                    Kind::Search => text.clear(),
                    _ => {
                        if let Some(o) = &origin {
                            *text = o.clone();
                        }
                    }
                }
            }
            let multiline = rows.is_some();
            let ink = if enabled { c.text } else { c.text_disabled };
            let hint = placeholder.as_deref().unwrap_or("").to_string();
            let keep_esc = focused_before
                && match kind {
                    Kind::Search => !text.is_empty(),
                    _ => origin.as_ref().is_some_and(|o| o != text.as_str()),
                };
            let show =
                |ui: &mut Ui, buffer: &mut dyn egui::TextBuffer| -> Response {
                    let edit = if multiline {
                        TextEdit::multiline(buffer).desired_rows(rows.unwrap_or(3))
                    } else {
                        TextEdit::singleline(buffer)
                    };
                    let edit = edit
                        .id(edit_id)
                        .frame(Frame::NONE)
                        .margin(Margin::ZERO)
                        .font(look.font(Type::Ui))
                        .text_color(ink)
                        .hint_text(
                            RichText::new(hint)
                                .color(c.text_muted)
                                .font(look.font(Type::Ui)),
                        )
                        .desired_width(inner.width())
                        .align(if multiline {
                            Align2::LEFT_TOP
                        } else {
                            Align2::LEFT_CENTER
                        })
                        .password(kind == Kind::Secret && !revealed)
                        .interactive(enabled)
                        .event_filter(EventFilter {
                            horizontal_arrows: true,
                            vertical_arrows: true,
                            tab: false,
                            escape: keep_esc,
                        });
                    ui.scope_builder(
                        UiBuilder::new().max_rect(inner).layout(
                            egui::Layout::centered_and_justified(egui::Direction::TopDown),
                        ),
                        |ui| ui.add(edit),
                    )
                    .inner
                };
            // The frame goes under the text: its place in the layer is kept before the
            // text edit draws, and filled in once its state is known.
            let frame_at = ui.painter().add(egui::Shape::Noop);
            let resp = if read_only || !enabled {
                let mut shown: &str = text.as_str();
                show(ui, &mut shown)
            } else {
                show(ui, text)
            };
            if resp.gained_focus() {
                let t = text.clone();
                ui.ctx().data_mut(|d| d.insert_temp(origin_id, t));
            }
            let st = state(ui, &resp, enabled, preview);
            let hovered = enabled && (frame_resp.hovered() || resp.hovered());
            let focused = resp.has_focus() || st.focused;
            let paint = field_paint(&look, enabled, read_only, error.is_some(), hovered, focused);
            if ui.is_rect_visible(rect) {
                let p = painter(ui);
                let r = theme::corner(t.radius.sm);
                p.set(
                    frame_at,
                    egui::epaint::RectShape::new(
                        rect,
                        r,
                        paint.fill,
                        Stroke::new(t.stroke.hairline, paint.outline),
                        StrokeKind::Inside,
                    ),
                );
                if let Some(i) = icon {
                    let sz = t.size.fixed.icon_sm;
                    let cy = if multiline {
                        rect.top() + t.space.sp8 + line / 2.0
                    } else {
                        rect.center().y
                    };
                    icons::paint(
                        &p,
                        i,
                        pos2(rect.left() + PAD + sz / 2.0, cy),
                        sz,
                        c.text_muted,
                    );
                }
                if focused && enabled && !read_only {
                    focus_ring(&p, rect, t.radius.sm, &look);
                }
            }
            // The trailing button: show or hide a secret, clear a search.
            if trailing {
                let br = Rect::from_center_size(
                    pos2(rect.right() - t.space.sp4 - TRAILING / 2.0, rect.center().y),
                    Vec2::splat(TRAILING),
                );
                let mut child = ui.new_child(UiBuilder::new().max_rect(br));
                match kind {
                    Kind::Secret => {
                        let (icon, label) = if revealed {
                            (Icon::EyeOff, "Hide")
                        } else {
                            (Icon::Eye, "Show")
                        };
                        let b = child.add(
                            IconButton::new(icon, label)
                                .small()
                                .toggled(revealed)
                                .enabled(enabled),
                        );
                        if b.clicked() {
                            revealed = !revealed;
                            ui.ctx().data_mut(|d| d.insert_temp(reveal_id, revealed));
                        }
                    }
                    Kind::Search => {
                        let b = child.add(
                            IconButton::new(Icon::Close, "Clear")
                                .small()
                                .enabled(enabled),
                        );
                        if b.clicked() {
                            text.clear();
                            ui.memory_mut(|m| m.request_focus(edit_id));
                        }
                    }
                    Kind::Plain => {}
                }
            }
            let name2 = name.to_string();
            let resp = resp.accessible_name(name2);
            if let Some(e) = &error {
                let e = e.to_string();
                ui.ctx().accesskit_node_builder(resp.id, |n| {
                    n.set_invalid(egui::accesskit::Invalid::True);
                    n.set_description(e);
                });
            }
            help_below(ui, &look, help.as_deref(), error.as_deref());
            resp
        })
        .inner
    }
}

/// A number field: the value, then its unit in `text_muted`. Up and Down change it by 1,
/// with Shift by 10; a value out of range is the error state with the range as help.
pub struct NumberField<'a> {
    value: &'a mut i64,
    name: Cow<'a, str>,
    unit: Option<Cow<'a, str>>,
    range: Option<RangeInclusive<i64>>,
    show_label: bool,
    help: Option<Cow<'a, str>>,
    small: bool,
    enabled: bool,
}

impl<'a> NumberField<'a> {
    pub fn new(value: &'a mut i64, name: impl Into<Cow<'a, str>>) -> Self {
        Self {
            value,
            name: name.into(),
            unit: None,
            range: None,
            show_label: false,
            help: None,
            small: false,
            enabled: true,
        }
    }

    /// "tokens", "%", "MiB", "s".
    pub fn unit(mut self, unit: impl Into<Cow<'a, str>>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    pub fn range(mut self, range: RangeInclusive<i64>) -> Self {
        self.range = Some(range);
        self
    }

    pub fn labelled(mut self) -> Self {
        self.show_label = true;
        self
    }

    pub fn help(mut self, text: impl Into<Cow<'a, str>>) -> Self {
        self.help = Some(text.into());
        self
    }

    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

impl Widget for NumberField<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let id = ui.next_auto_id().with("number");
        let edit_id = id.with("edit");
        let focused = ui.memory(|m| m.has_focus(edit_id));
        let mut text: String = if focused {
            ui.ctx()
                .data(|d| d.get_temp::<String>(id))
                .unwrap_or_else(|| self.value.to_string())
        } else {
            self.value.to_string()
        };
        if focused {
            let step = |i: &mut egui::InputState, key| {
                i.consume_key(Modifiers::SHIFT, key) as i64 * 10
                    + i.consume_key(Modifiers::NONE, key) as i64
            };
            let (up, down) = ui.input_mut(|i| (step(i, Key::ArrowUp), step(i, Key::ArrowDown)));
            if up != 0 || down != 0 {
                let v = text.trim().parse::<i64>().unwrap_or(*self.value) + up - down;
                text = v.to_string();
            }
        }
        let parsed = text.trim().parse::<i64>().ok();
        let out_of_range = match (&self.range, parsed) {
            (Some(r), Some(v)) => !r.contains(&v),
            (_, None) => !text.trim().is_empty(),
            _ => false,
        };
        let error = out_of_range.then(|| match &self.range {
            Some(r) => format!("From {} to {}", r.start(), r.end()),
            None => "A whole number".to_string(),
        });
        let mut field = TextField::new(&mut text, self.name.clone())
            .id(edit_id)
            .enabled(self.enabled);
        if self.show_label {
            field = field.labelled();
        }
        if self.small {
            field = field.small();
        }
        if let Some(h) = &self.help {
            field = field.help(h.clone());
        }
        let resp = ui.add(field.error(error));
        if let Some(v) = parsed
            && !out_of_range
            && v != *self.value
        {
            *self.value = v;
        }
        ui.ctx().data_mut(|d| d.insert_temp(id, text.clone()));
        if let Some(unit) = &self.unit {
            // The unit sits after the value, inside the field.
            let c = look.colors();
            let shown = if text.is_empty() { "0" } else { text.as_str() };
            let x = resp.rect.left()
                + look.text_width(ui.ctx(), shown, Type::Ui)
                + look.tokens().space.sp4;
            let g = look.layout(ui.ctx(), unit.as_ref(), Type::Ui, c.text_muted, Fit::Extend);
            if x + g.size().x < resp.rect.right() {
                ui.painter().galley(
                    text_pos(x, resp.rect.center().y, g.size().y),
                    g,
                    c.text_muted,
                );
            }
        }
        resp
    }
}

/// Shortcut capture (Settings › Keybindings): the current chord as keycaps. Enter or a click
/// starts capture ("Press keys", an `accent` outline); the next chord is taken, Esc cancels,
/// Backspace clears. A chord in use is the error state with what uses it and "Replace".
pub struct ShortcutField<'a> {
    value: &'a mut Option<KeyboardShortcut>,
    name: Cow<'a, str>,
    conflict: Option<Cow<'a, str>>,
    replace: Option<&'a mut bool>,
}

impl<'a> ShortcutField<'a> {
    pub fn new(value: &'a mut Option<KeyboardShortcut>, name: impl Into<Cow<'a, str>>) -> Self {
        Self {
            value,
            name: name.into(),
            conflict: None,
            replace: None,
        }
    }

    /// The chord is used by another action, e.g. "Toggle sidebar"; `replace` is set when
    /// the user chooses to take it anyway.
    pub fn conflict(
        mut self,
        used_by: Option<impl Into<Cow<'a, str>>>,
        replace: &'a mut bool,
    ) -> Self {
        self.conflict = used_by.map(Into::into);
        self.replace = Some(replace);
        self
    }
}

impl Widget for ShortcutField<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let h = look.size.control;
        let w = ui.available_width().min(super::FORM_CONTROL_W);
        let (rect, resp) = super::allocate(ui, vec2(w, h), Sense::click(), None);
        let cap_id = resp.id.with("capturing");
        let mut capturing = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(cap_id))
            .unwrap_or(false);
        if !capturing && resp.clicked() {
            capturing = true;
        } else if capturing && resp.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    resp.id,
                    EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                )
            });
            let taken = ui.input_mut(|i| {
                let mut taken = None;
                i.events.retain(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } if taken.is_none() => {
                        taken = Some((*key, *modifiers));
                        false
                    }
                    _ => true,
                });
                taken
            });
            match taken {
                Some((Key::Escape, m)) if m.is_none() => capturing = false,
                Some((Key::Backspace, m)) if m.is_none() => {
                    *self.value = None;
                    capturing = false;
                }
                Some((key, modifiers)) => {
                    *self.value = Some(KeyboardShortcut::new(modifiers, key));
                    capturing = false;
                }
                None => {}
            }
        } else if capturing && !resp.has_focus() {
            capturing = false;
        }
        if capturing {
            resp.request_focus();
        }
        ui.ctx().data_mut(|d| d.insert_temp(cap_id, capturing));
        let st = state(ui, &resp, true, None);
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let outline = if capturing {
                c.accent
            } else if self.conflict.is_some() {
                c.error
            } else if st.hovered {
                c.border_strong
            } else {
                c.border
            };
            p.rect(
                rect,
                theme::corner(t.radius.sm),
                c.surface,
                Stroke::new(t.stroke.hairline, outline),
                StrokeKind::Inside,
            );
            let y = rect.center().y;
            let x = rect.left() + PAD;
            if capturing {
                let g = look.layout(ui.ctx(), "Press keys", Type::Ui, c.text_muted, Fit::Extend);
                p.galley(text_pos(x, y, g.size().y), g, c.text_muted);
            } else if let Some(s) = *self.value {
                let keys = Keys::from(s);
                paint_keycaps(ui, &p, &look, &keys, x, y, KeycapOn::Surface);
            } else {
                let g = look.layout(ui.ctx(), "None", Type::Ui, c.text_muted, Fit::Extend);
                p.galley(text_pos(x, y, g.size().y), g, c.text_muted);
            }
            if st.ring || capturing {
                focus_ring(&p, rect, t.radius.sm, &look);
            }
        }
        let value = self.value.map(|s| Keys::from(s).text()).unwrap_or_default();
        let name = self.name.to_string();
        resp.widget_info(|| WidgetInfo {
            label: Some(name.clone()),
            current_text_value: Some(value.clone()),
            ..WidgetInfo::new(Role::Button)
        });
        if let Some(used_by) = &self.conflict {
            ui.horizontal(|ui| {
                let g = look.layout(
                    ui.ctx(),
                    format!("Used by {used_by}"),
                    Type::Small,
                    c.error,
                    Fit::Extend,
                );
                let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(r.min, g, c.error);
                if ui.add(super::Button::new("Replace").small()).clicked()
                    && let Some(replace) = self.replace
                {
                    *replace = true;
                }
            });
        }
        resp
    }
}
