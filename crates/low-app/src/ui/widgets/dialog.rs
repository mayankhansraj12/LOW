//! The dialog (ui-spec.md 5.11): 440 wide (or wider for one that holds a table,
//! [`Dialog::width`], never wider than the window less 24 on each side), padding 20,
//! radius `r.xl`, `overlay` with a `border` outline and the modal shadow, over `scrim`. A
//! title in `heading`, text in `ui` `text_muted`, the contents, then the actions at the
//! bottom right, 8 apart, the main action last. Focus stays inside; it starts on the first
//! field, else on the default button. Enter runs the default button and Esc cancels. When
//! the main action destroys something it is a solid danger button, Cancel is the default,
//! and a click on the scrim does nothing. A dialog that asks for a deliberate answer (Allow
//! everything) keeps the scrim from closing it too ([`Dialog::scrim_keeps_open`]).

use super::button::Button;
use crate::ui::theme::{Elevation, Fit, Type, look_of};
use egui::{
    Context, FocusDirection, Id, Key, Layout, Margin, Modal, Modifiers, Response, Sense, Ui,
    UiBuilder, vec2,
};
use std::borrow::Cow;

/// What an action of a dialog is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionKind {
    /// Closes without doing anything (Esc does the same).
    Cancel,
    /// The dialog's purpose; shown last.
    Main,
    /// Anything else, before the main action.
    Other,
}

/// A button of a dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogAction<'a> {
    pub label: Cow<'a, str>,
    pub kind: ActionKind,
    /// Why it cannot be used now (its tooltip); `None`: it can.
    pub disabled: Option<Cow<'a, str>>,
}

impl<'a> DialogAction<'a> {
    pub fn cancel(label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            label: label.into(),
            kind: ActionKind::Cancel,
            disabled: None,
        }
    }

    pub fn main(label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            label: label.into(),
            kind: ActionKind::Main,
            disabled: None,
        }
    }

    pub fn other(label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            label: label.into(),
            kind: ActionKind::Other,
            disabled: None,
        }
    }

    /// Shown but not usable, with why ("Stop the turn first"); it is never the default.
    pub fn disabled(mut self, reason: impl Into<Cow<'a, str>>) -> Self {
        self.disabled = Some(reason.into());
        self
    }
}

/// How a dialog ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogOutcome {
    /// An action was chosen: its index in the actions given.
    Action(usize),
    /// Esc, Cancel or a click on the scrim.
    Cancelled,
}

/// A dialog. Shown while the caller keeps it open; [`Dialog::show`] reports the outcome.
pub struct Dialog<'a> {
    id: Id,
    title: Cow<'a, str>,
    text: Option<Cow<'a, str>>,
    destructive: bool,
    /// Cancel is the default though the main action is not destructive.
    cancel_default: bool,
    /// A click on the scrim does not close it, though the main action is not destructive.
    scrim_keeps_open: bool,
    /// Wider than `dialog_w` (a file table): this, within the window.
    width: Option<f32>,
    actions: Vec<DialogAction<'a>>,
}

/// The least a dialog keeps between itself and each side of the window.
pub const DIALOG_MARGIN: f32 = 24.0;
/// The narrowest a wider dialog becomes in a small window.
const DIALOG_MIN_W: f32 = 280.0;

impl<'a> Dialog<'a> {
    pub fn new(id_salt: impl egui::AsIdSalt, title: impl Into<Cow<'a, str>>) -> Self {
        Self {
            id: Id::unique(("low-dialog", id_salt)),
            title: title.into(),
            text: None,
            destructive: false,
            cancel_default: false,
            scrim_keeps_open: false,
            width: None,
            actions: Vec::new(),
        }
    }

    /// Wider than the usual 440 (a dialog that holds a table), but never wider than the
    /// window less [`DIALOG_MARGIN`] on each side.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// The dialog's outer width: `dialog_w`, or the width asked for within the window (at
    /// least 280 however small the window).
    pub fn outer_width(&self, ctx: &Context) -> f32 {
        let usual = look_of(ctx).tokens().layout.dialog_w;
        match self.width {
            None => usual,
            Some(w) => {
                let room = ctx.content_rect().width() - 2.0 * DIALOG_MARGIN;
                w.min(room).max(DIALOG_MIN_W.min(w))
            }
        }
    }

