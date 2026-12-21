//! The composer (ui-spec.md 5.17) and the dock it sits in (6.1.4).
//!
//! The box: radius `r.xl`, `surface`, a 1 pt `border` (`border_strong` while its text has
//! focus); inside, `composer_pad`, the text in `body` with side padding 14, one line growing
//! to 10 (never above 40 % of the chat area) and then scrolling; 8 [6]; the control row,
//! `control` high, 8 [6] from the sides and the bottom. The placeholder and the Stop and
//! Send buttons follow `low_view::format::composer` for the situation.
//!
//! Keys, with the text focused: Enter sends (with "Send with Mod+Enter", Mod+Enter does and
//! Enter adds a line); Shift+Enter, Alt+Enter and Ctrl+J add a line; Up in an empty box
//! brings back the previous message, and Up and Down then walk the history; Shift+Tab
//! cycles the permission mode; Tab accepts a completion, else moves the focus on; Esc closes
//! the completion, else stops a running turn when the box is empty, and never clears text.
//! The command the text starts with is drawn in `accent` when there is one of that name and
//! in `warning` when there is none: the status line then says "No command /xyz · Tab to see
//! them", Tab lists every command, and Enter keeps the text and says how to send it as text
//! (`low_view::slash`, as in the terminal and the Mac app).
//! Mod+L, or `/` typed while focus is outside any text field, focuses the composer.
//!
//! The dock, bottom-up: 8 of space, the status line, the composer with the plan shelf as its
//! top when there are to-dos (one surface, a hairline under the shelf; plan-design-pass
//! 2.3), and the queued messages.

use super::completion::{self, CommandItem, Completion, FileItem, KeyAction};
use super::files::{Hold, Tray};
use super::pickers::{self, AddAction, AddChoice, ModelAction, ModelChoice, Place};
use super::status_line::{self, StatusAction, StatusProps};
use super::tray::{self, TrayAction, TrayProps};
use super::{plan_strip, queued};
use crate::OpSink;
use crate::ui::a11y::names;
use crate::ui::icons::{self, Icon};
use crate::ui::motion::Motion;
use crate::ui::theme::{self, Fit, Look, Type, look};
use crate::ui::widgets::{
    Keys, Menu, ProgressBar, allocate, focus_ring, painter, sense, state, tooltip,
};
use egui::text::{CCursor, CCursorRange, LayoutJob};
use egui::text_edit::TextEditState;
use egui::{
    Align, Context, EventFilter, FocusDirection, Frame, Id, Key, Layout, Margin, Modifiers, Rect,
    Response, RichText, Role, Sense, Stroke, StrokeKind, TextBuffer, TextEdit, Ui, UiBuilder,
    WidgetInfo, pos2, vec2,
};
use low_types::{Op, Pending, PermissionMode, RequestId};
use low_view::format::{self, Activity, ComposerState};
use low_view::slash::{self, Validity};
use low_view::{AppState, CellKind};

/// The text's side padding (ui-spec.md 5.17 gives 14, off the spacing grid).
const TEXT_PAD: f32 = 14.0;
/// The reading line: 2 high, 12 in from each side of the box's top edge.
const READING_H: f32 = 2.0;
/// What the transcript keeps of the chat area's height in a short window (ui-spec.md 4.5).
const TRANSCRIPT_MIN_H: f32 = 120.0;
/// In a short window the composer's text grows to 4 lines at most.
const SHORT_MAX_LINES: usize = 4;

/// The id of a session's composer text field.
pub fn text_id(session: &str) -> Id {
    Id::unique(("low-composer", session))
}

/// Whether the user is typing: the composer has focus and holds text. The approval keys do
/// nothing then (ui-spec.md 5.21).
pub fn typing(ctx: &Context, text_id: Id, draft: &str) -> bool {
    ctx.memory(|m| m.has_focus(text_id)) && !draft.trim().is_empty()
}

/// Take a key press with exactly these modifiers (egui's own matching ignores an extra
/// Shift or Alt, which would make Shift+Enter send).
pub(crate) fn take_key(ctx: &Context, modifiers: Modifiers, key: Key) -> bool {
    ctx.input_mut(|i| {
        let mut hit = false;
        i.events.retain(|e| {
            let is = matches!(e, egui::Event::Key { key: k, pressed: true, modifiers: m, .. }
                if *k == key && m.matches_exact(modifiers));
            hit |= is;
            !is
        });
        hit
    })
}

/// What the composer and the dock draw from.
#[derive(Clone, Copy)]
pub struct ComposerProps<'a> {
    pub state: &'a AppState,
    /// Auto mode may be chosen.
    pub auto_allowed: bool,
    /// Why the composer cannot be used now ("Set up a model to start"): no model, the
    /// engine is down, the session is open elsewhere.
    pub disabled: Option<&'a str>,
    /// Where the model runs.
    pub place: Place,
    /// `context.auto_compact` is on.
    pub auto_compact: bool,
    /// Settings › General › "Send with Mod+Enter".
    pub send_with_mod_enter: bool,
    /// The models the model picker offers (`models.list`), the current one among them or
    /// not.
    pub models: &'a [ModelChoice<'a>],
    /// The project's files for `@` completion; `None` until known.
    pub files: Option<&'a [FileItem]>,
    /// The user's own commands, which `/` completion offers after the built-in ones.
    pub commands: &'a [CommandItem],
    /// Files dragged over the chat area: the box is outlined and the status line says
    /// what a drop does.
    pub dragged_files: usize,
    /// The chat area's height: the composer takes at most 40 % of it, and in a short window
    /// the plan strip goes first.
    pub chat_height: f32,
    /// What the status line says the session does, when the session knows more than its
    /// state (a local model loading); `None`: as the state says.
    pub activity: Option<Activity<'a>>,
    /// The model runs on the user's ChatGPT plan: "Using ChatGPT plan · Manage usage"
    /// beside the model picker (OpenAI's guidelines).
    pub plan: bool,
    /// Said on the status line when the composer has nothing to say and no turn runs:
    /// what reading the conversation again costs when the local model's cache holds
    /// another session ("This session is not in the model's cache: …").
    pub note: Option<&'a str>,
    /// How the session runs its commands, as the host says (`None`: not said): the chip
    /// beside the mode picker, and "Allow everything · sandbox on" on the idle status line.
    pub sandbox: Option<&'a low_types::SessionSandbox>,
    /// The sandbox as Settings has it now: the chip's tooltip says when it differs from the
    /// session's own.
    pub sandbox_now: Option<&'a low_types::SandboxStatus>,
    /// The files that go with the message: the tray inside the box, above the text.
    pub tray: Option<&'a Tray>,
    /// Why Send waits for the tray: a file read, or a choice to make.
    pub hold: Option<&'a Hold>,
    /// The tray's total for the status line ("3 files · ≈ 45K tokens · about $0.18 to
    /// read once").
    pub files_line: Option<&'a str>,
    /// What the tray adds to the next request: the meter's pending share.
    pub pending: u32,
    /// What a drop of the dragged files would do ("Drop to attach 2 files").
    pub drop_words: Option<&'a str>,
    /// Why a file was not added (7.9), said on the status line at the `warn` level in
    /// place of its own line until the draft or the tray changes.
    pub refusal: Option<&'a str>,
    /// Low-memory mode: no thumbnails.
    pub low_memory: bool,
}

