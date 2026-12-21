//! Approval, plan and question cards (ui-spec.md 5.21): the blocks that wait for the user.
//! Each is the last block of the transcript, never a window; other sessions stay usable.
//!
//! **Approval card.** Radius `r.lg`, the `raised` fill with the `overlay` shadow and no
//! outline (one only without shadows). A header 40 high (`shield` in `warning`, the
//! question built from the request's title with its path in the mono font, the line counts
//! of an edit and "2 more waiting"); one `warning_soft` strip per risk; the preview (a diff
//! of at most 18 lines, a command with its folder, or text of at most 12 lines); and the
//! actions, rows of 48 that the buttons flow onto: Allow once (primary, `AllowOnce`), the
//! scope button naming the default "for this session" scope in the shared words ("Allow
//! edits in `tests/` for this session", soft, cut in its middle, never under 160) with a
//! menu of exactly the scopes offered (`AllowSession`, `AllowTool`, `AllowProject`;
//! plan-frontier 3.1.2), Deny… (soft; a form with an optional note: `Deny { feedback }`)
//! and Stop turn (a ghost in `text_muted`, `error` on hover; `Op::Interrupt`) at the right
//! of the last row, on a row of its own when narrower than 520. After a click the buttons
//! are disabled and the clicked one shows the spinner glyph until the engine answers.
//!
//! Keys: Mod+Enter allows once, Mod+Shift+Enter always allows for this session and
//! Mod+Shift+Backspace opens the deny form, anywhere in the window while no dialog is open,
//! unless the composer has focus and holds text; Y, A and N do the same with focus on the
//! card (N again denies without a note), and T allows the whole tool when offered; Esc
//! stops the turn with focus on the card or an empty composer; Tab moves through the
//! card's buttons.
//!
//! **Plan card.** The same shell with `plan` in `accent`, "Plan ready" and the plan, at most
//! half the transcript's height. **Question card.** `question` in `accent`, "LOW asks", the
//! question, an option button per answer with its digit, and "Or type an answer below.".

use super::composer::take_key;
use super::md;
use crate::OpSink;
use crate::ui::a11y::{self, names};
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::theme::{self, Fit, Look, Type, focus_visible, layout_format, look};
use crate::ui::widgets::chip::{KeycapOn, paint_keycaps};
use crate::ui::widgets::diff::DiffView;
use crate::ui::widgets::{
    Badge, Button, Keys, Menu, MenuEntry, TextField, allocate, focus_ring, painter, sense, state,
};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align, Color32, Context, Id, Key, KeyboardShortcut, Layout, Modifiers, Rect, Response, Role,
    Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use low_types::{
    ApprovalRequest, ApprovalScope, AskRequest, Decision, Op, Pending, PreviewKind, RequestId,
    ToolKind,
};
use low_view::AppState;
use low_view::format::{self, DiffKind};
use low_view::markdown;
use low_view::tokens::Tokens;

/// The header is 40 high (ui-spec.md 5.21).
const HEADER_H: f32 = 40.0;
/// The actions row is 48 high.
const ACTIONS_H: f32 = 48.0;
/// A question's options are 32 high.
const OPTION_H: f32 = 32.0;
/// The command and text previews are padded 10 x 12 (5.21 gives 10, off the spacing grid).
const PREVIEW_PAD_Y: f32 = 10.0;

/// The keys of the cards, by action (ui-spec.md 7.1, Approvals).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardKey {
    /// `approval.allow_once`: Mod+Enter.
    AllowOnce,
    /// `approval.allow_always`: Mod+Shift+Enter.
    AllowAlways,
    /// `approval.deny`: Mod+Shift+Backspace.
    Deny,
    /// `turn.stop`: Esc.
    Stop,
}

impl CardKey {
    pub fn shortcut(self) -> KeyboardShortcut {
        let cmd = Modifiers::COMMAND;
        match self {
            CardKey::AllowOnce => KeyboardShortcut::new(cmd, Key::Enter),
            CardKey::AllowAlways => KeyboardShortcut::new(cmd | Modifiers::SHIFT, Key::Enter),
            CardKey::Deny => KeyboardShortcut::new(cmd | Modifiers::SHIFT, Key::Backspace),
            CardKey::Stop => KeyboardShortcut::new(Modifiers::NONE, Key::Escape),
        }
    }
}

impl From<CardKey> for Keys {
    fn from(k: CardKey) -> Self {
        let s = k.shortcut();
        if s.modifiers.is_none() {
            Keys::from(s.logical_key)
        } else {
            Keys::from(s)
        }
    }
}

/// What the cards draw from.
#[derive(Clone, Copy)]
pub struct CardProps<'a> {
    pub state: &'a AppState,
    /// The composer's text field.
    pub composer: Id,
    /// The composer holds text (with focus on it, the approval keys do nothing).
    pub composer_text: bool,
    /// The buttons work: not while the engine is down (the card stays).
    pub enabled: bool,
    /// "For this project" can save a rule (11.4 D11).
    pub project_rules: bool,
    /// The transcript's height: a plan takes at most half of it.
    pub transcript_height: f32,
}

impl<'a> CardProps<'a> {
    pub fn new(state: &'a AppState, composer: Id, composer_text: bool) -> Self {
        Self {
            state,
            composer,
            composer_text,
            enabled: true,
            project_rules: true,
            transcript_height: 720.0,
        }
    }

    /// The user is typing in the composer: it has focus and holds text.
    fn typing(&self, ctx: &Context) -> bool {
        self.composer_text && ctx.memory(|m| m.has_focus(self.composer))
    }
}

/// What a card asks the session for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardAction {
    /// A question was answered (`Op::AskAnswer` was sent): no event takes it out of
    /// `pending`, so the session does.
    Answered(RequestId),
    /// "Next request" (the badge, `]`) or the one before (`[`): show another request of
    /// the queue on the card without answering this one (`AppState::step_pending`).
    Step { forward: bool },
    /// "From the sub-agent: …": show that sub-agent (its `task` call) in the Agents tab.
    ShowAgent(String),
    /// A file link or `path:line` chip in a plan: open the file, as the transcript does
    /// (its `Action::OpenFile`).
    OpenFile(String),
}

/// The question of an approval, from its request's title: `edit X` asks "Allow edit to X?",
/// `write X` "Allow writing X?", `bash …` "Allow this command?", `fetch …` "Allow fetching
/// from host?", anything else "Allow title?". Returns the text before, the part in the
/// mono font, and the text after.
pub fn question(title: &str) -> (String, String, String) {
    let title = title.trim();
    let (verb, arg) = title.split_once(' ').unwrap_or((title, ""));
    let arg = arg.trim();
    match verb {
        "edit" if !arg.is_empty() => ("Allow edit to ".into(), arg.into(), "?".into()),
        "write" if !arg.is_empty() => ("Allow writing ".into(), arg.into(), "?".into()),
        "bash" => ("Allow this command?".into(), String::new(), String::new()),
        "fetch" if !arg.is_empty() => ("Allow fetching from ".into(), host(arg).into(), "?".into()),
        _ => ("Allow ".into(), title.into(), "?".into()),
    }
}

/// The host of a URL: `https://docs.rs/egui` is `docs.rs`.
fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    rest.rsplit_once('@').map_or(rest, |(_, h)| h)
}

/// The line counts of a diff preview: (added, removed).
pub fn counts(diff: &str) -> (usize, usize) {
    let lines = format::diff_lines(diff);
    let added = lines.iter().filter(|l| l.kind == DiffKind::Added).count();
    let removed = lines.iter().filter(|l| l.kind == DiffKind::Removed).count();
    (added, removed)
}

/// "2 more waiting", when more requests wait besides the one on the card.
pub fn more_waiting(state: &AppState) -> Option<String> {
    let n = state.pending.len().saturating_sub(1);
    (n > 0).then(|| format!("{n} more waiting"))
}

/// What the user chose on a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    AllowOnce,
    AllowSession,
    AllowProject,
    AllowTool,
    Deny,
    Stop,
    Option(usize),
}

/// A card's state between frames.
#[derive(Clone, Debug, Default)]
struct CardState {
    /// The request this state is for.
    request: Option<RequestId>,
    /// The deny form is open, with its note.
    deny: bool,
    note: String,
    /// Move the focus into the deny field.
    focus_note: bool,
    /// Chosen: the buttons are disabled and this one loads until the engine answers.
    chosen: Option<Choice>,
    /// The card's rect last frame (its focus target is registered before its buttons).
    rect: Option<Rect>,
    /// Focus the card and scroll to it once it is drawn.
    focus_card: bool,
    /// The "Next request" badge was used this frame.
    next: bool,
    /// The "From the sub-agent" line was clicked this frame.
    from: bool,
    /// A file or `path:line` link in the plan was clicked this frame: its path.
    open: Option<String>,
}

