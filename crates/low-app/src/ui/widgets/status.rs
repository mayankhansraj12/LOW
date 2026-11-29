//! Status glyphs, the spinner and the working indicator (ui-spec.md 5.9, 3.8).
//!
//! A session is in one of nine states, each with a glyph, a colour and a word. Glyphs are
//! still pictures, and so is the `spinner` glyph in rows, chips and buttons. The chat
//! status line of the session on screen shows the working indicator instead, the one
//! ambient indicator (1.7 #11): the mark at 16, its dot gliding along the lower bar and back
//! every `working_ms` on `in_out`, drawn at the tier's ambient rate through the frame
//! scheduler with the turn as its cause. In the reduced tier it is the stepped `spinner`
//! glyph at 14, an eighth of a turn 4 times a second.

use super::{allocate, painter};
use crate::ui::icons::{self, Glyph};
use crate::ui::motion::{self, Motion};
use crate::ui::theme::{self, Colors32, Look, look};
use egui::{Color32, Painter, Rect, Response, Role, Sense, Ui, Widget, WidgetInfo, pos2, vec2};
use low_types::SessionStatus;
use low_view::motion::{Cause, Tier, working_phase};
use low_view::tokens::Tokens;
use std::time::Duration;

/// The nine states of a session (ui-spec.md 5.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SessionState {
    Idle,
    Starting,
    Running,
    NeedsApproval,
    Asked,
    Failed,
    Finished,
    /// Waiting for a local model another session holds.
    Queued,
    /// The engine process is down.
    Disconnected,
}

impl SessionState {
    pub const ALL: [SessionState; 9] = [
        SessionState::Idle,
        SessionState::Starting,
        SessionState::Running,
        SessionState::NeedsApproval,
        SessionState::Asked,
        SessionState::Failed,
        SessionState::Finished,
        SessionState::Queued,
        SessionState::Disconnected,
    ];

    /// The word a row's second line starts with and a screen reader says.
    pub fn word(self) -> &'static str {
        match self {
            SessionState::Idle => "Idle",
            SessionState::Starting => "Starting",
            SessionState::Running => "Working",
            SessionState::NeedsApproval => "Needs approval",
            SessionState::Asked => "Asked a question",
            SessionState::Failed => "Failed",
            SessionState::Finished => "Finished",
            SessionState::Queued => "Queued",
            SessionState::Disconnected => "Disconnected",
        }
    }

    fn key(self) -> &'static str {
        match self {
            SessionState::Idle => "idle",
            SessionState::Starting => "starting",
            SessionState::Running => "running",
            SessionState::NeedsApproval => "needs_approval",
            SessionState::Asked => "asked",
            SessionState::Failed => "failed",
            SessionState::Finished => "finished",
            SessionState::Queued => "queued",
            SessionState::Disconnected => "disconnected",
        }
    }

    /// The glyph, from `[status]` of the tokens; none for idle.
    pub fn glyph(self) -> Option<Glyph> {
        let style = Tokens::get()
            .status
            .entries()
            .into_iter()
            .find(|(k, _)| *k == self.key())
            .map(|(_, s)| s)?;
        style.glyph.as_deref().and_then(Glyph::from_name)
    }

    /// The colour of the glyph, from `[status]` of the tokens.
    pub fn color(self, look: &Look) -> Color32 {
        let role = Tokens::get()
            .status
            .entries()
            .into_iter()
            .find(|(k, _)| *k == self.key())
            .map(|(_, s)| s.color.clone())
            .unwrap_or_default();
        look.palette
            .color(&role)
            .map(theme::color)
            .unwrap_or(Color32::PLACEHOLDER)
    }

    /// Whether the state asks for the user (its second line is in `warning`).
    pub fn needs_user(self) -> bool {
        matches!(self, SessionState::NeedsApproval | SessionState::Asked)
    }
}

impl From<SessionStatus> for SessionState {
    fn from(s: SessionStatus) -> Self {
        match s {
            SessionStatus::Idle => SessionState::Idle,
            SessionStatus::Starting => SessionState::Starting,
            SessionStatus::Running => SessionState::Running,
            SessionStatus::NeedsApproval => SessionState::NeedsApproval,
            SessionStatus::Asked => SessionState::Asked,
            SessionStatus::Failed => SessionState::Failed,
            SessionStatus::Finished => SessionState::Finished,
            SessionStatus::Queued => SessionState::Queued,
        }
    }
}

/// How a tool call stands (ui-spec.md 5.9, 5.20).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolState {
    Running,
    WaitingForApproval,
    Done,
    Failed,
    /// Denied or stopped.
    Stopped,
}