    pub fn text(mut self, text: impl Into<Cow<'a, str>>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// The main action destroys something: solid danger, Cancel is the default, the scrim
    /// ignores clicks.
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    /// Cancel is the default button, the main one primary: an action that cannot be undone
    /// but destroys nothing this time (a rewind that changes no file).
    pub fn cancel_default(mut self) -> Self {
        self.cancel_default = true;
        self
    }

    /// A click on the scrim does nothing: only Cancel, Esc or an action close it. For a
    /// choice that must be made on purpose (Allow everything, plan-frontier 3.1.3).
    pub fn scrim_keeps_open(mut self) -> Self {
        self.scrim_keeps_open = true;
        self
    }

    /// Whether a click on the scrim cancels.
    fn scrim_closes(&self) -> bool {
        !self.destructive && !self.scrim_keeps_open
    }

    pub fn action(mut self, action: DialogAction<'a>) -> Self {
        self.actions.push(action);
        self
    }

    /// The index of the default button: Cancel in a destructive dialog (or one that asks
    /// for it), else the main one; never a disabled one.
    fn default_action(&self) -> Option<usize> {
        let find = |k: ActionKind| {
            self.actions
                .iter()
                .position(|a| a.kind == k && a.disabled.is_none())
        };
        if self.destructive || self.cancel_default {
            find(ActionKind::Cancel).or_else(|| find(ActionKind::Main))
        } else {
            find(ActionKind::Main).or_else(|| find(ActionKind::Cancel))
        }
    }

    fn opened_id(&self) -> Id {
        self.id.with("opened")
    }

    /// Where the dialog of `id_salt` was last drawn, while it is shown.
    pub fn rect(ctx: &Context, id_salt: impl egui::AsIdSalt) -> Option<egui::Rect> {
        ctx.memory(|m| m.area_rect(Id::unique(("low-dialog", id_salt))))
    }

    /// Forget that the dialog was shown, so focus starts afresh the next time.
    pub fn reset(ctx: &Context, id_salt: impl egui::AsIdSalt) {
        let id = Id::unique(("low-dialog", id_salt)).with("opened");
        ctx.data_mut(|d| d.remove::<bool>(id));
    }

    /// Show the dialog with its contents. `None` while it stays open.
    pub fn show(self, ctx: &Context, add: impl FnOnce(&mut Ui)) -> Option<DialogOutcome> {
        let look = look_of(ctx);
        let t = look.tokens();
        let c = look.colors();
        let pad = t.space.sp20;
        let width = self.outer_width(ctx);
        let inner_w = width - 2.0 * (pad + t.stroke.hairline);
        let first = !ctx
            .data(|d| d.get_temp::<bool>(self.opened_id()))
            .unwrap_or(false);
        let default = self.default_action();
        let mut chosen = None;
        let mut modal = Modal::new(self.id)
            .backdrop_color(c.scrim)
            .frame(look.floating_frame(Elevation::Modal, t.radius.xl, Margin::same(pad as i8)));
        modal.area = modal.area.accessible_name(self.title.to_string());
        let mut buttons: Vec<Response> = Vec::new();
        let mut drawn = false;
        let shown = modal.show(ctx, |ui| {
            ui.set_width(inner_w);
            ui.spacing_mut().item_spacing = vec2(t.space.sp8, 0.0);
            let visible = !ui.is_sizing_pass();
            drawn = visible;
            if first && visible {
                ui.memory_mut(|m| {
                    if let Some(f) = m.focused() {
                        m.surrender_focus(f);
                    }
                    m.move_focus(FocusDirection::Next);
                });
            }
            let g = look.layout(
                ctx,
                self.title.as_ref(),
                Type::Heading,
                c.text_strong,
                Fit::Wrap(inner_w),
            );
            let (r, _) = ui.allocate_exact_size(vec2(inner_w, g.size().y), Sense::hover());
            ui.painter().galley(r.min, g, c.text_strong);
            if let Some(text) = &self.text {
                ui.add_space(t.space.sp6);
                let g = look.layout(
                    ctx,
                    text.as_ref(),
                    Type::Ui,
                    c.text_muted,
                    Fit::Wrap(inner_w),
                );
                let (r, resp) = ui.allocate_exact_size(vec2(inner_w, g.size().y), Sense::hover());
                ui.painter().galley(r.min, g, c.text_muted);
                let text = text.to_string();
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &text));
            }
            // The contents, 16 below the text when there are any; the actions 20 below.
            let top = ui.cursor().top() + t.space.sp16;
            let mut contents = ui.new_child(
                UiBuilder::new()
                    .max_rect(egui::Rect::from_min_size(
                        egui::pos2(ui.cursor().left(), top),
                        vec2(inner_w, f32::INFINITY),
                    ))
                    .layout(Layout::top_down(egui::Align::Min)),
            );
            contents.spacing_mut().item_spacing.y = t.space.sp8;
            add(&mut contents);
            let used = contents.min_rect();
            if used.height() > 0.0 {
                ui.advance_cursor_after_rect(used);
            }
            ui.add_space(pad);
            ui.allocate_ui_with_layout(
                vec2(inner_w, look.size.control_lg),
                Layout::right_to_left(egui::Align::Center),
                |ui| {
                    // Right to left: the main action is drawn first and sits last.
                    let mut order: Vec<usize> = (0..self.actions.len()).collect();
                    order.sort_by_key(|&i| match self.actions[i].kind {
                        ActionKind::Main => 0,
                        ActionKind::Other => 1,
                        ActionKind::Cancel => 2,
                    });
                    let mut placed: Vec<(usize, Response)> = Vec::new();
                    for i in order {
                        let a = &self.actions[i];
                        let mut b = Button::new(a.label.clone()).large().in_dialog();
                        if let Some(why) = &a.disabled {
                            b = b.disabled(why.clone());
                        }
                        if a.kind == ActionKind::Main {
                            b = if self.destructive {
                                b.danger_solid()
                            } else {
                                b.primary()
                            };
                        }
                        let r = ui.add(b);
                        if r.clicked() {
                            chosen = Some(match a.kind {
                                ActionKind::Cancel => DialogOutcome::Cancelled,
                                _ => DialogOutcome::Action(i),
                            });
                        }
                        placed.push((i, r));
                    }
                    placed.sort_by_key(|p| p.0);
                    buttons = placed.into_iter().map(|p| p.1).collect();
                },
            );
            if first && visible {
                // No field took the focus: the default button has it.
                let in_buttons = ui
                    .memory(|m| m.focused())
                    .is_some_and(|f| buttons.iter().any(|b| b.id == f));
                let none = ui.memory(|m| m.focused()).is_none();
                if (in_buttons || none)
                    && let Some(d) = default.and_then(|d| buttons.get(d))
                {
                    d.request_focus();
                }
            }
        });
        let on_button = ctx
            .memory(|m| m.focused())
            .is_some_and(|f| buttons.iter().any(|b| b.id == f));
        if !on_button
            && chosen.is_none()
            && ctx.input(|i| i.key_pressed(Key::Enter))
            && let Some(d) = default
        {
            chosen = Some(match self.actions[d].kind {
                ActionKind::Cancel => DialogOutcome::Cancelled,
                _ => DialogOutcome::Action(d),
            });
        }
        if chosen.is_none() {
            let esc = shown.is_top_modal
                && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
            let scrim = shown.backdrop_response.clicked() && self.scrim_closes();
            if esc || scrim {
                chosen = Some(DialogOutcome::Cancelled);
            }
        }
        if drawn {
            ctx.data_mut(|d| d.insert_temp(self.opened_id(), true));
        }
        if chosen.is_some() {
            ctx.data_mut(|d| d.remove::<bool>(self.opened_id()));
        }
        chosen
    }
}