/// The id of the card of a session.
pub fn card_id(state: &AppState) -> Id {
    Id::unique(("low-card", state.session.id.0.as_str()))
}

/// Draw the card of the request that waits for the user, if any: the last block of the
/// transcript. It is `AppState::current_pending`, the one the user stepped to with "Next
/// request" (`]`, `[` with focus on the card) while it still waits, else the oldest
/// (the plan for parallel sub-agents, 4.7). Its buttons and keys send their ops through
/// `sink`.
pub fn approval_block(
    ui: &mut Ui,
    props: &CardProps<'_>,
    sink: &dyn OpSink,
    out: &mut Vec<CardAction>,
) -> Option<Response> {
    let ctx = ui.ctx().clone();
    let id = card_id(props.state);
    let Some(front) = props.state.current_pending() else {
        ctx.data_mut(|d| d.remove::<CardState>(id));
        return None;
    };
    let request = match front {
        Pending::Approval(r) => r.id,
        Pending::Ask(q) => q.id,
    };
    let mut st: CardState = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    if st.request != Some(request) {
        // A new request: say so, and take the focus unless the user is typing.
        st = CardState {
            request: Some(request),
            focus_card: !props.composer_text,
            ..Default::default()
        };
        let said = match front {
            Pending::Approval(r) if r.kind == ToolKind::Meta => {
                "Approval needed: Plan ready".to_string()
            }
            Pending::Approval(r) => names::fill(names::APPROVAL_CARD, &[("title", &r.title)]),
            Pending::Ask(q) => names::fill(names::QUESTION_CARD, &[("question", &q.question)]),
        };
        a11y::announce(&ctx, said, a11y::Urgency::AtOnce);
    }
    // The card's focus target, before its buttons in the Tab order.
    let focus_rect = st
        .rect
        .unwrap_or(Rect::from_min_size(ui.cursor().min, vec2(1.0, 1.0)));
    let card = ui.interact(focus_rect, id, Sense::FOCUSABLE);
    if std::mem::take(&mut st.focus_card) {
        card.request_focus();
    }
    // The card is a group that holds what is drawn in it (8.3): its node first.
    let name = match front {
        Pending::Approval(r) if r.kind == ToolKind::Meta => "Plan ready".to_string(),
        Pending::Approval(r) => names::fill(names::APPROVAL_CARD, &[("title", &r.title)]),
        Pending::Ask(q) => names::fill(names::QUESTION_CARD, &[("question", &q.question)]),
    };
    card.widget_info(|| WidgetInfo::labeled(Role::Group, true, &name));
    let resp = ui
        .scope_builder(
            UiBuilder::new().accessibility_parent(id),
            |ui| match front {
                Pending::Approval(r) if r.kind == ToolKind::Meta => {
                    plan_card(ui, props, r, &card, &mut st, sink)
                }
                Pending::Approval(r) => approval_card(ui, props, r, &card, &mut st, sink),
                Pending::Ask(q) => question_card(ui, props, q, &card, &mut st, sink, out),
            },
        )
        .inner;
    if st.rect.is_none_or(|r| r != resp.rect) {
        ctx.request_repaint();
    }
    // The queue: the badge, or `]` and `[` with focus on the card.
    let on_card = card_focused(&ctx, &card, st.rect);
    let several = props.state.pending.len() > 1;
    let mut step = std::mem::take(&mut st.next).then_some(true);
    if several && on_card && keys_free(&ctx) && !ctx.text_edit_focused() {
        if take_key(&ctx, Modifiers::NONE, Key::CloseBracket) {
            step = Some(true);
        } else if take_key(&ctx, Modifiers::NONE, Key::OpenBracket) {
            step = Some(false);
        }
    }
    if let Some(forward) = step.filter(|_| several) {
        out.push(CardAction::Step { forward });
        ctx.request_repaint();
    }
    if std::mem::take(&mut st.from)
        && let Pending::Approval(r) = front
    {
        out.push(CardAction::ShowAgent(r.call.id.clone()));
        ctx.request_repaint();
    }
    if let Some(path) = st.open.take() {
        out.push(CardAction::OpenFile(path));
        ctx.request_repaint();
    }
    if card.gained_focus() {
        ui.scroll_to_rect(resp.rect, Some(Align::BOTTOM));
    }
    st.rect = Some(resp.rect);
    if card.has_focus() && focus_visible(&ctx) {
        let look = look(ui);
        focus_ring(&painter(ui), resp.rect, look.tokens().radius.lg, &look);
    }
    ctx.accesskit_node_builder(id, |n| {
        n.set_bounds(egui::accesskit::Rect {
            x0: resp.rect.min.x.into(),
            y0: resp.rect.min.y.into(),
            x1: resp.rect.max.x.into(),
            y1: resp.rect.max.y.into(),
        });
    });
    ctx.data_mut(|d| d.insert_temp(id, st));
    Some(resp)
}

/// Whether focus is on the card or inside it.
fn card_focused(ctx: &Context, card: &Response, rect: Option<Rect>) -> bool {
    if card.has_focus() {
        return true;
    }
    let Some(rect) = rect else { return false };
    let Some(focused) = ctx.memory(|m| m.focused()) else {
        return false;
    };
    ctx.read_response(focused)
        .is_some_and(|r| rect.contains_rect(r.rect))
}

/// Whether nothing that takes keys of its own is in the way: no dialog, no menu.
fn keys_free(ctx: &Context) -> bool {
    ctx.memory(|m| m.top_modal_layer()).is_none() && !Menu::any_open(ctx)
}

/// Esc stops the turn: with focus on the card, or with an empty composer when the focus is
/// nowhere else that has a use for it.
fn esc_stops(ctx: &Context, props: &CardProps<'_>, on_card: bool) -> bool {
    if !keys_free(ctx) {
        return false;
    }
    let free = on_card
        || (!props.composer_text
            && ctx
                .memory(|m| m.focused())
                .is_none_or(|f| f == props.composer));
    free && take_key(ctx, Modifiers::NONE, Key::Escape)
}

/// The global approval keys (and Y, A, N on the card). Returns what they chose.
fn approval_keys(
    ctx: &Context,
    props: &CardProps<'_>,
    on_card: bool,
    st: &mut CardState,
) -> Option<Choice> {
    if st.chosen.is_some() || !props.enabled || !keys_free(ctx) {
        return None;
    }
    if !props.typing(ctx) {
        let shortcut = |k: CardKey| {
            let s = k.shortcut();
            take_key(ctx, s.modifiers, s.logical_key)
        };
        if shortcut(CardKey::AllowAlways) {
            return Some(Choice::AllowSession);
        }
        if shortcut(CardKey::AllowOnce) {
            return Some(Choice::AllowOnce);
        }
        if shortcut(CardKey::Deny) {
            st.deny = true;
            st.focus_note = true;
            return None;
        }
    }
    let field = ctx.text_edit_focused();
    if on_card && !field {
        if take_key(ctx, Modifiers::NONE, Key::Y) {
            return Some(Choice::AllowOnce);
        }
        if take_key(ctx, Modifiers::NONE, Key::A) {
            return Some(Choice::AllowSession);
        }
        if take_key(ctx, Modifiers::NONE, Key::T) {
            return Some(Choice::AllowTool);
        }
        if take_key(ctx, Modifiers::NONE, Key::N) {
            if st.deny {
                return Some(Choice::Deny);
            }
            // Focus stays on the card, so N again denies without a note.
            st.deny = true;
            return None;
        }
    }
    None
}

/// Send what was chosen on an approval or plan card.
fn decide(r: &ApprovalRequest, choice: Choice, note: &str, sink: &dyn OpSink) {
    let decision = match choice {
        Choice::AllowOnce => Decision::AllowOnce,
        Choice::AllowSession => Decision::AllowSession,
        Choice::AllowProject => Decision::AllowProject,
        Choice::AllowTool => Decision::AllowTool,
        Choice::Deny => Decision::Deny {
            feedback: (!note.trim().is_empty()).then(|| note.trim().to_string()),
        },
        Choice::Stop => {
            sink.send(Op::Interrupt);
            return;
        }
        Choice::Option(_) => return,
    };
    sink.send(Op::Approval {
        request: r.id,
        decision,
    });
}

