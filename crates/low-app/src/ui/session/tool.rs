//! Tool rows, cards and groups (ui-spec.md 5.20).
//!
//! A row is `tool_row` high: the state's glyph in a column 16 wide, the verb in
//! `code_small` and the neutral `tool` colour, the argument in `quiet` (cut in the middle
//! when it is a path), the details in `text_muted`, and a chevron when there is output to
//! show. The log stays quiet (plan-frontier 1.2): a failure is a cross in `error_quiet`
//! with its details in `text_muted`, and counts like `+18 −4` are in the quiet diff colours
//! until the row is hovered. When a row's state changes on screen its glyph cross-fades
//! with a 1.15 to 1 pop (1.7 #10); the chevron turns as the disclosure's does. Open, it is a card: the row as
//! a header 32 high, the output in `code_small` `text_muted` (at most 12 lines high, then it
//! scrolls), and a foot when only part of it shows or it was capped. A running tool that
//! prints shows its last 6 lines. A failure stays closed while the turn goes on (the agent
//! handled it); it opens by itself with its last 12 lines only when it is the last action of
//! a turn that ended in failure, or the user's own `!` command (the failure rule of
//! plan-frontier 1.2). `edit` and `write` stay closed. In the Steps view every call belongs to
//! a titled step ([`low_view::group::steps`]): a step line on the trace rail, which opens to
//! list its trace rows, indented 24.

use crate::ui::icons::{self, Glyph};
use crate::ui::motion::Motion;
use crate::ui::theme::{self, Colors32, Fit, Look, Type};
use crate::ui::widgets::diff::DiffView;
use crate::ui::widgets::disclosure::paint_chevron;
use crate::ui::widgets::{Button, focus_ring_inside, state};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Color32, Context, Galley, Id, Key, Label, Rect, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder,
    WidgetInfo, pos2, vec2,
};
use low_core::config::ToolSteps;
use low_view::Cell;
use low_view::group::{self, ToolState};
use std::sync::Arc;

/// The glyph column, the chevron, and a card's header and foot (ui-spec.md 5.20).
const GLYPH_COL: f32 = 16.0;
const CHEVRON: f32 = 12.0;
const HEADER: f32 = 32.0;
const HEADER_PAD_LEFT: f32 = 6.0;
const HEADER_PAD_RIGHT: f32 = 10.0;
const FOOT: f32 = 28.0;
/// The body's padding: 8 12 10 30, so the output starts under the verb.
const BODY_TOP: f32 = 8.0;
const BODY_RIGHT: f32 = 12.0;
const BODY_BOTTOM: f32 = 10.0;
const BODY_LEFT: f32 = 30.0;
/// The steps of an open group are indented 24.
pub const STEP_INDENT: f32 = 24.0;
/// Between the steps of an open group when one of them is a card.
const STEP_GAP: f32 = 4.0;

/// How much of a tool's output shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Open {
    /// A row.
    Closed,
    /// A card with the last n lines.
    Tail(usize),
    /// A card with all the output loaded, at most 12 lines high, then scrolling.
    Full,
}

impl Open {
    pub fn is_open(self) -> bool {
        self != Open::Closed
    }
}

/// The state a tool row shows: [`group::tool_state`], except that a command that exited
/// with a code other than 0 is failed (ui-spec.md 5.20: `exit 101 · 3.2 s` in `error`),
/// though the engine hands its output to the model as a result rather than an error.
pub fn state_of(
    cell: &Cell,
    pending: &std::collections::VecDeque<low_types::Pending>,
) -> ToolState {
    let st = group::tool_state(cell, pending);
    let exited = |d: &str| {
        d.strip_prefix("exit ")
            .and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next())
            .is_some_and(|code| !code.is_empty() && code != "0")
    };
    let command = group::verb_and_argument(&cell.title).0 == "bash";
    match &cell.summary {
        Some(s) if st == ToolState::Done && command && s.detail.as_deref().is_some_and(exited) => {
            ToolState::Failed
        }
        _ => st,
    }
}

/// How much of a tool cell shows: the user's choice when they made one, else the rules of
/// 5.20 for its state, and every card open with Settings › Tool steps › Open. `loud`: a
/// failure here is the user's to handle ([`failure_is_loud`]), so it opens.
pub fn open_of(
    cell: &Cell,
    state: ToolState,
    user: Option<bool>,
    steps: ToolSteps,
    loud: bool,
) -> Open {
    let output = !cell.text.trim().is_empty();
    match user {
        Some(true) if output => return Open::Full,
        Some(_) => return Open::Closed,
        None => {}
    }
    if !output {
        return Open::Closed;
    }
    // The start card of a background command (plan-windows-shell 2.3): "Started in the
    // background · b1", with Show output.
    if cell.process.is_some() {
        return Open::Full;
    }
    if steps == ToolSteps::Open {
        return Open::Full;
    }
    let (verb, _) = group::verb_and_argument(&cell.title);
    if matches!(verb, "edit" | "write") {
        return Open::Closed;
    }
    let l = &low_view::Tokens::get().limits;
    match state {
        ToolState::Running | ToolState::Waiting => Open::Tail(l.tool_live_lines),
        ToolState::Failed if loud => Open::Tail(l.tool_failed_lines),
        _ => Open::Closed,
    }
}

/// Whether a failure of tool cell `i` is the user's to handle (plan-frontier 1.2): the
/// user's own `!` command, or the last action of a turn that ended in failure (an error
/// after it in its turn, or the session's problem after the last turn).
pub fn failure_is_loud(i: usize, state: &low_view::AppState) -> bool {
    let cells = &state.cells;
    let Some(cell) = cells.get(i) else {
        return false;
    };
    if cell.summary.as_ref().is_some_and(|s| s.by_user) {
        return true;
    }
    let rest = &cells[i + 1..];
    let end = rest
        .iter()
        .position(|c| c.kind == low_view::CellKind::User)
        .unwrap_or(rest.len());
    let turn = &rest[..end];
    if turn.iter().any(|c| c.kind == low_view::CellKind::Tool) {
        return false;
    }
    let last_turn = end == rest.len();
    if last_turn && state.busy {
        return false;
    }
    turn.iter()
        .any(|c| c.kind == low_view::CellKind::Notice(low_types::Level::Error))
        || (last_turn && state.problem.is_some())
}

/// What a card's foot says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Foot {
    /// Only the last lines show: "212 lines · the last 12 shown", and "Show all".
    Partial { lines: usize, shown: usize },
    /// The output was cut to save context; the whole of it is in a file.
    Capped(String),
    /// The call started a background command (plan-windows-shell 2.3): "Started in the
    /// background · b1", and "Show output", which shows it in the Agents tab.
    Started { id: String, call: String },
    /// A `bash` call running in the foreground: "Keep running in the background"
    /// (`Op::BackgroundCall`), offered once its session's status line names the call as
    /// its own ([`mark_foreground`]; a sub-agent's call, in its sheet, is not). `partial`:
    /// only the last lines show, as [`Foot::Partial`] says, which it says otherwise.
    KeepRunning {
        call: String,
        partial: Option<(usize, usize)>,
    },
}

