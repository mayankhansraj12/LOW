//! Frame budgets of ui-spec.md 10.2, measured headless in optimised code on the long
//! session every interface measures with (`low_view::fixtures::long_session(1430)`, R10K:
//! 10,010 cells, every one in the scroll range). These are ignored by default: they mean
//! something only in the `perf` profile, on a quiet machine.
//!
//! ```text
//! cargo test -p low-app --no-default-features --profile perf --test perf -- --ignored perf --nocapture
//! ```
//!
//! - Paging: a frame that lays out the rows a Page Down or Page Up brings into view takes
//!   at most 4 ms at the 95th percentile (the plan for seamless history, G4).
//! - Streaming: a frame that takes a streamed piece of the reply at the end of R10K takes
//!   at most 2 ms at the 95th percentile.
//! - The first frame, which estimates every row's height from its text, is reported
//!   (the plan for seamless history, 3.4: estimated in part only if it is over 16 ms).

use egui::accesskit::Role;
use egui::{Key, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use low_app::{GuiOptions, OpSink, SessionUi};
use low_types::{BlockKind, Event, ItemId, Message, Op, Origin, TokenCount, TranscriptItem};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// ui-spec.md 10.2: a frame that lays out new rows.
const PAGE_BUDGET: Duration = Duration::from_millis(4);
/// A frame that only takes a streamed piece (the plan for seamless history, G4).
const STREAM_BUDGET: Duration = Duration::from_millis(2);
/// The first frame of R10K above which only the rows near the view are estimated (3.4).
const FIRST_FRAME_BUDGET: Duration = Duration::from_millis(16);
/// R10K's turns: seven cells each.
const R10K: usize = 1430;

struct Discard;

impl OpSink for Discard {
    fn send(&self, _op: Op) {}
}

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("low-app-perf-{}", std::process::id()))
        .join(tag);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A session view of R10K, its first frame drawn; and how long that frame took.
fn long(tag: &str) -> (Harness<'static, SessionUi>, Duration) {
    let dir = tmp(tag);
    let view = |snapshot: &low_types::Snapshot| {
        SessionUi::new(
            snapshot,
            Box::new(Discard),
            GuiOptions {
                theme: low_view::theme::low_dark(),
                themes_dir: dir.join("themes"),
                prefs: Default::default(),
                prefs_file: dir.join("ui.toml"),
                auto_allowed: false,
            },
        )
    };
    // The harness draws its first frames as it is built: on an empty session, so the
    // long one's first frame is the one timed.
    let mut empty = low_view::fixtures::long_session(0);
    empty.items.clear();
    let mut h = Harness::builder()
        .with_size(vec2(1000.0, 760.0))
        .with_max_steps(40)
        .build_ui_state(|ui, s: &mut SessionUi| s.show(ui), view(&empty));
    let ui = view(&low_view::fixtures::long_session(R10K));
    assert_eq!(ui.state.cells.len(), R10K * 7);
    *h.state_mut() = ui;
    let t = Instant::now();
    h.step();
    let first = t.elapsed();
    h.run_ok();
    (h, first)
}

fn percentile(v: &mut [Duration], p: f64) -> Duration {
    v.sort();
    v[((v.len() as f64 * p) as usize).min(v.len() - 1)]
}

/// The frames that follow `key`, `times` times, each from a settled view: they lay out
/// the rows the key brings into view and near it.
fn page(h: &mut Harness<'static, SessionUi>, key: Key, times: usize) -> Vec<Duration> {
    let mut took = Vec::new();
    for _ in 0..times {
        // Its press and release: two frames, the second laying out the rows below.
        h.key_press(key);
        let t = Instant::now();
        h.step();
        took.push(t.elapsed());
        h.run_ok();
    }
    took
}

