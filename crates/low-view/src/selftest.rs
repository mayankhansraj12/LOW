//! What `--self-test` measures and prints, in both apps (ui-spec.md 10.5, 12.4): the cases,
//! the limits, and the one line of JSON each app prints, field by field. The egui app
//! builds a [`Report`] and prints it; the macOS app prints the same fields, which
//! `tests/fixtures/ui/selftest-report.json` shows and both apps' tests read.
//!
//! A case is a screen held still for [`IDLE_WINDOW_SECS`] seconds, in which nothing may be
//! drawn (egui: frames) or applied (macOS: host updates) that the user did not cause. The
//! measurements around the cases are the redraws and text layouts a second during a
//! scripted stream and a scripted read, the shadows drawn in low-memory mode, memory with
//! one session, the time to the first frame, and the launch animation's length and what it
//! leaves live.
//!
//! Two cases check the motion system (ui-spec.md 3.8, 10.5): [`Case::Settle`] moves things
//! (a side pane opens and closes), waits `settle_ms`, and must then draw nothing;
//! [`Case::Launch`] is the workspace as the launch animation leaves it. Until the motion
//! lanes land, the apps report today's behaviour: no launch animation (`launch_ms` 0,
//! nothing live after it) and one text layout per stream redraw.
//!
//! Times are held to their limits in release builds only: a debug build ([`Report::debug`])
//! reports them, and is held to the counts (ui-spec.md 10.5; CI runs a debug bundle).

use serde::{Deserialize, Serialize};

/// How long each case is held still, in seconds.
pub const IDLE_WINDOW_SECS: u32 = 2;
/// The most text layouts a second while a scripted reply streams (`[motion] stream_fps`).
pub const STREAM_LAYOUTS_MAX_PER_SEC: f64 = 30.0;
/// The longest the launch animation may take, in milliseconds (`[motion] intro_max_ms`).
pub const LAUNCH_MAX_MS: f64 = 2200.0;
/// The most times a second the reading progress shows a new value while a scripted prompt
/// is read (`[motion] spinner_fps_reading`). Frames the working indicator draws between
/// them are not counted.
pub const READ_MAX_PER_SEC: f64 = 4.0;
/// The longest a switch to another saved session may take, from the click to the frame
/// that draws its transcript at its end, in milliseconds: the macOS self-test's `switch`
/// case measures it on its biggest session (the median of its switches), and the egui
/// app's `tests/switch.rs` the slowest. A switch rebuilds the chat's views, which takes
/// about 100 ms in a full-width window on a 2026 MacBook Air; the limit leaves room for a
/// slower machine and catches a switch that does much more.
pub const SWITCH_MAX_MS: f64 = 150.0;
/// The longest a return to a session whose screen is kept may take (L-04: the Mac keeps
/// the last three; the target is 60).
pub const SWITCH_BACK_MAX_MS: f64 = 150.0;
/// The longest Review may take to open on the 30-file change set, to its first frame
/// (L-05; the target is 80).
pub const REVIEW_OPEN_MAX_MS: f64 = 150.0;
/// How far [`Case::Review`] moves the inspector's edge, in points.
pub const REVIEW_MOVE: f64 = 200.0;
/// [`Case::History`]: the most the row at the top of the view may move across a page of
/// earlier cells, in points (ui-spec.md 7.6: a page never moves what is read).
pub const HISTORY_DRIFT_MAX_PT: f64 = 1.0;
/// [`Case::History`]: the longest frame while the history is scrolled through, in
/// milliseconds.
pub const HISTORY_HITCH_MAX_MS: f64 = 50.0;
/// The longest a switch to a saved session that is not open may take, from the click to
/// content at its end, on the long session (`long_session(715)`), in milliseconds.
pub const SWITCH_COLD_MAX_MS: f64 = 250.0;
/// The longest a return to a kept session may take, from the click to the first frame
/// that shows it as it was left, in milliseconds.
pub const SWITCH_KEPT_MAX_MS: f64 = 50.0;