/// The card's shell (ui-spec.md 5.21): the `raised` fill with the `overlay` shadow and no
/// outline, radius `r.lg`, as wide as the column: the one thing that needs the user is the
/// one lifted thing. Without shadows (high contrast, low memory) a `border_strong` outline
/// takes the shadow's place.
fn shell<R>(ui: &mut Ui, look: &Look, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    let t = look.tokens();
    let c = look.colors();
    let stroke = if look.shadows() {
        Stroke::NONE
    } else {
        Stroke::new(t.stroke.hairline, c.border_strong)
    };
    egui::Frame::new()
        .fill(c.raised)
        .stroke(stroke)
        .shadow(look.shadow(theme::Elevation::Overlay))
        .corner_radius(theme::corner(t.radius.lg))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            add(ui)
        })
}

/// A line under a part of the card.
fn rule(ui: &mut Ui, look: &Look) {
    let t = look.tokens();
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), t.stroke.hairline),
        Sense::hover(),
    );
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(t.stroke.hairline, look.colors().border_subtle),
    );
}

/// The header: an icon, the title (with a part in the mono font), and at the right the
/// line counts and the count of requests waiting.
///
/// The count of requests waiting is a button named "Next request": it shows the next
/// request of the queue on the card. Returns whether it was used.
fn header(
    ui: &mut Ui,
    look: &Look,
    icon: Icon,
    tint: Color32,
    title: (&str, &str, &str),
    counts: Option<(usize, usize)>,
    more: Option<String>,
) -> bool {
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, HEADER_H), Sense::hover());
    let pad = t.space.sp12;
    let gap = t.space.sp8;
    let y = rect.center().y;
    let p = ui.painter();
    let size = t.size.fixed.icon;
    icons::paint(p, icon, pos2(rect.left() + pad + size / 2.0, y), size, tint);
    let mut right = rect.right() - pad;
    let mut next = false;
    if let Some(m) = &more {
        let badge = Badge::text(m.clone()).warning();
        let sz = badge.size(look, ui);
        let r = Rect::from_min_size(pos2(right - sz.x, y - sz.y / 2.0), sz);
        let b = ui.interact(r.expand(2.0), resp.id.with("next"), Sense::click());
        badge.paint(look, ui, p, r);
        if b.hovered() {
            p.rect_filled(r, theme::corner(t.radius.pill), c.hover);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if b.has_focus() && focus_visible(&ctx) {
            focus_ring(p, r, t.radius.pill, look);
        }
        let value = m.clone();
        b.widget_info(|| WidgetInfo {
            label: Some(names::NEXT_REQUEST.to_string()),
            current_text_value: Some(value.clone()),
            ..WidgetInfo::new(Role::Button)
        });
        crate::ui::widgets::tooltip::show(
            &b,
            names::NEXT_REQUEST,
            Some(&Keys::from(Key::CloseBracket)),
        );
        next = b.clicked();
        right = r.left() - t.space.sp6;
    }
    if let Some((added, removed)) = counts {
        let mut job = LayoutJob::default();
        job.append(
            &format!("+{added}"),
            0.0,
            look.numbers_format(Type::CodeSmall, c.diff_add),
        );
        job.append(" ", 0.0, look.numbers_format(Type::CodeSmall, c.text_muted));
        job.append(
            &format!("{}{removed}", crate::ui::widgets::diff::MINUS),
            0.0,
            look.numbers_format(Type::CodeSmall, c.diff_del),
        );
        let g = ctx.fonts_mut(|f| f.layout_job(job));
        p.galley(
            pos2(right - g.size().x, y - g.size().y / 2.0),
            g.clone(),
            c.text,
        );
        right -= g.size().x + t.space.sp6;
    }
    let x = rect.left() + pad + size + gap;
    let mut job = LayoutJob::default();
    let strong = look.format(Type::Subheading, c.text_strong);
    let mut mono = look.format(Type::Code, c.text_strong);
    mono.line_height = look.line_height(Type::Subheading);
    job.append(title.0, 0.0, strong.clone());
    job.append(title.1, 0.0, mono);
    job.append(title.2, 0.0, strong);
    job.wrap = TextWrapping {
        max_width: (right - gap - x).max(0.0),
        max_rows: 1,
        break_anywhere: true,
        ..Default::default()
    };
    let g = ctx.fonts_mut(|f| f.layout_job(job));
    p.galley(pos2(x, y - g.size().y / 2.0), g, c.text_strong);
    let text = format!("{}{}{}", title.0, title.1, title.2);
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
    next
}

/// One `warning_soft` strip per risk.
fn risks(ui: &mut Ui, look: &Look, risks: &[String]) {
    let t = look.tokens();
    let c = look.colors();
    for risk in risks {
        let w = ui.available_width();
        let (px, py) = (t.space.sp12, t.space.sp8);
        let icon = t.size.fixed.icon_sm;
        let gap = t.space.sp8;
        let g = look.layout(
            ui.ctx(),
            risk.as_str(),
            Type::Small,
            c.text,
            Fit::Wrap((w - 2.0 * px - icon - gap).max(0.0)),
        );
        let h = g.size().y.max(icon) + 2.0 * py;
        let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 0.0, c.warning_soft);
        let line = look.line(Type::Small);
        icons::paint(
            p,
            Icon::Alert,
            pos2(rect.left() + px + icon / 2.0, rect.top() + py + line / 2.0),
            icon,
            c.warning,
        );
        p.galley(
            pos2(rect.left() + px + icon + gap, rect.top() + py),
            g,
            c.text,
        );
        let text = risk.clone();
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
    }
}

/// "From the sub-agent: <description>" above the title of an approval a sub-agent asks
/// for, in `small` and `text_muted`, padded as the header is.
fn from_line(ui: &mut Ui, look: &Look, text: &str) {
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let pad = t.space.sp12;
    let g = look.layout(
        ui.ctx(),
        text,
        Type::Small,
        c.text_muted,
        Fit::Truncate((w - 2.0 * pad).max(0.0)),
    );
    let h = t.space.sp8 + g.size().y;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    ui.painter().galley(
        pos2(rect.left() + pad, rect.top() + t.space.sp8),
        g,
        c.text_muted,
    );
    let text = text.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
}

/// "From the sub-agent: <description>" as a link: underlined under the pointer, a click
/// shows that sub-agent in the Agents tab. Returns whether it was clicked.
fn from_link(ui: &mut Ui, look: &Look, text: &str) -> bool {
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let pad = t.space.sp12;
    let g = look.layout(
        ui.ctx(),
        text,
        Type::Small,
        c.text_muted,
        Fit::Truncate((w - 2.0 * pad).max(0.0)),
    );
    let h = t.space.sp8 + g.size().y;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let at = pos2(rect.left() + pad, rect.top() + t.space.sp8);
    let hit = Rect::from_min_size(at, g.size());
    let resp = ui.interact(hit, ui.scope_id().with("low-from"), Sense::click());
    let ink = if resp.hovered() { c.text } else { c.text_muted };
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter().hline(
            hit.x_range(),
            hit.bottom() - 1.0,
            Stroke::new(t.stroke.hairline, ink),
        );
    }
    if resp.has_focus() && focus_visible(ui.ctx()) {
        focus_ring(&painter(ui), hit.expand(2.0), t.radius.xs, look);
    }
    ui.painter().galley(at, g, ink);
    let text = text.to_string();
    resp.widget_info(|| WidgetInfo {
        label: Some(text.clone()),
        current_text_value: Some(text.clone()),
        ..WidgetInfo::new(Role::Link)
    });
    resp.clicked()
}