#[test]
#[ignore = "a measurement: run in the perf profile with --ignored"]
fn perf_paging_10000_cells_lays_out_a_page_within_4_ms() {
    if cfg!(debug_assertions) {
        eprintln!("skipped: measure in the perf profile (--profile perf)");
        return;
    }
    let (mut h, first) = long("paging");
    eprintln!("R10K: the first frame {first:?}");
    h.get_by_role_and_label(Role::List, "Conversation").focus();
    h.run_ok();
    h.key_press(Key::Home);
    h.run_ok();
    let start = h.state().transcript().stats().offset;
    // Down through rows never laid out, then back up through rows whose layouts are kept.
    let mut took = page(&mut h, Key::PageDown, 40);
    assert!(h.state().transcript().stats().offset > start + 10_000.0);
    took.extend(page(&mut h, Key::PageUp, 20));
    // And from the end, where the session opened.
    h.key_press(Key::End);
    h.run_ok();
    took.extend(page(&mut h, Key::PageUp, 20));
    let worst = *took.iter().max().unwrap();
    let median = percentile(&mut took, 0.5);
    let p95 = percentile(&mut took, 0.95);
    eprintln!(
        "R10K, {} pages: {median:?} median, {p95:?} p95, {worst:?} worst",
        took.len()
    );
    assert!(
        p95 <= PAGE_BUDGET,
        "a page took {p95:?} at the 95th percentile (budget {PAGE_BUDGET:?})"
    );
}

#[test]
#[ignore = "a measurement: run in the perf profile with --ignored"]
fn perf_streaming_at_the_end_of_10000_cells_within_2_ms() {
    if cfg!(debug_assertions) {
        eprintln!("skipped: measure in the perf profile (--profile perf)");
        return;
    }
    let (mut h, _) = long("streaming");
    let turn = (R10K + 1) as u32;
    h.state_mut().apply(&Event::ItemCommitted(TranscriptItem {
        id: ItemId(1_000_000),
        epoch: 0,
        turn,
        origin: Origin::User,
        message: Message::user_text("And the lexer, once more?"),
        tokens: TokenCount::default(),
        shown: Default::default(),
    }));
    h.state_mut().apply(&Event::TurnStarted { turn });
    h.state_mut().apply(&Event::BlockStart {
        index: 0,
        kind: BlockKind::Text,
        note: false,
    });
    h.run_ok();
    let kept = h.state().transcript().prefix_builds();
    let mut took = Vec::new();
    for i in 0..300 {
        let text = if i % 40 == 39 {
            "\n\n```rust\nlet depth = open + 1;\n```\n\n".to_string()
        } else {
            format!("word{i} ")
        };
        h.state_mut().apply(&Event::TextDelta { index: 0, text });
        let t = Instant::now();
        h.step();
        took.push(t.elapsed());
    }
    assert_eq!(h.state().transcript().prefix_builds(), kept);
    let worst = *took.iter().max().unwrap();
    let median = percentile(&mut took, 0.5);
    let p95 = percentile(&mut took, 0.95);
    eprintln!(
        "R10K, {} streamed frames: {median:?} median, {p95:?} p95, {worst:?} worst",
        took.len()
    );
    assert!(
        p95 <= STREAM_BUDGET,
        "a streamed frame took {p95:?} at the 95th percentile (budget {STREAM_BUDGET:?})"
    );
}

#[test]
#[ignore = "a measurement: run in the perf profile with --ignored"]
fn perf_the_first_frame_of_10000_cells() {
    if cfg!(debug_assertions) {
        eprintln!("skipped: measure in the perf profile (--profile perf)");
        return;
    }
    let mut firsts: Vec<Duration> = (0..5).map(|n| long(&format!("first-{n}")).1).collect();
    let median = percentile(&mut firsts, 0.5);
    eprintln!("R10K: the first frame {median:?} median of 5 ({firsts:?})");
    assert!(
        median <= FIRST_FRAME_BUDGET,
        "the first frame took {median:?} (estimate only the rows near the view above {FIRST_FRAME_BUDGET:?})"
    );
}
