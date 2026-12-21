//! The sub-agent sheet (ui-spec.md 6.18; the plan for seamless history, 5.3 and 5.4): one
//! sub-agent's conversation, as it runs or as it ended, LOW's own modal over the `scrim`.
//!
//! - The sheet is `min(layout.agent_sheet_w, window − 64)` by `min(layout.agent_sheet_h,
//!   window − 64)` (`window − 32` below 640 wide), radius `r.xl`, the `modal` shadow. Head
//!   and foot on `overlay`, the body on `background`, as in the chat.
//! - The head (60): the status glyph, the task in `heading` (cut with an ellipsis, its
//!   tooltip the whole of it), the chip ([`SheetChip`]: words as well as colour); when its
//!   turn has other sub-agents, "Previous sub-agent", "2 of 4", "Next sub-agent"; the close.
//!   Its second line is [`SheetHead::line`].
//! - The body: the chat's own [`Transcript`] as a guest over the sub-agent's state (no
//!   composer, no approval card, no gutter handles, no Rewind, Fork, Quote or reference
//!   items, never the new-session state), or the words of
//!   [`low_view::agents::sheet_notice`]: queued, never started, its log gone. Three skeleton
//!   blocks from 150 ms while its state is on its way.
//! - The strip (36), while one of its requests waits: what it asks and "Review in chat".
//!   The sheet never answers a request.
//! - The foot (44): while it runs the working indicator and what it does, else its glyph
//!   and totals; "Stop this sub-agent" while live, "Show in chat", "Open log" (its menu:
//!   "Reveal in Finder", "Copy path"; in a `more` menu below 560 wide).
//!
//! The shell runs `low_core::subagent::watch` on the runtime and builds the sub-agent's
//! state there (`effects.rs`); the answer comes back as an [`AgentSource`] for the ticket
//! of the [`WatchRequest`] the sheet asked with. A live one's events arrive through an
//! [`AgentFeed`], drawn at most `stream_fps` times a second. Keys anywhere in it: Esc
//! closes, `[` and `]` go to the turn's other sub-agents, `s`, `c` and `l` stop it, show it
//! in the chat and open its log (`low_view::keymap::local`). Esc, a click on the scrim, a
//! session switch, the palette and a rewind that takes the sub-agent away close it, and the
//! focus returns to what had it. A finished sub-agent's sheet asks for no frame.

use super::transcript::{Action, Settings, Transcript};
use crate::bus::AgentFeed;
use crate::ui::a11y::{self, names};
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::motion::Motion;
use crate::ui::theme::{self, Elevation, Fit, Look, Type, look_of};
use crate::ui::widgets::{Button, Chip, IconButton, Menu, MenuEntry, MenuItem, Skeleton, tooltip};
use egui::{
    Align, Color32, Context, Id, Layout, Margin, Modal, Rect, Role, Sense, Stroke, Ui, UiBuilder,
    WidgetInfo, pos2, vec2,
};
use low_types::{AgentNode, AgentStatus, RequestId, SessionId};
use low_view::AppState;
use low_view::agents::{self as model, SheetChip, SheetHead};
use low_view::keymap::{Chord, Platform, local};
use low_view::motion::{Cause, Curve};
use low_view::words;
use std::sync::atomic::{AtomicU64, Ordering};

/// The head's, the strip's and the foot's heights.
const HEAD_H: f32 = 60.0;
const STRIP_H: f32 = 36.0;
const FOOT_H: f32 = 44.0;
/// Below this width the foot's "Open log" is in a `more` menu.
const FOOT_NARROW: f32 = 560.0;
/// Its state on its way: the skeleton shows from this long after it was asked for, and
/// three blocks of it.
const SKELETON_BLOCKS: usize = 3;
/// A live sub-agent whose watch found nothing yet (its engine starts) is asked again after
/// this long.
const RETRY_S: f64 = 0.5;

/// Tickets of the watches asked for, one series for every sheet: an answer to an earlier
/// one, or another sheet's, is left aside.
static TICKETS: AtomicU64 = AtomicU64::new(1);
/// How many sheets opened: each one's arrival is its own motion.
static OPENS: AtomicU64 = AtomicU64::new(0);

/// What the sheet's body is made from: the answer to a watch
/// (`low_core::subagent::watch`), its state built off the UI thread.
pub enum AgentSource {
    /// It runs: its state now (what streams included), and its events from then on.
    Live(Box<AppState>, AgentFeed),
    /// It ended: its conversation, read from its log.
    Saved(Box<AppState>),
    /// Queued, or never started: it has no log yet.
    NotStarted,
    /// Its log is gone.
    Missing,
}

impl std::fmt::Debug for AgentSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            AgentSource::Live(..) => "Live",
            AgentSource::Saved(_) => "Saved",
            AgentSource::NotStarted => "NotStarted",
            AgentSource::Missing => "Missing",
        })
    }
}

/// What the sheet asks the shell to watch: the sub-agent's node as the parent knows it, and
/// the ticket its answer carries.
#[derive(Clone, Debug, PartialEq)]
pub struct WatchRequest {
    pub call: String,
    pub ticket: u64,
    pub node: AgentNode,
}

