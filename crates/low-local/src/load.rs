//! How far a model's load has gone (F4-02).
//!
//! llama-server prints no progress while it loads (research R2, build 12232), only the
//! phase markers of [`crate::logparse::LoadMark`]. So the share done is the time elapsed
//! against the last load of the same model with the same server settings
//! ([`LoadTimes`], kept by a [`LoadBook`]): it never passes the end of the stage the load is
//! in before that stage's marker arrives, and never 0.9 before the server is ready. With
//! no record there is no share and no time left: the apps show the stage and the time
//! elapsed.
//!
//! A newer llama-server reports the weights' own fraction on `GET /models/sse`. Where it
//! does ([`LoadBook::sse`], probed once per build), that fraction places the bar inside
//! the Weights stage.

use crate::logparse::LoadMark;
use low_types::{LoadStage, ServerEvent};
use serde::{Deserialize, Serialize};

/// Events go out at most this often (twice a second).
pub const EVERY_MS: u64 = 500;

/// The share shown before the server is ready, at most.
pub const BEFORE_READY: f32 = 0.9;

/// One recorded load: its total time and the time of each stage, in
/// [`LoadStage::ALL`]'s order (a stage whose marker never came took 0).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadTimes {
    pub total_ms: u64,
    pub stages_ms: [u64; 5],
}

/// Where load times and what each llama-server build reports are kept (`low-core` keeps
/// them in `<state>/models.toml`). The default keeps nothing.
pub trait LoadBook: Send + Sync {
    /// The last load of `model` with server settings `settings` (a spec hash).
    fn last(&self, model: &str, settings: &str) -> Option<LoadTimes> {
        let _ = (model, settings);
        None
    }

    /// A load of `model` with `settings` finished in `times`.
    fn record(&self, model: &str, settings: &str, times: LoadTimes) {
        let _ = (model, settings, times);
    }

    /// Whether `build` reports load progress on `/models/sse`: `None` until probed.
    fn sse(&self, build: &str) -> Option<bool> {
        let _ = build;
        None
    }

    /// What probing `build` found.
    fn set_sse(&self, build: &str, works: bool) {
        let _ = (build, works);
    }
}

/// Keeps nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoBook;

impl LoadBook for NoBook {}

fn index(stage: LoadStage) -> usize {
    LoadStage::ALL.iter().position(|s| *s == stage).unwrap_or(0)
}

/// The stage a marker begins; `None` for Ready.
fn stage_of(mark: LoadMark) -> Option<LoadStage> {
    Some(match mark {
        LoadMark::Read => LoadStage::Read,
        LoadMark::Weights => LoadStage::Weights,
        LoadMark::Setup => LoadStage::Setup,
        LoadMark::Warm => LoadStage::Warm,
        LoadMark::Ready => return None,
    })
}

/// One load as it goes: its stages, as the markers arrive, against the last record.
/// Times are milliseconds since the process started.
#[derive(Clone, Debug)]
pub struct LoadClock {
    last: Option<LoadTimes>,
    stage: LoadStage,
    starts: [Option<u64>; 5],
    ready_at: Option<u64>,
    /// The weights' own fraction, from `/models/sse`.
    weights: Option<f32>,
    /// When the last event went out, and what it said.
    sent: Option<(u64, ServerEvent)>,
}

impl LoadClock {
    pub fn new(last: Option<LoadTimes>) -> Self {
        Self {
            last: last.filter(|t| t.total_ms > 0),
            stage: LoadStage::Start,
            starts: [Some(0), None, None, None, None],
            ready_at: None,
            weights: None,
            sent: None,
        }
    }

    /// The stage the load is in.
    pub fn stage(&self) -> LoadStage {
        self.stage
    }

    /// Whether a record of an earlier load is known.
    pub fn recorded(&self) -> bool {
        self.last.is_some()
    }

    /// A marker arrived at `at`. Stages only move forward; a marker of a stage already
    /// passed changes nothing.
    pub fn mark(&mut self, mark: LoadMark, at: u64) {
        let Some(stage) = stage_of(mark) else {
            self.ready_at.get_or_insert(at);
            return;
        };
        let i = index(stage);
        if i <= index(self.stage) {
            return;
        }
        self.starts[i] = Some(at);
        self.stage = stage;
    }

    /// `listening on`: a load's end only once the weights started (a newer server listens
    /// before it loads).
    pub fn listening(&mut self, at: u64) {
        if index(self.stage) >= index(LoadStage::Weights) {
            self.mark(LoadMark::Ready, at);
        }
    }

    /// The weights' own fraction, 0 to 1 (`/models/sse`); read during Weights only.
    pub fn weights_fraction(&mut self, value: f32) {
        if self.stage == LoadStage::Weights && value.is_finite() {
            self.weights = Some(value.clamp(0.0, 1.0));
        }
    }

