//! The chat status line (ui-spec.md 5.18): one line under the composer, `status_line` high,
//! as wide as the column, side padding 6, `small` type.
//!
//! Left: what the session is doing, from `low_view::format::status_line`: a glyph, the
//! phase in `text`, then its details in `text_muted`; while a turn runs and does not wait
//! for the user, the keycap Esc and "stops". Right: the speeds of a local model or the cost
//! of a cloud one in the words of who pays (dropped first when space is short), then the
//! context meter.
//!
//! While the session's local model loads, the left side is its load sequence (`loadbar`,
//! ui-spec.md 5.10): the words with the time left, and the stage bar.
//!
//! The working indicator of this line is the one ambient motion (3.8), with the session's
//! turn as its cause: it stops when the turn ends or the session leaves the screen. Times
//! count from `phase_since` and change once a second; while the session waits for the user
//! nothing is scheduled, so its wait is said in minutes ("Waiting for your approval · 4
//! min"), never as a clock that would stand still.
//!
//! While the turn's sub-agents are live the line says them ("3 sub-agents working · 2
//! queued · 0:42", `Activity::Agents`), with the batch's time; the diamond in `warning`
//! and no clock while one waits for the user.
//!
//! Background commands that run are counted (plan-windows-shell 2.3): first on an idle
//! line ("1 background command running · Last turn …"), last while a turn runs. The count
//! has no clock, so a quiet command schedules nothing. The line also sends the session's
//! "Keep running in the background" asks of its running `bash` cards
//! (`Op::BackgroundCall`).

use super::meter::{self, MeterAction, MeterProps};
use crate::OpSink;
use crate::ui::icons::{self, Glyph};
use crate::ui::theme::{Fit, Type, layout_format, look};
use crate::ui::widgets::chip::{KEYCAP, keycaps_width};
use crate::ui::widgets::{Keycap, Keys, LoadSequence, Spinner};
use egui::text::{LayoutJob, TextWrapping};
use egui::{Key, Rect, Response, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use low_types::Billing;
use low_view::AppState;
use low_view::format::{self, Activity, LineGlyph, StatusLine};
use low_view::motion::Cause;
use low_view::usage;
use std::time::Duration;

/// What the status line draws from.
#[derive(Clone, Copy)]
pub struct StatusProps<'a> {
    pub state: &'a AppState,
    /// What the session is doing, when the caller knows more than its state says (a local
    /// model loading); `None`: as the state says.
    pub activity: Option<Activity<'a>>,
    /// Said instead of the session's own line: "Enter saves this line to LOW.md", "Drop to
    /// mention 2 files".
    pub hint: Option<&'a str>,
    /// The hint is said at the `warn` level: an `alert` glyph in `warning` before it, the
    /// words in `text` ("Choose how to send manual.pdf", why a file was not added).
    pub hint_alert: bool,
    /// What the files in the tray add to the next request: the meter's pending share.
    pub pending: u32,
    /// The model runs on this computer.
    pub local: bool,
    /// `context.auto_compact` is on.
    pub auto_compact: bool,
    /// How the session runs its commands (`None`: not said).
    pub sandbox: Option<&'a low_types::SessionSandbox>,
}

/// What the user asked for from the status line that the session carries out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusAction {
    /// The context popover's "Open the Context tab".
    OpenContext,
}

/// The line's left side for a session's state: the text of 5.18, as `format` gives it,
/// `secs` after the phase began.
pub fn line_at(props: &StatusProps<'_>, secs: f64) -> StatusLine {
    let activity = props.activity.unwrap_or_else(|| Activity::of(props.state));
    let l = background(props, activity, format::status_line(activity, secs));
    allow_all(props, activity, l)
}

