//! The launch animation (ui-spec.md 6.14, plan-frontier 2.5): the mark's 910 dots spiral
//! in from the corners (`low_view::motion::Intro` on the 2x map), lock into the solid
//! mark, and dock into the sidebar's brand row while the interface fades in beneath.
//!
//! Seam S2 gives the shape the shell calls; the EGUI lane draws it. Until then
//! [`Intro::show`] ends on its first frame and draws nothing.
//!
//! The rules the drawing keeps: its first frame is the app's first frame (the host and the
//! session index load behind it); a click or a key jumps to the docked state within 120
//! ms; the reduced tier is a 200 ms fade of the still mark (`low_memory.launch_fade_ms`);
//! it registers through the scheduler as `Cause::Intro` and leaves `Motion::live() == 0`
//! when it ends, within `motion.intro_max_ms`.

use crate::ui::theme::Look;
use low_core::config::AppConfig;
use low_view::UiPrefs;

/// Whether the launch animation is due when the app starts: `[app] intro` (`always`, the
/// default; `once` per LOW minor version, by `ui.toml`'s `intro_seen`; `never`). The
/// shell leaves it out in low-memory mode; `--self-test` plays it only in its `launch`
/// case.
pub fn due(app: &AppConfig, prefs: &UiPrefs) -> bool {
    prefs.intro_due(app.intro, env!("CARGO_PKG_VERSION"))
}

/// One run of the launch animation, from the app's first frame.
#[derive(Debug, Default)]
pub struct Intro {
    /// When it started, by the egui clock (`ctx.input(|i| i.time)`), from its first frame.
    started: Option<f64>,
    /// A click or a key asked to jump to the end.
    skipped: bool,
}

impl Intro {
    pub fn new() -> Self {
        Self::default()
    }

    /// Draw this frame of it over the window, after everything else; `false` once it has
    /// ended, when the shell drops it. The stub ends at once.
    pub fn show(&mut self, ui: &mut egui::Ui, look: &Look) -> bool {
        let _ = look;
        let now = ui.ctx().input(|i| i.time);
        self.started.get_or_insert(now);
        // The stub: over on its first frame, drawing nothing.
        false
    }

    /// Jump to the docked state (a click or a key, ui-spec.md 6.14).
    pub fn skip(&mut self) {
        self.skipped = true;
    }

    /// A click or a key asked it to end.
    pub fn skipped(&self) -> bool {
        self.skipped
    }

    /// Seconds since its first frame, `None` before it.
    pub fn elapsed(&self, now: f64) -> Option<f64> {
        self.started.map(|t| (now - t).max(0.0))
    }
}