impl<'a> ComposerProps<'a> {
    /// The props of a session as its state says, with the defaults of the settings.
    pub fn new(state: &'a AppState) -> Self {
        Self {
            state,
            auto_allowed: false,
            disabled: None,
            place: place_of(state),
            auto_compact: true,
            send_with_mod_enter: false,
            models: &[],
            files: None,
            commands: &[],
            dragged_files: 0,
            chat_height: f32::INFINITY,
            activity: None,
            plan: false,
            note: None,
            sandbox: state.sandbox.as_ref(),
            sandbox_now: None,
            tray: None,
            hold: None,
            files_line: None,
            pending: 0,
            drop_words: None,
            refusal: None,
            low_memory: false,
        }
    }

    /// The files in the tray.
    pub fn has_files(&self) -> bool {
        self.tray.is_some_and(|t| !t.is_empty())
    }

    fn local(&self) -> bool {
        self.place == Place::ThisComputer
    }

    /// The session has had a turn.
    pub fn has_turns(&self) -> bool {
        self.state.stats.turns > 0 || self.state.cells.iter().any(|c| c.kind == CellKind::User)
    }

    /// The situation of 5.17 for this draft. A message of files alone may be sent: with
    /// files in the tray, an empty draft counts as written.
    pub fn situation<'b>(&'b self, draft: &'b str) -> ComposerState<'b> {
        let draft = if draft.trim().is_empty() && self.has_files() {
            FILES_ONLY
        } else {
            draft
        };
        ComposerState {
            new_session: !self.has_turns(),
            running: self.state.busy,
            question: matches!(self.state.pending.front(), Some(Pending::Ask(_))),
            plan_mode: self.state.mode == PermissionMode::Plan,
            disabled: self.disabled,
            text: draft,
        }
    }
}

/// "Using ChatGPT plan · Manage usage": the plan is in use, and where its usage is
/// managed. The link opens ChatGPT's usage settings in the browser.
fn plan_badge(ui: &mut Ui, look: &Look) {
    use low_view::app::chatgpt;
    let c = look.colors();
    ui.add_space(look.tokens().space.sp6);
    let text = format!("{} ·", chatgpt::USING_PLAN);
    let g = look.layout(ui.ctx(), &text, Type::Small, c.text_muted, Fit::Extend);
    let (r, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(r.min, g, c.text_muted);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, chatgpt::USING_PLAN));
    if ui
        .add(
            crate::ui::widgets::Button::new(chatgpt::MANAGE_USAGE)
                .ghost()
                .small(),
        )
        .clicked()
    {
        ui.ctx()
            .open_url(egui::OpenUrl::new_tab(low_types::CHATGPT_USAGE_URL));
    }
}

/// Beside the mode picker: how the session runs its commands, in `small` text ("sandbox
/// on", "sandbox off"; `text_muted`, the warning colour only when commands are refused or
/// there is no sandbox here), and on hover what that means ([`low_view::sandbox::tip`]).
fn sandbox_chip(
    ui: &mut Ui,
    look: &Look,
    sb: &low_types::SessionSandbox,
    mode: PermissionMode,
    now: Option<&low_types::SandboxStatus>,
) {
    let c = look.colors();
    let chip = low_view::sandbox::chip(sb);
    let ink = if chip.warn { c.warning } else { c.text_muted };
    ui.add_space(look.tokens().space.sp6);
    let g = look.layout(ui.ctx(), chip.text, Type::Small, ink, Fit::Extend);
    let (r, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(r.min, g, ink);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, chip.text));
    let tip = low_view::sandbox::tip(sb, mode, now);
    crate::ui::widgets::tooltip::show(&resp, &tip, None);
    ui.add_space(look.tokens().space.sp6);
}

/// Where a session's model runs: as the host says (`AppState::place`, from the snapshot
/// and `ModelChanged`), or, when it does not, as far as the state tells: the `local`
/// provider is this computer; a model whose reading speed is that of a local one is a
/// server the user runs; the rest are cloud models.
pub fn place_of(state: &AppState) -> Place {
    match state.place {
        Some(low_types::ModelPlace::Local) => Place::ThisComputer,
        Some(low_types::ModelPlace::Server) => Place::Server,
        Some(low_types::ModelPlace::Cloud) => Place::Cloud,
        None if state.model.starts_with("local/") => Place::ThisComputer,
        None if state.meter.read_tps > 0.0 && state.meter.read_tps < 5000.0 => Place::Server,
        None => Place::Cloud,
    }
}

/// What stands for the text of a message of files alone, so it may be sent.
const FILES_ONLY: &str = "\u{fffc}";

/// What the user did in the dock that the session carries out.
#[derive(Clone, Debug, PartialEq)]
pub enum DockAction {
    /// Enter or Send, with the text: a command, an answer or a message, as the session
    /// decides. The draft is empty again.
    Submit(String),
    /// A question was answered with its option's digit (`Op::AskAnswer` was sent).
    Answered(RequestId),
    /// The plan strip: open the inspector on Plan.
    OpenPlan,
    /// The context popover's "Open the Context tab".
    OpenContext,
    /// The model picker.
    Model(ModelAction),
    /// `@` completion wants the project's files.
    WantFiles,
    /// The mode picker's Allow everything: its confirmation first
    /// (`UiAction::Permissions(Choose)`, plan-frontier 3.1.3).
    AllowEverything,
    /// "Attach files…": the file picker.
    AttachFiles,
    /// Something done in the tray or a choice row.
    Tray(TrayAction),
}

