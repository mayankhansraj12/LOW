//! The terminal's bell (`[ui] bell`, plan-windows-shell 2.6): `low` in a terminal rings
//! when a turn that took over 5 s ends, or when an approval or a question waits, so a
//! user in another window hears that the session wants them.
//!
//! - `unfocused` (the default) rings only while the terminal says it is not in front. LOW
//!   turns the terminal's focus reports on (DECSET 1004); a terminal that never reports
//!   focus counts as in front, so nothing rings unasked.
//! - `always` rings whatever the focus.
//! - `notify` sends a desktop notification through the terminal instead (OSC 9, or OSC 777
//!   where the terminal speaks that one), while it is not in front; with no focus reports
//!   it sends one every time, since the user chose it.
//! - `off` never rings.
//!
//! An interrupted turn is silent. The bell is an effect written to the terminal, never
//! frame content: the app's terminal view (the host's `term.frame`) draws a
//! [`crate::TuiSession`] and never runs this, so it sees no BEL.

use low_types::{BellSetting, Event, StopReason};
use std::time::{Duration, Instant};

/// A turn shorter than this ends quietly: the user is still watching.
pub const LONG_TURN: Duration = Duration::from_secs(5);

/// Two rings closer than this are one (a batch of approvals from sub-agents).
const QUIET: Duration = Duration::from_secs(2);

/// What a ring says, for a desktop notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// A turn that took over [`LONG_TURN`] ended.
    TurnEnded,
    /// An approval waits: its title (`edit src/lib.rs`).
    Approval(String),
    /// A question waits.
    Question,
}

/// A ring to write to the terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ring {
    /// BEL.
    Bell,
    /// A desktop notification: its title and its line.
    Notify { title: String, body: String },
}

/// How a desktop notification is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Osc {
    /// `ESC ] 9 ; text BEL`: iTerm2, Windows Terminal, WezTerm, Ghostty, kitty and others.
    Nine,
    /// `ESC ] 777 ; notify ; title ; body BEL`: foot, urxvt, VTE (GNOME Terminal), Ghostty.
    SevenSevenSeven,
}

/// The bell's decision: fed the engine's events and the terminal's focus reports, it says
/// when to ring. It writes nothing itself ([`bytes`] makes what [`Ring`] writes).
#[derive(Clone, Debug)]
pub struct Bell {
    setting: BellSetting,
    /// The terminal's last focus report; `None` until it sends one.
    focused: Option<bool>,
    /// When the running turn started, by this clock.
    turn_since: Option<Instant>,
    last_ring: Option<Instant>,
    /// The session's title, for a notification.
    title: Option<String>,
}

impl Bell {
    pub fn new(setting: BellSetting) -> Self {
        Self {
            setting,
            focused: None,
            turn_since: None,
            last_ring: None,
            title: None,
        }
    }

    pub fn setting(&self) -> BellSetting {
        self.setting
    }

    /// `[ui] bell` changed (Settings closed).
    pub fn set(&mut self, setting: BellSetting) {
        self.setting = setting;
    }

    /// Whether the terminal's focus reports matter to this setting: LOW asks for them
    /// only then.
    pub fn wants_focus(&self) -> bool {
        matches!(self.setting, BellSetting::Unfocused | BellSetting::Notify)
    }

    /// The terminal said it came to the front (`true`) or went behind (`false`).
    pub fn focus(&mut self, focused: bool) {
        self.focused = Some(focused);
    }

    /// The session's title, for a notification's heading.
    pub fn set_title(&mut self, title: Option<String>) {
        self.title = title.filter(|t| !t.trim().is_empty());
    }

    /// An engine event: the ring it calls for, if any. `now` is the caller's clock.
    pub fn hear(&mut self, ev: &Event, now: Instant) -> Option<Ring> {
        let why = match ev {
            Event::TurnStarted { .. } => {
                self.turn_since.get_or_insert(now);
                return None;
            }
            Event::TurnFinished { reason, stats } => {
                let since = self.turn_since.take();
                if matches!(reason, StopReason::Interrupted) {
                    return None;
                }
                // The engine's own time for the turn, else this clock's.
                let took = match stats.wall_ms {
                    0 => since.map_or(Duration::ZERO, |s| now.saturating_duration_since(s)),
                    ms => Duration::from_millis(ms),
                };
                if took <= LONG_TURN {
                    return None;
                }
                Why::TurnEnded
            }
            Event::ApprovalRequested(a) => Why::Approval(a.title.clone()),
            Event::AskRequested(_) => Why::Question,
            _ => return None,
        };
        self.ring(why, now)
    }

    /// Whether to ring for `why` now, and how.
    fn ring(&mut self, why: Why, now: Instant) -> Option<Ring> {
        let behind = self.focused == Some(false);
        let ring = match self.setting {
            BellSetting::Off => return None,
            BellSetting::Always => Ring::Bell,
            BellSetting::Unfocused if behind => Ring::Bell,
            BellSetting::Unfocused => return None,
            BellSetting::Notify if self.focused == Some(true) => return None,
            BellSetting::Notify => Ring::Notify {
                title: self.title.clone().unwrap_or_else(|| "LOW".into()),
                body: words(&why),
            },
        };
        if self
            .last_ring
            .is_some_and(|t| now.saturating_duration_since(t) < QUIET)
        {
            return None;
        }
        self.last_ring = Some(now);
        Some(ring)
    }
}