/// What the sheet asks of the session view.
#[derive(Clone, Debug, PartialEq)]
pub enum SheetAction {
    /// Esc, the scrim, the close button.
    Close,
    /// "Stop this sub-agent" (or `s`): no confirmation; the turn goes on.
    Stop(String),
    /// "Show in chat" (or `c`): the sheet closes and the chat scrolls to its line.
    ShowInChat(String),
    /// "Review in chat" on the strip: the sheet closes, the request comes to the front of
    /// the card's queue and the chat scrolls to the sub-agent's line.
    ReviewInChat { request: RequestId, call: String },
    /// "Open log" (or `l`): its log with the system's program for it.
    OpenLog(String),
    /// "Reveal in Finder": the folder that holds its log.
    RevealLog(String),
    /// "Copy path".
    Copy(String),
    /// `‹` `›` (or `[` `]`): another sub-agent of the turn, in the same sheet.
    Go(String),
    /// What its transcript asked that the sheet carries out ([`carried_out`]).
    Transcript(Action),
}

/// Whether the sheet carries out an action of its guest transcript: opening files, links
/// and logs. Copying, text selection and opening and closing rows happen in the transcript
/// itself; nothing that changes a conversation or writes in the composer (a rewind, a
/// fork, a quote, a reference, a suggestion) and no other sheet.
pub fn carried_out(a: &Action) -> bool {
    matches!(
        a,
        Action::OpenFile(_) | Action::RevealFile(_) | Action::OpenLog(_)
    )
}

/// What the session view gives the sheet each frame.
#[derive(Clone, Copy, Debug)]
pub struct SheetProps {
    /// The chat's transcript settings (tool steps, wrap code); the sheet's column is never
    /// the wide one.
    pub settings: Settings,
    /// The app's clock, in Unix milliseconds (its times count on it, as the chat's do).
    pub now_ms: u64,
    /// Low-memory mode.
    pub low_memory: bool,
}

/// The sub-agent's conversation, as the sheet holds it.
struct Shown {
    state: AppState,
    transcript: Transcript,
    /// Its events while it runs; `None` once read from its log.
    live: Option<AgentFeed>,
}

/// What the body shows.
enum Body {
    /// Nothing asked for yet: it is queued or never started, or it is asked again at
    /// `retry` (egui seconds).
    Waiting {
        retry: Option<f64>,
    },
    /// Asked for with `ticket` at `since` (egui seconds).
    Asked {
        ticket: u64,
        since: f64,
    },
    Shown(Box<Shown>),
    /// The watch found no log: it never started (or ran before logs were kept).
    NotStarted,
    /// Its log is gone.
    Missing,
}

/// The sheet while it is open.
pub struct AgentSheet {
    /// Its sub-agent's `task` call.
    call: String,
    body: Body,
    /// The watch to ask for, until the shell takes it ([`AgentSheet::take_watch`]).
    want: Option<WatchRequest>,
    /// What had the focus when it opened: it gets it back.
    opener: Option<Id>,
    /// The list takes the focus once it is drawn (on opening, and after `‹` `›`).
    focus_list: bool,
    /// Its arrival's motion, and how many times its content changed (each change
    /// cross-fades in).
    opens: u64,
    shows: u32,
    /// The node's status last drawn, and how many times it changed (the chip's and the
    /// glyph's pop).
    status: Option<AgentStatus>,
    changes: u32,
    /// It was seen live while open: its end is said once.
    seen_live: bool,
    said_end: bool,
}

/// The modal's id (its area, its layer, its dialog node).
fn sheet_id() -> Id {
    Id::unique("low-agent-sheet")
}

/// Where the Agents tab leaves a sub-agent to open for a session ("Open transcript", `T`, a
/// double-click), until the session's view takes it.
fn asked_id(session: &SessionId) -> Id {
    Id::unique(("low-agent-sheet-asked", session.0.as_str()))
}

/// Ask the session's view to open a sub-agent's transcript on its next frame (the Agents
/// tab is drawn beside the chat, which owns the sheet).
pub fn ask_open(ctx: &Context, session: &SessionId, call: &str) {
    ctx.data_mut(|d| d.insert_temp(asked_id(session), call.to_string()));
    ctx.request_repaint();
}

/// The sub-agent the Agents tab asked to open for this session, once.
pub fn take_asked(ctx: &Context, session: &SessionId) -> Option<String> {
    ctx.data_mut(|d| d.remove_temp::<String>(asked_id(session)))
}

/// Take a key of `low_view::keymap::local` pressed this frame, without modifiers.
pub fn take_local(ctx: &Context, chord: Chord) -> bool {
    let platform = Platform::current();
    ctx.input_mut(|i| {
        let mut hit = false;
        i.events.retain(|e| {
            let is = matches!(e, egui::Event::Key { key, pressed: true, modifiers, .. }
                if !modifiers.ctrl && !modifiers.command && !modifiers.alt && !modifiers.mac_cmd
                    && crate::ui::palette::chord_of(*key, egui::Modifiers::NONE, platform) == Some(chord));
            hit |= is;
            !is
        });
        hit
    })
}

impl AgentSheet {
    /// Open on the sub-agent of `call`: its watch is asked for at once unless it is queued
    /// or never started.
    pub fn new(ctx: &Context, call: &str) -> AgentSheet {
        AgentSheet {
            call: call.to_string(),
            body: Body::Waiting { retry: None },
            want: None,
            opener: ctx.memory(|m| m.focused()),
            focus_list: true,
            opens: OPENS.fetch_add(1, Ordering::Relaxed),
            shows: 0,
            status: None,
            changes: 0,
            seen_live: false,
            said_end: false,
        }
    }