/// The transcript's column for a chat area this wide (ui-spec.md 4.4): min(760, width − 48),
/// with 16 of side padding below 560, never narrower than 368.
pub fn column_width(avail: f32) -> f32 {
    let l = &low_view::tokens::Tokens::get().layout;
    let pad = if avail < l.column_pad_narrow_below {
        l.column_pad_min
    } else {
        l.column_pad
    };
    let floor = (l.chat_min - 2.0 * l.column_pad_min).min(avail);
    (avail - 2.0 * pad).min(l.column).max(floor)
}

/// The dock in the transcript's column: queued messages, the plan strip, the composer, the
/// status line and 8 of space.
pub fn dock(
    ui: &mut Ui,
    draft: &mut String,
    props: &ComposerProps<'_>,
    sink: &dyn OpSink,
    out: &mut Vec<DockAction>,
) {
    let look = look(ui);
    let avail = ui.available_width();
    let col = column_width(avail);
    let left = ui.cursor().left() + ((avail - col) / 2.0).max(0.0);
    let top = ui.cursor().top();
    let rect = Rect::from_min_size(pos2(left, top), vec2(col, ui.available_height()));
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let hint = composer_area(ui, draft, props, sink, out);
            // What the line says in place of its own: a refusal, the drop's words, the
            // composer's hint, a choice to make or a file read, the tray's total, a note.
            let idle = !props.state.busy;
            let drop = props
                .drop_words
                .map(str::to_string)
                .or_else(|| (props.dragged_files > 0).then(|| drop_hint(props.dragged_files)));
            let unknown = unknown_words(ui.ctx(), draft, props);
            let (hint, alert) = match (props.refusal, drop.as_deref(), hint, props.hold) {
                (Some(r), ..) => (Some(r.to_string()), true),
                (_, Some(d), ..) => (Some(d.to_string()), false),
                _ if unknown.is_some() => (unknown, true),
                (_, _, Some(h), _) => (Some(h), false),
                (.., Some(h)) if h.choice => (Some(h.words.clone()), true),
                (.., Some(h)) => (Some(low_view::attach::reading_line(&h.name)), false),
                _ => match props.files_line.filter(|_| idle) {
                    Some(l) => (Some(l.to_string()), false),
                    None => (props.note.filter(|_| idle).map(str::to_string), false),
                },
            };
            let sp = StatusProps {
                state: props.state,
                activity: props.activity,
                hint: hint.as_deref(),
                hint_alert: alert,
                local: props.local(),
                auto_compact: props.auto_compact,
                sandbox: props.sandbox,
                pending: props.pending,
            };
            let mut s_out = Vec::new();
            status_line::status_line(ui, &sp, sink, &mut s_out);
            out.extend(s_out.into_iter().map(|a| match a {
                StatusAction::OpenContext => DockAction::OpenContext,
            }));
            ui.add_space(look.tokens().space.sp8);
        },
    );
}

/// The history the Up key walks: this session's messages, then the project's others sent
/// since the app started; the last 50.
#[derive(Clone, Debug, Default)]
struct Sent(Vec<String>);

fn sent_id(cwd: &str) -> Id {
    Id::unique(("low-composer-sent", cwd))
}

/// The messages Up brings back, oldest first.
pub fn history(state: &AppState, sent: &[String]) -> Vec<String> {
    let mut list: Vec<String> = state
        .cells
        .iter()
        .filter(|c| c.kind == CellKind::User)
        .map(|c| c.text.clone())
        .collect();
    for s in sent {
        if !list.contains(s) {
            list.push(s.clone());
        }
    }
    let keep = low_view::tokens::Tokens::get().limits.composer_history;
    let cut = list.len().saturating_sub(keep);
    list.split_off(cut)
}

/// The composer's own state between frames.
#[derive(Clone, Copy, Debug, Default)]
struct Walk {
    /// Where Up and Down are in the history; `None`: not walking.
    at: Option<usize>,
    /// The pass this composer was last drawn in.
    pass: Option<u64>,
    /// Send and Stop were shown last frame: one that comes in morphs in (1.7 #5).
    send_shown: bool,
    stop_shown: bool,
}

fn walk_id(text_id: Id) -> Id {
    text_id.with("walk")
}

/// Put the caret at a character offset.
pub fn set_caret(ctx: &Context, id: Id, at: usize) {
    let mut st = TextEditState::load(ctx, id).unwrap_or_default();
    st.cursor
        .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
    st.store(ctx, id);
}