/// A tool cell laid out.
pub struct ToolLayout {
    pub verb: String,
    pub argument: String,
    pub open: Open,
    /// The output shown, and how high its view is.
    pub body: Option<(Arc<Galley>, f32)>,
    /// An `edit` or `write` whose output is a diff: the diff, shown in the diff view
    /// (5.23), and how high that view is.
    pub diff: Option<(String, f32)>,
    pub foot: Option<Foot>,
    pub height: f32,
    pub output: bool,
    /// A web search opened: its results, drawn as links, and how high their list is.
    pub results: Option<(Vec<low_types::WebSource>, f32)>,
    /// The call started a background command: the row's details say so ("started · b1",
    /// "background · b2") in place of the result's.
    pub tag: Option<String>,
}

/// The output of an `edit` or `write`: a unified diff.
fn is_diff(text: &str) -> bool {
    text.lines().any(|l| l.starts_with("@@"))
}

/// The unified diff in a tool's output: from its first file or hunk header on (an edit's
/// output starts with a sentence).
fn unified_of(text: &str) -> &str {
    let mut at = 0;
    for l in text.split_inclusive('\n') {
        if l.starts_with("--- ") || l.starts_with("@@") {
            return &text[at..];
        }
        at += l.len();
    }
    text
}

/// Lay out a tool cell for a width.
pub fn layout(ctx: &Context, look: &Look, cell: &Cell, open: Open, width: f32) -> ToolLayout {
    let (verb, arg) = group::verb_and_argument(&cell.title);
    let output = !cell.text.trim().is_empty();
    let row = look.size.tool_row;
    let mut out = ToolLayout {
        verb: verb.to_string(),
        argument: arg.to_string(),
        open,
        body: None,
        diff: None,
        foot: None,
        height: row,
        output,
        results: None,
        tag: low_view::procs::cell_tag(cell),
    };
    // A web search: "Searched the web · query · 5 results", which opens to its results;
    // while the provider runs it, "Searching the web · query…" ("Opening docs.rs…").
    if let Some(s) = &cell.search {
        let results = s.results.clone().unwrap_or_default();
        let w = low_view::search::words(s, low_view::search::running(cell));
        (out.verb, out.argument) = if w.phrase {
            (format!("{} {}", w.name, w.argument), String::new())
        } else {
            (w.name, w.argument)
        };
        out.output = !results.is_empty() && !cell.streaming;
        if open.is_open() && out.output {
            let line = look.tokens().stroke.hairline;
            let h = super::search::results_height(look, results.len());
            out.height = line + HEADER + line + BODY_TOP + h + BODY_BOTTOM + line;
            out.results = Some((results, h));
        } else {
            out.open = Open::Closed;
        }
        return out;
    }
    if !open.is_open() {
        return out;
    }
    let t = look.tokens();
    let line = t.stroke.hairline;
    let text = cell.text.trim_end_matches('\n');
    let lines: Vec<&str> = text.split('\n').collect();
    let (shown, foot) = match open {
        Open::Tail(n) if lines.len() > n => (
            lines[lines.len() - n..].join("\n"),
            Some(Foot::Partial {
                lines: lines.len(),
                shown: n,
            }),
        ),
        _ => (text.to_string(), None),
    };
    let foot = foot.or_else(|| {
        cell.summary
            .as_ref()
            .and_then(|s| s.spilled.clone())
            .map(Foot::Capped)
    });
    // A background command's start card, and a running `bash` call that can go there.
    let foot = match (&cell.process, &cell.call) {
        (Some(id), Some(call)) if foot.is_none() => Some(Foot::Started {
            id: id.clone(),
            call: call.clone(),
        }),
        (None, Some(call)) if low_view::procs::can_background(cell) => Some(Foot::KeepRunning {
            call: call.clone(),
            partial: match foot {
                Some(Foot::Partial { lines, shown }) => Some((lines, shown)),
                _ => None,
            },
        }),
        _ => foot,
    };
    if matches!(verb, "edit" | "write") && is_diff(text) {
        let unified = unified_of(text).to_string();
        // The card's diff wraps inside it (D2-20), so its height is the width's.
        let diff_w = (width - 2.0 * line).max(1.0);
        if let Some(h) = crate::ui::widgets::diff::wrapped_height(
            ctx,
            look,
            &unified,
            diff_w,
            t.limits.tool_output_lines,
        ) {
            let capped = cell
                .summary
                .as_ref()
                .and_then(|s| s.spilled.clone())
                .map(Foot::Capped);
            let foot_h = capped.as_ref().map_or(0.0, |_| line + FOOT);
            out.height = line + HEADER + line + h + foot_h + line;
            out.diff = Some((unified, h));
            out.foot = capped;
            return out;
        }
    }
    let galley = body_galley(ctx, look, &shown, is_diff(text));
    let max = t.limits.tool_output_lines as f32 * look.line(Type::CodeSmall);
    let view = galley.size().y.min(max);
    let body_h = BODY_TOP + view + BODY_BOTTOM;
    let foot_h = foot.as_ref().map_or(0.0, |_| line + FOOT);
    out.height = line + HEADER + line + body_h + foot_h + line;
    out.body = Some((galley, view));
    out.foot = foot;
    let _ = width;
    out
}

/// The output as a galley, its lines not wrapped; a diff's added and removed lines in
/// their colours (`edit` and `write` show theirs in the diff view instead).
fn body_galley(ctx: &Context, look: &Look, text: &str, diff: bool) -> Arc<Galley> {
    let c = look.colors();
    let mut job = LayoutJob::default();
    let plain = look.format(Type::CodeSmall, c.text_muted);
    for (i, l) in text.split('\n').enumerate() {
        if i > 0 {
            job.append("\n", 0.0, plain.clone());
        }
        let color = if !diff {
            c.text_muted
        } else if l.starts_with('+') && !l.starts_with("+++") {
            c.diff_add
        } else if l.starts_with('-') && !l.starts_with("---") {
            c.diff_del
        } else {
            c.text_muted
        };
        let mut f = plain.clone();
        f.color = color;
        job.append(l, 0.0, f);
    }
    job.wrap = TextWrapping::no_max_width();
    ctx.fonts_mut(|f| f.layout_job(job))
}