    /// Its sub-agent's `task` call.
    pub fn call(&self) -> &str {
        &self.call
    }

    /// What had the focus when it opened.
    pub fn opener(&self) -> Option<Id> {
        self.opener
    }

    /// The watch the sheet waits for, once: the shell runs it.
    pub fn take_watch(&mut self) -> Option<WatchRequest> {
        self.want.take()
    }

    /// The sub-agent's state, once it arrived.
    pub fn guest(&self) -> Option<&AppState> {
        match &self.body {
            Body::Shown(s) => Some(&s.state),
            _ => None,
        }
    }

    /// Its transcript, once its state arrived.
    pub fn transcript(&self) -> Option<&Transcript> {
        match &self.body {
            Body::Shown(s) => Some(&s.transcript),
            _ => None,
        }
    }

    /// Its events arrive as it runs.
    pub fn is_live(&self) -> bool {
        matches!(&self.body, Body::Shown(s) if s.live.is_some())
    }

    /// The watch asked for has not answered yet.
    pub fn is_waiting(&self) -> bool {
        matches!(self.body, Body::Asked { .. })
    }

    /// Its watch answered: a transcript, or the words in its place.
    pub fn answered(&self) -> bool {
        matches!(self.body, Body::Shown(_) | Body::NotStarted | Body::Missing)
    }

    /// The answer to a watch. `false` when it is not for the watch asked last (an earlier
    /// sub-agent's, or one asked again since): it is dropped, and with a live one's feed its
    /// subscription ends.
    pub fn opened(&mut self, ticket: u64, source: AgentSource) -> bool {
        if !matches!(self.body, Body::Asked { ticket: t, .. } if t == ticket) {
            return false;
        }
        self.body = match source {
            AgentSource::Live(state, feed) => Body::Shown(Box::new(Shown {
                state: *state,
                transcript: Transcript::guest(),
                live: Some(feed),
            })),
            AgentSource::Saved(state) => Body::Shown(Box::new(Shown {
                state: *state,
                transcript: Transcript::guest(),
                live: None,
            })),
            AgentSource::NotStarted => Body::NotStarted,
            AgentSource::Missing => Body::Missing,
        };
        true
    }

    /// Show another sub-agent of the turn in the same sheet: its watch is asked for, and
    /// the old one's subscription ends.
    pub fn go(&mut self, call: &str) {
        if call == self.call {
            return;
        }
        self.call = call.to_string();
        self.body = Body::Waiting { retry: None };
        self.want = None;
        self.focus_list = true;
        self.shows += 1;
        self.status = None;
        self.seen_live = false;
        self.said_end = false;
    }

    /// Ask for the node's watch.
    fn ask(&mut self, node: &AgentNode, now: f64) {
        let ticket = TICKETS.fetch_add(1, Ordering::Relaxed);
        self.want = Some(WatchRequest {
            call: self.call.clone(),
            ticket,
            node: node.clone(),
        });
        self.body = Body::Asked { ticket, since: now };
    }

    /// The live sub-agent's events that are due: at most `stream_fps` layouts a second;
    /// what waits asks for its frame.
    fn pump(&mut self, ctx: &Context) {
        let Body::Shown(s) = &mut self.body else {
            return;
        };
        let Some(live) = &s.live else {
            return;
        };
        let events = live.feed().take();
        for e in &events {
            s.state.apply(e);
        }
        if let Some(d) = live.feed().held() {
            ctx.request_repaint_after(d);
        }
    }

    /// Follow the node: ask for its watch once it may have one, and say once that it ended
    /// while open.
    fn follow(&mut self, ctx: &Context, node: &AgentNode) {
        let now = ctx.input(|i| i.time);
        let started = node.status != AgentStatus::Queued
            && (node.status.is_live() || node.started_ms.is_some() || node.session.is_some());
        match self.body {
            Body::Waiting { retry } if started => match retry {
                Some(at) if now < at => {
                    ctx.request_repaint_after_secs((at - now) as f32);
                }
                _ => self.ask(node, now),
            },
            // Its engine had not started yet when it was watched: once more, shortly.
            Body::NotStarted if node.status.is_live() => {
                self.body = Body::Waiting {
                    retry: Some(now + RETRY_S),
                };
                ctx.request_repaint_after_secs(RETRY_S as f32);
            }
            _ => {}
        }
        if self.status != Some(node.status) {
            if self.status.is_some() {
                self.changes += 1;
            }
            self.status = Some(node.status);
        }
        if node.status.is_live() {
            self.seen_live = true;
        } else if self.seen_live
            && !self.said_end
            && let Some(said) = model::sheet_ended(node.status)
        {
            self.said_end = true;
            a11y::announce(ctx, said, a11y::Urgency::WhenIdle);
        }
    }