/// The preview of an approval, by its kind (an MCP tool's call shows its arguments).
fn preview(ui: &mut Ui, look: &Look, props: &CardProps<'_>, r: &ApprovalRequest) {
    let Some((kind, text)) = format::approval_preview(r) else {
        return;
    };
    let text = text.as_str();
    let t = look.tokens();
    let c = look.colors();
    let limits = &Tokens::get().limits;
    match kind {
        PreviewKind::Diff => {
            let path = r
                .title
                .split_once(' ')
                .map_or(r.title.as_str(), |(_, a)| a.trim());
            ui.add(
                DiffView::new(text, path)
                    .max_lines(limits.approval_diff_lines)
                    .wrap()
                    .id_salt(("low-approval-diff", r.id.0)),
            );
        }
        PreviewKind::Command => {
            let (px, py) = (t.space.sp12, PREVIEW_PAD_Y);
            let w = ui.available_width();
            let mut job = LayoutJob::default();
            job.append("$ ", 0.0, look.format(Type::Code, c.text_muted));
            job.append(text.trim(), 0.0, look.format(Type::Code, c.code));
            job.wrap = TextWrapping::wrap_at_width((w - 2.0 * px).max(0.0));
            let g = ui.ctx().fonts_mut(|f| f.layout_job(job));
            let folder = look.layout(
                ui.ctx(),
                props.state.session.cwd.as_str(),
                Type::Small,
                c.text_muted,
                Fit::Truncate((w - 2.0 * px).max(0.0)),
            );
            let h = py + g.size().y + t.space.sp4 + folder.size().y + py;
            let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            let p = ui.painter();
            let at = pos2(rect.left() + px, rect.top() + py);
            let gh = g.size().y;
            p.galley(at, g, c.code);
            p.galley(at + vec2(0.0, gh + t.space.sp4), folder, c.text_muted);
            let spoken = format!("$ {}", text.trim());
            resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &spoken));
        }
        PreviewKind::Text => {
            let (px, py) = (t.space.sp12, PREVIEW_PAD_Y);
            let line = look.line(Type::Body);
            let max_h = limits.approval_text_lines as f32 * line;
            let w = ui.available_width();
            ui.add_space(py);
            let area = egui::ScrollArea::vertical()
                .id_salt(("low-approval-text", r.id.0))
                .max_height(max_h)
                .auto_shrink([false, true]);
            crate::ui::widgets::scroll::show(ui, area, |ui| {
                let g = look.layout(ui.ctx(), text, Type::Body, c.text, Fit::Wrap(w - 2.0 * px));
                let (rect, resp) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
                ui.painter()
                    .galley(pos2(rect.left() + px, rect.top()), g, c.text);
                let text = text.to_string();
                resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
            });
            ui.add_space(py);
        }
    }
}

/// The secondary look of the cards' own buttons (the option buttons and the session button).
fn paint_secondary(
    p: &egui::Painter,
    look: &Look,
    rect: Rect,
    st: &crate::ui::widgets::State,
    enabled: bool,
) -> Color32 {
    let t = look.tokens();
    let c = look.colors();
    let r = theme::corner(t.radius.sm);
    if !enabled {
        p.rect_stroke(
            rect,
            r,
            Stroke::new(t.stroke.hairline, c.border_subtle),
            StrokeKind::Inside,
        );
        return c.text_disabled;
    }
    p.rect_filled(rect, r, c.surface);
    if st.pressed {
        p.rect_filled(rect, r, c.pressed);
    } else if st.hovered {
        p.rect_filled(rect, r, c.hover);
    }
    let outline = if st.hovered || st.pressed {
        c.border_strong
    } else {
        c.border
    };
    p.rect_stroke(
        rect,
        r,
        Stroke::new(t.stroke.hairline, outline),
        StrokeKind::Inside,
    );
    c.text
}

/// The soft secondary look (ui-spec.md 5.21: the scope button and Deny…): the `control`
/// fill with the hover and pressed layers and no outline; high contrast keeps one.
fn paint_soft(
    p: &egui::Painter,
    look: &Look,
    rect: Rect,
    st: &crate::ui::widgets::State,
    enabled: bool,
) -> Color32 {
    let t = look.tokens();
    let c = look.colors();
    let r = theme::corner(t.radius.sm);
    if !enabled {
        p.rect_stroke(
            rect,
            r,
            Stroke::new(t.stroke.hairline, c.border_subtle),
            StrokeKind::Inside,
        );
        return c.text_disabled;
    }
    p.rect_filled(rect, r, c.control);
    if st.pressed {
        p.rect_filled(rect, r, c.pressed);
    } else if st.hovered {
        p.rect_filled(rect, r, c.hover);
    }
    if look.palette.high_contrast {
        p.rect_stroke(
            rect,
            r,
            Stroke::new(t.stroke.hairline, c.border_strong),
            StrokeKind::Inside,
        );
    }
    c.text
}

/// What a scope button says: words, a part in the mono font, more words; its accessible
/// name and value; and whether it opens a menu (`chevron_down`).
struct Words<'a> {
    before: &'a str,
    mono: &'a str,
    after: &'a str,
    name: &'a str,
    value: &'a str,
    menu: bool,
}

/// The scope button is never narrower than this (ui-spec.md 5.21).
const SCOPE_MIN_W: f32 = 160.0;

/// The scope button's natural width: its words and padding.
fn words_width(ui: &Ui, look: &Look, words: &Words<'_>) -> f32 {
    let t = look.tokens();
    let ctx = ui.ctx();
    let gap = t.space.sp6;
    let part = |text: &str, ty: Type| {
        if text.is_empty() {
            0.0
        } else {
            look.text_width(ctx, text, ty)
        }
    };
    let gap_of = |text: &str| if text.is_empty() { 0.0 } else { gap };
    let chevron = if words.menu { gap + CHEVRON } else { 0.0 };
    2.0 * t.space.sp12
        + t.size.fixed.icon
        + gap
        + part(words.before, Type::UiMedium)
        + gap_of(words.mono)
        + part(words.mono, Type::Code)
        + gap_of(words.after)
        + part(words.after, Type::UiMedium)
        + chevron
}

/// A menu's chevron is 12 across.
const CHEVRON: f32 = 12.0;

/// A scope button `width` wide: soft, its words cut in the middle of the mono part (then at
/// the end) when it is narrower than its words.
fn words_button(
    ui: &mut Ui,
    look: &Look,
    words: &Words<'_>,
    enabled: bool,
    loading: bool,
    width: f32,
) -> Response {
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let pad = t.space.sp12;
    let gap = t.space.sp6;
    let natural = words_width(ui, look, words);
    // The spinner's slot is kept, so loading does not move the words.
    let lead = t.size.fixed.icon + gap;
    let tail_w = if words.after.is_empty() {
        0.0
    } else {
        gap + look.text_width(&ctx, words.after, Type::UiMedium)
    };
    let chevron = if words.menu { gap + CHEVRON } else { 0.0 };
    let w = width.min(natural);
    // The mono part gives way first, cut in its middle.
    let mono_room = w - (natural - look.text_width(&ctx, words.mono, Type::Code));
    let mono = if words.mono.is_empty() || w >= natural {
        words.mono.to_string()
    } else if mono_room > look.text_width(&ctx, "a…a", Type::Code) {
        theme::elide_middle(words.mono, mono_room, |s| {
            look.text_width(&ctx, s, Type::Code)
        })
    } else {
        String::new()
    };
    let mono_g = look.layout(
        &ctx,
        mono.as_str(),
        Type::Code,
        Color32::PLACEHOLDER,
        Fit::Extend,
    );
    let mono_w = if mono.is_empty() {
        0.0
    } else {
        gap + mono_g.size().x
    };
    let label_room = (w - 2.0 * pad - lead - mono_w - tail_w - chevron).max(0.0);
    let label = look.layout(
        &ctx,
        words.before,
        Type::UiMedium,
        Color32::PLACEHOLDER,
        Fit::Truncate(label_room),
    );
    let tail = look.layout(
        &ctx,
        words.after,
        Type::UiMedium,
        Color32::PLACEHOLDER,
        Fit::Extend,
    );
    let h = look.size.control;
    let active = enabled && !loading;
    let (rect, resp) = allocate(ui, vec2(w, h), sense(active), None);
    let st = state(ui, &resp, active, None);
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        let ink = if loading {
            paint_soft(&p, look, rect, &crate::ui::widgets::State::default(), true);
            c.text_muted
        } else {
            paint_soft(&p, look, rect, &st, enabled)
        };
        let y = rect.center().y;
        let mut x = rect.left() + pad;
        if loading {
            let s = t.size.fixed.icon;
            icons::paint(&p, Glyph::Spinner, pos2(x + s / 2.0, y), s, ink);
            x += lead;
        } else {
            x += lead / 2.0;
        }
        let lw = label.size().x;
        p.galley(pos2(x, y - label.size().y / 2.0), label, ink);
        x += lw;
        if !mono.is_empty() {
            x += gap;
            let mw = mono_g.size().x;
            p.galley(pos2(x, y - mono_g.size().y / 2.0), mono_g, ink);
            x += mw;
        }
        if !words.after.is_empty() {
            x += gap;
            let tw = tail.size().x;
            p.galley(pos2(x, y - tail.size().y / 2.0), tail, ink);
            x += tw;
        }
        if words.menu {
            icons::paint(
                &p,
                Icon::ChevronDown,
                pos2(x + gap + CHEVRON / 2.0, y),
                CHEVRON,
                ink,
            );
        }
        if st.ring {
            focus_ring(&p, rect, t.radius.sm, look);
        }
    }
    let (name, value, menu) = (words.name.to_string(), words.value.to_string(), words.menu);
    resp.widget_info(|| WidgetInfo {
        label: Some(name.clone()),
        current_text_value: Some(value.clone()),
        enabled: active,
        ..WidgetInfo::new(Role::Button)
    });
    ui.ctx().accesskit_node_builder(resp.id, |n| {
        if menu {
            n.set_has_popup(egui::accesskit::HasPopup::Menu);
        }
        n.set_keyboard_shortcut(Keys::from(CardKey::AllowAlways).text());
        if loading {
            n.set_busy();
        }
    });
    if w < natural {
        let full = [words.before, words.mono, words.after]
            .into_iter()
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        crate::ui::widgets::tooltip::show(&resp, &full, None);
    }
    resp
}