impl ToolState {
    /// The glyph and its colour; a running tool shows the still spinner.
    pub fn glyph(self, c: &Colors32) -> (Glyph, Color32) {
        match self {
            ToolState::Running => (Glyph::Spinner, c.text_muted),
            ToolState::WaitingForApproval => (Glyph::DiamondFilled, c.warning),
            ToolState::Done => (Glyph::Check, c.success),
            ToolState::Failed => (Glyph::Cross, c.error),
            ToolState::Stopped => (Glyph::Dash, c.text_muted),
        }
    }
}

/// A status glyph: 12 x 12, centred in a column 16 wide. Its name is the state's word.
pub struct StatusGlyph {
    glyph: Option<(Glyph, Color32)>,
    word: &'static str,
    colors_of: Option<SessionState>,
}

impl StatusGlyph {
    pub fn session(state: SessionState) -> Self {
        Self {
            glyph: None,
            word: state.word(),
            colors_of: Some(state),
        }
    }

    pub fn tool(state: ToolState, look: &Look) -> Self {
        let word = match state {
            ToolState::Running => "Running",
            ToolState::WaitingForApproval => "Waiting for approval",
            ToolState::Done => "Done",
            ToolState::Failed => "Failed",
            ToolState::Stopped => "Stopped",
        };
        Self {
            glyph: Some(state.glyph(&look.colors())),
            word,
            colors_of: None,
        }
    }
}

impl Widget for StatusGlyph {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let (rect, resp) = allocate(
            ui,
            vec2(t.size.fixed.icon, t.size.fixed.icon),
            Sense::hover(),
            None,
        );
        let glyph = match self.colors_of {
            Some(state) => state.glyph().map(|g| (g, state.color(&look))),
            None => self.glyph,
        };
        if let Some((g, color)) = glyph
            && ui.is_rect_visible(rect)
        {
            icons::paint(
                &painter(ui),
                g,
                rect.center(),
                t.size.fixed.status_glyph,
                color,
            );
        }
        let word = self.word;
        resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, word));
        resp
    }
}

/// Where a spinner sits, which sets its size, colour and whether it turns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// 12, in rows and chips; still.
    Row,
    /// 14 in `accent`, the chat status line: the only one that turns.
    StatusLine,
    /// 16, in buttons and large states; still.
    Large,
}

/// The spinner: a progress indicator named "Working".
pub struct Spinner {
    place: Place,
    reading: bool,
    cause: Option<Cause>,
}

impl Spinner {
    /// The still glyph at 12, in rows and chips, in `text_muted`.
    pub fn row() -> Self {
        Self {
            place: Place::Row,
            reading: false,
            cause: None,
        }
    }

    /// The working indicator of the chat status line: the mark at 16 with its gliding dot
    /// (the stepped spinner at 14 in the reduced tier), moving for a turn of no session in
    /// particular until [`Spinner::cause`] names it.
    pub fn status_line() -> Self {
        Self {
            place: Place::StatusLine,
            reading: false,
            cause: Some(Cause::Turn(String::new())),
        }
    }

    /// What keeps it moving: the turn of the session on screen.
    pub fn cause(mut self, cause: Cause) -> Self {
        self.cause = Some(cause);
        self
    }

    /// The still glyph at 16, for large states.
    pub fn large() -> Self {
        Self {
            place: Place::Large,
            reading: false,
            cause: None,
        }
    }

    /// A local model reads the prompt (the line says so; the indicator moves the same).
    pub fn reading(mut self, reading: bool) -> Self {
        self.reading = reading;
        self
    }

    /// The step a turning spinner shows at `time` (seconds), and how long until the next.
    pub fn step(look: &Look, reading: bool, time: f64) -> (u8, Duration) {
        let fps = f64::from(look.spinner_fps(reading).max(1));
        let step = (time * fps).floor() as i64;
        (step.rem_euclid(8) as u8, Duration::from_secs_f64(1.0 / fps))
    }
}

impl Widget for Spinner {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let tier = motion::tier(ui.ctx());
        let mark = self.place == Place::StatusLine && tier != Tier::Reduced;
        let (size, color) = match self.place {
            Place::Row => (t.size.fixed.status_glyph, c.text_muted),
            Place::StatusLine if mark => (t.size.fixed.icon, c.accent),
            Place::StatusLine => (t.size.fixed.icon_sm, c.accent),
            Place::Large => (t.size.fixed.icon, c.text_muted),
        };
        let (rect, resp) = allocate(ui, vec2(size, size), Sense::hover(), None);
        resp.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, "Working"));
        if !ui.is_rect_visible(rect) {
            return resp;
        }
        let moving = self.place == Place::StatusLine && self.cause.is_some();
        let now = ui.input(|i| i.time);
        if moving && let Some(cause) = self.cause.clone() {
            // The one ambient indicator: the scheduler draws its frames (ui-spec.md 3.8).
            Motion::ambient(ui.ctx(), cause);
        }
        if mark {
            let period = f64::from(t.motion.working_ms.max(1)) / 1000.0;
            let phase = if moving {
                working_phase(tier, (now % (period * 100.0)) as f32)
            } else {
                0.0
            };
            paint_working(&painter(ui), &look, rect, phase);
            return resp;
        }
        let turn = if moving {
            Spinner::step(&look, true, now).0
        } else {
            0
        };
        icons::paint_turned(
            &painter(ui),
            Glyph::Spinner,
            rect.center(),
            size,
            color,
            turn,
        );
        resp
    }
}