    /// Draw the sheet over the session `parent` (whose node of the sub-agent the head
    /// reads). Returns what the session view does.
    pub fn show(
        &mut self,
        ctx: &Context,
        parent: &AppState,
        props: &SheetProps,
    ) -> Vec<SheetAction> {
        let mut out = Vec::new();
        // A rewind took the sub-agent away: the sheet goes with it.
        let Some(entry) = parent.agents.get(&self.call) else {
            out.push(SheetAction::Close);
            return out;
        };
        let node = entry.node.clone();
        self.pump(ctx);
        self.follow(ctx, &node);
        let turn: Vec<String> = parent
            .agents
            .of_turn(node.turn)
            .map(|e| e.node.call.clone())
            .collect();
        let at = turn.iter().position(|c| *c == self.call).unwrap_or(0);
        let prev = at.checked_sub(1).and_then(|k| turn.get(k)).cloned();
        let next = turn.get(at + 1).cloned();
        let detail = model::detail(parent, &format!("agent/{}", self.call), props.now_ms);
        let log = node
            .log
            .clone()
            .filter(|_| !matches!(self.body, Body::Missing));
        let missing = matches!(self.body, Body::Missing | Body::NotStarted);
        let model_name = match &self.body {
            Body::Shown(s) => s.state.model.clone(),
            _ => parent.model.clone(),
        };
        let model_name = super::pickers::model_name(&model_name).to_string();
        let head = model::sheet(&node, Some(&model_name), props.now_ms);
        let live = node.status.is_live();
        if live && node.started_ms.is_some() {
            // The head's time moves once a second while it runs.
            let into = props.now_ms % 1000;
            ctx.request_repaint_after(std::time::Duration::from_millis(1000 - into));
        }

        // The keys first: the sheet is the topmost modal while open. A menu open in it takes
        // Esc first.
        let ours = ctx
            .memory(|m| m.top_modal_layer())
            .is_none_or(|l| l.id == sheet_id());
        if ours && !Menu::any_open(ctx) {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                out.push(SheetAction::Close);
            }
            if !ctx.text_edit_focused() {
                if take_local(ctx, local::PREVIOUS)
                    && let Some(c) = prev.clone()
                {
                    out.push(SheetAction::Go(c));
                }
                if take_local(ctx, local::NEXT)
                    && let Some(c) = next.clone()
                {
                    out.push(SheetAction::Go(c));
                }
                if take_local(ctx, local::AGENT_STOP) && live {
                    out.push(SheetAction::Stop(self.call.clone()));
                }
                if take_local(ctx, local::AGENT_CHAT) {
                    out.push(SheetAction::ShowInChat(self.call.clone()));
                }
                if take_local(ctx, local::AGENT_LOG)
                    && let Some(l) = log.clone()
                {
                    out.push(SheetAction::OpenLog(l));
                }
            }
        }