/// A screen the self-test holds still and counts what is drawn on (ui-spec.md 10.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Case {
    /// The workspace with a session on screen and its composer focused.
    Workspace,
    /// The session in the terminal view.
    Terminal,
    /// The model manager with a download paused.
    Models,
    /// The settings page.
    Settings,
    /// The Usage page, on the week by model.
    Usage,
    /// The workspace while a session in the background runs a scripted turn: its state
    /// changes may be drawn (the sidebar row), nothing else.
    Background,
    /// The workspace after things moved (a side pane opened and closed), `settle_ms`
    /// later: every transition has ended.
    Settle,
    /// The inspector open on Review, its edge moved by [`REVIEW_MOVE`] and back, review
    /// mode turned on and off, `settle_ms` later (the design pass, wave D1). It reports
    /// the inspector's width range and how far the move took it.
    Review,
    /// The workspace as the launch animation leaves it.
    Launch,
    /// Attached files (plan-attachments 10): a tray of three files and a sent message's
    /// gallery on screen, held still. The egui app also reports `thumb_textures`. Until
    /// the dock and transcript lanes draw them, the workspace stands in.
    Attach,
    /// A drag of files enters the chat area and leaves it; `settle_ms` later nothing is
    /// drawn. Until the dock lanes take drops, the workspace stands in.
    AttachDrop,
    /// The workspace with the Agents tab open on a finished batch, a sub-agent selected
    /// (the plan for parallel sub-agents, 6.5): two idle seconds draw no frame. Until the
    /// Agents tab is drawn (PA-EGUI2, PA-MACU), the workspace stands in.
    Agents,
    /// The sub-agent sheet (ui-spec.md 6.18) open on a finished sub-agent of the Agents
    /// tab's batch, its transcript read from its log: two idle seconds draw nothing (the
    /// plan for seamless history, 7). Until the sheet is drawn (B-EGUI, B-MACU), the Agents
    /// tab stands in.
    AgentSheet,
    /// A long session (at least 5,000 cells) shown at its end and scrolled to its first
    /// cell by input, then back to the latest (the plan for seamless history, 7). It
    /// reports the `history_` fields of [`Report`]. Until the history lanes land, the
    /// workspace stands in.
    History,
}

impl Case {
    /// Every case, in the order they run.
    pub const ALL: [Case; 14] = [
        Case::Workspace,
        Case::Terminal,
        Case::Models,
        Case::Settings,
        Case::Usage,
        Case::Background,
        Case::Settle,
        Case::Review,
        Case::Launch,
        Case::Attach,
        Case::AttachDrop,
        Case::Agents,
        Case::AgentSheet,
        Case::History,
    ];

    /// Its name on the command line (`--case terminal`) and in the report.
    pub fn name(self) -> &'static str {
        match self {
            Case::Workspace => "workspace",
            Case::Terminal => "terminal",
            Case::Models => "models",
            Case::Settings => "settings",
            Case::Usage => "usage",
            Case::Background => "background",
            Case::Settle => "settle",
            Case::Review => "review",
            Case::Launch => "launch",
            Case::Attach => "attach",
            Case::AttachDrop => "attach_drop",
            Case::Agents => "agents",
            Case::AgentSheet => "agent_sheet",
            Case::History => "history",
        }
    }

    pub fn parse(name: &str) -> Option<Case> {
        Case::ALL.into_iter().find(|c| c.name() == name)
    }

    /// What it shows, for `--help`.
    pub fn about(self) -> &'static str {
        match self {
            Case::Workspace => "the workspace with the composer focused",
            Case::Terminal => "the terminal view",
            Case::Models => "the model manager with a paused download",
            Case::Settings => "the settings page",
            Case::Usage => "the Usage page",
            Case::Background => "the workspace while a background session runs a turn",
            Case::Settle => "the workspace after a side pane opened and closed",
            Case::Review => "the Review tab after its edge moved and review mode came and went",
            Case::Launch => "the workspace as the launch animation leaves it",
            Case::Attach => "a tray of three files and a sent message's gallery",
            Case::AttachDrop => "the chat area after a drag of files entered and left",
            Case::Agents => "the Agents tab on a finished batch, a sub-agent selected",
            Case::AgentSheet => "the sub-agent sheet on a finished sub-agent's transcript",
            Case::History => "a long session scrolled from its end to its first cell and back",
        }
    }
}