/// The widget's state for a group's state.
fn glyph_of(state: ToolState, c: &Colors32) -> (Glyph, Color32) {
    use crate::ui::widgets::ToolState as W;
    let w = match state {
        ToolState::Running => W::Running,
        ToolState::Waiting => W::WaitingForApproval,
        ToolState::Done => W::Done,
        ToolState::Failed => W::Failed,
        ToolState::Denied | ToolState::Stopped => W::Stopped,
    };
    match state {
        // A failure the agent handled is a log line, not an alarm (plan-frontier 1.2).
        ToolState::Failed => (Glyph::Cross, c.error_quiet),
        _ => w.glyph(c),
    }
}

/// The glyph of a row whose state changed on screen: the old one fading out under the new
/// one, which pops from 1.15 to 1 over `fast_ms` (1.7 #10). The first time a row is drawn
/// its glyph is still.
fn paint_glyph(ui: &Ui, p: &egui::Painter, id: Id, state: ToolState, at: egui::Pos2, size: f32) {
    let c = theme::look(ui).colors();
    paint_mark(ui, p, id, glyph_of(state, &c), at, size);
}

/// [`paint_glyph`] for any glyph and colour: a new one cross-fades in with the pop.
fn paint_mark(
    ui: &Ui,
    p: &egui::Painter,
    id: Id,
    mark: (Glyph, Color32),
    at: egui::Pos2,
    size: f32,
) {
    let ctx = ui.ctx();
    let m = &low_view::Tokens::get().motion;
    let key = id.with("low-glyph");
    type Marks = ((Glyph, Color32), (Glyph, Color32), u32);
    let (mut prev, mut cur, mut n) = ctx
        .data(|d| d.get_temp::<Marks>(key))
        .unwrap_or((mark, mark, 0));
    if cur != mark {
        (prev, cur, n) = (cur, mark, n + 1);
        ctx.data_mut(|d| d.insert_temp(key, (prev, cur, n)));
    } else if n == 0 {
        ctx.data_mut(|d| d.insert_temp(key, (prev, cur, n)));
    }
    let v = Motion::tween(
        ctx,
        key,
        n as f32,
        m.fast_ms,
        low_view::motion::Curve::enter(),
    );
    let k = (1.0 - (n as f32 - v)).clamp(0.0, 1.0);
    if k < 1.0 && prev != cur {
        let mut old = p.clone();
        old.set_opacity(p.opacity() * (1.0 - k));
        icons::paint(&old, prev.0, at, size, prev.1);
    }
    // The pop, in steps of 0.05 so the icon cache holds a few sizes only.
    let pop = m.pop_scale - (m.pop_scale - 1.0) * k;
    let pop = if n == 0 {
        1.0
    } else {
        (pop * 20.0).round() / 20.0
    };
    let mut new = p.clone();
    new.set_opacity(p.opacity() * if n == 0 { 1.0 } else { k });
    // A running tool's or sub-agent's spinner turns.
    let look = theme::look(ui);
    crate::ui::widgets::status::paint_mark(&new, &look, cur.0, at, size * pop, cur.1);
}

/// The state as a word, for the row's accessible value.
pub fn state_word(state: ToolState) -> &'static str {
    match state {
        ToolState::Running => "running",
        ToolState::Waiting => "waiting for approval",
        ToolState::Done => "done",
        ToolState::Failed => "failed",
        ToolState::Denied => "denied",
        ToolState::Stopped => "stopped",
    }
}

/// What a row shows, apart from its layout.
pub struct RowFacts<'a> {
    pub glyph: ToolState,
    pub verb: &'a str,
    pub argument: &'a str,
    pub details: &'a str,
    /// The argument is a path: it is cut in the middle.
    pub path: bool,
    /// There is something to open.
    pub chevron: bool,
    pub open: bool,
    /// Its accessible name and value.
    pub name: &'a str,
    pub value: &'a str,
    /// The focus pull (plan-frontier 1.2): 0 at rest, 1 while its step is hovered or
    /// focused, when the argument lifts from `quiet` to `text_muted`.
    pub lift: f32,
    /// Words, not a command (a web search, "Searched the web · query · 5 results"): the
    /// verb in `small` and the parts joined by " · ".
    pub prose: bool,
}

/// Draw a tool row (or a card's header, `header`) in `rect`. Returns whether it was used to
/// open or close it.
pub fn row_paint(ui: &mut Ui, rect: Rect, f: &RowFacts<'_>, header: bool, id: Id) -> bool {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let hit = if header {
        rect
    } else {
        rect.expand2(vec2(t.space.sp6, 0.0))
    };
    let resp = ui.interact(hit, id, Sense::click());
    let st = state(ui, &resp, true, None);
    let p = ui.painter().clone();
    let r = if header {
        egui::CornerRadius {
            nw: theme::corner(t.radius.md).nw,
            ne: theme::corner(t.radius.md).ne,
            ..Default::default()
        }
    } else {
        theme::corner(t.radius.sm)
    };
    if st.hovered && f.chevron {
        p.rect_filled(hit, r, c.hover);
    }
    if st.pressed && f.chevron {
        p.rect_filled(hit, r, c.pressed);
    }
    let y = rect.center().y;
    let left = rect.left() + if header { HEADER_PAD_LEFT } else { 0.0 };
    let right = rect.right() - if header { HEADER_PAD_RIGHT } else { 0.0 };
    let gs = t.size.fixed.status_glyph;
    paint_glyph(ui, &p, id, f.glyph, pos2(left + GLYPH_COL / 2.0, y), gs);
    let mut x = left + GLYPH_COL + t.space.sp8;
    let (verb_type, verb_ink) = if f.prose {
        (Type::Small, c.text)
    } else {
        (Type::CodeSmall, c.tool)
    };
    let verb = look.layout(ui.ctx(), f.verb, verb_type, verb_ink, Fit::Extend);
    p.galley(pos2(x, y - verb.size().y / 2.0), verb.clone(), verb_ink);
    x += verb.size().x + t.space.sp8;
    // Prose rows put a quiet " · " between their parts.
    let dot = |x: &mut f32| {
        if f.prose {
            let g = look.layout(ui.ctx(), "·", Type::Small, c.quiet, Fit::Extend);
            p.galley(pos2(*x, y - g.size().y / 2.0), g.clone(), c.quiet);
            *x += g.size().x + t.space.sp8;
        }
    };
    if !f.argument.is_empty() || !f.details.is_empty() {
        dot(&mut x);
    }
    let end = if f.chevron {
        right - CHEVRON - t.space.sp8
    } else {
        right
    };
    let details = details_galley(ui.ctx(), &look, f.details, f.glyph, st.hovered);
    let arg_room = (end - x - details.size().x - t.space.sp8).max(0.0);
    let arg_text = if f.path {
        look.elide_path(ui.ctx(), f.argument, Type::CodeSmall, arg_room)
    } else {
        f.argument.to_string()
    };
    let quiet = crate::ui::motion::mix(c.quiet, c.text_muted, f.lift);
    let (arg_type, arg_ink) = if f.prose {
        (Type::Small, c.text_muted)
    } else {
        (Type::CodeSmall, quiet)
    };
    let arg = look.layout(
        ui.ctx(),
        arg_text,
        arg_type,
        arg_ink,
        Fit::Truncate(arg_room),
    );
    p.galley(pos2(x, y - arg.size().y / 2.0), arg.clone(), arg_ink);
    if !f.argument.is_empty() {
        x += arg.size().x + t.space.sp8;
        if !f.details.is_empty() {
            dot(&mut x);
        }
    }
    p.galley(
        pos2(x, y - details.size().y / 2.0),
        details.clone(),
        c.text_muted,
    );
    if f.chevron {
        let turn = Motion::tween(
            ui.ctx(),
            id.with("low-chevron"),
            f32::from(u8::from(f.open)),
            t.motion.fast_ms,
            low_view::motion::Curve::in_out(),
        );
        paint_chevron(
            &p,
            pos2(right - CHEVRON / 2.0, y),
            CHEVRON,
            c.text_disabled,
            turn,
        );
    }
    if st.ring {
        focus_ring_inside(&p, hit, t.radius.sm, &look);
    }
    let (name, value, open, chevron) = (f.name.to_string(), f.value.to_string(), f.open, f.chevron);
    resp.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Button, true, &name);
        info.current_text_value = Some(value.clone());
        info
    });
    if chevron {
        ui.ctx()
            .accesskit_node_builder(resp.id, |n| n.set_expanded(open));
    }
    let keys =
        resp.has_focus() && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space));
    f.chevron && (resp.clicked() || keys)
}