        let look = look_of(ctx);
        let t = look.tokens();
        let c = look.colors();
        let size = sheet_size(ctx, &look);
        let name = names::fill(names::SUB_AGENT, &[("task", &head.title)]);
        let mut modal = Modal::new(sheet_id())
            .backdrop_color(c.scrim)
            .frame(look.floating_frame(Elevation::Modal, t.radius.xl, Margin::ZERO));
        modal.area = modal
            .area
            .accessible_name(name)
            .role(Role::Dialog)
            .fade_in(false);
        let mut shapes = (0usize, Rect::NOTHING);
        let opens = self.opens;
        let shown = modal.show(ctx, |ui| {
            // The frame's background was put down just before its content.
            shapes.0 = next_shape(ui.ctx(), ui.layer_id()).saturating_sub(1);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            shapes.1 = rect;
            let arrive = Motion::tween_from(
                ui.ctx(),
                Id::unique(("low-agent-sheet-fade", opens)),
                Some(0.0),
                1.0,
                t.motion.base_ms,
                Curve::enter(),
            );
            if arrive < 1.0 {
                ui.multiply_opacity(arrive);
            }
            let strip = detail.as_ref().and_then(|d| d.needs.clone());
            let head_r = Rect::from_min_size(rect.min, vec2(size.x, HEAD_H));
            let foot_r = Rect::from_min_max(pos2(rect.left(), rect.bottom() - FOOT_H), rect.max);
            let strip_r = strip.as_ref().map(|_| {
                Rect::from_min_max(
                    pos2(rect.left(), foot_r.top() - STRIP_H),
                    pos2(rect.right(), foot_r.top()),
                )
            });
            let body_r = Rect::from_min_max(
                pos2(rect.left(), head_r.bottom()),
                pos2(
                    rect.right(),
                    strip_r
                        .map_or(foot_r.top(), |s| s.top())
                        .max(head_r.bottom()),
                ),
            );
            self.head_part(
                ui,
                head_r,
                &head,
                (at, turn.len()),
                (&prev, &next),
                &mut out,
            );
            self.body_part(ui, body_r, &node, missing, props, &mut out);
            if let (Some(r), Some((request, said))) = (strip_r, strip) {
                strip_part(ui, r, &said, request, &self.call, &mut out);
            }
            self.foot_part(ui, foot_r, &head, live, log.as_deref(), parent, &mut out);
        });
        // It arrives at `palette_scale`, as the palette does.
        let scale = Motion::tween_from(
            ctx,
            Id::unique(("low-agent-sheet-scale", opens)),
            Some(t.motion.palette_scale),
            1.0,
            t.motion.base_ms,
            Curve::enter(),
        );
        if scale < 1.0 {
            let layer = shown.response.layer_id;
            let end = next_shape(ctx, layer);
            let centre = shapes.1.center().to_vec2();
            let about = egui::emath::TSTransform::new(centre * (1.0 - scale), scale);
            ctx.graphics_mut(|g| {
                g.entry(layer).transform_range(
                    egui::layers::ShapeIdx(shapes.0),
                    egui::layers::ShapeIdx(end),
                    about,
                )
            });
        }
        // The dialog's value is the node's, as spoken.
        let value = head.value.clone();
        ctx.accesskit_node_builder(sheet_id(), |n| n.set_value(value));
        if shown.backdrop_response.clicked() {
            out.push(SheetAction::Close);
        }
        out
    }

    /// The head (60): the glyph, the task, the chip; `‹ 2 of 4 ›` when the turn has other
    /// sub-agents; the close.
    fn head_part(
        &self,
        ui: &mut Ui,
        rect: Rect,
        head: &SheetHead,
        (at, of): (usize, usize),
        (prev, next): (&Option<String>, &Option<String>),
        out: &mut Vec<SheetAction>,
    ) {
        let ctx = ui.ctx().clone();
        let look = look_of(&ctx);
        let t = look.tokens();
        let c = look.colors();
        let p = ui.painter().clone();
        p.rect_filled(rect, 0.0, c.overlay);
        p.hline(
            rect.x_range(),
            rect.bottom() - t.stroke.hairline / 2.0,
            Stroke::new(t.stroke.hairline, c.border_subtle),
        );
        let pad = t.space.sp16;
        let y1 = rect.top() + 22.0;
        let y2 = rect.top() + 43.0;
        let button = vec2(28.0, 28.0);
        // The right side, from the right: the close, then `‹ 2 of 4 ›`.
        let close = Rect::from_center_size(pos2(rect.right() - pad - 14.0, y1), button);
        let mut left_of = close.left();
        let mut turn = None;
        if of > 1 {
            let next_r =
                Rect::from_center_size(pos2(close.left() - t.space.sp8 - 14.0, y1), button);
            let words = format!("{} of {of}", at + 1);
            let count = look.layout_numbers(&ctx, words, Type::Small, c.text_muted, Fit::Extend);
            let count_r = Rect::from_min_size(
                pos2(
                    next_r.left() - t.space.sp4 - count.size().x,
                    y1 - count.size().y / 2.0,
                ),
                count.size(),
            );
            let prev_r =
                Rect::from_center_size(pos2(count_r.left() - t.space.sp4 - 14.0, y1), button);
            p.galley(count_r.min, count, c.text_muted);
            left_of = prev_r.left();
            turn = Some((prev_r, next_r));
        }
        // The buttons in reading order: previous, next, close.
        if let Some((prev_r, next_r)) = turn {
            let b = IconButton::new(Icon::ChevronLeft, names::PREVIOUS_AGENT)
                .tooltip("[")
                .enabled(prev.is_some());
            if ui.place(prev_r, b).clicked()
                && let Some(c) = prev.clone()
            {
                out.push(SheetAction::Go(c));
            }
            let b = IconButton::new(Icon::ChevronRight, names::NEXT_AGENT)
                .tooltip("]")
                .enabled(next.is_some());
            if ui.place(next_r, b).clicked()
                && let Some(c) = next.clone()
            {
                out.push(SheetAction::Go(c));
            }
        }
        let b = IconButton::new(Icon::Close, names::CLOSE_AGENT_SHEET).tooltip("Esc");
        if ui.place(close, b).clicked() {
            out.push(SheetAction::Close);
        }
        // The left: the glyph, the task and the chip, cross-faded and popped when the
        // status changes.
        let pop = if self.changes > 0 {
            Motion::tween_from(
                &ctx,
                Id::unique(("low-agent-sheet-pop", self.opens, self.shows, self.changes)),
                Some(0.0),
                1.0,
                t.motion.fast_ms,
                Curve::enter(),
            )
        } else {
            1.0
        };
        let glyph = t.size.fixed.status_glyph;
        let gx = rect.left() + pad + glyph / 2.0;
        let (mark, ink) = mark(head.glyph, &c);
        let grow = t.motion.pop_scale + (1.0 - t.motion.pop_scale) * pop;
        crate::ui::widgets::status::paint_mark(
            &p,
            &look,
            mark,
            pos2(gx, y1),
            glyph * grow,
            ink.gamma_multiply(pop),
        );
        let chip = chip(head.chip);
        let chip_w = chip.width(ui);
        let tx = gx + glyph / 2.0 + t.space.sp8;
        let room = (left_of - t.space.sp16 - chip_w - t.space.sp8 - tx).max(40.0);
        let title = look.layout(
            &ctx,
            head.title.as_str(),
            Type::Heading,
            c.text_strong,
            Fit::Truncate(room),
        );
        let cut = title.elided;
        let title_r = Rect::from_min_size(pos2(tx, y1 - title.size().y / 2.0), title.size());
        p.galley(title_r.min, title, c.text_strong);
        let resp = ui.interact(title_r, sheet_id().with("title"), Sense::hover());
        let whole = head.title.clone();
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &whole));
        if cut {
            tooltip::show(&resp, &head.title, None);
        }
        let chip_r = Rect::from_min_size(
            pos2(title_r.right() + t.space.sp8, y1 - 10.0),
            vec2(chip_w, 20.0),
        );
        let mut slot = ui.new_child(
            UiBuilder::new()
                .max_rect(chip_r)
                .id_salt("low-agent-sheet-chip"),
        );
        if pop < 1.0 {
            slot.multiply_opacity(pop);
        }
        slot.add(chip);
        // The second line: the facts, in `small` `text_muted`, tabular.
        let narrow = ctx.content_rect().width() < t.layout.breakpoint_compact;
        let line = head.line(narrow);
        let room = (rect.right() - pad - tx).max(40.0);
        let g = look.layout_numbers(&ctx, line, Type::Small, c.text_muted, Fit::Truncate(room));
        p.galley(pos2(tx, y2 - g.size().y / 2.0), g, c.text_muted);
    }

    /// The body: the transcript as a guest, the notice in its place, or the skeleton while
    /// its state is on its way.
    fn body_part(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        node: &AgentNode,
        missing: bool,
        props: &SheetProps,
        out: &mut Vec<SheetAction>,
    ) {
        let ctx = ui.ctx().clone();
        let look = look_of(&ctx);
        let t = look.tokens();
        let c = look.colors();
        ui.painter().rect_filled(rect, 0.0, c.background);
        let mut body = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .id_salt(("low-agent-sheet-body", self.shows)),
        );
        body.set_clip_rect(rect.intersect(ui.clip_rect()));
        // Another sub-agent's content cross-fades in.
        if self.shows > 0 {
            let k = Motion::tween_from(
                &ctx,
                Id::unique(("low-agent-sheet-show", self.opens, self.shows)),
                Some(0.0),
                1.0,
                t.motion.fast_ms,
                Curve::enter(),
            );
            if k < 1.0 {
                body.multiply_opacity(k);
            }
        }
        if let Some(notice) = model::sheet_notice(node, missing) {
            notice_part(&mut body, rect, &notice, missing, &self.call, out);
            return;
        }
        match &mut self.body {
            Body::Shown(s) => {
                let settings = Settings {
                    wide: false,
                    ..props.settings
                };
                s.transcript.set_clock_ms(props.now_ms);
                s.transcript
                    .set_low_memory(props.low_memory || look.low_memory);
                let acts = s.transcript.show(&mut body, &s.state, settings, None);
                out.extend(
                    acts.into_iter()
                        .filter(carried_out)
                        .map(SheetAction::Transcript),
                );
                if self.focus_list
                    && let Some(list) = s.transcript.list_id()
                {
                    self.focus_list = false;
                    ctx.memory_mut(|m| m.request_focus(list));
                }
            }
            Body::Asked { since, .. } => {
                let since = *since;
                let inner = rect.shrink2(vec2(t.space.sp24, t.space.sp24));
                let mut slot = body.new_child(
                    UiBuilder::new()
                        .max_rect(
                            inner.with_max_x(inner.left() + inner.width().min(t.layout.column)),
                        )
                        .layout(Layout::top_down(Align::Min)),
                );
                for k in 0..SKELETON_BLOCKS {
                    if k > 0 {
                        slot.add_space(t.space.sp24);
                    }
                    slot.add(Skeleton::lines(3).after(since));
                }
            }
            // Asked for once it may have a log (it starts, or is asked again shortly).
            Body::Waiting { .. } | Body::NotStarted | Body::Missing => {}
        }
    }

    /// The foot (44): what it does or did at the left; "Stop this sub-agent", "Show in
    /// chat" and "Open log" at the right.
    #[expect(clippy::too_many_arguments)]
    fn foot_part(
        &self,
        ui: &mut Ui,
        rect: Rect,
        head: &SheetHead,
        live: bool,
        log: Option<&str>,
        parent: &AppState,
        out: &mut Vec<SheetAction>,
    ) {
        let ctx = ui.ctx().clone();
        let look = look_of(&ctx);
        let t = look.tokens();
        let c = look.colors();
        let p = ui.painter().clone();
        p.rect_filled(rect, 0.0, c.overlay);
        p.hline(
            rect.x_range(),
            rect.top() + t.stroke.hairline / 2.0,
            Stroke::new(t.stroke.hairline, c.border_subtle),
        );
        let pad = t.space.sp12;
        let y = rect.center().y;
        let glyph = t.size.fixed.status_glyph;
        let gx = rect.left() + pad + glyph / 2.0;
        if head.glyph == model::Glyph::Running {
            // The working indicator: the one thing that moves besides the text, on the
            // parent's turn's own beat.
            Motion::ambient(&ctx, Cause::Turn(parent.session.id.0.clone()));
            let now = ctx.input(|i| i.time);
            let turn = if look.spinner_turns() {
                crate::ui::widgets::Spinner::step(&look, false, now).0
            } else {
                0
            };
            icons::paint_turned(&p, Glyph::Spinner, pos2(gx, y), glyph, c.accent, turn);
        } else {
            let (m, ink) = mark(head.glyph, &c);
            icons::paint(&p, m, pos2(gx, y), glyph, ink);
        }
        let narrow = rect.width() < FOOT_NARROW;
        // The right group, in reading order.
        let mut row = ui.new_child(
            UiBuilder::new()
                .max_rect(rect.shrink2(vec2(pad, 0.0)))
                .id_salt("low-agent-sheet-foot")
                .layout(Layout::left_to_right(Align::Center)),
        );
        let used = crate::ui::widgets::trailing(&mut row, "low-agent-sheet-foot", |ui| {
            if live
                && ui
                    .add(Button::new(words::STOP_AGENT).small().tooltip("S"))
                    .clicked()
            {
                out.push(SheetAction::Stop(self.call.clone()));
            }
            if ui
                .add(
                    Button::new(words::SHOW_IN_CHAT)
                        .small()
                        .ghost()
                        .tooltip("C"),
                )
                .clicked()
            {
                out.push(SheetAction::ShowInChat(self.call.clone()));
            }
            let reveal = crate::ui::inspector::agents::reveal_words(ctx.os());
            match (log, narrow) {
                (Some(log), false) => {
                    let open = ui.add(Button::new(words::OPEN_LOG).small().ghost().tooltip("L"));
                    if open.clicked() {
                        out.push(SheetAction::OpenLog(log.to_string()));
                    }
                    let entries = [
                        MenuEntry::from(MenuItem::new(reveal)),
                        MenuItem::new("Copy path").into(),
                    ];
                    let chosen = Menu::new(&entries).context(ui, &open);
                    // The menu is the secondary button's: a click opens the log.
                    ui.ctx()
                        .accesskit_node_builder(open.id, |n| n.clear_has_popup());
                    match chosen {
                        Some(0) => out.push(SheetAction::RevealLog(log.to_string())),
                        Some(1) => out.push(SheetAction::Copy(log.to_string())),
                        _ => {}
                    }
                }
                (Some(log), true) => {
                    let more = ui.add(IconButton::new(Icon::More, "More").menu());
                    let entries = [
                        MenuEntry::from(MenuItem::new(words::OPEN_LOG)),
                        MenuItem::new(reveal).into(),
                        MenuItem::new("Copy path").into(),
                    ];
                    match Menu::new(&entries).show(ui, &more) {
                        Some(0) => out.push(SheetAction::OpenLog(log.to_string())),
                        Some(1) => out.push(SheetAction::RevealLog(log.to_string())),
                        Some(2) => out.push(SheetAction::Copy(log.to_string())),
                        _ => {}
                    }
                }
                (None, _) => {}
            }
            ui.min_rect().width()
        });
        // What it does, or did, between the glyph and the buttons.
        let tx = gx + glyph / 2.0 + t.space.sp8;
        let room = (rect.right() - pad - used - t.space.sp12 - tx).max(20.0);
        let g = look.layout_numbers(
            &ctx,
            head.foot.as_str(),
            Type::Small,
            c.text_muted,
            Fit::Truncate(room),
        );
        p.galley(pos2(tx, y - g.size().y / 2.0), g, c.text_muted);
    }
}