/// One case's numbers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CaseReport {
    /// [`Case::name`].
    pub case: String,
    /// What was drawn (egui: frames; macOS: host updates applied) in the idle window that
    /// nothing the user did caused. 0 to pass; in [`Case::Background`], the background
    /// session's own state changes are not counted.
    pub idle_2s: u32,
    /// What the user did cause in the window (the pointer moving over it), not counted.
    pub input_2s: u32,
    /// What asked for each counted one: `file:line reason` (egui) or an event's kind
    /// (macOS), with `xN` when it came N times.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub idle_causes: Vec<String>,
    /// Why the case could not be measured (the screen did not appear in time).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// [`Case::Review`]: the inspector's narrowest and widest (300 and 640 to pass), its
    /// width at the end, and how far moving its edge by [`REVIEW_MOVE`] changed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspector_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspector_max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspector_w: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspector_moved: Option<f64>,
    /// [`Case::Review`]: from opening Review on the 30-file change set to its first frame,
    /// in milliseconds; at most [`REVIEW_OPEN_MAX_MS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_open_ms: Option<f64>,
}

impl CaseReport {
    /// What is wrong with the review case's widths, in words; its time only in a release
    /// build.
    fn review_failures(&self, debug: bool) -> Vec<String> {
        let l = &crate::Tokens::get().layout;
        let (min, max) = (f64::from(l.inspector_min), f64::from(l.inspector_max));
        let mut out = Vec::new();
        match (self.inspector_min, self.inspector_max, self.inspector_moved) {
            (Some(lo), Some(hi), Some(moved)) => {
                if lo != min || hi != max {
                    out.push(format!(
                        "review: the inspector is {lo}–{hi} wide (it should be {min}–{max})"
                    ));
                }
                if (moved - REVIEW_MOVE).abs() > 1.0 {
                    out.push(format!(
                        "review: moving the inspector's edge {REVIEW_MOVE} pt changed it by {moved}"
                    ));
                }
            }
            _ => out.push("review: the inspector's widths were not measured".into()),
        }
        if let Some(ms) = self.review_open_ms
            && ms > REVIEW_OPEN_MAX_MS
            && !debug
        {
            out.push(format!(
                "review: opening Review took {ms:.0} ms (at most {REVIEW_OPEN_MAX_MS})"
            ));
        }
        out
    }
}