/// The light's centre along the lower bar at `phase`, on the mark's 16 grid: 0 is the left
/// end, the hole mirrored (as far from the bar's left end as the hole is from its right
/// end), 1 is the hole. The macOS app's `WorkingIndicator.lightX` maps it the same way.
pub fn working_light_x(phase: f32) -> f32 {
    let g = &low_view::brand::MARK.grid16;
    let left = g.lower.x0 + (g.lower.x1 - g.hole.cx);
    left + (g.hole.cx - left) * phase.clamp(0.0, 1.0)
}

/// The working indicator in `rect` (16 x 16): the mark on its 16 grid (`[grid16]` of
/// `mark.toml`) in `text_muted`, with the dot in `accent` on a `glow` halo, `phase` of the
/// way from the lower bar's left end, the hole mirrored (0), to the hole (1).
pub fn paint_working(p: &Painter, look: &Look, rect: Rect, phase: f32) {
    let g = &low_view::brand::MARK.grid16;
    let c = look.colors();
    let k = rect.width() / 16.0;
    let at = |x: f32, y: f32| pos2(rect.left() + x * k, rect.top() + y * k);
    for bar in [&g.upper, &g.lower] {
        let r = Rect::from_min_max(at(bar.x0, bar.y0), at(bar.x1, bar.y1));
        p.rect_filled(r, theme::corner(bar.radius * k), c.text_muted);
    }
    let centre = at(working_light_x(phase), g.hole.cy);
    p.circle_filled(centre, g.hole.r * 2.0 * k, c.glow);
    p.circle_filled(centre, g.hole.r * k, c.accent);
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_view::theme;

    #[test]
    fn the_light_starts_at_the_hole_mirrored_and_ends_at_the_hole() {
        let g = &low_view::brand::MARK.grid16;
        assert_eq!(working_light_x(1.0), g.hole.cx);
        // Phase 0 is as far from the bar's left end as the hole is from its right end.
        let left = working_light_x(0.0);
        assert!(((left - g.lower.x0) - (g.lower.x1 - g.hole.cx)).abs() < 1e-5);
        assert!(left < working_light_x(0.5) && working_light_x(0.5) < g.hole.cx);
    }

    #[test]
    fn states_take_their_glyph_and_colour_from_the_tokens() {
        let look = Look::new(&theme::low_dark());
        let c = look.colors();
        assert_eq!(SessionState::Idle.glyph(), None);
        assert_eq!(SessionState::Running.glyph(), Some(Glyph::RingDot));
        assert_eq!(SessionState::Running.color(&look), c.accent);
        assert_eq!(
            SessionState::NeedsApproval.glyph(),
            Some(Glyph::DiamondFilled)
        );
        assert_eq!(SessionState::Asked.color(&look), c.warning);
        assert_eq!(SessionState::Failed.glyph(), Some(Glyph::Cross));
        assert_eq!(SessionState::Finished.glyph(), Some(Glyph::Dot));
        assert_eq!(SessionState::Queued.glyph(), Some(Glyph::Clock));
        assert_eq!(SessionState::Queued.color(&look), c.text_muted);
        assert_eq!(SessionState::Disconnected.color(&look), c.text_disabled);
        assert_eq!(SessionState::Running.word(), "Working");
        assert_eq!(
            SessionState::from(SessionStatus::Asked),
            SessionState::Asked
        );
    }

    #[test]
    fn the_spinner_steps_8_or_4_times_a_second() {
        let look = Look::new(&theme::low_dark());
        assert_eq!(
            Spinner::step(&look, false, 0.0),
            (0, Duration::from_millis(125))
        );
        assert_eq!(Spinner::step(&look, false, 0.26).0, 2);
        assert_eq!(Spinner::step(&look, false, 1.13).0, 1);
        assert_eq!(
            Spinner::step(&look, true, 0.6),
            (2, Duration::from_millis(250))
        );
    }
}
