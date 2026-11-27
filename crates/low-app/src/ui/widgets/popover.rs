//! The popover (ui-spec.md 5.11): a small floating panel tied to a control, 320 wide (480 at
//! most), padding 12, radius `r.lg`, `overlay` with a `border` outline and the overlay
//! shadow. Focus moves into it; Esc or a click outside closes it and returns focus to its
//! control. Used for the context breakdown, the compaction and revert confirmations and
//! the "always allow" choice.

use crate::ui::theme::{Elevation, look};
use egui::{
    Context, FocusDirection, Id, Key, Margin, Modifiers, Popup, PopupCloseBehavior, RectAlign,
    Response, Ui,
};

#[derive(Clone, Copy, Debug, Default)]
struct PopoverState {
    open: bool,
    /// Move focus into it on its first drawn frame.
    focus_in: bool,
}

/// A popover anchored to a control. It opens and closes when the control is clicked (or
/// activated with Space or Enter).
pub struct Popover<'a> {
    anchor: &'a Response,
    name: &'a str,
    wide: bool,
}

impl<'a> Popover<'a> {
    pub fn new(anchor: &'a Response, name: &'a str) -> Self {
        Self {
            anchor,
            name,
            wide: false,
        }
    }

    /// The widest popover, 480.
    pub fn wide(mut self) -> Self {
        self.wide = true;
        self
    }

    fn id(anchor: Id) -> Id {
        anchor.with("low-popover")
    }

    fn load(ctx: &Context, anchor: Id) -> PopoverState {
        ctx.data(|d| d.get_temp(Self::id(anchor)))
            .unwrap_or_default()
    }

    fn store(ctx: &Context, anchor: Id, st: PopoverState) {
        ctx.data_mut(|d| d.insert_temp(Self::id(anchor), st));
    }

    pub fn is_open(ctx: &Context, anchor: Id) -> bool {
        Self::load(ctx, anchor).open
    }

    pub fn open(ctx: &Context, anchor: Id) {
        Self::store(
            ctx,
            anchor,
            PopoverState {
                open: true,
                focus_in: true,
            },
        );
    }

    /// Close it and give focus back to its control.
    pub fn close(ctx: &Context, anchor: Id) {
        Self::store(ctx, anchor, PopoverState::default());
        ctx.memory_mut(|m| m.request_focus(anchor));
    }

    /// Show the popover while it is open. Returns the contents' value while shown.
    pub fn show<R>(self, ui: &Ui, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        let ctx = ui.ctx().clone();
        let look = look(ui);
        let t = look.tokens();
        let anchor = self.anchor;
        let mut st = Self::load(&ctx, anchor.id);
        if anchor.clicked() {
            if st.open {
                Self::close(&ctx, anchor.id);
                return None;
            }
            Self::open(&ctx, anchor.id);
            st = Self::load(&ctx, anchor.id);
        }
        if !st.open {
            return None;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            Self::close(&ctx, anchor.id);
            return None;
        }
        let width = if self.wide {
            t.layout.popover_max_w
        } else {
            t.layout.popover_w
        };
        let pad = t.space.sp12;
        let frame = look.floating_frame(Elevation::Overlay, t.radius.lg, Margin::same(pad as i8));
        let inner_w = width - 2.0 * (pad + t.stroke.hairline);
        let mut focus_in = st.focus_in;
        let shown = Popup::from_response(anchor)
            .id(Self::id(anchor.id).with("area"))
            .open(true)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .align(RectAlign::BOTTOM_START)
            .align_alternatives(&[
                RectAlign::TOP_START,
                RectAlign::BOTTOM_END,
                RectAlign::TOP_END,
            ])
            .gap(t.space.sp4)
            .frame(frame)
            .width(width)
            .accessible_name(self.name)
            .show(|ui| {
                ui.set_width(inner_w);
                if focus_in && !ui.is_sizing_pass() {
                    // The first control inside takes focus.
                    ui.memory_mut(|m| {
                        if let Some(f) = m.focused() {
                            m.surrender_focus(f);
                        }
                        m.move_focus(FocusDirection::Next);
                    });
                    focus_in = false;
                }
                add(ui)
            });
        st.focus_in = focus_in;
        match shown {
            Some(r) if r.response.should_close() => {
                Self::close(&ctx, anchor.id);
                Some(r.inner)
            }
            Some(r) => {
                Self::store(&ctx, anchor.id, st);
                Some(r.inner)
            }
            None => None,
        }
    }
}