/// A soft secondary button with an optional keycap (Deny…, the plan's second action).
fn soft_width(ui: &Ui, look: &Look, label: &str, keys: Option<&Keys>) -> f32 {
    let t = look.tokens();
    let keys_w = keys.map_or(0.0, |k| {
        t.space.sp6 + crate::ui::widgets::chip::keycaps_width(look, ui, k)
    });
    2.0 * t.space.sp12 + look.text_width(ui.ctx(), label, Type::UiMedium) + keys_w
}

fn soft_button(
    ui: &mut Ui,
    look: &Look,
    label: &str,
    keys: Option<&Keys>,
    enabled: bool,
    loading: bool,
) -> Response {
    let t = look.tokens();
    let c = look.colors();
    let pad = t.space.sp12;
    let lead = if loading {
        t.size.fixed.icon + t.space.sp6
    } else {
        0.0
    };
    let w = soft_width(ui, look, label, keys) + lead;
    let active = enabled && !loading;
    let (rect, resp) = allocate(ui, vec2(w, look.size.control), sense(active), None);
    let st = state(ui, &resp, active, None);
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        let ink = if loading {
            paint_soft(&p, look, rect, &crate::ui::widgets::State::default(), true);
            c.text_muted
        } else {
            paint_soft(&p, look, rect, &st, enabled)
        };
        let y = rect.center().y;
        let mut x = rect.left() + pad;
        if loading {
            let s = t.size.fixed.icon;
            icons::paint(&p, Glyph::Spinner, pos2(x + s / 2.0, y), s, ink);
            x += lead;
        }
        let g = look.layout(ui.ctx(), label, Type::UiMedium, ink, Fit::Extend);
        let gw = g.size().x;
        p.galley(pos2(x, y - g.size().y / 2.0), g, ink);
        x += gw;
        if let Some(k) = keys {
            paint_keycaps(ui, &p, look, k, x + t.space.sp6, y, KeycapOn::Surface);
        }
        if st.ring {
            focus_ring(&p, rect, t.radius.sm, look);
        }
    }
    let label = label.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, active, &label));
    if let Some(k) = keys {
        let text = k.text();
        ui.ctx()
            .accesskit_node_builder(resp.id, |n| n.set_keyboard_shortcut(text));
    }
    resp
}

/// "Stop turn": a ghost in `text_muted`, `error` on hover (not red at rest), with no keycap
/// at rest: Esc is in its tooltip and its shortcut (ui-spec.md 5.21).
fn stop_width(ui: &Ui, look: &Look) -> f32 {
    let t = look.tokens();
    2.0 * t.space.sp12
        + t.size.fixed.icon
        + t.space.sp6
        + look.text_width(ui.ctx(), names::STOP_TURN, Type::UiMedium)
}

fn stop_button(ui: &mut Ui, look: &Look, enabled: bool, loading: bool) -> Response {
    let t = look.tokens();
    let c = look.colors();
    let pad = t.space.sp12;
    let w = stop_width(ui, look);
    let active = enabled && !loading;
    let (rect, resp) = allocate(ui, vec2(w, look.size.control), sense(active), None);
    let st = state(ui, &resp, active, None);
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        let r = theme::corner(t.radius.sm);
        if st.pressed {
            p.rect_filled(rect, r, c.pressed);
        } else if st.hovered {
            p.rect_filled(rect, r, c.hover);
        }
        let ink = if !enabled {
            c.text_disabled
        } else if st.hovered || st.pressed {
            c.error
        } else {
            c.text_muted
        };
        let y = rect.center().y;
        // The spinner's slot is kept at the left, so the words stay put while it loads.
        let s = t.size.fixed.icon;
        let mut x = rect.left() + pad;
        if loading {
            icons::paint(&p, Glyph::Spinner, pos2(x + s / 2.0, y), s, ink);
        }
        x += s + t.space.sp6;
        let g = look.layout(ui.ctx(), names::STOP_TURN, Type::UiMedium, ink, Fit::Extend);
        p.galley(pos2(x, y - g.size().y / 2.0), g, ink);
        if st.ring {
            focus_ring(&p, rect, t.radius.sm, look);
        }
    }
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, active, names::STOP_TURN));
    let text = Keys::from(CardKey::Stop).text();
    let resp = resp.on_hover_text(format!("{} ({text})", names::STOP_TURN));
    ui.ctx().accesskit_node_builder(resp.id, |n| {
        n.set_keyboard_shortcut(text);
        if loading {
            n.set_busy();
        }
    });
    resp
}

/// The buttons of the actions rows, in reading order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Primary,
    Scope,
    Secondary,
    Deny,
    Stop,
}

/// Where the buttons go (ui-spec.md 5.21): left to right onto rows of `inner` wide, `gap`
/// apart, a button that does not fit starting the next row; Stop turn at the right of the
/// last row, on a row of its own when it does not fit there or the card is `narrow`. A
/// button wider than a row is cut to it (the scope button never below its minimum).
/// Returns each button's left, row and width, and the number of rows.
fn flow(
    widths: &[(Slot, f32)],
    inner: f32,
    gap: f32,
    narrow: bool,
) -> (Vec<(Slot, f32, usize, f32)>, usize) {
    let mut out = Vec::with_capacity(widths.len());
    let (mut x, mut row) = (0.0_f32, 0_usize);
    for &(slot, w) in widths {
        if slot == Slot::Stop {
            let alone = (narrow && row == 0) || (x > 0.0 && x + w > inner);
            if alone {
                row += 1;
            }
            out.push((slot, (inner - w).max(0.0), row, w.min(inner)));
            continue;
        }
        if x > 0.0 && x + w > inner {
            row += 1;
            x = 0.0;
        }
        let min = if slot == Slot::Scope {
            SCOPE_MIN_W
        } else {
            0.0
        };
        let w = w.min(inner.max(min));
        out.push((slot, x, row, w));
        x += w + gap;
    }
    (out, row + 1)
}