/// The details in `small`: `text_muted` (a failure's "exit 101" too), or `warning` for a
/// wait; counts like `+18 −4` in the quiet diff colours, in full when `hovered`.
fn details_galley(
    ctx: &Context,
    look: &Look,
    text: &str,
    state: ToolState,
    hovered: bool,
) -> Arc<Galley> {
    let c = look.colors();
    let base = match state {
        ToolState::Waiting => c.warning,
        _ => c.text_muted,
    };
    let (add, del) = if hovered {
        (c.diff_add, c.diff_del)
    } else {
        (c.diff_add_quiet, c.diff_del_quiet)
    };
    let mut job = LayoutJob::default();
    let words: Vec<&str> = text.split(' ').collect();
    for (i, w) in words.iter().enumerate() {
        let color = if is_count(w, '+') {
            add
        } else if is_count(w, '−') || is_count(w, '-') {
            del
        } else {
            base
        };
        let sep = if i + 1 < words.len() { " " } else { "" };
        job.append(
            &format!("{w}{sep}"),
            0.0,
            look.numbers_format(Type::Small, color),
        );
    }
    job.wrap = TextWrapping::no_max_width();
    ctx.fonts_mut(|f| f.layout_job(job))
}

fn is_count(w: &str, sign: char) -> bool {
    w.strip_prefix(sign)
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// What the user did on a tool card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardOutcome {
    /// The row or header: open or close.
    Toggle,
    /// "Show all" in the foot.
    ShowAll,
    /// "Copy path" of a capped output's file.
    CopyPath(String),
}

/// Draw a tool cell (a row, or a card when open) in `rect`.
pub fn paint(
    ui: &mut Ui,
    rect: Rect,
    l: &ToolLayout,
    facts: &RowFacts<'_>,
    id: Id,
) -> Option<CardOutcome> {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    // A call that started a background command says so in place of its result's details.
    let (tagged, said);
    let facts = match &l.tag {
        Some(tag) => {
            said = format!("{}, {tag}", state_word(facts.glyph));
            tagged = RowFacts {
                details: tag,
                value: &said,
                ..*facts
            };
            &tagged
        }
        None => facts,
    };
    if !l.open.is_open() {
        return row_paint(ui, rect, facts, false, id.with("row")).then_some(CardOutcome::Toggle);
    }
    let line = t.stroke.hairline;
    let mut out = None;
    ui.painter().rect(
        rect,
        theme::corner(t.radius.md),
        c.surface,
        Stroke::new(line, c.border_subtle),
        StrokeKind::Inside,
    );
    let head = Rect::from_min_size(
        rect.min + vec2(line, line),
        vec2(rect.width() - 2.0 * line, HEADER),
    );
    if row_paint(ui, head, facts, true, id.with("row")) {
        out = Some(CardOutcome::Toggle);
    }
    let stroke = Stroke::new(line, c.border_subtle);
    ui.painter()
        .hline(rect.x_range(), head.bottom() + line / 2.0, stroke);
    if let Some((unified, h)) = &l.diff {
        let body = Rect::from_min_size(
            pos2(rect.left() + line, head.bottom() + line),
            vec2(rect.width() - 2.0 * line, *h),
        );
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(body)
                .id_salt(id.with("diff"))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(body.intersect(ui.clip_rect()));
        DiffView::new(unified, l.argument.as_str())
            .max_lines(t.limits.tool_output_lines)
            .wrap()
            .show(&mut child);
        if let Some(foot) = &l.foot {
            let r = Rect::from_min_size(
                pos2(rect.left() + line, body.bottom() + line),
                vec2(rect.width() - 2.0 * line, FOOT),
            );
            ui.painter()
                .hline(rect.x_range(), body.bottom() + line / 2.0, stroke);
            out = foot_paint(ui, r, foot, id.with("foot")).or(out);
        }
    }
    if let Some((results, h)) = &l.results {
        let inner = Rect::from_min_size(
            pos2(
                rect.left() + line + BODY_LEFT,
                head.bottom() + line + BODY_TOP,
            ),
            vec2(rect.width() - 2.0 * line - BODY_LEFT - BODY_RIGHT, *h),
        );
        super::search::paint_results(ui, inner, results, id.with("results"));
    }
    if let Some((galley, view)) = &l.body {
        let body = Rect::from_min_size(
            pos2(rect.left() + line, head.bottom() + line),
            vec2(rect.width() - 2.0 * line, BODY_TOP + view + BODY_BOTTOM),
        );
        let inner = Rect::from_min_max(
            pos2(body.left() + BODY_LEFT, body.top() + BODY_TOP),
            pos2(body.right() - BODY_RIGHT, body.top() + BODY_TOP + view),
        );
        let mut child = ui.new_child(UiBuilder::new().max_rect(inner).id_salt(id.with("body")));
        child.set_clip_rect(inner.intersect(ui.clip_rect()));
        let label = Label::new(galley.clone()).selectable(true);
        if galley.size().x <= inner.width() && galley.size().y <= *view + 0.5 {
            child.place(Rect::from_min_size(inner.min, galley.size()), label);
        } else {
            egui::ScrollArea::both()
                .id_salt(id.with("out"))
                .auto_shrink([false, false])
                .max_height(*view)
                .show(&mut child, |ui| {
                    ui.add(label);
                });
        }
        if let Some(foot) = &l.foot {
            let r = Rect::from_min_size(
                pos2(rect.left() + line, body.bottom() + line),
                vec2(rect.width() - 2.0 * line, FOOT),
            );
            ui.painter()
                .hline(rect.x_range(), body.bottom() + line / 2.0, stroke);
            out = foot_paint(ui, r, foot, id.with("foot")).or(out);
        }
    }
    out
}