/// The one line `--self-test` prints, as JSON. Fields an app does not measure yet are left
/// out; an app may add its own after these (the macOS host's footprint, egui's renderer).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// `egui` or `swiftui`.
    pub ui: String,
    /// Every case passed and every measurement is within its limit.
    pub ok: bool,
    /// The app is a debug build: its times are reported and not held to their limits
    /// (switches, Review's opening, the history's frames); counts still are. Left out for
    /// a release build.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub debug: bool,
    /// From the process starting to the first frame on screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_frame_ms: Option<f64>,
    /// The app's memory with one session open (egui: resident set; macOS: footprint).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<f64>,
    /// Redraws a second while the scripted reply streamed: the text, the follow glide and
    /// the working indicator together. Reported, with no limit: the motion system may draw
    /// at the display's rate, and the text's own limit is [`STREAM_LAYOUTS_MAX_PER_SEC`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_redraws_per_s: Option<f64>,
    /// Text layouts a second while the scripted reply streamed; at most
    /// [`STREAM_LAYOUTS_MAX_PER_SEC`]. Between layouts the ink edge may still move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_layouts_per_s: Option<f64>,
    /// New reading values shown a second while the scripted prompt was read; at most
    /// [`READ_MAX_PER_SEC`]. The indicator's frames between them are not counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_updates_per_s: Option<f64>,
    /// Shadows drawn in low-memory mode; 0 to pass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low_memory_shadows: Option<u32>,
    /// The p95 of the time to lay out and draw a frame, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_ms_p95: Option<f64>,
    /// How long the launch animation ran, in milliseconds; at most [`LAUNCH_MAX_MS`]. 0
    /// when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_ms: Option<f64>,
    /// Animations still live once it ended (`Motion::live()`); 0 to pass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_live: Option<u32>,
    /// From a click in the sessions list to the frame that draws the biggest saved session
    /// at its end, in milliseconds; at most [`SWITCH_MAX_MS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_ms: Option<f64>,
    /// From a click in the sessions list to the frame that draws a session whose screen
    /// was kept (one of the last three, L-04), in milliseconds; at most
    /// [`SWITCH_BACK_MAX_MS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_back_ms: Option<f64>,
    /// From a click in the sessions list to content at the end of the long session when it
    /// was not open, in milliseconds; at most [`SWITCH_COLD_MAX_MS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_cold_ms: Option<f64>,
    /// From a click in the sessions list to the first frame of a kept session as it was
    /// left, in milliseconds; at most [`SWITCH_KEPT_MAX_MS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_kept_ms: Option<f64>,
    /// [`Case::History`]: the cells of the session it scrolled through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_cells: Option<u32>,
    /// [`Case::History`]: the most the row at the top of the view moved across a page, in
    /// points; at most [`HISTORY_DRIFT_MAX_PT`]. macOS: in frames where a page or a piece of
    /// one went in or its hold could still be running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_drift_pt: Option<f64>,
    /// [`Case::History`] (macOS): the same in frames with no page going in, where it is the
    /// lazy stack re-estimating the rows above as they are first laid out, which the plan
    /// for seamless history leaves alone this round (8.1, U4). Reported, with no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_estimate_drift_pt: Option<f64>,
    /// [`Case::History`]: frames with the first cell held in view while earlier cells
    /// existed (the reader outran what was loaded); 0 to pass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_gap_frames: Option<u32>,
    /// [`Case::History`]: the p95 of a page's time from its request to its rows, in
    /// milliseconds. Reported, with no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_page_ms_p95: Option<f64>,
    /// [`Case::History`]: the longest frame, in milliseconds; at most
    /// [`HISTORY_HITCH_MAX_MS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_hitch_ms: Option<f64>,
    /// [`Case::History`] (macOS): fetched messages whose markdown was cut into segments on
    /// the main thread; 0 to pass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_cuts_main: Option<u32>,
    /// [`Case::History`] (macOS): from opening the session to every earlier cell held by
    /// the preload (or `limits.transcript_preload_max` of them), in milliseconds. Reported,
    /// with no limit; the case scrolls once it is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_preload_ms: Option<f64>,
    /// Thumbnail textures alive after [`Case::Attach`] (egui); at most
    /// `limits.thumb_textures`, and 0 in low-memory mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb_textures: Option<u32>,
    /// The cases that ran, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cases: Vec<CaseReport>,
    /// Why the self-test stopped before it finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