/// The actions rows of an approval or plan card, or its deny form. Returns what was chosen.
fn actions(
    ui: &mut Ui,
    look: &Look,
    props: &CardProps<'_>,
    st: &mut CardState,
    buttons: &Actions<'_>,
    scopes: Option<&Scopes>,
) -> Option<Choice> {
    let t = look.tokens();
    let w = ui.available_width();
    let narrow = w < t.layout.approval_wrap_below;
    let pad = t.space.sp12;
    let enabled = props.enabled && st.chosen.is_none();
    let loading = |c: Choice| st.chosen == Some(c);
    let mut chosen = None;
    if st.deny {
        let (rect, _) = ui.allocate_exact_size(vec2(w, ACTIONS_H), Sense::hover());
        let mut first = ui.new_child(
            UiBuilder::new()
                .max_rect(rect.shrink2(vec2(pad, 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        first.spacing_mut().item_spacing.x = t.space.sp8;
        // The deny form, in place of the actions.
        let deny_w = Button::new(buttons.deny_form).width(&first);
        let cancel_w = Button::new("Cancel").ghost().width(&first);
        let field_w = (first.available_width() - deny_w - cancel_w - 2.0 * t.space.sp8).max(0.0);
        let note_id = Id::unique(("low-deny-note", st.request.map_or(0, |r| r.0)));
        let field_focused = first.memory(|m| m.has_focus(note_id));
        if field_focused && take_key(first.ctx(), Modifiers::NONE, Key::Escape) {
            st.deny = false;
            return None;
        }
        let mut field = None;
        first.allocate_ui_with_layout(
            vec2(field_w, look.size.input),
            Layout::top_down(Align::Min),
            |ui| {
                let r = ui.add(
                    TextField::new(&mut st.note, buttons.note_name)
                        .placeholder(buttons.note_placeholder)
                        .id(note_id)
                        .enabled(enabled),
                );
                field = Some(r);
            },
        );
        if std::mem::take(&mut st.focus_note) {
            first.memory_mut(|m| m.request_focus(note_id));
        }
        let entered = field
            .as_ref()
            .is_some_and(|r| r.lost_focus() && first.input(|i| i.key_pressed(Key::Enter)));
        let deny = first.add(
            Button::new(buttons.deny_form)
                .loading(loading(Choice::Deny))
                .enabled(enabled),
        );
        if (deny.clicked() || entered) && enabled {
            chosen = Some(Choice::Deny);
        }
        if first
            .add(Button::new("Cancel").ghost().enabled(enabled))
            .clicked()
        {
            st.deny = false;
        }
        return chosen;
    }
    // The scope button's words and menu, when the request offers a scope beyond once.
    let scope = scopes.and_then(|sc| sc.button(props.project_rules));
    let secondary_keys = Keys::from(CardKey::AllowAlways);
    let words = scope.as_ref().map(|b| Words {
        before: &b.lead,
        mono: &b.mono,
        after: &b.trail,
        name: b.name,
        value: &b.value,
        menu: b.menu.len() > 1,
    });
    let mut widths = vec![(
        Slot::Primary,
        Button::new(buttons.primary)
            .primary()
            .keycap(CardKey::AllowOnce)
            .loading(loading(buttons.primary_choice))
            .width(ui),
    )];
    if let Some(words) = &words {
        widths.push((Slot::Scope, words_width(ui, look, words)));
    } else if !buttons.always {
        let w = soft_width(ui, look, buttons.secondary, Some(&secondary_keys));
        widths.push((Slot::Secondary, w + t.size.fixed.icon + t.space.sp6));
    }
    widths.push((Slot::Deny, soft_width(ui, look, buttons.deny, None)));
    widths.push((Slot::Stop, stop_width(ui, look)));
    let inner = (w - 2.0 * pad).max(0.0);
    let (placed, rows) = flow(&widths, inner, t.space.sp8, narrow);
    let (area, _) = ui.allocate_exact_size(vec2(w, rows as f32 * ACTIONS_H), Sense::hover());
    for (slot, x, row, bw) in placed {
        let r = Rect::from_min_size(
            pos2(area.left() + pad + x, area.top() + row as f32 * ACTIONS_H),
            vec2(bw, ACTIONS_H),
        );
        let mut cell = ui.new_child(
            UiBuilder::new()
                .max_rect(r)
                .layout(Layout::left_to_right(Align::Center)),
        );
        match slot {
            Slot::Primary => {
                let b = cell.add(
                    Button::new(buttons.primary)
                        .primary()
                        .keycap(CardKey::AllowOnce)
                        .loading(loading(buttons.primary_choice))
                        .enabled(enabled),
                );
                if b.clicked() {
                    chosen = Some(buttons.primary_choice);
                }
            }
            Slot::Scope => {
                let (Some(words), Some(b)) = (&words, &scope) else {
                    continue;
                };
                let loading_any = b.menu.iter().any(|(_, c)| loading(*c));
                let resp = words_button(&mut cell, look, words, enabled, loading_any, bw);
                if b.menu.len() > 1 {
                    let entries: Vec<MenuEntry> = b
                        .menu
                        .iter()
                        .map(|(label, _)| MenuEntry::item(label.clone()))
                        .collect();
                    if let Some(k) = Menu::new(&entries)
                        .name(b.name)
                        .above()
                        .show(&mut cell, &resp)
                    {
                        chosen = b.menu.get(k).map(|(_, c)| *c);
                    }
                } else if resp.clicked() {
                    chosen = b.menu.first().map(|(_, c)| *c);
                }
            }
            Slot::Secondary => {
                let resp = soft_button(
                    &mut cell,
                    look,
                    buttons.secondary,
                    Some(&secondary_keys),
                    enabled,
                    loading(buttons.secondary_choice),
                );
                if resp.clicked() {
                    chosen = Some(buttons.secondary_choice);
                }
            }
            Slot::Deny => {
                let resp = soft_button(&mut cell, look, buttons.deny, None, enabled, false);
                if resp.clicked() {
                    st.deny = true;
                    st.focus_note = true;
                }
                let _ = resp.accessible_name(buttons.deny_name);
            }
            Slot::Stop => {
                if stop_button(&mut cell, look, enabled, loading(Choice::Stop)).clicked() {
                    chosen = Some(Choice::Stop);
                }
            }
        }
    }
    chosen
}

/// The scope button of an approval: its words (lead, mono, trail), name and value, and its
/// menu (what each line sends).
struct ScopeButton {
    lead: String,
    mono: String,
    trail: String,
    name: &'static str,
    value: String,
    menu: Vec<(String, Choice)>,
}

/// The scopes an approval offers, in words (plan-frontier 3.1.2, ui-spec.md 5.21; the
/// words are the Mac's `ApprovalScopes`): the button names the default "for this session"
/// scope, its menu lists exactly the request's `scopes`. "Always allow" is not a label any
/// more: every grant says how long it lasts. A request from an older host carries no
/// scopes: its suggested rule (or none) stands for "this pattern".
struct Scopes {
    /// What the request offers, `once` included.
    offered: Vec<ApprovalScope>,
    /// The rules "this pattern" grants: one per segment of a compound command.
    rules: Vec<String>,
    /// The tool's verb, the title's first word: `bash`, `edit`, `mcp`.
    verb: String,
    /// From an older host, which sends no scopes.
    legacy: bool,
}

impl Scopes {
    fn of(r: &ApprovalRequest) -> Scopes {
        let rules = if r.rules.is_empty() {
            r.suggested_rule.iter().cloned().collect()
        } else {
            r.rules.clone()
        };
        let legacy = r.scopes.is_empty();
        let offered = if !legacy {
            r.scopes.clone()
        } else if rules.is_empty() {
            vec![ApprovalScope::Once, ApprovalScope::Rule]
        } else {
            vec![
                ApprovalScope::Once,
                ApprovalScope::Rule,
                ApprovalScope::Project,
            ]
        };
        let verb = r.title.split_whitespace().next().unwrap_or("").to_string();
        Scopes {
            offered,
            rules,
            verb,
            legacy,
        }
    }

    fn offers_rule(&self) -> bool {
        self.offered.contains(&ApprovalScope::Rule) && (!self.rules.is_empty() || self.legacy)
    }

    fn offers_tool(&self) -> bool {
        self.offered.contains(&ApprovalScope::Tool)
    }

    fn offers_project(&self, project_rules: bool) -> bool {
        project_rules && self.offered.contains(&ApprovalScope::Project) && !self.rules.is_empty()
    }

    /// The default "for this session" scope (Mod+Shift+Enter, A): this pattern, else the
    /// tool; `None` when only once is offered.
    fn default(&self) -> Option<Choice> {
        if self.offers_rule() {
            Some(Choice::AllowSession)
        } else if self.offers_tool() {
            Some(Choice::AllowTool)
        } else {
            None
        }
    }

    /// What a rule is about, without its tool and wildcard: `bash(cargo test*)` gives
    /// "cargo test", `edit(tests/*)` gives "tests/".
    fn subject(rule: &str) -> String {
        rule.split_once('(')
            .and_then(|(_, r)| r.strip_suffix(')'))
            .map_or(rule, |inner| inner.trim_end_matches('*'))
            .trim()
            .to_string()
    }

    /// The whole tool, in words: "Every bash command, this session" in the menu, "Allow
    /// every bash command this session" on the button.
    fn tool_words(&self, sentence: bool) -> String {
        let what = match self.verb.as_str() {
            "bash" => "bash command".to_string(),
            "edit" | "write" => "edit".to_string(),
            "" => "call".to_string(),
            v => format!("{v} call"),
        };
        if sentence {
            format!("Allow every {what} this session")
        } else {
            format!("Every {what}, this session")
        }
    }

    /// The button, or none when only once is offered.
    fn button(&self, project_rules: bool) -> Option<ScopeButton> {
        let mut menu = Vec::new();
        if self.offers_rule() {
            let label = if self.rules.is_empty() {
                "For this session".to_string()
            } else {
                format!("This pattern: {}", self.rules.join(", "))
            };
            menu.push((label, Choice::AllowSession));
        }
        if self.offers_tool() {
            menu.push((self.tool_words(false), Choice::AllowTool));
        }
        if self.offers_project(project_rules) {
            menu.push((
                "This pattern, for this project · saved to .low/settings.toml".to_string(),
                Choice::AllowProject,
            ));
        }
        if menu.is_empty() {
            return None;
        }
        let subjects = || {
            self.rules
                .iter()
                .map(|r| Scopes::subject(r))
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (lead, mono, trail) = if !self.offers_rule() && !self.offers_tool() {
            // Only the project's pattern is offered.
            (
                "Allow".to_string(),
                subjects(),
                "for this project".to_string(),
            )
        } else if self.offers_rule() {
            let subject = subjects();
            if let Some(words) = format::session_grant(&self.rules) {
                // Leaving the sandbox, one exact command, a folder to read.
                words
            } else if subject.is_empty() {
                (
                    "Allow for this session".to_string(),
                    String::new(),
                    String::new(),
                )
            } else if matches!(self.verb.as_str(), "edit" | "write") {
                (
                    "Allow edits in".to_string(),
                    subject,
                    "for this session".to_string(),
                )
            } else {
                ("Allow".to_string(), subject, "for this session".to_string())
            }
        } else {
            (self.tool_words(true), String::new(), String::new())
        };
        // One name whatever the scope (8.3); an older host's grant says its rule, the
        // scopes of 3.1.2 say their words.
        let value = if self.legacy && !self.rules.is_empty() {
            self.rules.join(", ")
        } else {
            [lead.as_str(), mono.as_str(), trail.as_str()]
                .into_iter()
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let name = names::ALLOW_FOR_SESSION;
        Some(ScopeButton {
            lead,
            mono,
            trail,
            name,
            value,
            menu,
        })
    }
}

/// Why an approval can only be allowed once ("Asked every time: runs as administrator"),
/// in `small` `text_muted` under the header.
fn why_line(ui: &mut Ui, look: &Look, text: &str) {
    from_line(ui, look, text);
}

/// The words of an approval or plan card's actions.
struct Actions<'a> {
    primary: &'a str,
    primary_choice: Choice,
    /// The session button with its scope and menu (approvals), else `secondary`.
    always: bool,
    secondary: &'a str,
    secondary_choice: Choice,
    deny: &'a str,
    deny_name: &'a str,
    deny_form: &'a str,
    note_name: &'a str,
    note_placeholder: &'a str,
}

const APPROVAL_ACTIONS: Actions<'static> = Actions {
    primary: names::ALLOW_ONCE,
    primary_choice: Choice::AllowOnce,
    always: true,
    secondary: names::ALLOW_FOR_SESSION,
    secondary_choice: Choice::AllowSession,
    deny: "Deny…",
    deny_name: names::DENY,
    deny_form: names::DENY,
    note_name: "What should LOW do instead?",
    note_placeholder: "What should LOW do instead? Optional.",
};

const PLAN_ACTIONS: Actions<'static> = Actions {
    primary: "Approve and allow edits",
    primary_choice: Choice::AllowSession,
    always: false,
    secondary: "Approve, ask before each edit",
    secondary_choice: Choice::AllowOnce,
    deny: "Keep planning…",
    deny_name: "Keep planning",
    deny_form: "Keep planning",
    note_name: "What should change?",
    note_placeholder: "What should change?",
};

fn approval_card(
    ui: &mut Ui,
    props: &CardProps<'_>,
    r: &ApprovalRequest,
    card: &Response,
    st: &mut CardState,
    sink: &dyn OpSink,
) -> Response {
    let ctx = ui.ctx().clone();
    let look = look(ui);
    let c = look.colors();
    let on_card = card_focused(&ctx, card, st.rect);
    let scopes = Scopes::of(r);
    let mut chosen = approval_keys(&ctx, props, on_card, st);
    // "Always" is the default scope, and there is none when only "once" is offered; T
    // takes the whole tool when it is offered.
    chosen = match chosen {
        Some(Choice::AllowSession) => scopes.default(),
        Some(Choice::AllowTool) => scopes.offers_tool().then_some(Choice::AllowTool),
        other => other,
    };
    if chosen.is_none() && st.chosen.is_none() && esc_stops(&ctx, props, on_card) {
        chosen = Some(Choice::Stop);
    }
    let (before, mono, after) = match format::mcp_server(&r.title) {
        // "MCP tool · github", the server in the mono font (ui-spec.md 5.21, wave five).
        Some(server) if r.kind == ToolKind::Mcp => {
            ("MCP tool · ".to_string(), server.to_string(), String::new())
        }
        // A labelled command asks in the model's words: "Run the parser tests?"
        _ => match format::label_question(r.label.as_deref()) {
            Some(q) => (q, String::new(), String::new()),
            None => question(&r.title),
        },
    };
    let from = format::approval_from(r);
    let lines = (r.preview_kind == PreviewKind::Diff)
        .then(|| r.preview.as_deref().map(counts))
        .flatten();
    let more = more_waiting(props.state);
    let resp = shell(ui, &look, |ui| {
        if let Some(from) = &from {
            st.from |= from_link(ui, &look, from);
        }
        st.next |= header(
            ui,
            &look,
            Icon::Shield,
            c.warning,
            (&before, &mono, &after),
            lines,
            more,
        );
        if let Some(why) = r.why.as_deref().filter(|w| !w.is_empty()) {
            why_line(ui, &look, why);
        }
        rule(ui, &look);
        risks(ui, &look, &r.risk);
        preview(ui, &look, props, r);
        rule(ui, &look);
        actions(ui, &look, props, st, &APPROVAL_ACTIONS, Some(&scopes))
    });
    if let Some(choice) = resp.inner.or(chosen)
        && st.chosen.is_none()
    {
        decide(r, choice, &st.note, sink);
        st.chosen = Some(choice);
    }
    resp.response
}

fn plan_card(
    ui: &mut Ui,
    props: &CardProps<'_>,
    r: &ApprovalRequest,
    card: &Response,
    st: &mut CardState,
    sink: &dyn OpSink,
) -> Response {
    let ctx = ui.ctx().clone();
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let on_card = card_focused(&ctx, card, st.rect);
    // The plan's keys: Mod+Enter approves and allows edits, Mod+Shift+Enter approves and
    // asks before each edit, Mod+Shift+Backspace keeps planning.
    let mut chosen = None;
    if st.chosen.is_none() && props.enabled && keys_free(&ctx) && !props.typing(&ctx) {
        let key = |k: CardKey| {
            let s = k.shortcut();
            take_key(&ctx, s.modifiers, s.logical_key)
        };
        if key(CardKey::AllowAlways) {
            chosen = Some(Choice::AllowOnce);
        } else if key(CardKey::AllowOnce) {
            chosen = Some(Choice::AllowSession);
        } else if key(CardKey::Deny) {
            st.deny = true;
            st.focus_note = true;
        }
    }
    if chosen.is_none() && st.chosen.is_none() && esc_stops(&ctx, props, on_card) {
        chosen = Some(Choice::Stop);
    }
    let more = more_waiting(props.state);
    let plan = r.preview.as_deref().unwrap_or("");
    let resp = shell(ui, &look, |ui| {
        st.next |= header(
            ui,
            &look,
            Icon::Plan,
            c.accent,
            ("Plan ready", "", ""),
            None,
            more,
        );
        rule(ui, &look);
        let max_h = (props.transcript_height / 2.0).max(look.line(Type::Body));
        let w = ui.available_width();
        let pad = t.space.sp12;
        ui.add_space(t.space.sp8);
        let area = egui::ScrollArea::vertical()
            .id_salt(("low-plan", r.id.0))
            .max_height(max_h)
            .auto_shrink([false, true]);
        crate::ui::widgets::scroll::show(ui, area, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(w, 0.0), Sense::hover());
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(Rect::from_min_size(
                        pos2(rect.left() + pad, rect.top()),
                        vec2(w - 2.0 * pad, f32::INFINITY),
                    ))
                    .layout(Layout::top_down(Align::Min)),
            );
            st.open = st.open.take().or(plan_text(&mut child, &look, plan));
            let used = child.min_rect().height();
            ui.allocate_exact_size(vec2(w, used), Sense::hover());
        });
        ui.add_space(t.space.sp8);
        rule(ui, &look);
        actions(ui, &look, props, st, &PLAN_ACTIONS, None)
    });
    if let Some(choice) = resp.inner.or(chosen)
        && st.chosen.is_none()
    {
        decide(r, choice, &st.note, sink);
        st.chosen = Some(choice);
    }
    resp.response
}