fn foot_paint(ui: &mut Ui, r: Rect, foot: &Foot, id: Id) -> Option<CardOutcome> {
    let look = theme::look(ui);
    let c = look.colors();
    let t = look.tokens();
    let (text, button) = match foot {
        Foot::Partial { lines, shown } => (
            format!(
                "{} lines · the last {} shown",
                low_view::format::count(*lines as u64),
                shown
            ),
            "Show all",
        ),
        Foot::Capped(path) => (
            format!("Capped to save context. Full output: {path}"),
            "Copy path",
        ),
        Foot::Started { id, .. } => (
            low_view::procs::card_words(id),
            low_view::words::SHOW_OUTPUT,
        ),
        Foot::KeepRunning { call, partial } => {
            let said = partial.map(|(lines, shown)| {
                format!(
                    "{} lines · the last {} shown",
                    low_view::format::count(lines as u64),
                    shown
                )
            });
            match (foreground(ui.ctx(), call), said) {
                (true, said) => (
                    said.unwrap_or_default(),
                    low_view::words::KEEP_RUNNING_IN_BACKGROUND,
                ),
                (false, Some(said)) => (said, "Show all"),
                (false, None) => return None,
            }
        }
    };
    let b = Button::new(button).ghost().small();
    let bw = b.width(ui);
    let x = r.left() + BODY_LEFT;
    let g = look.layout(
        ui.ctx(),
        text.clone(),
        Type::Small,
        c.text_muted,
        Fit::Truncate((r.right() - x - bw - t.space.sp8 - HEADER_PAD_RIGHT).max(0.0)),
    );
    let at = pos2(x, r.center().y - g.size().y / 2.0);
    ui.painter().galley(at, g.clone(), c.text_muted);
    // A background command's line is read, as its button names only what it does.
    if let Foot::Started { .. } = foot {
        let said = ui.interact(
            Rect::from_min_size(at, g.size()),
            id.with("said"),
            Sense::hover(),
        );
        said.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
    }
    let br = Rect::from_min_size(
        pos2(
            (x + g.size().x + t.space.sp8).min(r.right() - HEADER_PAD_RIGHT - bw),
            r.center().y - 12.0,
        ),
        vec2(bw, 24.0),
    );
    if ui.place(br, b).clicked() {
        return match foot {
            Foot::Partial { .. } => Some(CardOutcome::ShowAll),
            Foot::Capped(p) => Some(CardOutcome::CopyPath(p.clone())),
            Foot::Started { call, .. } => {
                ask(ui.ctx(), OUTPUT_ASKS, call);
                None
            }
            Foot::KeepRunning { call, .. } if foreground(ui.ctx(), call) => {
                ask(ui.ctx(), BACKGROUND_ASKS, call);
                None
            }
            Foot::KeepRunning { .. } => Some(CardOutcome::ShowAll),
        };
    }
    None
}

// ---------------------------------------------------------------------------------------
// Background commands (plan-windows-shell 2.3)

/// The calls whose background command the user asked to see ("Show output" on its start
/// card): the Agents tab selects it and shows its output.
pub const OUTPUT_ASKS: &str = "low-proc-output-asks";
/// The running `bash` calls the user asked to keep running in the background: the
/// session's status line sends `Op::BackgroundCall` for its own.
pub const BACKGROUND_ASKS: &str = "low-proc-background-asks";

/// The running foreground `bash` calls of each session on screen, by session, as its
/// status line last saw them.
const FOREGROUND: &str = "low-proc-foreground";

/// The session `session`'s running foreground `bash` calls: their cards offer "Keep
/// running in the background". Each status line says its own, every frame.
pub fn mark_foreground(ctx: &Context, session: &str, calls: Vec<String>) {
    type Calls = std::collections::BTreeMap<String, Vec<String>>;
    ctx.data_mut(|d| {
        let all = d.get_temp_mut_or_default::<Calls>(Id::unique(FOREGROUND));
        if calls.is_empty() {
            all.remove(session);
        } else if all.get(session) != Some(&calls) {
            all.insert(session.to_string(), calls);
        }
    });
}

/// `call` runs in the foreground in a session on screen.
fn foreground(ctx: &Context, call: &str) -> bool {
    type Calls = std::collections::BTreeMap<String, Vec<String>>;
    ctx.data(|d| {
        d.get_temp::<Calls>(Id::unique(FOREGROUND))
            .is_some_and(|all| all.values().any(|v| v.iter().any(|c| c == call)))
    })
}

/// Ask, for the call `call`, what `list` stands for. The call ids are unique, so the
/// session that has the call takes it ([`take_asks`]).
pub fn ask(ctx: &Context, list: &str, call: &str) {
    ctx.data_mut(|d| {
        let asks = d.get_temp_mut_or_default::<Vec<String>>(Id::unique(list));
        if !asks.iter().any(|c| c == call) {
            asks.push(call.to_string());
        }
    });
    ctx.request_repaint();
}

/// Take the asks of `list` that `mine` says are this session's; the rest stay.
pub fn take_asks(ctx: &Context, list: &str, mine: impl Fn(&str) -> bool) -> Vec<String> {
    ctx.data_mut(|d| {
        let asks = d.get_temp_mut_or_default::<Vec<String>>(Id::unique(list));
        if asks.is_empty() {
            return Vec::new();
        }
        let (taken, kept): (Vec<String>, Vec<String>) = asks.drain(..).partition(|c| mine(c));
        *asks = kept;
        taken
    })
}

// ---------------------------------------------------------------------------------------
// Steps (ui-spec.md 5.20; plan-frontier 5.1)

/// Where the trace rail runs: 8 inside the column's left edge. Step nodes sit on it.
pub const RAIL_X: f32 = 8.0;
/// A step's node: 8 across.
pub const NODE: f32 = 8.0;

/// The gap between two trace rows when either is an open card.
pub fn trace_gap(open_above: bool, open_below: bool) -> f32 {
    if open_above || open_below {
        STEP_GAP
    } else {
        0.0
    }
}