/// The composer, with the queued messages and the plan strip above it. Returns what the
/// status line should say instead of its own line ("Enter saves this line to LOW.md").
pub fn composer_area(
    ui: &mut Ui,
    draft: &mut String,
    props: &ComposerProps<'_>,
    sink: &dyn OpSink,
    out: &mut Vec<DockAction>,
) -> Option<String> {
    let ctx = ui.ctx().clone();
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let state = props.state;
    let id = text_id(&state.session.id.0);
    let w = ui.available_width();
    let compact_window = ctx.content_rect().width() < t.layout.breakpoint_compact;
    let compact = look.density == low_view::Density::Compact;
    let inner_gap = if compact { t.space.sp6 } else { t.space.sp8 };
    let border = t.stroke.hairline;
    let line = look.line(Type::Body);
    let ctl_h = look.size.control;
    // The tray, then the choice rows, above the text.
    let empty = Tray::default();
    let files = props.tray.unwrap_or(&empty);
    let now = ctx.input(|i| i.time);
    let pad = look.size.composer_pad;
    let tray_w = (w - 2.0 * (border + pad)).max(0.0);
    let tray_h = tray::height(ui, files, tray_w, now);
    let choice_h = tray::choice_height(ui, files, tray_w);
    let chips_h = if tray_h > 0.0 {
        tray_h + inner_gap + choice_h
    } else {
        0.0
    };
    let chrome = 2.0 * border + look.size.composer_pad + 2.0 * inner_gap + ctl_h + chips_h;

    // How many lines the text may take: 10, or what 40 % of the chat area allows.
    let l = &t.layout;
    let by_frac = ((props.chat_height * l.composer_max_frac - chrome) / line).floor();
    let mut max_lines = l.composer_max_lines.min(by_frac.max(1.0) as usize).max(1);
    let text_w = (w - 2.0 * (border + TEXT_PAD)).max(0.0);
    let rows = text_rows(&ctx, &look, draft, text_w);
    // A short window gives up the plan strip first, then the composer's height.
    let queued_h = queued_height(state);
    let status_h = look.size.status_line + t.space.sp8;
    let need = |lines: usize, strip: bool| {
        queued_h
            + status_h
            + chrome
            + rows.min(lines) as f32 * line
            + if strip { plan_strip::HEIGHT } else { 0.0 }
    };
    let room = props.chat_height - TRANSCRIPT_MIN_H;
    let mut strip = !state.todos.is_empty();
    if strip && need(max_lines, true) > room {
        strip = false;
    }
    if need(max_lines, strip) > room {
        max_lines = max_lines.min(SHORT_MAX_LINES);
    }

    let enabled = format::composer(&props.situation(draft)).enabled;

    // Above the box: the queued messages, then the plan shelf, which is the box's top
    // (drawn with it below).
    queued::queued(ui, &state.queued, sink);
    let shelf = strip.then(|| {
        ui.allocate_exact_size(vec2(w, plan_strip::HEIGHT), Sense::hover())
            .0
    });

    // Keys, before the text field sees them.
    let focused = ctx.memory(|m| m.has_focus(id));
    let mut walk: Walk = ctx.data(|d| d.get_temp(walk_id(id))).unwrap_or_default();
    let mut completion = Completion::load(&ctx, id);
    let mut submit = false;
    if focused && enabled {
        if let Some(KeyAction::Insert(token, item)) = completion.keys(&ctx) {
            let caret = completion::insert(draft, &token, &item);
            set_caret(&ctx, id, caret);
            walk.at = None;
        }
        // Ctrl+J adds a line, as Shift+Enter does in the text field.
        ctx.input_mut(|i| {
            for e in &mut i.events {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = e
                    && *key == Key::J
                    && modifiers.matches_exact(Modifiers::CTRL)
                {
                    *key = Key::Enter;
                    *modifiers = Modifiers::SHIFT;
                }
            }
        });
        let send_mods = if props.send_with_mod_enter {
            Modifiers::COMMAND
        } else {
            Modifiers::NONE
        };
        let sendable = format::composer(&props.situation(draft))
            .send
            .is_some_and(|s| s.enabled)
            && props.hold.is_none();
        if take_key(&ctx, send_mods, Key::Enter) && sendable {
            // A command no one has stays in the box, and the status line says so.
            if command_validity(draft, props).is_some_and(|v| v != Validity::Known) {
                ctx.data_mut(|d| d.insert_temp(tried_id(id), draft.clone()));
            } else {
                submit = true;
            }
        }
        if take_key(&ctx, Modifiers::SHIFT, Key::Tab) {
            sink.send(Op::SetMode {
                mode: state.mode.next(props.auto_allowed),
            });
        }
        if command_validity(draft, props) == Some(Validity::Unknown)
            && take_key(&ctx, Modifiers::NONE, Key::Tab)
        {
            // Tab on a command no one has lists them all.
            completion.show_all(completion::first_word(draft));
        }
        if take_key(&ctx, Modifiers::NONE, Key::Tab) {
            // Tab goes to the tray when it has files, else on: the next widget that wants
            // the focus takes it.
            match files.files.first() {
                Some(f) => {
                    let tile = tray::tile_id(id, f.token);
                    ctx.memory_mut(|m| m.request_focus(tile));
                }
                None => ctx.memory_mut(|m| m.move_focus(FocusDirection::Next)),
            }
        }
        if take_key(&ctx, Modifiers::NONE, Key::Escape) && draft.trim().is_empty() && state.busy {
            sink.send(Op::Interrupt);
        }
        // Up in an empty box brings back the previous message; Up and Down then walk.
        let sent: Sent = ctx
            .data(|d| d.get_temp(sent_id(&state.session.cwd)))
            .unwrap_or_default();
        let list = history(state, &sent.0);
        if walk.at.is_some_and(|k| list.get(k) != Some(draft)) {
            walk.at = None;
        }
        let walking = walk.at.is_some();
        if (draft.is_empty() || walking) && !list.is_empty() {
            if take_key(&ctx, Modifiers::NONE, Key::ArrowUp) {
                let k = walk.at.map_or(list.len() - 1, |k| k.saturating_sub(1));
                walk.at = Some(k);
                *draft = list[k].clone();
                set_caret(&ctx, id, draft.chars().count());
            } else if walking && take_key(&ctx, Modifiers::NONE, Key::ArrowDown) {
                match walk.at.map(|k| k + 1) {
                    Some(k) if k < list.len() => {
                        walk.at = Some(k);
                        *draft = list[k].clone();
                    }
                    _ => {
                        walk.at = None;
                        draft.clear();
                    }
                }
                set_caret(&ctx, id, draft.chars().count());
            }
        }
        // An option's digit answers a question from an empty box.
        if draft.is_empty()
            && let Some(Pending::Ask(q)) = state.pending.front()
            && let Some(k) = take_digit(&ctx, q.options.len())
        {
            sink.send(Op::AskAnswer {
                request: q.id,
                answer: q.options[k - 1].clone(),
            });
            out.push(DockAction::Answered(q.id));
        }
    } else if enabled {
        global_focus_keys(&ctx, id, draft);
    }

    // Focus starts in the composer when the session comes on screen, unless a card waits
    // for the user and the box is empty: then the card takes it.
    let pass = ctx.cumulative_pass_nr();
    let shown_again = walk.pass.is_none_or(|p| p + 1 < pass);
    walk.pass = Some(pass);
    if shown_again
        && enabled
        && ctx.memory(|m| m.focused()).is_none()
        && (state.pending.is_empty() || !draft.is_empty())
    {
        ctx.memory_mut(|m| m.request_focus(id));
    }

    // What the box shows for the text as it is now.
    let (placeholder, send, stop, hint) = {
        let v = format::composer(&props.situation(draft));
        (v.placeholder.to_string(), v.send, v.stop, v.hint)
    };

    // The box.
    let text_h = rows.min(max_lines) as f32 * line;
    let box_h = chrome + text_h;
    let (rect, _) = ui.allocate_exact_size(vec2(w, box_h), Sense::hover());
    // One object: the shelf and the box share one surface, outline and shadow.
    let text_box = rect;
    let rect = shelf.map_or(rect, |s| s.union(rect));
    let has_focus = ctx.memory(|m| m.has_focus(id));
    let p = painter(ui);
    let r = theme::corner(t.radius.xl);
    let (fill, outline) = if !enabled {
        (egui::Color32::TRANSPARENT, c.border_subtle)
    } else if has_focus {
        (c.raised, c.border_strong)
    } else {
        (c.raised, c.border)
    };
    // Raised (plan-frontier 1.5): a light shadow, the fill, and a hairline highlight on
    // the top edge; on focus a 3 pt glow ring grows in over `fast_ms` (5.1).
    if enabled {
        p.add(look.shadow(theme::Elevation::Raised).as_shape(rect, r));
    }
    p.rect(
        rect,
        r,
        fill,
        Stroke::new(border, outline),
        StrokeKind::Inside,
    );
    if enabled {
        let inset = t.radius.xl;
        p.hline(
            (rect.left() + inset)..=(rect.right() - inset),
            rect.top() + border + 0.5,
            Stroke::new(1.0, c.highlight),
        );
    }
    let glow = crate::ui::motion::Motion::fade(
        &ctx,
        id.with("low-glow"),
        has_focus && enabled,
        t.motion.fast_ms,
    );
    if glow > 0.0 {
        let w = 3.0 * glow;
        p.rect_stroke(
            rect.expand(w / 2.0),
            theme::corner(t.radius.xl + w / 2.0),
            Stroke::new(w, c.glow.gamma_multiply(glow)),
            StrokeKind::Middle,
        );
    }
    // Allow everything: a 2 pt `warning` rail on the box's top edge (plan-frontier 3.1.3).
    if state.mode == PermissionMode::AllowAll {
        let inset = t.radius.xl;
        let rail = Rect::from_min_size(
            pos2(rect.left() + inset, rect.top()),
            vec2((rect.width() - 2.0 * inset).max(0.0), 2.0),
        );
        p.rect_filled(rail, theme::corner(1.0), c.warning);
    }
    let dragging = props.dragged_files > 0 || props.drop_words.is_some();
    // The plan shelf: a hairline under it, then its contents, before the text in the Tab
    // order.
    if let Some(sr) = shelf {
        p.hline(
            (sr.left() + border)..=(sr.right() - border),
            sr.bottom() - border / 2.0,
            Stroke::new(border, c.border),
        );
        let inner = Rect::from_min_max(
            pos2(sr.left() + border, sr.top() + border),
            pos2(sr.right() - border, sr.bottom() - border),
        );
        let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
        if let Some(r) = plan_strip::plan_strip(&mut child, &state.todos, t.radius.xl - border)
            && r.clicked()
        {
            out.push(DockAction::OpenPlan);
        }
    }
    if let Some(rp) = state.reading.as_ref().filter(|r| r.total > 0) {
        let bar = Rect::from_min_size(
            pos2(rect.left() + t.space.sp12, rect.top()),
            vec2(rect.width() - 2.0 * t.space.sp12, READING_H),
        );
        let frac = rp.processed as f32 / rp.total as f32;
        let mut child = ui.new_child(UiBuilder::new().max_rect(bar));
        child.add(ProgressBar::new("Reading the prompt", frac).thin());
    }

    // The tray and the choice rows, then the text.
    if tray_h > 0.0 {
        let tray_rect = Rect::from_min_size(
            pos2(
                text_box.left() + border + pad,
                text_box.top() + border + pad,
            ),
            vec2(tray_w, tray_h),
        );
        let tp = TrayProps {
            tray: files,
            text_id: id,
            enabled,
            low_memory: props.low_memory,
            now,
        };
        let mut acts = Vec::new();
        tray::tray(ui, tray_rect, &tp, &mut acts);
        tray::choice_rows(
            ui,
            tray_rect.left(),
            tray_rect.bottom() + inner_gap,
            tray_w,
            &tp,
            &mut acts,
        );
        for a in acts {
            match a {
                TrayAction::FocusText => ctx.memory_mut(|m| m.request_focus(id)),
                TrayAction::FocusControls => {
                    let add = add_button_id(&ctx, id);
                    ctx.memory_mut(|m| match add {
                        Some(a) => m.request_focus(a),
                        None => m.request_focus(id),
                    });
                }
                a => out.push(DockAction::Tray(a)),
            }
        }
    }
    let text_rect = Rect::from_min_size(
        pos2(
            text_box.left() + border + TEXT_PAD,
            text_box.top() + border + look.size.composer_pad + chips_h,
        ),
        vec2(text_w, text_h),
    );
    let ink = if enabled { c.text } else { c.text_disabled };
    let mut child = ui.new_child(UiBuilder::new().max_rect(text_rect));
    // The caret never blinks (ui-spec.md 3.8), whatever the window's style says.
    child.visuals_mut().text_cursor.blink = false;
    if !enabled {
        child.disable();
    }
    let edit_out = {
        let user = completion::user_names(props.commands);
        let asking = matches!(state.pending.front(), Some(Pending::Ask(_)));
        let mut layouter = |ui: &Ui, buf: &dyn TextBuffer, wrap: f32| {
            let text = buf.as_str();
            // The command it starts with: `accent` when there is one, `warning` when not.
            let validity = if asking {
                None
            } else {
                slash::validity(text, &user)
            };
            let command = match validity {
                Some(Validity::Known) if enabled => Some(c.accent),
                Some(Validity::Unknown) if enabled => Some(c.warning),
                _ => None,
            };
            let mut job = match command {
                Some(color) => {
                    let lead = text.len() - text.trim_start().len();
                    let end = lead + completion::first_word(&text[lead..]).len();
                    let mut job = LayoutJob::default();
                    job.append(&text[..lead], 0.0, look.format(Type::Body, ink));
                    job.append(&text[lead..end], 0.0, look.format(Type::Body, color));
                    job.append(&text[end..], 0.0, look.format(Type::Body, ink));
                    job
                }
                None => LayoutJob::single_section(text.to_owned(), look.format(Type::Body, ink)),
            };
            job.wrap.max_width = wrap;
            ui.ctx().fonts_mut(|f| f.layout_job(job))
        };
        let edit = TextEdit::multiline(draft)
            .id(id)
            .frame(Frame::NONE)
            .margin(Margin::ZERO)
            .desired_rows(1)
            .desired_width(text_w)
            .hint_text(
                RichText::new(placeholder)
                    .color(c.text_muted)
                    .font(look.font(Type::Body))
                    .line_height(Some(line)),
            )
            .layouter(&mut layouter)
            .interactive(enabled)
            .event_filter(EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            });
        if rows > max_lines {
            let area = egui::ScrollArea::vertical()
                .id_salt(id.with("scroll"))
                .max_height(text_h)
                .auto_shrink([false, true]);
            crate::ui::widgets::scroll::show(&mut child, area, |ui| edit.show(ui))
        } else {
            edit.show(&mut child)
        }
    };
    let text_resp = edit_out
        .response
        .response
        .clone()
        .accessible_name(names::MESSAGE);

    // The control row.
    let ctl = Rect::from_min_size(
        pos2(
            rect.left() + border + inner_gap,
            rect.bottom() - border - inner_gap - ctl_h,
        ),
        vec2(rect.width() - 2.0 * (border + inner_gap), ctl_h),
    );
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(ctl)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = t.space.sp2;
    let price = pickers::effort_price(props.local(), &state.meter, props.has_turns());
    let levels = pickers::effort_levels(state.reasoning_control.as_ref());
    let effort_in_add = if compact_window {
        levels
            .clone()
            .map(|l| (state.reasoning, l, price.as_deref()))
    } else {
        None
    };
    let (add_resp, add) = pickers::add_menu(&mut row, effort_in_add, enabled);
    ctx.data_mut(|d| d.insert_temp(id.with("low-add-button"), add_resp.id));
    match add {
        Some(AddAction::Insert(choice)) => {
            insert_start(draft, choice, &ctx, id);
            walk.at = None;
        }
        Some(AddAction::AttachFiles) => out.push(DockAction::AttachFiles),
        Some(AddAction::Effort(level)) => sink.send(Op::SetReasoning { level }),
        None => {}
    }
    // Allow everything is offered when the engine lists it (or says nothing of its modes).
    let allow_all = state.modes.is_empty() || state.modes.contains(&PermissionMode::AllowAll);
    let (_, all) = pickers::mode_picker(
        &mut row,
        state.mode,
        props.auto_allowed,
        allow_all,
        compact_window,
        enabled,
        sink,
    );
    if all {
        out.push(DockAction::AllowEverything);
    }
    if !compact_window && let Some(sb) = props.sandbox {
        sandbox_chip(&mut row, &look, sb, state.mode, props.sandbox_now);
    }
    let (_, model) = pickers::model_picker(
        &mut row,
        &state.model,
        props.place,
        props.models,
        compact_window,
        enabled,
    );
    if let Some(m) = model {
        out.push(DockAction::Model(m));
    }
    if !compact_window {
        pickers::effort_picker(
            &mut row,
            state.reasoning,
            state.reasoning_control.as_ref(),
            price.as_deref(),
            enabled,
            sink,
        );
    }
    if props.plan {
        plan_badge(&mut row, &look);
    }
    // Stop and Send at the right.
    let mut right = row.new_child(
        UiBuilder::new()
            .max_rect(ctl)
            .layout(Layout::right_to_left(Align::Center)),
    );
    right.spacing_mut().item_spacing.x = t.space.sp6;
    // A button that comes in morphs in: it fades in from 0.9 of its size (1.7 #5). Not
    // when the composer itself has just come on screen.
    let send_in = send.is_some() && !walk.send_shown && !shown_again;
    let stop_in = stop && !walk.stop_shown && !shown_again;
    walk.send_shown = send.is_some();
    walk.stop_shown = stop;
    if let Some(mut send) = send {
        // A file that is read or waits for a choice holds Send, and its tooltip says which.
        let held = props.hold.map(|h| h.words.clone());
        if held.is_some() {
            send.enabled = false;
        }
        let resp = square(&mut right, &look, Square::Send(send, held), send_in);
        if resp.clicked() {
            submit = true;
            ctx.memory_mut(|m| m.request_focus(id));
        }
    }
    if stop && square(&mut right, &look, Square::Stop, stop_in).clicked() {
        sink.send(Op::Interrupt);
    }

    // Completion, from the text and caret as they are now.
    let mut caret = edit_out
        .cursor_range
        .filter(|_| has_focus || text_resp.has_focus())
        .map(|r| r.primary.index.0);
    // A press on the popup takes the focus from the text for a moment: it stays open.
    if completion.pointer_on(&ctx) {
        caret = completion.caret();
        ctx.memory_mut(|m| m.request_focus(id));
    }
    completion.set_caret(caret);
    let files = props.files;
    let shown = if enabled && !submit {
        completion.update(&ctx, draft, caret, files, props.commands, &state.cells)
    } else {
        completion.close();
        None
    };
    if let Some((token, items)) = shown {
        if token.kind == completion::Kind::Files && files.is_none() {
            out.push(DockAction::WantFiles);
        }
        if let Some(item) = completion.popup(&ctx, id, rect, &token, &items) {
            let caret = completion::insert(draft, &token, &item);
            set_caret(&ctx, id, caret);
            completion.close();
            ctx.memory_mut(|m| m.request_focus(id));
            ctx.request_repaint();
        }
    } else if !Menu::any_open(&ctx) {
        ctx.accesskit_node_builder(id, |n| {
            n.clear_active_descendant();
        });
    }

    if submit {
        let text = std::mem::take(draft);
        let key = sent_id(&state.session.cwd);
        let mut sent: Sent = ctx.data(|d| d.get_temp(key)).unwrap_or_default();
        if sent.0.last() != Some(&text) {
            sent.0.push(text.clone());
        }
        let keep = t.limits.composer_history;
        if sent.0.len() > keep {
            sent.0.drain(..sent.0.len() - keep);
        }
        ctx.data_mut(|d| d.insert_temp(key, sent));
        walk.at = None;
        completion.close();
        set_caret(&ctx, id, 0);
        out.push(DockAction::Submit(text));
    }
    completion.store(&ctx, id);
    ctx.data_mut(|d| d.insert_temp(walk_id(id), walk));

    // While files are dragged over the chat: the dashed outline 4 inside the box, its
    // contents faded to 40 %, and the words in the middle with the paperclip.
    let over = Motion::fade(&ctx, id.with("low-drop"), dragging, t.motion.fast_ms);
    if over > 0.0 {
        let p = ui.painter().clone();
        p.rect_filled(
            rect.shrink(border),
            theme::corner(t.radius.xl - border),
            fill.gamma_multiply(0.6 * over),
        );
        let words = props
            .drop_words
            .map(str::to_string)
            .unwrap_or_else(|| drop_hint(props.dragged_files));
        let mut p2 = p.clone();
        p2.multiply_opacity(over);
        queued::dashed_rect(
            &p2,
            rect.shrink(t.space.sp4),
            t.radius.xl - t.space.sp4,
            Stroke::new(2.0, c.accent),
        );
        let g = look.layout(&ctx, words, Type::UiMedium, c.text, Fit::Extend);
        let icon = t.size.fixed.icon;
        let total = icon + t.space.sp6 + g.size().x;
        let left = rect.center().x - total / 2.0;
        icons::paint(
            &p2,
            Icon::Paperclip,
            pos2(left + icon / 2.0, rect.center().y),
            icon,
            c.accent,
        );
        p2.galley(
            pos2(
                left + icon + t.space.sp6,
                rect.center().y - g.size().y / 2.0,
            ),
            g,
            c.text,
        );
    }

    hint.map(str::to_string)
}

