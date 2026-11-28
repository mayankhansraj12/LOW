//! Status glyphs and the spinner (ui-spec.md 5.9, 3.8).
//!
//! A session is in one of nine states, each with a glyph, a colour and a word. Glyphs are
//! still pictures. The spinner is the `spinner` glyph: only the one in the chat status line
//! of the session on screen turns, one eighth of a turn per step, 8 steps a second (4 while
//! a local model reads, or in low-memory mode), each step one frame, and none with reduced
//! motion.

use super::{allocate, painter};
use crate::ui::icons::{self, Glyph};
use crate::ui::theme::{self, Colors32, Look, look};
use egui::{Color32, Response, Role, Sense, Ui, Widget, WidgetInfo, vec2};
use low_types::SessionStatus;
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
}

impl Spinner {
    /// The still glyph at 12, in rows and chips, in `text_muted`.
    pub fn row() -> Self {
        Self {
            place: Place::Row,
            reading: false,
        }
    }

    /// The spinner of the chat status line: 14, `accent`, turning in steps.
    pub fn status_line() -> Self {
        Self {
            place: Place::StatusLine,
            reading: false,
        }
    }

    /// The still glyph at 16, for large states.
    pub fn large() -> Self {
        Self {
            place: Place::Large,
            reading: false,
        }
    }

    /// A local model reads the prompt: 4 steps a second.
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
        let (size, color) = match self.place {
            Place::Row => (t.size.fixed.status_glyph, c.text_muted),
            Place::StatusLine => (t.size.fixed.icon_sm, c.accent),
            Place::Large => (t.size.fixed.icon, c.text_muted),
        };
        let (rect, resp) = allocate(ui, vec2(size, size), Sense::hover(), None);
        resp.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, "Working"));
        if !ui.is_rect_visible(rect) {
            return resp;
        }
        let turning = self.place == Place::StatusLine && look.spinner_turns();
        let turn = if turning {
            let now = ui.input(|i| i.time);
            let (step, next) = Spinner::step(&look, self.reading, now);
            // One frame per step, never sooner than a step's length (ui-spec.md 3.8).
            ui.ctx().request_repaint_after(next);
            step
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

#[cfg(test)]
mod tests {
    use super::*;
    use low_view::theme;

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