/// What a step line shows.
pub struct StepFacts<'a> {
    pub title: &'a str,
    /// Its accessible name, when it is not the title ("Sub-agent: Find the parser" for
    /// the line "Sub-agent · Find the parser").
    pub name: Option<&'a str>,
    pub meta: &'a str,
    pub state: group::StepState,
    /// Its trace rows show.
    pub open: bool,
    /// How far the step is lifted by hover or focus (0 to 1), the focus pull of 1.2.
    pub lift: f32,
}

/// A step's node on the rail, centred on `at`: a ring when done, filled `accent` while
/// live, the `diamond_filled` glyph in `warning` while one of its calls waits for the user,
/// a cross in `error_quiet` when its last action failed (ui-spec.md 5.20).
pub fn paint_node(p: &egui::Painter, at: egui::Pos2, state: group::StepState, c: &Colors32) {
    use group::StepState as S;
    let r = NODE / 2.0;
    match state {
        S::Done => {
            p.circle_stroke(at, r - 0.5, Stroke::new(1.0, c.border_strong));
        }
        S::Live => {
            p.circle_filled(at, r, c.accent);
        }
        S::Waiting => {
            icons::paint(p, Glyph::DiamondFilled, at, WAITING_NODE, c.warning);
        }
        S::Failed => {
            let d = r * 0.8;
            let s = Stroke::new(1.5, c.error_quiet);
            p.line_segment([at + vec2(-d, -d), at + vec2(d, d)], s);
            p.line_segment([at + vec2(-d, d), at + vec2(d, -d)], s);
        }
    }
}

/// The waiting node's diamond: the size of a status glyph.
const WAITING_NODE: f32 = 12.0;

/// A step line's meta (ui-spec.md 5.20): "live" while it runs, nothing while it waits (the
/// card below is the loud thing), else "3 actions · 0:08". The live step carries no plan
/// chip ("live · 4 of 5"): the plan shelf says where the plan is.
pub fn step_meta(step: &group::Step) -> String {
    match step.state {
        group::StepState::Live => "live".into(),
        group::StepState::Waiting => String::new(),
        _ => step.meta(None),
    }
}

/// Draw a step line in `rect` (`tool_row` high): the node on the rail, the title in
/// `ui_medium` (`text_muted`; `text` while live or lifted), then its meta in `micro`
/// `text_muted` and the chevron right after it, not at the column's far edge. The whole row
/// takes the `hover` layer. A button named by its title, its value the meta. Returns
/// whether it was clicked or used with Enter or Space.
pub fn step_line_paint(ui: &mut Ui, rect: Rect, f: &StepFacts<'_>, id: Id) -> bool {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let hit = rect.expand2(vec2(t.space.sp6, 0.0));
    let resp = ui.interact(hit, id, Sense::click());
    let st = state(ui, &resp, true, None);
    let p = ui.painter().clone();
    let r = theme::corner(t.radius.sm);
    if st.hovered {
        p.rect_filled(hit, r, c.hover);
    }
    if st.pressed {
        p.rect_filled(hit, r, c.pressed);
    }
    let y = rect.center().y;
    paint_node(&p, pos2(rect.left() + RAIL_X, y), f.state, &c);
    let x = rect.left() + STEP_INDENT;
    let meta = look.layout(ui.ctx(), f.meta, Type::Micro, c.text_muted, Fit::Extend);
    let meta_w = if f.meta.is_empty() {
        0.0
    } else {
        t.space.sp8 + meta.size().x
    };
    let tail = meta_w + t.space.sp6 + CHEVRON;
    let title_room = (rect.right() - x - tail).max(0.0);
    let lifted = if f.state.is_live() { 1.0 } else { f.lift };
    let ink = crate::ui::motion::mix(c.text_muted, c.text, lifted);
    let title = look.layout(
        ui.ctx(),
        f.title,
        Type::UiMedium,
        ink,
        Fit::Truncate(title_room),
    );
    let mut after = x + title.size().x;
    p.galley(pos2(x, y - title.size().y / 2.0), title, ink);
    if !f.meta.is_empty() {
        after += t.space.sp8;
        p.galley(
            pos2(after, y - meta.size().y / 2.0),
            meta.clone(),
            c.text_muted,
        );
        after += meta.size().x;
    }
    let turn = Motion::tween(
        ui.ctx(),
        id.with("low-chevron"),
        f32::from(u8::from(f.open)),
        t.motion.fast_ms,
        low_view::motion::Curve::in_out(),
    );
    paint_chevron(
        &p,
        pos2(after + t.space.sp6 + CHEVRON / 2.0, y),
        CHEVRON,
        c.text_disabled,
        turn,
    );
    if st.ring {
        focus_ring_inside(&p, hit, t.radius.sm, &look);
    }
    // A waiting step draws no meta and is spoken as waiting (5.20).
    let value = if f.state == group::StepState::Waiting {
        "waiting".to_string()
    } else {
        f.meta.to_string()
    };
    let (name, open) = (f.name.unwrap_or(f.title).to_string(), f.open);
    resp.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Button, true, &name);
        info.current_text_value = (!value.is_empty()).then(|| value.clone());
        info
    });
    ui.ctx()
        .accesskit_node_builder(resp.id, |n| n.set_expanded(open));
    let keys =
        resp.has_focus() && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space));
    resp.clicked() || keys
}

// ---------------------------------------------------------------------------------------
// Sub-agents (the plan for parallel sub-agents, 4.4)

/// A sub-agent's glyph in the transcript and its colour: a running one is the spinner in
/// `accent`, which turns where it is drawn, an ended one in the quiet colours.
pub fn agent_mark(g: low_view::agents::Glyph, c: &Colors32) -> (Glyph, Color32) {
    use low_view::agents::Glyph as G;
    match g {
        G::Queued => (Glyph::Clock, c.text_muted),
        G::Running | G::Spinner => (Glyph::Spinner, c.accent),
        G::Waiting => (Glyph::DiamondFilled, c.warning),
        G::Done => (Glyph::Check, c.success_quiet),
        G::Failed => (Glyph::Cross, c.error_quiet),
        G::Stopped => (Glyph::Dash, c.text_muted),
    }
}

/// The state a sub-agent's own step shows as a trace row.
pub fn agent_step_state(state: low_types::AgentStepState) -> ToolState {
    use low_types::AgentStepState as S;
    match state {
        S::Running => ToolState::Running,
        S::Waiting => ToolState::Waiting,
        S::Done => ToolState::Done,
        S::Failed => ToolState::Failed,
        S::Denied => ToolState::Denied,
        S::Stopped => ToolState::Stopped,
    }
}

/// What a sub-agent's line in a batch shows.
pub struct AgentLineFacts<'a> {
    pub glyph: low_view::agents::Glyph,
    /// The task, in `ui` `text`.
    pub title: &'a str,
    /// "grep Token:: src · 0:42", "12 steps · 48K tok · 32.0 s", in `small` `text_muted`
    /// (`warning` while it waits for the user).
    pub details: &'a str,
    /// It ended with a report to open.
    pub chevron: bool,
    pub open: bool,
    /// "Sub-agent: Find the parser", and as spoken: "waiting for approval, 12.4K tokens".
    pub name: &'a str,
    pub value: &'a str,
}