/// A plan in markdown, drawn by the transcript's renderer (`md`): headings, lists, code
/// blocks with their Copy button, tables and quotes. Returns the path of a file link or
/// `path:line` chip clicked this frame.
fn plan_text(ui: &mut Ui, look: &Look, text: &str) -> Option<String> {
    let w = ui.available_width();
    let blocks = markdown::parse(text);
    let params = md::MdParams {
        width: w,
        streaming: false,
        wrap_code: false,
    };
    let l = md::layout(ui.ctx(), look, &blocks, params, &|_| true);
    let (rect, _) = ui.allocate_exact_size(vec2(w, l.height), Sense::hover());
    let mut outs = Vec::new();
    let id = ui.unique_id().with("plan-md");
    md::paint(ui, rect.min, &l, id, &|_| false, &mut outs);
    let mut open = None;
    for o in outs {
        match o {
            md::MdOutcome::CopyCode(_, code) => ui.ctx().copy_text(code),
            md::MdOutcome::Ref(r) if r.kind == markdown::RefKind::Path => {
                let (path, _) = markdown::split_lines(&r.target);
                open = Some(path.to_string());
            }
            _ => {}
        }
    }
    open
}

/// An option of a question: a secondary button across the card, 32 high, its digit in a
/// keycap before the label.
fn option_button(
    ui: &mut Ui,
    look: &Look,
    n: usize,
    label: &str,
    enabled: bool,
    loading: bool,
) -> Response {
    let t = look.tokens();
    let w = ui.available_width();
    let active = enabled && !loading;
    let (rect, resp) = allocate(ui, vec2(w, OPTION_H), sense(active), None);
    let st = state(ui, &resp, active, None);
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        let ink = if loading {
            paint_secondary(&p, look, rect, &crate::ui::widgets::State::default(), true);
            look.colors().text_muted
        } else {
            paint_secondary(&p, look, rect, &st, enabled)
        };
        let y = rect.center().y;
        let mut x = rect.left() + t.space.sp12;
        if loading {
            let s = t.size.fixed.icon;
            icons::paint(&p, Glyph::Spinner, pos2(x + s / 2.0, y), s, ink);
            x += s + t.space.sp6;
        }
        let keys = Keys::words(&[&n.to_string()]);
        x += paint_keycaps(ui, &p, look, &keys, x, y, KeycapOn::Surface) + t.space.sp6;
        let room = (rect.right() - t.space.sp12 - x).max(0.0);
        let g = layout_format(
            ui.ctx(),
            label.to_string(),
            look.format(Type::UiMedium, ink),
            Fit::Truncate(room),
        );
        p.galley(pos2(x, y - g.size().y / 2.0), g, ink);
        if st.ring {
            focus_ring(&p, rect, t.radius.sm, look);
        }
    }
    let name = names::fill(
        names::QUESTION_OPTION,
        &[("n", &n.to_string()), ("option", label)],
    );
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, active, &name));
    resp
}