/// What is known of the command the draft starts with; `None` when it starts with none or
/// a question waits for the draft as its answer.
fn command_validity(draft: &str, props: &ComposerProps<'_>) -> Option<Validity> {
    if matches!(props.state.pending.front(), Some(Pending::Ask(_))) {
        return None;
    }
    slash::validity(draft, &completion::user_names(props.commands))
}

/// Where the draft Enter was pressed on with a command no one has is kept.
fn tried_id(text_id: Id) -> Id {
    text_id.with("low-unknown-command")
}

/// The status line's words for a draft whose command no one has: the hint while it is
/// typed, and after Enter on it how to send it as text.
fn unknown_words(ctx: &Context, draft: &str, props: &ComposerProps<'_>) -> Option<String> {
    if command_validity(draft, props) != Some(Validity::Unknown) {
        return None;
    }
    let name = slash::command_name(draft)?;
    let id = text_id(&props.state.session.id.0);
    let tried = ctx.data(|d| d.get_temp::<String>(tried_id(id)));
    Some(if tried.as_deref() == Some(draft) {
        slash::unknown_note(name)
    } else {
        slash::unknown_hint(name)
    })
}

/// The Add button's id, as the last frame drew it (Tab from the tray goes there).
fn add_button_id(ctx: &Context, text_id: Id) -> Option<Id> {
    ctx.data(|d| d.get_temp::<Id>(text_id.with("low-add-button")))
}