/// The sheet's size for the window (6.18): `min(agent_sheet_w, window − 64)` by
/// `min(agent_sheet_h, window − 64)`; below 640 wide, the window less 32.
pub fn sheet_size(ctx: &Context, look: &Look) -> egui::Vec2 {
    let t = look.tokens();
    let screen = ctx.content_rect();
    if screen.width() < t.layout.breakpoint_compact {
        return vec2(
            (screen.width() - 32.0).max(200.0),
            (screen.height() - 32.0)
                .min(t.layout.agent_sheet_h)
                .max(200.0),
        );
    }
    vec2(
        (screen.width() - 64.0)
            .min(t.layout.agent_sheet_w)
            .max(200.0),
        (screen.height() - 64.0)
            .min(t.layout.agent_sheet_h)
            .max(200.0),
    )
}

/// The strip (36) while one of its requests waits: what it asks, and "Review in chat".
fn strip_part(
    ui: &mut Ui,
    rect: Rect,
    said: &str,
    request: RequestId,
    call: &str,
    out: &mut Vec<SheetAction>,
) {
    let ctx = ui.ctx().clone();
    let look = look_of(&ctx);
    let t = look.tokens();
    let c = look.colors();
    let pad = t.space.sp12;
    ui.painter().rect_filled(rect, 0.0, c.warning_soft);
    let (m, ink) = (Glyph::DiamondFilled, c.warning);
    let glyph = t.size.fixed.status_glyph;
    let gx = rect.left() + pad + glyph / 2.0;
    icons::paint(ui.painter(), m, pos2(gx, rect.center().y), glyph, ink);
    let button = Button::new(words::REVIEW_IN_CHAT).small();
    let bw = button.width(ui);
    let tx = gx + glyph / 2.0 + t.space.sp8;
    let room = (rect.right() - pad - bw - t.space.sp12 - tx).max(20.0);
    let g = look.layout(&ctx, said, Type::Small, c.text, Fit::Truncate(room));
    let text_r = Rect::from_min_size(pos2(tx, rect.center().y - g.size().y / 2.0), g.size());
    ui.painter().galley(text_r.min, g, c.text);
    let resp = ui.interact(text_r, sheet_id().with("strip"), Sense::hover());
    let label = said.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &label));
    let at = Rect::from_center_size(
        pos2(rect.right() - pad - bw / 2.0, rect.center().y),
        vec2(bw, 24.0),
    );
    if ui.place(at, button).clicked() {
        out.push(SheetAction::ReviewInChat {
            request,
            call: call.to_string(),
        });
    }
}