/// Draw a sub-agent's line (a trace row, `tool_row` high): its glyph, the task in
/// `ui`, then its details in `small` tabular figures, and a chevron once it has a report to
/// open. A button named "Sub-agent: {task}". Returns whether it was used to open or close.
pub fn agent_line_paint(ui: &mut Ui, rect: Rect, f: &AgentLineFacts<'_>, id: Id) -> bool {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let hit = rect.expand2(vec2(t.space.sp6, 0.0));
    let resp = ui.interact(hit, id, Sense::click());
    let st = state(ui, &resp, true, None);
    let p = ui.painter().clone();
    let r = theme::corner(t.radius.sm);
    if st.hovered && f.chevron {
        p.rect_filled(hit, r, c.hover);
    }
    if st.pressed && f.chevron {
        p.rect_filled(hit, r, c.pressed);
    }
    let y = rect.center().y;
    let gs = t.size.fixed.status_glyph;
    paint_mark(
        ui,
        &p,
        id,
        agent_mark(f.glyph, &c),
        pos2(rect.left() + GLYPH_COL / 2.0, y),
        gs,
    );
    let x = rect.left() + GLYPH_COL + t.space.sp8;
    let end = if f.chevron {
        rect.right() - CHEVRON - t.space.sp8
    } else {
        rect.right()
    };
    let ink = if f.glyph == low_view::agents::Glyph::Waiting {
        c.warning
    } else {
        c.text_muted
    };
    let details = look.layout_numbers(ui.ctx(), f.details, Type::Small, ink, Fit::Extend);
    let room = (end - x - details.size().x - t.space.sp8).max(0.0);
    let title = look.layout(ui.ctx(), f.title, Type::Ui, c.text, Fit::Truncate(room));
    p.galley(pos2(x, y - title.size().y / 2.0), title.clone(), c.text);
    let dx = x + title.size().x + t.space.sp8;
    p.galley(pos2(dx, y - details.size().y / 2.0), details, ink);
    if f.chevron {
        let turn = Motion::tween(
            ui.ctx(),
            id.with("low-chevron"),
            f32::from(u8::from(f.open)),
            t.motion.fast_ms,
            low_view::motion::Curve::in_out(),
        );
        paint_chevron(
            &p,
            pos2(rect.right() - CHEVRON / 2.0, y),
            CHEVRON,
            c.text_disabled,
            turn,
        );
    }
    if st.ring {
        focus_ring_inside(&p, hit, t.radius.sm, &look);
    }
    let (name, value, open, chevron) = (f.name.to_string(), f.value.to_string(), f.open, f.chevron);
    resp.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Button, true, &name);
        info.current_text_value = (!value.is_empty()).then(|| value.clone());
        info
    });
    if chevron {
        ui.ctx()
            .accesskit_node_builder(resp.id, |n| n.set_expanded(open));
    }
    let keys =
        resp.has_focus() && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space));
    f.chevron && (resp.clicked() || keys)
}

/// A sub-agent's report card laid out: its text and the foot's words.
pub struct ReportLayout {
    pub body: Arc<Galley>,
    /// How high the text's view is: at most `limits.agent_report_lines` lines, then it
    /// scrolls.
    pub view: f32,
    /// "Report · 2 lines".
    pub foot: String,
    pub height: f32,
}

/// Lay out a sub-agent's report (plain text) as a card for a width.
pub fn report_layout(ctx: &Context, look: &Look, text: &str, width: f32) -> ReportLayout {
    let t = look.tokens();
    let line = t.stroke.hairline;
    let c = look.colors();
    let inner = (width - 2.0 * line - 2.0 * BODY_RIGHT).max(1.0);
    let body = look.layout(ctx, text, Type::Ui, c.text, Fit::Wrap(inner));
    let max = t.limits.agent_report_lines as f32 * look.line(Type::Ui);
    let view = body.size().y.min(max);
    let lines = text.lines().count().max(1);
    let foot = match lines {
        1 => format!("{} · 1 line", low_view::words::REPORT),
        n => format!("{} · {n} lines", low_view::words::REPORT),
    };
    ReportLayout {
        body,
        view,
        foot,
        height: line + BODY_TOP + view + BODY_BOTTOM + line + FOOT + line,
    }
}

/// What the user did on a report card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportOutcome {
    /// "Open transcript": the sub-agent's conversation in its sheet.
    OpenTranscript,
    /// "Show in Agents".
    ShowInAgents,
    /// "Open log".
    OpenLog,
}