/// What a drag of `n` files over the chat says when their names are not known.
pub fn drop_hint(n: usize) -> String {
    low_view::attach::drop_words(low_view::attach::Drop {
        attach: n as u32,
        ..Default::default()
    })
}

/// `@path` mentions of dropped files at the caret, ten at most (ui-spec.md 7.4); returns
/// how many were left out.
pub fn insert_mentions(ctx: &Context, id: Id, draft: &mut String, paths: &[String]) -> usize {
    let limit = low_view::tokens::Tokens::get().limits.mentions_per_drop;
    let shown: Vec<String> = paths.iter().take(limit).map(|p| format!("@{p}")).collect();
    insert_at_caret(ctx, id, draft, &shown.join(" "));
    paths.len().saturating_sub(limit)
}

/// Put `text` at the caret, a space before it when the text there has none and one after
/// it, and the caret after that: a reference such as `@src/lexer.rs:40-49` that the
/// inspector's "Comment to the agent" brings (ui-spec.md 6.9).
pub fn insert_at_caret(ctx: &Context, id: Id, draft: &mut String, text: &str) {
    let caret = TextEditState::load(ctx, id)
        .and_then(|s| s.cursor.char_range())
        .map_or(draft.chars().count(), |r| r.primary.index.0);
    let chars: Vec<char> = draft.chars().collect();
    let caret = caret.min(chars.len());
    let before: String = chars[..caret].iter().collect();
    let after: String = chars[caret..].iter().collect();
    let mut ins = String::new();
    if !before.is_empty() && !before.ends_with(char::is_whitespace) {
        ins.push(' ');
    }
    ins += text;
    if !after.starts_with(char::is_whitespace) {
        ins.push(' ');
    }
    *draft = format!("{before}{ins}{after}");
    set_caret(ctx, id, before.chars().count() + ins.chars().count());
}