/// The body's words in place of a transcript (6.18's states): a glyph at 20 in
/// `text_disabled` while queued, the title, its sentence; "Show in chat" when its log is
/// gone.
fn notice_part(
    ui: &mut Ui,
    rect: Rect,
    notice: &model::SheetNotice,
    missing: bool,
    call: &str,
    out: &mut Vec<SheetAction>,
) {
    let ctx = ui.ctx().clone();
    let look = look_of(&ctx);
    let t = look.tokens();
    let c = look.colors();
    let w = (rect.width() - 2.0 * t.space.sp24)
        .min(t.layout.column)
        .max(40.0);
    let title = look.layout(
        &ctx,
        notice.title.as_str(),
        Type::Subheading,
        c.text,
        Fit::Wrap(w),
    );
    let line = (!notice.line.is_empty()).then(|| {
        look.layout(
            &ctx,
            notice.line.as_str(),
            Type::Ui,
            c.text_muted,
            Fit::Wrap(w),
        )
    });
    let icon = t.size.fixed.icon_lg.max(20.0);
    let show = missing && notice.glyph.is_none();
    let mut h = title.size().y;
    if notice.glyph.is_some() {
        h += icon + t.space.sp8;
    }
    if let Some(l) = &line {
        h += t.space.sp4 + l.size().y;
    }
    if show {
        h += t.space.sp12 + 24.0;
    }
    let mut y = rect.center().y - h / 2.0;
    let cx = rect.center().x;
    if let Some(g) = notice.glyph {
        let (m, _) = mark(g, &c);
        icons::paint(
            ui.painter(),
            m,
            pos2(cx, y + icon / 2.0),
            20.0,
            c.text_disabled,
        );
        y += icon + t.space.sp8;
    }
    let texts = [Some(title), line].into_iter().flatten();
    for (k, g) in texts.enumerate() {
        if k > 0 {
            y += t.space.sp4;
        }
        let r = Rect::from_min_size(pos2(cx - g.size().x / 2.0, y), g.size());
        let ink = if k == 0 { c.text } else { c.text_muted };
        ui.painter().galley(r.min, g.clone(), ink);
        let resp = ui.interact(r, sheet_id().with(("notice", k)), Sense::hover());
        let words = g.text().to_string();
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &words));
        y += g.size().y;
    }
    if show {
        y += t.space.sp12;
        let b = Button::new(words::SHOW_IN_CHAT).small();
        let bw = b.width(ui);
        let r = Rect::from_min_size(pos2(cx - bw / 2.0, y), vec2(bw, 24.0));
        if ui.place(r, b).clicked() {
            out.push(SheetAction::ShowInChat(call.to_string()));
        }
    }
}