/// A notification's line.
fn words(why: &Why) -> String {
    match why {
        Why::TurnEnded => "Finished".to_string(),
        Why::Approval(title) => {
            low_view::words::fill(low_view::words::NEEDS_APPROVAL_FOR, &[("title", title)])
        }
        Why::Question => "A question waits for you".to_string(),
    }
}

/// Text that is safe inside an OSC string: no control characters (one would end it or
/// start another sequence), no `;` for OSC 777's fields, at most 120 characters.
fn osc_text(text: &str, fields: bool) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .map(|c| if fields && c == ';' { ',' } else { c })
        .take(120)
        .collect()
}

/// Which notification sequence this terminal speaks, from its environment.
pub fn osc_for(env: impl Fn(&str) -> Option<String>) -> Osc {
    let term = env("TERM").unwrap_or_default();
    if env("VTE_VERSION").is_some() || term.starts_with("foot") || term.starts_with("rxvt") {
        Osc::SevenSevenSeven
    } else {
        Osc::Nine
    }
}

/// The bytes that ring: BEL, or the notification's sequence; inside tmux (`tmux`) an OSC
/// goes through its passthrough, which tmux forwards when `allow-passthrough` is on.
pub fn bytes(ring: &Ring, osc: Osc, tmux: bool) -> Vec<u8> {
    let Ring::Notify { title, body } = ring else {
        return vec![0x07];
    };
    let seq = match osc {
        Osc::Nine => format!(
            "\x1b]9;{}: {}\x07",
            osc_text(title, false),
            osc_text(body, false)
        ),
        Osc::SevenSevenSeven => format!(
            "\x1b]777;notify;{};{}\x07",
            osc_text(title, true),
            osc_text(body, true)
        ),
    };
    if tmux {
        // Every ESC inside is doubled.
        format!("\x1bPtmux;{}\x1b\\", seq.replace('\x1b', "\x1b\x1b")).into_bytes()
    } else {
        seq.into_bytes()
    }
}

/// `[ui] bell` as config.toml says it now (the default when it does not read).
pub fn configured(paths: &low_core::config::Paths) -> BellSetting {
    low_core::config::load_user(paths)
        .map(|c| c.ui.bell)
        .unwrap_or_default()
}