/// The add menu's characters: `@` at the caret (after a space), `/` or `# ` at the start.
fn insert_start(draft: &mut String, choice: AddChoice, ctx: &Context, id: Id) {
    let caret = match choice {
        AddChoice::Mention => {
            let at = TextEditState::load(ctx, id)
                .and_then(|s| s.cursor.char_range())
                .map_or(draft.chars().count(), |r| r.primary.index.0);
            let chars: Vec<char> = draft.chars().collect();
            let at = at.min(chars.len());
            let before: String = chars[..at].iter().collect();
            let after: String = chars[at..].iter().collect();
            let space = if before.is_empty() || before.ends_with(char::is_whitespace) {
                ""
            } else {
                " "
            };
            *draft = format!("{before}{space}@{after}");
            before.chars().count() + space.len() + 1
        }
        AddChoice::Command => {
            if !draft.starts_with('/') {
                draft.insert(0, '/');
            }
            1
        }
        AddChoice::Note => {
            if !draft.starts_with("# ") {
                draft.insert_str(0, "# ");
            }
            2
        }
    };
    set_caret(ctx, id, caret);
    ctx.memory_mut(|m| m.request_focus(id));
}

/// Mod+L, or `/` typed while focus is outside any text field, focuses the composer; the
/// `/` starts a command when the box is empty.
fn global_focus_keys(ctx: &Context, id: Id, draft: &mut String) {
    if take_key(ctx, Modifiers::COMMAND, Key::L) {
        ctx.memory_mut(|m| m.request_focus(id));
        return;
    }
    if ctx.text_edit_focused() || Menu::any_open(ctx) {
        return;
    }
    let slash = ctx.input_mut(|i| {
        let before = i.events.len();
        i.events
            .retain(|e| !matches!(e, egui::Event::Text(t) if t == "/"));
        i.events.len() != before
    });
    if slash {
        if draft.is_empty() {
            draft.push('/');
        }
        set_caret(ctx, id, draft.chars().count());
        ctx.memory_mut(|m| m.request_focus(id));
    }
}