/// The running background commands, counted: before an idle line's words, after a busy
/// one's.
fn background(props: &StatusProps<'_>, activity: Activity<'_>, mut l: StatusLine) -> StatusLine {
    let Some(said) = low_view::procs::status_words(props.state.running_processes()) else {
        return l;
    };
    if matches!(activity, Activity::Fresh | Activity::Done(_)) {
        let rest = format!("{}{}", l.text, l.detail);
        let rest = rest.trim_start_matches(" · ").trim();
        l.text = said;
        l.detail = if rest.is_empty() {
            String::new()
        } else {
            format!(" · {rest}")
        };
    } else {
        l.detail = format!("{} · {said}", l.detail);
    }
    l
}

/// Send `Op::BackgroundCall` for the "Keep running in the background" asks of this
/// session's running `bash` calls (`super::tool::BACKGROUND_ASKS`), and name those calls
/// (`super::tool::mark_foreground`).
fn send_background_asks(ctx: &egui::Context, state: &AppState, sink: &dyn OpSink) {
    let mine = |call: &str| {
        state
            .cells
            .iter()
            .any(|c| c.call.as_deref() == Some(call) && low_view::procs::can_background(c))
    };
    for call in super::tool::take_asks(ctx, super::tool::BACKGROUND_ASKS, mine) {
        sink.send(low_types::Op::BackgroundCall { call });
    }
    // Its own running calls: their cards offer to keep them running.
    let calls = state
        .cells
        .iter()
        .filter(|c| low_view::procs::can_background(c))
        .filter_map(|c| c.call.clone())
        .collect();
    super::tool::mark_foreground(ctx, &state.session.id.0, calls);
}

/// The line's left side now.
pub fn line(props: &StatusProps<'_>) -> StatusLine {
    line_at(props, props.state.phase_since.elapsed().as_secs_f64())
}

/// An idle session in Allow everything says so first (plan-frontier 3.1.3): "Allow
/// everything · sandbox on" (or off, unavailable, …: the session's own, left out while the
/// host has not said), then what the line said.
fn allow_all(props: &StatusProps<'_>, activity: Activity<'_>, l: StatusLine) -> StatusLine {
    let idle = matches!(activity, Activity::Fresh | Activity::Done(_));
    if !idle || props.state.mode != low_types::PermissionMode::AllowAll {
        return l;
    }
    let sandbox = props
        .sandbox
        .map(|s| format!(" · {}", low_view::sandbox::chip(s).text))
        .unwrap_or_default();
    let rest = format!("{}{}", l.text, l.detail);
    let rest = if rest.trim().is_empty() {
        String::new()
    } else if rest.starts_with(" · ") {
        rest
    } else {
        format!(" · {rest}")
    };
    StatusLine {
        glyph: None,
        text: "Allow everything".into(),
        detail: format!("{sandbox}{rest}"),
        stops: false,
    }
}

/// Whether the line shows a time that changes once a second (`phase_since`). A session
/// that waits for the user schedules nothing: nothing moves then.
/// Sub-agents count the batch's time while nobody waits (the plan for parallel
/// sub-agents, 4.5); when one waits for the user nothing is scheduled.
pub fn ticks(activity: Activity<'_>) -> bool {
    match activity {
        Activity::Agents { counts, .. } => counts.waiting == 0,
        _ => matches!(
            activity,
            Activity::Loading { .. }
                | Activity::Waiting
                | Activity::Thinking
                | Activity::Writing(_)
                | Activity::Tool(_)
                | Activity::Compacting
        ),
    }
}

/// The right side's facts: a local model's speeds, else who pays in the words of
/// `low_view::usage::session_cost` ("$0.042", "$0.042 +", "no price", "ChatGPT plan"). A
/// host that does not say who pays: the speeds of a local model, the cost of a cloud one.
pub fn facts(state: &AppState, local: bool) -> Option<String> {
    let speeds = match state.billing {
        Some(b) => b == Billing::Local,
        None => local,
    };
    if speeds {
        let t = state.last_timings.as_ref()?;
        format::speeds(t.read_tps(), t.gen_tps())
    } else {
        usage::session_cost(&state.stats, state.billing, state.price.as_ref()).status
    }
}