/// Draw a report card in `rect`: the text (selectable, scrolling past its limit), then a
/// foot 28 high, "Report · 2 lines", with "Open transcript" (when there is a sub-agent to
/// watch), "Show in Agents" and "Open log" (when its log is known) at its right.
pub fn report_paint(
    ui: &mut Ui,
    rect: Rect,
    l: &ReportLayout,
    transcript: bool,
    log: bool,
    id: Id,
) -> Option<ReportOutcome> {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let line = t.stroke.hairline;
    ui.painter().rect(
        rect,
        theme::corner(t.radius.md),
        c.surface,
        Stroke::new(line, c.border_subtle),
        StrokeKind::Inside,
    );
    let inner = Rect::from_min_size(
        pos2(
            rect.left() + line + BODY_RIGHT,
            rect.top() + line + BODY_TOP,
        ),
        vec2(rect.width() - 2.0 * line - 2.0 * BODY_RIGHT, l.view),
    );
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner).id_salt(id.with("body")));
    child.set_clip_rect(inner.intersect(ui.clip_rect()));
    let label = Label::new(l.body.clone()).selectable(true);
    if l.body.size().y <= l.view + 0.5 {
        child.place(Rect::from_min_size(inner.min, l.body.size()), label);
    } else {
        egui::ScrollArea::vertical()
            .id_salt(id.with("out"))
            .auto_shrink([false, false])
            .max_height(l.view)
            .show(&mut child, |ui| {
                ui.add(label);
            });
    }
    let top = inner.bottom() + BODY_BOTTOM;
    ui.painter().hline(
        rect.x_range(),
        top + line / 2.0,
        Stroke::new(line, c.border_subtle),
    );
    let foot = Rect::from_min_size(
        pos2(rect.left() + line, top + line),
        vec2(rect.width() - 2.0 * line, FOOT),
    );
    let g = look.layout(ui.ctx(), &l.foot, Type::Small, c.text_muted, Fit::Extend);
    ui.painter().galley(
        pos2(foot.left() + BODY_RIGHT, foot.center().y - g.size().y / 2.0),
        g,
        c.text_muted,
    );
    // The links, in reading order at the foot's right: "Open transcript", "Show in
    // Agents", "Open log".
    let mut links = Vec::new();
    if transcript {
        links.push((
            low_view::words::OPEN_TRANSCRIPT,
            ReportOutcome::OpenTranscript,
        ));
    }
    links.push((low_view::words::SHOW_IN_AGENTS, ReportOutcome::ShowInAgents));
    if log {
        links.push((low_view::words::OPEN_LOG, ReportOutcome::OpenLog));
    }
    let buttons: Vec<(Button<'_>, f32, ReportOutcome)> = links
        .into_iter()
        .map(|(label, what)| {
            let b = Button::new(label).ghost().small();
            let w = b.width(ui);
            (b, w, what)
        })
        .collect();
    let all: f32 = buttons.iter().map(|(_, w, _)| w + t.space.sp4).sum::<f32>() - t.space.sp4;
    let mut x = foot.right() - HEADER_PAD_RIGHT - all;
    let mut out = None;
    for (b, w, what) in buttons {
        let r = Rect::from_min_size(pos2(x, foot.center().y - 12.0), vec2(w, 24.0));
        x = r.right() + t.space.sp4;
        if ui.place(r, b).clicked() {
            out = Some(what);
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use low_types::ToolSummary;
    use low_view::CellKind;

    pub(crate) fn snapshot() -> low_types::Snapshot {
        low_types::Snapshot {
            processes: Vec::new(),
            agents_off: None,
            agents: Vec::new(),
            inputs: None,
            profile: None,
            vision: None,
            session: low_types::SessionInfo {
                id: low_types::SessionId("s".into()),
                cwd: "/p".into(),
                title: None,
                created: "now".into(),
            },
            items: Vec::new(),
            live: None,
            pending: Vec::new(),
            meter: Default::default(),
            todos: Vec::new(),
            changes: Vec::new(),
            pins: Vec::new(),
            queued: Vec::new(),
            mode: low_types::PermissionMode::Ask,
            model: low_types::ModelRef::new("mock", "m"),
            reasoning: None,
            reasoning_control: None,
            stats: Default::default(),
            server: None,
            busy: true,
            problem: None,
            place: None,
            auto_allowed: None,
            modes: Vec::new(),
            billing: None,
            price: None,
        }
    }

    fn tool(title: &str, text: &str, streaming: bool, ok: Option<bool>) -> Cell {
        let mut s = low_view::AppState::new(&snapshot(), false);
        s.apply(&low_types::Event::ToolStarted {
            call: "c".into(),
            name: "x".into(),
            title: title.into(),
            label: None,
        });
        if !text.is_empty() {
            s.apply(&low_types::Event::ToolOutput {
                call: "c".into(),
                chunk: text.into(),
            });
        }
        if let Some(ok) = ok {
            s.apply(&low_types::Event::ToolFinished {
                call: "c".into(),
                summary: ToolSummary {
                    ok,
                    title: title.into(),
                    ..Default::default()
                },
            });
        }
        let mut c = s.cells.pop().unwrap();
        c.streaming = streaming;
        assert_eq!(c.kind, CellKind::Tool);
        c
    }

    #[test]
    fn cards_open_by_themselves_as_section_5_20_says() {
        let g = ToolSteps::Grouped;
        let running = tool("bash cargo test", "a\nb\n", true, None);
        assert_eq!(
            open_of(&running, ToolState::Running, None, g, false),
            Open::Tail(6)
        );
        let failed = tool("bash cargo test", "a\n", false, Some(false));
        // A failure the agent handled stays closed; one the user must handle opens.
        assert_eq!(
            open_of(&failed, ToolState::Failed, None, g, false),
            Open::Closed
        );
        assert_eq!(
            open_of(&failed, ToolState::Failed, None, g, true),
            Open::Tail(12)
        );
        let done = tool("bash ls", "a\n", false, Some(true));
        assert_eq!(
            open_of(&done, ToolState::Done, None, g, false),
            Open::Closed
        );
        assert_eq!(
            open_of(&done, ToolState::Done, Some(true), g, false),
            Open::Full
        );
        assert_eq!(
            open_of(&failed, ToolState::Failed, Some(false), g, true),
            Open::Closed
        );
        let edit = tool("edit src/a.rs", "@@ -1 +1 @@\n", false, Some(false));
        assert_eq!(
            open_of(&edit, ToolState::Failed, None, g, true),
            Open::Closed
        );
        assert_eq!(
            open_of(&done, ToolState::Done, None, ToolSteps::Open, false),
            Open::Full
        );
        let quiet = tool("bash true", "", false, Some(true));
        assert_eq!(
            open_of(&quiet, ToolState::Done, Some(true), g, false),
            Open::Closed
        );
    }

    #[test]
    fn a_failure_is_loud_only_when_the_user_must_handle_it() {
        use low_types::{Event, Level, StopReason, TurnStats};
        let started = |call: &str| Event::ToolStarted {
            call: call.into(),
            name: "bash".into(),
            title: "bash cargo test".into(),
            label: None,
        };
        let failed = |call: &str| Event::ToolFinished {
            call: call.into(),
            summary: ToolSummary {
                ok: false,
                title: "bash cargo test".into(),
                ..Default::default()
            },
        };
        let end = Event::TurnFinished {
            reason: StopReason::EndTurn,
            stats: TurnStats::default(),
        };
        // The agent goes on after the failure: handled.
        let mut s = low_view::AppState::new(&snapshot(), false);
        s.apply(&started("a"));
        s.apply(&failed("a"));
        s.apply(&started("b"));
        s.apply(&failed("b"));
        assert!(!failure_is_loud(0, &s), "another action follows");
        // The last action of a turn that ends in an error: the user's.
        s.apply(&Event::Notice {
            level: Level::Error,
            text: "the model stopped".into(),
        });
        s.apply(&end);
        assert!(failure_is_loud(1, &s));
        assert!(!failure_is_loud(0, &s));
        // The user's own `!` command (its summary says so): always theirs.
        let mut s = low_view::AppState::new(&snapshot(), false);
        s.busy = false;
        s.apply(&started("user-shell-1"));
        s.apply(&Event::ToolFinished {
            call: "user-shell-1".into(),
            summary: ToolSummary {
                ok: false,
                title: "bash cargo test".into(),
                by_user: true,
                ..Default::default()
            },
        });
        s.apply(&started("b"));
        s.apply(&failed("b"));
        assert!(failure_is_loud(0, &s), "a later action does not quiet it");
    }

    #[test]
    fn counts_in_details_are_told_apart() {
        assert!(is_count("+18", '+'));
        assert!(is_count("−4", '−'));
        assert!(!is_count("+", '+'));
        assert!(!is_count("exit", '+'));
    }
}