/// A digit 1 to `n` typed this frame (its text is taken, so the field does not insert it).
fn take_digit(ctx: &Context, n: usize) -> Option<usize> {
    if n == 0 {
        return None;
    }
    ctx.input_mut(|i| {
        let pos = i.events.iter().position(|e| {
            matches!(e, egui::Event::Text(t) if t.len() == 1
                && t.chars().next().and_then(|c| c.to_digit(10))
                    .is_some_and(|d| d >= 1 && d as usize <= n.min(9)))
        })?;
        let egui::Event::Text(t) = i.events.remove(pos) else {
            return None;
        };
        t.chars().next()?.to_digit(10).map(|d| d as usize)
    })
}

/// How many lines the text takes at this width (the placeholder's when empty: one).
fn text_rows(ctx: &Context, look: &Look, text: &str, width: f32) -> usize {
    if text.is_empty() {
        return 1;
    }
    let g = look.layout(
        ctx,
        text,
        Type::Body,
        egui::Color32::PLACEHOLDER,
        Fit::Wrap(width),
    );
    g.rows.len().max(1)
}

/// The height the queued rows take.
fn queued_height(state: &AppState) -> f32 {
    let t = low_view::tokens::Tokens::get();
    let n = state.queued.len();
    let rows = n.min(queued::MAX_ROWS) as f32 * (queued::ROW_H + t.space.sp4);
    let more = if n > queued::MAX_ROWS {
        t.type_scale.small.line + t.space.sp4
    } else {
        0.0
    };
    rows + more
}

/// The Send and Stop buttons: `control` square, radius `r.sm` (ui-spec.md 5.17). Send
/// fills `primary`.
enum Square {
    /// Send, with the tooltip that says why it waits, when it does.
    Send(format::SendButton, Option<String>),
    Stop,
}

fn square(ui: &mut Ui, look: &Look, kind: Square, appeared: bool) -> Response {
    let t = look.tokens();
    let c = look.colors();
    let side = look.size.control;
    let enabled = match &kind {
        Square::Send(s, _) => s.enabled,
        Square::Stop => true,
    } && ui.is_enabled();
    let (hit, resp) = allocate(ui, vec2(side, side), sense(enabled), None);
    let st = state(ui, &resp, enabled, None);
    // Coming in: a cross-fade from 0.9 of its size over `base_ms` on `enter` (1.7 #5).
    let morph = resp.id.with("low-morph");
    let curve = low_view::motion::Curve::enter();
    if appeared {
        crate::ui::motion::Motion::tween(ui.ctx(), morph, 0.0, 0, curve);
    }
    let k = crate::ui::motion::Motion::tween(ui.ctx(), morph, 1.0, t.motion.base_ms, curve);
    let rect = egui::Rect::from_center_size(hit.center(), hit.size() * (0.9 + 0.1 * k));
    if ui.is_rect_visible(hit) {
        let mut p = painter(ui);
        p.multiply_opacity(k);
        let r = theme::corner(t.radius.sm);
        let icon = t.size.fixed.icon;
        match &kind {
            Square::Send(..) if !enabled => {
                p.rect_filled(rect, r, c.hover);
                icons::paint(&p, Icon::ArrowUp, rect.center(), icon, c.text_disabled);
            }
            Square::Send(..) => {
                let fill = if st.pressed {
                    crate::ui::motion::mix(c.primary, c.background, 0.24)
                } else if st.hovered {
                    crate::ui::motion::mix(c.primary, c.background, 0.12)
                } else {
                    c.primary
                };
                p.rect_filled(rect, r, fill);
                icons::paint(&p, Icon::ArrowUp, rect.center(), icon, c.on_primary);
            }
            Square::Stop => {
                p.rect_filled(rect, r, c.overlay);
                if st.pressed {
                    p.rect_filled(rect, r, c.pressed);
                } else if st.hovered {
                    p.rect_filled(rect, r, c.hover);
                }
                p.rect_stroke(
                    rect,
                    r,
                    Stroke::new(t.stroke.hairline, c.border_strong),
                    StrokeKind::Inside,
                );
                icons::paint(&p, Icon::Stop, rect.center(), icon, c.text);
            }
        }
        if st.ring {
            focus_ring(&p, hit, t.radius.sm, look);
        }
    }
    let (name, tip, keys) = match &kind {
        Square::Send(s, held) => (
            s.name,
            held.as_deref().unwrap_or(s.tooltip),
            Keys::from(Key::Enter),
        ),
        Square::Stop => (names::STOP, names::STOP, Keys::from(Key::Escape)),
    };
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    let shortcut = keys.text();
    ui.ctx()
        .accesskit_node_builder(resp.id, |n| n.set_keyboard_shortcut(shortcut));
    tooltip::show(&resp, tip, Some(&keys));
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_column_follows_section_4_4() {
        assert_eq!(column_width(1200.0), 760.0);
        assert_eq!(column_width(700.0), 652.0);
        assert_eq!(column_width(500.0), 468.0, "16 of padding below 560");
        assert_eq!(column_width(380.0), 368.0, "never narrower than 368");
    }

    #[test]
    fn a_drop_names_how_many_files() {
        assert_eq!(drop_hint(1), "Drop to attach 1 file");
        assert_eq!(drop_hint(2), "Drop to attach 2 files");
    }
}