impl Report {
    /// What is over its limit or failed, in words; empty when everything passed.
    pub fn failures(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(p) = &self.problem {
            out.push(p.clone());
        }
        for c in &self.cases {
            if let Some(p) = &c.problem {
                out.push(format!("{}: {p}", c.case));
            } else if c.idle_2s > 0 {
                out.push(format!(
                    "{}: {} drawn in {IDLE_WINDOW_SECS} idle seconds",
                    c.case, c.idle_2s
                ));
            }
            if c.problem.is_none() && c.case == Case::Review.name() {
                out.extend(c.review_failures(self.debug));
            }
        }
        if let Some(n) = self.stream_layouts_per_s
            && n > STREAM_LAYOUTS_MAX_PER_SEC
        {
            out.push(format!(
                "{n:.1} text layouts a second while streaming (at most {STREAM_LAYOUTS_MAX_PER_SEC})"
            ));
        }
        if let Some(n) = self.read_updates_per_s
            && n > READ_MAX_PER_SEC
        {
            out.push(format!(
                "{n:.1} reading updates a second (at most {READ_MAX_PER_SEC})"
            ));
        }
        if let Some(n) = self.low_memory_shadows
            && n > 0
        {
            out.push(format!("{n} shadows drawn in low-memory mode"));
        }
        if let Some(ms) = self.launch_ms
            && ms > LAUNCH_MAX_MS
        {
            out.push(format!(
                "the launch took {ms:.0} ms (at most {LAUNCH_MAX_MS})"
            ));
        }
        if let Some(n) = self.launch_live
            && n > 0
        {
            out.push(format!("{n} animations still live after the launch"));
        }
        if let Some(n) = self.thumb_textures {
            let budget = crate::Tokens::get().limits.thumb_textures;
            if n as usize > budget {
                out.push(format!("{n} thumbnail textures alive (at most {budget})"));
            }
        }
        if let Some(n) = self.history_gap_frames
            && n > 0
        {
            out.push(format!(
                "history: {n} frames showed the first cell held while earlier ones existed"
            ));
        }
        if let Some(pt) = self.history_drift_pt
            && pt > HISTORY_DRIFT_MAX_PT
        {
            out.push(format!(
                "history: a page moved what was read by {pt:.1} pt (at most {HISTORY_DRIFT_MAX_PT})"
            ));
        }
        if let Some(n) = self.history_cuts_main
            && n > 0
        {
            out.push(format!(
                "history: {n} fetched messages were cut on the main thread"
            ));
        }
        if self.debug {
            return out;
        }
        // Times, in a release build only.
        let times = [
            (
                self.switch_ms,
                SWITCH_MAX_MS,
                "a switch to the biggest session",
            ),
            (
                self.switch_back_ms,
                SWITCH_BACK_MAX_MS,
                "a switch back to a kept session",
            ),
            (
                self.switch_cold_ms,
                SWITCH_COLD_MAX_MS,
                "a cold switch to the long session",
            ),
            (
                self.switch_kept_ms,
                SWITCH_KEPT_MAX_MS,
                "a return to a kept session",
            ),
            (
                self.history_hitch_ms,
                HISTORY_HITCH_MAX_MS,
                "history: the longest frame",
            ),
        ];
        for (ms, max, what) in times {
            if let Some(ms) = ms
                && ms > max
            {
                out.push(format!("{what} took {ms:.0} ms (at most {max})"));
            }
        }
        out
    }

    /// [`Report::ok`] as [`Report::failures`] says.
    pub fn settle(&mut self) {
        self.ok = self.failures().is_empty();
    }

    /// The line to print.
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).expect("a report always serialises")
    }
}