#[allow(clippy::too_many_arguments)]
fn question_card(
    ui: &mut Ui,
    props: &CardProps<'_>,
    q: &AskRequest,
    card: &Response,
    st: &mut CardState,
    sink: &dyn OpSink,
    out: &mut Vec<CardAction>,
) -> Response {
    let ctx = ui.ctx().clone();
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let on_card = card_focused(&ctx, card, st.rect);
    let mut chosen = None;
    if st.chosen.is_none() && props.enabled && keys_free(&ctx) {
        // An option's digit, with focus on the card or an empty composer.
        if (on_card || !props.composer_text) && !ctx.text_edit_focused() {
            for (k, key) in DIGITS.iter().enumerate().take(q.options.len()) {
                if take_key(&ctx, Modifiers::NONE, *key) {
                    chosen = Some(Choice::Option(k));
                    break;
                }
            }
        }
        if chosen.is_none() && esc_stops(&ctx, props, on_card) {
            chosen = Some(Choice::Stop);
        }
    }
    let more = more_waiting(props.state);
    let resp = shell(ui, &look, |ui| {
        st.next |= header(
            ui,
            &look,
            Icon::Question,
            c.accent,
            ("LOW asks", "", ""),
            None,
            more,
        );
        rule(ui, &look);
        let w = ui.available_width();
        let pad = t.space.sp12;
        ui.add_space(t.space.sp12);
        let g = look.layout(
            ui.ctx(),
            q.question.as_str(),
            Type::Body,
            c.text,
            Fit::Wrap(w - 2.0 * pad),
        );
        let (rect, resp) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
        ui.painter()
            .galley(pos2(rect.left() + pad, rect.top()), g, c.text);
        let text = q.question.clone();
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
        ui.add_space(t.space.sp12);
        let mut picked = None;
        let enabled = props.enabled && st.chosen.is_none();
        let (area, _) = ui.allocate_exact_size(vec2(w, 0.0), Sense::hover());
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_size(
                    pos2(area.left() + pad, area.top()),
                    vec2(w - 2.0 * pad, f32::INFINITY),
                ))
                .layout(Layout::top_down(Align::Min)),
        );
        child.spacing_mut().item_spacing.y = t.space.sp6;
        for (k, option) in q.options.iter().enumerate().take(DIGITS.len()) {
            let loading = st.chosen == Some(Choice::Option(k));
            if option_button(&mut child, &look, k + 1, option, enabled, loading).clicked() {
                picked = Some(Choice::Option(k));
            }
        }
        let hint = look.layout(
            child.ctx(),
            "Or type an answer below.",
            Type::Small,
            c.text_muted,
            Fit::Extend,
        );
        let (r, resp) =
            child.allocate_exact_size(vec2(child.available_width(), hint.size().y), Sense::hover());
        child.painter().galley(r.min, hint, c.text_muted);
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, "Or type an answer below."));
        let used = child.min_rect().height();
        ui.allocate_exact_size(vec2(w, used), Sense::hover());
        ui.add_space(t.space.sp12);
        picked
    });
    if let Some(choice) = resp.inner.or(chosen)
        && st.chosen.is_none()
    {
        match choice {
            Choice::Option(k) => {
                sink.send(Op::AskAnswer {
                    request: q.id,
                    answer: q.options[k].clone(),
                });
                out.push(CardAction::Answered(q.id));
                st.chosen = Some(choice);
            }
            Choice::Stop => {
                sink.send(Op::Interrupt);
                st.chosen = Some(choice);
            }
            _ => {}
        }
    }
    resp.response
}

/// The digits that pick a question's options.
const DIGITS: [Key; 9] = [
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_follows_the_title() {
        let q = |t: &str| {
            let (a, b, c) = question(t);
            format!("{a}[{b}]{c}")
        };
        assert_eq!(
            q("edit tests/parser.rs"),
            "Allow edit to [tests/parser.rs]?"
        );
        assert_eq!(q("write notes.txt"), "Allow writing [notes.txt]?");
        assert_eq!(q("bash cargo test parser"), "Allow this command?[]");
        assert_eq!(
            q("fetch https://docs.rs/egui/latest?x=1"),
            "Allow fetching from [docs.rs]?"
        );
        assert_eq!(q("mcp_search the web"), "Allow [mcp_search the web]?");
    }

    #[test]
    fn keys_are_words_one_keycap_per_key() {
        let mac = egui::os::OperatingSystem::Mac;
        assert_eq!(
            Keys::of_os(CardKey::AllowOnce.shortcut(), mac).text(),
            "Cmd+Enter"
        );
        let nix = egui::os::OperatingSystem::Nix;
        assert_eq!(
            Keys::of_os(CardKey::Deny.shortcut(), nix).text(),
            "Ctrl+Shift+Backspace"
        );
        assert_eq!(Keys::from(CardKey::Stop).text(), "Esc");
    }

    #[test]
    fn edits_count_their_lines() {
        let diff = "@@ -1,2 +1,3 @@\n a\n-b\n+c\n+d\n";
        assert_eq!(counts(diff), (2, 1));
    }
}
