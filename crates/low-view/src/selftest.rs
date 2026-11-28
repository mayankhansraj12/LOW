//! What `--self-test` measures and prints, in both apps (ui-spec.md 10.5, 12.4): the cases,
//! the limits, and the one line of JSON each app prints, field by field. The egui app
//! builds a [`Report`] and prints it; the macOS app prints the same fields, which
//! `tests/fixtures/ui/selftest-report.json` shows and both apps' tests read.
//!
//! A case is a screen held still for [`IDLE_WINDOW_SECS`] seconds, in which nothing may be
//! drawn (egui: frames) or applied (macOS: host updates) that the user did not cause. The
//! measurements around the cases are the redraws a second during a scripted stream and a
//! scripted read, the shadows drawn in low-memory mode, memory with one session, and the
//! time to the first frame.

use serde::{Deserialize, Serialize};

/// How long each case is held still, in seconds.
pub const IDLE_WINDOW_SECS: u32 = 2;
/// The most redraws a second while a scripted reply streams.
pub const STREAM_MAX_PER_SEC: f64 = 30.0;
/// The most redraws a second while a scripted prompt is read (the reading progress).
pub const READ_MAX_PER_SEC: f64 = 4.0;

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
}

impl Case {
    /// Every case, in the order they run.
    pub const ALL: [Case; 6] = [
        Case::Workspace,
        Case::Terminal,
        Case::Models,
        Case::Settings,
        Case::Usage,
        Case::Background,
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
}

/// The one line `--self-test` prints, as JSON. Fields an app does not measure yet are left
/// out; an app may add its own after these (the macOS host's footprint, egui's renderer).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// `egui` or `swiftui`.
    pub ui: String,
    /// Every case passed and every measurement is within its limit.
    pub ok: bool,
    /// From the process starting to the first frame on screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_frame_ms: Option<f64>,
    /// The app's memory with one session open (egui: resident set; macOS: footprint).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<f64>,
    /// Redraws a second while the scripted reply streamed; at most [`STREAM_MAX_PER_SEC`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_redraws_per_s: Option<f64>,
    /// Redraws a second while the scripted prompt was read; at most [`READ_MAX_PER_SEC`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_redraws_per_s: Option<f64>,
    /// Shadows drawn in low-memory mode; 0 to pass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low_memory_shadows: Option<u32>,
    /// The p95 of the time to lay out and draw a frame, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_ms_p95: Option<f64>,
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
        }
        if let Some(n) = self.stream_redraws_per_s
            && n > STREAM_MAX_PER_SEC
        {
            out.push(format!(
                "{n:.1} redraws a second while streaming (at most {STREAM_MAX_PER_SEC})"
            ));
        }
        if let Some(n) = self.read_redraws_per_s
            && n > READ_MAX_PER_SEC
        {
            out.push(format!(
                "{n:.1} redraws a second while reading (at most {READ_MAX_PER_SEC})"
            ));
        }
        if let Some(n) = self.low_memory_shadows
            && n > 0
        {
            out.push(format!("{n} shadows drawn in low-memory mode"));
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
    fn failures_name_what_is_over_its_limit() {
        let mut r: Report = serde_json::from_str(EXAMPLE).unwrap();
        r.cases[1].idle_2s = 3;
        r.cases[2].problem = Some("the screen did not appear".into());
        r.stream_redraws_per_s = Some(41.0);
        r.read_redraws_per_s = Some(4.0);
        r.low_memory_shadows = Some(2);
        r.settle();
        assert!(!r.ok);
        assert_eq!(
            r.failures(),
            [
                "terminal: 3 drawn in 2 idle seconds",
                "models: the screen did not appear",
                "41.0 redraws a second while streaming (at most 30)",
                "2 shadows drawn in low-memory mode",
            ]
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
        assert!(cases_from(&[]).unwrap().is_empty());
    }
}