/// The chip of a status: its words and its role colour (6.18's head).
fn chip(chip: SheetChip) -> Chip<'static> {
    let c = Chip::new(chip.label());
    match chip {
        SheetChip::Live => c.accent().glyph(Glyph::RingDot),
        SheetChip::Queued => c.quiet().glyph(Glyph::Clock),
        SheetChip::NeedsApproval => c.warn().glyph(Glyph::DiamondFilled),
        SheetChip::Done => c.quiet().glyph(Glyph::Check),
        SheetChip::Failed => c.quiet().glyph(Glyph::Cross),
        SheetChip::Stopped => c.quiet().glyph(Glyph::Dash),
    }
}

/// A glyph of the Agents tab as a mark and its ink.
fn mark(g: model::Glyph, c: &theme::Colors32) -> (Glyph, Color32) {
    match g {
        model::Glyph::Queued => (Glyph::Clock, c.text_muted),
        model::Glyph::Running => (Glyph::Spinner, c.accent),
        model::Glyph::Waiting => (Glyph::DiamondFilled, c.warning),
        model::Glyph::Done => (Glyph::Check, c.success_quiet),
        model::Glyph::Failed => (Glyph::Cross, c.error_quiet),
        model::Glyph::Stopped => (Glyph::Dash, c.text_muted),
        model::Glyph::Spinner => (Glyph::Spinner, c.accent),
    }
}

/// The index the next shape painted on `layer` will have.
fn next_shape(ctx: &Context, layer: egui::LayerId) -> usize {
    ctx.graphics(|g| g.get(layer).map_or(0, |l| l.next_idx().0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The guest transcript's actions the sheet carries out: opening files, links and
    /// logs; nothing else.
    #[test]
    fn only_opening_is_carried_out() {
        use super::super::files_view::FilesOutcome;
        let yes = [
            Action::OpenFile("src/lexer.rs".into()),
            Action::RevealFile("src/lexer.rs".into()),
            Action::OpenLog("/tmp/a.jsonl".into()),
        ];
        let no = [
            Action::Compose("x".into()),
            Action::ChooseFolder,
            Action::Mention("src/lexer.rs".into()),
            Action::Op(low_types::Op::Interrupt),
            Action::Rewind(low_types::ItemId(1)),
            Action::ToggleThinking,
            Action::Quote("> x".into()),
            Action::Fork(None),
            Action::CopyLink("#1.1".parse().unwrap()),
            Action::File {
                cell: 0,
                outcome: FilesOutcome::Preview(0),
            },
            Action::FileRef {
                cell: 0,
                file: 0,
                page: None,
            },
            Action::ShowAgent("toolu_01".into()),
            Action::OpenAgent("toolu_01".into()),
        ];
        assert!(yes.iter().all(carried_out));
        assert!(!no.iter().any(carried_out));
    }

    /// The keys of `low_view::keymap::local` read from egui's keys without modifiers.
    #[test]
    fn the_local_keys_are_read_from_egui_keys() {
        let platform = Platform::current();
        let of = |k| crate::ui::palette::chord_of(k, egui::Modifiers::NONE, platform);
        assert_eq!(of(egui::Key::OpenBracket), Some(local::PREVIOUS));
        assert_eq!(of(egui::Key::CloseBracket), Some(local::NEXT));
        assert_eq!(of(egui::Key::S), Some(local::AGENT_STOP));
        assert_eq!(of(egui::Key::C), Some(local::AGENT_CHAT));
        assert_eq!(of(egui::Key::L), Some(local::AGENT_LOG));
        assert_eq!(of(egui::Key::T), Some(local::AGENT_TRANSCRIPT));
    }
}