/// Draw the status line.
pub fn status_line(
    ui: &mut Ui,
    props: &StatusProps<'_>,
    sink: &dyn OpSink,
    out: &mut Vec<StatusAction>,
) -> Response {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    send_background_asks(&ctx, props.state, sink);
    let w = ui.available_width();
    let h = look.size.status_line;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let pad = t.space.sp6;
    let gap = t.space.sp8;
    let y = rect.center().y;
    let compact = ctx.content_rect().width() < t.layout.breakpoint_compact;
    let activity = props.activity.unwrap_or_else(|| Activity::of(props.state));
    let l = line(props);
    // The line's node before the meter's: it is read first, as it is drawn left of it. Its
    // name is what the session does ("Waiting for your approval"); the clock, speeds and
    // the rest are its value (ui-spec.md 8.3, 12.5).
    let (name, value) = match props.hint {
        Some(hint) => (hint.to_string(), String::new()),
        None => {
            let rest = l.detail.trim_start_matches(" · ").to_string();
            if l.text.is_empty() {
                (rest, String::new())
            } else {
                (l.text.clone(), rest)
            }
        }
    };
    resp.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Status, true, &name);
        info.current_text_value = (!value.is_empty()).then(|| value.clone());
        info
    });

    // Right: the meter, then the speeds or cost before it when there is room.
    let mprops = MeterProps {
        meter: &props.state.meter,
        local: props.local,
        auto_compact: props.auto_compact,
        bar_only: compact,
        pending: props.pending,
    };
    let meter_w = meter::width(ui, &mprops);
    let meter_rect = Rect::from_min_size(
        pos2(rect.right() - pad - meter_w, y - 10.0),
        vec2(meter_w, 20.0),
    );
    let mut meter_out = Vec::new();
    let mut child = ui.new_child(UiBuilder::new().max_rect(meter_rect));
    meter::meter(&mut child, &mprops, sink, &mut meter_out);
    out.extend(meter_out.into_iter().map(|a| match a {
        MeterAction::OpenContext => StatusAction::OpenContext,
    }));
    let mut right_edge = meter_rect.left() - gap;

    // Left: the session's line, or a hint instead of it.
    let (glyph, mut text, mut detail, stops) = match props.hint {
        Some(hint) if props.hint_alert => (None, hint.to_string(), String::new(), false),
        Some(hint) => (None, String::new(), hint.to_string(), false),
        None => (l.glyph, l.text.clone(), l.detail.clone(), l.stops),
    };
    let alert_w = if props.hint.is_some() && props.hint_alert {
        t.size.fixed.status_glyph + t.space.sp6
    } else {
        0.0
    };
    let glyph_w = match glyph {
        // The working indicator: the mark at 16, the stepped spinner at 14 in low-memory
        // mode.
        Some(LineGlyph::Spinner | LineGlyph::SpinnerReading)
            if crate::ui::widgets::status::working_mark(&look) =>
        {
            t.size.fixed.icon
        }
        Some(LineGlyph::Spinner | LineGlyph::SpinnerReading) => t.size.fixed.icon_sm,
        Some(_) => t.size.fixed.status_glyph,
        None => 0.0,
    };
    let lead = if glyph.is_some() { glyph_w + gap } else { 0.0 };
    let esc = Keys::from(Key::Escape);
    let esc_w = keycaps_width(&look, ui, &esc);
    let stops_w = if stops {
        let k = esc_w;
        gap + k + t.space.sp6 + look.text_width(&ctx, "stops", Type::Small)
    } else {
        0.0
    };
    let left_w = lead
        + alert_w
        + look.text_width(&ctx, &text, Type::Small)
        + look.text_width(&ctx, &detail, Type::Small)
        + stops_w;
    if let Some(f) = facts(props.state, props.local).filter(|_| !compact) {
        let g = look.layout_numbers(&ctx, f, Type::Small, c.text_muted, Fit::Extend);
        let fits = rect.left() + pad + left_w + gap + g.size().x <= right_edge;
        if fits {
            let at = pos2(right_edge - g.size().x, y - g.size().y / 2.0);
            ui.painter().galley(at, g, c.text_muted);
            right_edge = at.x - gap;
        }
    }

    // A loading model: its load sequence in place of the words.
    if props.hint.is_none()
        && matches!(activity, Activity::Loading { .. })
        && let Some(l) = props.state.loading.as_ref()
    {
        let r = Rect::from_min_max(
            pos2(rect.left() + pad, rect.top()),
            pos2(right_edge.max(rect.left() + pad), rect.bottom()),
        );
        let mut child = ui.new_child(UiBuilder::new().max_rect(r));
        let since = props.state.phase_since.elapsed().as_secs_f64();
        LoadSequence::new(l.model.as_str())
            .stage(l.stage, l.progress, l.eta_ms)
            .elapsed(since)
            .detail(detail.as_str())
            .show(&mut child);
        let next = 1.0 - since.fract();
        ctx.request_repaint_after(Duration::from_secs_f64(next.max(0.05)));
        return resp;
    }

    let mut x = rect.left() + pad;
    if alert_w > 0.0 {
        let g = t.size.fixed.status_glyph;
        icons::paint(
            ui.painter(),
            crate::ui::icons::Icon::Alert,
            pos2(x + g / 2.0, y),
            g,
            c.warning,
        );
        x += alert_w;
    }
    // The idle hint's last part, the first to go when space is short (plan-attachments
    // 7.2): "· drop or paste files".
    if props.hint.is_none() && matches!(activity, Activity::Fresh) && text.is_empty() {
        let more = format!("{} · {}", detail, low_view::attach::IDLE_HINT);
        if x + look.text_width(&ctx, &more, Type::Small) <= right_edge {
            detail = more;
        }
    }
    let _ = &mut text;
    if let Some(gl) = glyph {
        let at = pos2(x + glyph_w / 2.0, y);
        match gl {
            LineGlyph::Spinner | LineGlyph::SpinnerReading => {
                let r = Rect::from_center_size(at, vec2(glyph_w, glyph_w));
                let reading = gl == LineGlyph::SpinnerReading;
                let cause = Cause::Turn(props.state.session.id.0.clone());
                ui.put(r, Spinner::status_line().reading(reading).cause(cause));
            }
            LineGlyph::Approval => {
                icons::paint(ui.painter(), Glyph::DiamondFilled, at, glyph_w, c.warning)
            }
            LineGlyph::Question => {
                icons::paint(ui.painter(), Glyph::DiamondDot, at, glyph_w, c.warning)
            }
            LineGlyph::Clock => icons::paint(ui.painter(), Glyph::Clock, at, glyph_w, c.text_muted),
        }
        x += lead;
    }
    // The text and its details as one run, cut with an ellipsis when short of room.
    let room = (right_edge - x - stops_w).max(0.0);
    let mut job = LayoutJob::default();
    job.append(&text, 0.0, look.format(Type::Small, c.text));
    job.append(&detail, 0.0, look.format(Type::Small, c.text_muted));
    job.wrap = TextWrapping {
        max_width: room,
        max_rows: 1,
        break_anywhere: true,
        ..Default::default()
    };
    let g = ctx.fonts_mut(|f| f.layout_job(job));
    let text_w = g.size().x;
    ui.painter()
        .galley(pos2(x, y - g.size().y / 2.0), g, c.text_muted);
    x += text_w;
    if stops {
        x += gap;
        let r = Rect::from_min_size(pos2(x, y - KEYCAP / 2.0), vec2(esc_w, KEYCAP));
        ui.put(r, Keycap::new(esc));
        x += esc_w + t.space.sp6;
        let g = layout_format(
            &ctx,
            "stops".into(),
            look.format(Type::Small, c.text_muted),
            Fit::Extend,
        );
        ui.painter()
            .galley(pos2(x, y - g.size().y / 2.0), g, c.text_muted);
    }

    // A time that changes once a second, also when the spinner does not turn.
    if props.hint.is_none() && ticks(activity) {
        let since = props.state.phase_since.elapsed().as_secs_f64();
        let next = 1.0 - since.fract();
        ctx.request_repaint_after(Duration::from_secs_f64(next.max(0.05)));
    }

    resp
}