/// The cases `--case NAME` (repeated, or `all`) asks for, in [`Case::ALL`]'s order, each
/// once.
pub fn cases_from(names: &[String]) -> Result<Vec<Case>, String> {
    let mut wanted = Vec::new();
    for n in names {
        if n == "all" {
            wanted.extend(Case::ALL);
            continue;
        }
        let c = Case::parse(n).ok_or_else(|| {
            let known: Vec<&str> = Case::ALL.iter().map(|c| c.name()).collect();
            format!(
                "no self-test case is named {n} (they are {}, all)",
                known.join(", ")
            )
        })?;
        wanted.push(c);
    }
    Ok(Case::ALL
        .into_iter()
        .filter(|c| wanted.contains(c))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = include_str!("../../../tests/fixtures/ui/selftest-report.json");

    #[test]
    fn the_example_report_reads_and_writes_the_same_fields() {
        let value: serde_json::Value = serde_json::from_str(EXAMPLE).unwrap();
        let report: Report = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(&report).unwrap(), value);
        assert!(report.ok && report.failures().is_empty());
        let names: Vec<&str> = report.cases.iter().map(|c| c.case.as_str()).collect();
        let all: Vec<&str> = Case::ALL.iter().map(|c| c.name()).collect();
        assert_eq!(names, all, "the example runs every case");
    }

    #[test]
    fn the_limits_are_the_motion_tokens() {
        let m = &crate::Tokens::get().motion;
        assert_eq!(STREAM_LAYOUTS_MAX_PER_SEC, f64::from(m.stream_fps));
        assert_eq!(LAUNCH_MAX_MS, f64::from(m.intro_max_ms));
        assert_eq!(READ_MAX_PER_SEC, f64::from(m.spinner_fps_reading));
    }

    #[test]
    fn failures_name_what_is_over_its_limit() {
        let mut r: Report = serde_json::from_str(EXAMPLE).unwrap();
        r.cases[1].idle_2s = 3;
        r.cases[2].problem = Some("the screen did not appear".into());
        r.stream_redraws_per_s = Some(41.0);
        r.stream_layouts_per_s = Some(31.0);
        r.read_updates_per_s = Some(4.5);
        r.low_memory_shadows = Some(2);
        r.launch_ms = Some(2300.0);
        r.launch_live = Some(1);
        r.switch_ms = Some(180.0);
        r.switch_back_ms = Some(160.0);
        r.switch_cold_ms = Some(260.0);
        r.switch_kept_ms = Some(51.0);
        r.history_gap_frames = Some(2);
        r.history_drift_pt = Some(1.5);
        r.history_cuts_main = Some(3);
        r.history_hitch_ms = Some(64.0);
        r.thumb_textures = Some(25);
        let review = r.cases.iter_mut().find(|c| c.case == "review").unwrap();
        review.inspector_max = Some(270.0);
        review.inspector_moved = Some(0.0);
        review.review_open_ms = Some(151.0);
        r.settle();
        assert!(!r.ok);
        assert_eq!(
            r.failures(),
            [
                "terminal: 3 drawn in 2 idle seconds",
                "models: the screen did not appear",
                "review: the inspector is 300–270 wide (it should be 300–640)",
                "review: moving the inspector's edge 200 pt changed it by 0",
                "review: opening Review took 151 ms (at most 150)",
                "31.0 text layouts a second while streaming (at most 30)",
                "4.5 reading updates a second (at most 4)",
                "2 shadows drawn in low-memory mode",
                "the launch took 2300 ms (at most 2200)",
                "1 animations still live after the launch",
                "25 thumbnail textures alive (at most 24)",
                "history: 2 frames showed the first cell held while earlier ones existed",
                "history: a page moved what was read by 1.5 pt (at most 1)",
                "history: 3 fetched messages were cut on the main thread",
                "a switch to the biggest session took 180 ms (at most 150)",
                "a switch back to a kept session took 160 ms (at most 150)",
                "a cold switch to the long session took 260 ms (at most 250)",
                "a return to a kept session took 51 ms (at most 50)",
                "history: the longest frame took 64 ms (at most 50)",
            ]
        );
        // A debug build is held to the counts, not the times (the launch's length is the
        // motion system's, not a measure of speed).
        r.debug = true;
        assert_eq!(
            r.failures(),
            [
                "terminal: 3 drawn in 2 idle seconds",
                "models: the screen did not appear",
                "review: the inspector is 300–270 wide (it should be 300–640)",
                "review: moving the inspector's edge 200 pt changed it by 0",
                "31.0 text layouts a second while streaming (at most 30)",
                "4.5 reading updates a second (at most 4)",
                "2 shadows drawn in low-memory mode",
                "the launch took 2300 ms (at most 2200)",
                "1 animations still live after the launch",
                "25 thumbnail textures alive (at most 24)",
                "history: 2 frames showed the first cell held while earlier ones existed",
                "history: a page moved what was read by 1.5 pt (at most 1)",
                "history: 3 fetched messages were cut on the main thread",
            ]
        );
        assert!(
            serde_json::to_string(&r)
                .unwrap()
                .contains("\"debug\":true")
        );
    }

    #[test]
    fn cases_come_by_name_in_their_order() {
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            cases_from(&names(&["settings", "workspace", "settings"])).unwrap(),
            [Case::Workspace, Case::Settings]
        );
        assert_eq!(cases_from(&names(&["all"])).unwrap(), Case::ALL);
        assert!(
            cases_from(&names(&["scroll"]))
                .unwrap_err()
                .contains("workspace")
        );
        assert_eq!(
            cases_from(&names(&["launch", "settle", "review"])).unwrap(),
            [Case::Settle, Case::Review, Case::Launch]
        );
        assert!(cases_from(&[]).unwrap().is_empty());
    }
}