    /// The share done and the time left at `at`, against the record; both `None` without
    /// one.
    pub fn progress(&self, at: u64) -> (Option<f32>, Option<u64>) {
        let Some(last) = self.last else {
            return (None, None);
        };
        let total = last.total_ms.max(1) as f64;
        let i = index(self.stage);
        let begin: u64 = last.stages_ms[..i].iter().sum();
        let end: u64 = begin + last.stages_ms[i];
        let (lo, hi) = (begin as f64 / total, (end as f64 / total).min(1.0));
        let mut p = at as f64 / total;
        if self.stage == LoadStage::Weights
            && let Some(v) = self.weights
        {
            p = (begin as f64 + f64::from(v) * last.stages_ms[i] as f64) / total;
        }
        let p = p.clamp(lo, hi.max(lo)).min(f64::from(BEFORE_READY)) as f32;
        let left = last.total_ms.saturating_sub(at);
        (Some(p), (left > 0).then_some(left))
    }

    /// The event to send at `at`, if one is due: the first at once, then at most one each
    /// [`EVERY_MS`], and only when it says something new.
    pub fn tick(&mut self, at: u64) -> Option<ServerEvent> {
        let (progress, eta_ms) = self.progress(at);
        let ev = ServerEvent::Stage {
            stage: self.stage,
            progress,
            eta_ms,
        };
        match &self.sent {
            Some((when, _)) if at < when + EVERY_MS => return None,
            Some((_, last)) if *last == ev => return None,
            _ => {}
        }
        self.sent = Some((at, ev.clone()));
        Some(ev)
    }

    /// The load ended (the server answers) at `at`: its times, to record. The end is the
    /// Ready marker when one came first.
    pub fn finish(&self, at: u64) -> LoadTimes {
        let end = self.ready_at.map_or(at, |r| r.min(at));
        let mut stages_ms = [0u64; 5];
        for (i, start) in self.starts.iter().enumerate() {
            let Some(start) = *start else { continue };
            let next = self.starts[i + 1..]
                .iter()
                .flatten()
                .copied()
                .next()
                .unwrap_or(end);
            stages_ms[i] = next.saturating_sub(start);
        }
        LoadTimes {
            total_ms: end,
            stages_ms,
        }
    }
}