/// Write `ring` to the terminal LOW runs in. A failed write is not worth stopping for.
pub fn ring(ring: &Ring) {
    use std::io::Write;
    let env = |k: &str| std::env::var(k).ok();
    let out = bytes(ring, osc_for(env), std::env::var_os("TMUX").is_some());
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(&out);
    let _ = stdout.flush();
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{ApprovalRequest, AskRequest, TurnStats};

    fn finished(reason: StopReason, wall_ms: u64) -> Event {
        Event::TurnFinished {
            reason,
            stats: TurnStats {
                wall_ms,
                ..Default::default()
            },
        }
    }

    fn approval() -> Event {
        Event::ApprovalRequested(ApprovalRequest {
            id: low_types::RequestId(1),
            call: low_types::ToolCall {
                id: "c1".into(),
                name: "edit".into(),
                input: Default::default(),
            },
            kind: low_types::ToolKind::Edit,
            title: "edit src/lib.rs".into(),
            label: None,
            preview: None,
            preview_kind: low_types::PreviewKind::Diff,
            risk: Vec::new(),
            suggested_rule: None,
            scopes: Vec::new(),
            rules: Vec::new(),
            why: None,
            agent: None,
        })
    }

    fn ask() -> Event {
        Event::AskRequested(AskRequest {
            id: low_types::RequestId(2),
            question: "Which one?".into(),
            options: Vec::new(),
        })
    }

    /// A turn of `secs` that ends with `reason`, heard by `bell`, `at` seconds after `t0`.
    fn turn(bell: &mut Bell, t0: Instant, at: u64, secs: u64, reason: StopReason) -> Option<Ring> {
        let start = t0 + Duration::from_secs(at);
        bell.hear(&Event::TurnStarted { turn: 1 }, start);
        bell.hear(&finished(reason, 0), start + Duration::from_secs(secs))
    }

    #[test]
    fn unfocused_rings_only_behind_and_never_without_focus_reports() {
        let t0 = Instant::now();
        let mut b = Bell::new(BellSetting::Unfocused);
        assert!(b.wants_focus());
        // No report yet: in front.
        assert_eq!(turn(&mut b, t0, 0, 30, StopReason::EndTurn), None);
        assert_eq!(b.hear(&approval(), t0 + Duration::from_secs(40)), None);
        b.focus(false);
        assert_eq!(
            turn(&mut b, t0, 50, 30, StopReason::EndTurn),
            Some(Ring::Bell)
        );
        assert_eq!(
            b.hear(&ask(), t0 + Duration::from_secs(100)),
            Some(Ring::Bell)
        );
        b.focus(true);
        assert_eq!(b.hear(&approval(), t0 + Duration::from_secs(110)), None);
    }

    #[test]
    fn a_short_turn_and_an_interrupt_are_silent() {
        let t0 = Instant::now();
        let mut b = Bell::new(BellSetting::Always);
        assert!(!b.wants_focus());
        assert_eq!(turn(&mut b, t0, 0, 5, StopReason::EndTurn), None);
        assert_eq!(turn(&mut b, t0, 10, 60, StopReason::Interrupted), None);
        assert_eq!(
            turn(&mut b, t0, 100, 6, StopReason::Other { detail: "e".into() }),
            Some(Ring::Bell)
        );
        // The engine's own time wins over this clock's.
        let at = t0 + Duration::from_secs(200);
        b.hear(&Event::TurnStarted { turn: 2 }, at);
        assert_eq!(
            b.hear(&finished(StopReason::EndTurn, 9_000), at),
            Some(Ring::Bell)
        );
        b.hear(
            &Event::TurnStarted { turn: 3 },
            at + Duration::from_secs(10),
        );
        assert_eq!(
            b.hear(
                &finished(StopReason::EndTurn, 1_000),
                at + Duration::from_secs(70)
            ),
            None
        );
    }

    #[test]
    fn always_rings_in_front_and_rings_once_for_a_burst() {
        let t0 = Instant::now();
        let mut b = Bell::new(BellSetting::Always);
        b.focus(true);
        assert_eq!(b.hear(&approval(), t0), Some(Ring::Bell));
        // Three sub-agents ask at once: one ring.
        assert_eq!(b.hear(&approval(), t0 + Duration::from_millis(300)), None);
        assert_eq!(b.hear(&ask(), t0 + Duration::from_millis(600)), None);
        assert_eq!(
            b.hear(&ask(), t0 + Duration::from_secs(5)),
            Some(Ring::Bell)
        );
    }

    #[test]
    fn off_never_rings() {
        let t0 = Instant::now();
        let mut b = Bell::new(BellSetting::Off);
        b.focus(false);
        assert_eq!(turn(&mut b, t0, 0, 60, StopReason::EndTurn), None);
        assert_eq!(b.hear(&approval(), t0 + Duration::from_secs(90)), None);
        b.set(BellSetting::Always);
        assert_eq!(
            b.hear(&approval(), t0 + Duration::from_secs(99)),
            Some(Ring::Bell)
        );
    }

    #[test]
    fn notify_says_what_waits_and_stays_quiet_in_front() {
        let t0 = Instant::now();
        let mut b = Bell::new(BellSetting::Notify);
        b.set_title(Some("Fix the parser".into()));
        // No focus reports: it notifies, as asked.
        assert_eq!(
            b.hear(&approval(), t0),
            Some(Ring::Notify {
                title: "Fix the parser".into(),
                body: "Needs approval · edit src/lib.rs".into()
            })
        );
        b.focus(true);
        assert_eq!(turn(&mut b, t0, 10, 60, StopReason::EndTurn), None);
        b.focus(false);
        let ring = turn(&mut b, t0, 100, 60, StopReason::EndTurn).unwrap();
        assert_eq!(
            ring,
            Ring::Notify {
                title: "Fix the parser".into(),
                body: "Finished".into()
            }
        );
    }

    #[test]
    fn the_bytes_are_bel_or_one_clean_osc() {
        assert_eq!(bytes(&Ring::Bell, Osc::Nine, false), b"\x07");
        assert_eq!(bytes(&Ring::Bell, Osc::Nine, true), b"\x07");
        let n = Ring::Notify {
            title: "a;b".into(),
            body: "x\x07\x1b]y;z".into(),
        };
        assert_eq!(bytes(&n, Osc::Nine, false), b"\x1b]9;a;b: x]y;z\x07");
        assert_eq!(
            bytes(&n, Osc::SevenSevenSeven, false),
            b"\x1b]777;notify;a,b;x]y,z\x07"
        );
        assert_eq!(
            bytes(&n, Osc::Nine, true),
            b"\x1bPtmux;\x1b\x1b]9;a;b: x]y;z\x07\x1b\\"
        );
    }

    #[test]
    fn the_terminal_picks_the_notification_sequence() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert_eq!(osc_for(env(&[("TERM", "xterm-256color")])), Osc::Nine);
        assert_eq!(osc_for(env(&[("TERM", "foot")])), Osc::SevenSevenSeven);
        assert_eq!(
            osc_for(env(&[("TERM", "rxvt-unicode")])),
            Osc::SevenSevenSeven
        );
        assert_eq!(
            osc_for(env(&[("TERM", "xterm-256color"), ("VTE_VERSION", "7600")])),
            Osc::SevenSevenSeven
        );
    }
}