/// The weights' fraction in one `/models/sse` event's data (the JSON after `data:`):
/// `{"event": "status_change" | "model_status", "data": {"status": "loading", "progress":
/// {"value": 0.5}}}`. The SSE `event:` line may name the event instead of the envelope.
pub fn sse_fraction(event: Option<&str>, data: &str) -> Option<f32> {
    let v: serde_json::Value = serde_json::from_str(data).ok()?;
    let name = v
        .get("event")
        .and_then(|e| e.as_str())
        .or(event)
        .unwrap_or("");
    if !matches!(name, "status_change" | "model_status") {
        return None;
    }
    let d = v.get("data").unwrap_or(&v);
    if let Some(status) = d.get("status").and_then(|s| s.as_str())
        && status != "loading"
    {
        return None;
    }
    d.pointer("/progress/value")
        .and_then(|x| x.as_f64())
        .map(|x| x as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R2's file A: meta at 0.17 s, tensors at 0.23 s, offloaded at 5.27 s, warm-up at
    /// 12.9 s, loaded at 13.65 s.
    fn file_a(clock: &mut LoadClock) {
        clock.mark(LoadMark::Read, 174);
        clock.mark(LoadMark::Weights, 230);
        clock.mark(LoadMark::Setup, 5_272);
        clock.mark(LoadMark::Warm, 12_908);
        clock.mark(LoadMark::Ready, 13_648);
    }

    #[test]
    fn a_load_is_timed_by_its_markers() {
        let mut c = LoadClock::new(None);
        file_a(&mut c);
        let t = c.finish(13_700);
        assert_eq!(t.total_ms, 13_648, "the Ready marker ends it");
        assert_eq!(t.stages_ms, [174, 56, 5_042, 7_636, 740]);
        assert_eq!(t.stages_ms.iter().sum::<u64>(), t.total_ms);
    }

    #[test]
    fn a_missing_marker_gives_its_time_to_the_stage_before() {
        let mut c = LoadClock::new(None);
        c.mark(LoadMark::Read, 100);
        c.mark(LoadMark::Weights, 200);
        c.mark(LoadMark::Warm, 3_000);
        let t = c.finish(4_000);
        assert_eq!(t.stages_ms, [100, 100, 2_800, 0, 1_000]);
        // Markers out of order move nothing back.
        let mut c = LoadClock::new(None);
        c.mark(LoadMark::Setup, 100);
        c.mark(LoadMark::Read, 200);
        assert_eq!(c.stage(), LoadStage::Setup);
    }

    #[test]
    fn without_a_record_there_is_no_share_or_time_left() {
        let mut c = LoadClock::new(None);
        c.mark(LoadMark::Weights, 300);
        c.weights_fraction(0.5);
        assert_eq!(c.progress(2_000), (None, None));
        let ev = c.tick(2_000).unwrap();
        assert_eq!(
            ev,
            ServerEvent::Stage {
                stage: LoadStage::Weights,
                progress: None,
                eta_ms: None
            }
        );
    }

    fn recorded() -> LoadTimes {
        let mut c = LoadClock::new(None);
        file_a(&mut c);
        c.finish(13_648)
    }

    #[test]
    fn a_second_load_reports_a_share_and_a_time_left() {
        let mut c = LoadClock::new(Some(recorded()));
        c.mark(LoadMark::Read, 170);
        c.mark(LoadMark::Weights, 228);
        let (p, eta) = c.progress(2_000);
        assert!((p.unwrap() - 2_000.0 / 13_648.0).abs() < 1e-3, "{p:?}");
        assert_eq!(eta, Some(13_648 - 2_000));
    }

    #[test]
    fn the_share_waits_at_the_stage_end_for_its_marker_and_below_0_9() {
        let last = recorded();
        let mut c = LoadClock::new(Some(last));
        c.mark(LoadMark::Weights, 230);
        // The weights take longer this time: the share stops at their recorded end.
        let weights_end = (174 + 56 + 5_042) as f32 / 13_648.0;
        let (p, _) = c.progress(9_000);
        assert!((p.unwrap() - weights_end).abs() < 1e-4, "{p:?}");
        // The marker comes early: the share jumps to the stage's start at least.
        c.mark(LoadMark::Setup, 9_500);
        c.mark(LoadMark::Warm, 9_600);
        let warm_start = (13_648 - 740) as f32 / 13_648.0;
        let (p, _) = c.progress(9_700);
        assert!(p.unwrap() >= BEFORE_READY.min(warm_start) - 1e-4, "{p:?}");
        // Never past 0.9 before Ready, and no time left once past the record.
        let (p, eta) = c.progress(20_000);
        assert_eq!(p, Some(BEFORE_READY));
        assert_eq!(eta, None);
    }

    #[test]
    fn the_weights_fraction_places_the_bar_inside_the_weights() {
        let mut c = LoadClock::new(Some(recorded()));
        c.weights_fraction(0.9);
        assert_eq!(
            c.progress(100).0,
            Some(100.0 / 13_648.0),
            "read during Weights only"
        );
        c.mark(LoadMark::Weights, 230);
        c.weights_fraction(0.5);
        let want = (230.0 + 0.5 * 5_042.0) / 13_648.0;
        assert!((c.progress(400).0.unwrap() - want).abs() < 1e-4);
    }

    #[test]
    fn events_go_out_at_most_twice_a_second() {
        let mut c = LoadClock::new(Some(recorded()));
        assert!(c.tick(0).is_some(), "the first at once");
        assert!(c.tick(250).is_none());
        c.mark(LoadMark::Read, 300);
        assert!(c.tick(300).is_none(), "a new stage waits its turn");
        let ev = c.tick(500).unwrap();
        assert!(matches!(
            ev,
            ServerEvent::Stage {
                stage: LoadStage::Read,
                ..
            }
        ));
        // Without a record nothing changes between ticks: nothing is sent again.
        let mut c = LoadClock::new(None);
        assert!(c.tick(0).is_some());
        assert!(c.tick(600).is_none());
        c.mark(LoadMark::Read, 700);
        assert!(c.tick(1_200).is_some());
    }

    #[test]
    fn listening_ends_a_load_only_after_the_weights_started() {
        let mut c = LoadClock::new(None);
        c.listening(50);
        c.mark(LoadMark::Read, 100);
        c.mark(LoadMark::Weights, 200);
        assert_eq!(c.finish(1_000).total_ms, 1_000);
        c.listening(800);
        assert_eq!(c.finish(1_000).total_ms, 800);
    }

    #[test]
    fn sse_events_of_both_names_give_the_fraction() {
        let master = r#"{"model":"m","event":"status_change","data":{"status":"loading","progress":{"stages":["text_model"],"current":"text_model","value":0.25}}}"#;
        assert_eq!(sse_fraction(None, master), Some(0.25));
        let readme =
            r#"{"event":"model_status","data":{"status":"loading","progress":{"value":0.5}}}"#;
        assert_eq!(sse_fraction(None, readme), Some(0.5));
        let bare = r#"{"status":"loading","progress":{"value":0.75}}"#;
        assert_eq!(sse_fraction(Some("model_status"), bare), Some(0.75));
        assert_eq!(sse_fraction(None, bare), None, "no event name");
        let loaded = r#"{"event":"status_change","data":{"status":"loaded"}}"#;
        assert_eq!(sse_fraction(None, loaded), None);
        assert_eq!(sse_fraction(None, "not json"), None);
    }
}
