//! Frame budgets of ui-spec.md 10.2, measured headless in optimised code. These are
//! ignored by default: they mean something only in the `perf` profile, on a quiet machine.
//!
//! ```text
//! cargo test -p low-app --no-default-features --profile perf --test perf -- --ignored perf
//! ```
//!
//! - Paging a transcript of 10,000 cells, every page loaded: a frame that lays out the
//!   rows a Page Down or Page Up brings into view takes at most 4 ms at the 95th
//!   percentile.

use egui::accesskit::Role;
use egui::{Key, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use low_app::{GuiOptions, OpSink, SessionUi};
use low_types::{
    ContentBlock, ContextMeter, Event, ItemId, Message, ModelRef, Op, Origin, PermissionMode,
    Role as MsgRole, SessionId, SessionInfo, SessionStats, Snapshot, TokenCount, TranscriptItem,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// ui-spec.md 10.2: a frame that lays out new rows.
const PAGE_BUDGET: Duration = Duration::from_millis(4);

struct Discard;

impl OpSink for Discard {
    fn send(&self, _op: Op) {}
}

fn snapshot() -> Snapshot {
    Snapshot {
        agents_off: None,
        agents: Vec::new(),
        inputs: None,
        profile: None,
        vision: None,
        session: SessionInfo {
            id: SessionId("perf".into()),
            cwd: "/projects/parsekit".into(),
            title: None,
            created: "2026-11-27T10:00:00Z".into(),
        },
        items: Vec::new(),
        live: None,
        pending: Vec::new(),
        meter: ContextMeter::default(),
        todos: Vec::new(),
        changes: Vec::new(),
        pins: Vec::new(),
        queued: Vec::new(),
        mode: PermissionMode::Ask,
        model: ModelRef::new("mock", "demo"),
        reasoning: None,
        reasoning_control: None,
        stats: SessionStats::default(),
        server: None,
        busy: false,
        problem: None,
        place: None,
        auto_allowed: None,
        modes: Vec::new(),
        billing: None,
        price: None,
    }
}

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir()
        .join(format!("low-app-perf-{}", std::process::id()))
        .join(tag);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn item(id: u64, origin: Origin, message: Message) -> Event {
    Event::ItemCommitted(TranscriptItem {
        id: ItemId(id),
        epoch: 0,
        turn: 1,
        origin,
        message,
        tokens: TokenCount::default(),
        shown: Default::default(),
    })
}

/// A reply of the kind a session has: prose, a list, and every few a code block.
fn reply(i: u64) -> String {
    let mut s = format!(
        "Answer **{i}**, with `code` and a sentence that wraps once the column is narrow \
         enough to need it.\n\n- the first point, with *emphasis*\n- the second point, \
         which runs a little longer than the first\n"
    );
    if i.is_multiple_of(3) {
        s += "\n```rust\nfn parse(input: &str) -> Result<Ast, Error> {\n    let mut p = \
              Parser::new(input);\n    p.expr(0)\n}\n```\n";
    }
    if i.is_multiple_of(5) {
        s += "\n## A heading\n\nA second paragraph, to end on.";
    }
    s
}

/// A session view with `cells` cells, every page of them loaded.
fn big(cells: usize) -> Harness<'static, SessionUi> {
    let dir = tmp(&format!("big-{cells}"));
    let ui = SessionUi::new(
        &snapshot(),
        Box::new(Discard),
        GuiOptions {
            theme: low_view::theme::low_dark(),
            themes_dir: dir.join("themes"),
            prefs: Default::default(),
            prefs_file: dir.join("ui.toml"),
            auto_allowed: false,
        },
    );
    let mut h = Harness::builder()
        .with_size(vec2(1000.0, 760.0))
        .with_max_steps(40)
        .build_ui_state(|ui, s: &mut SessionUi| s.show(ui), ui);
    for i in 0..cells as u64 / 2 {
        h.state_mut().apply(&item(
            2 * i,
            Origin::User,
            Message::user_text(format!("Question number {i}: why does the parser fail?")),
        ));
        h.state_mut().apply(&item(
            2 * i + 1,
            Origin::Assistant,
            Message::new(
                MsgRole::Assistant,
                vec![ContentBlock::Text { text: reply(i) }],
            ),
        ));
    }
    h.run_ok();
    h.state_mut().show_earlier(cells);
    h.run_ok();
    assert_eq!(h.state().transcript().stats().rows, cells);
    h
}

fn percentile(v: &mut [Duration], p: f64) -> Duration {
    v.sort();
    v[((v.len() as f64 * p) as usize).min(v.len() - 1)]
}

/// The frames that follow `key`, `times` times, each from a settled view: the first frame
/// after the key lays out the rows it brings into view.
fn page(h: &mut Harness<'static, SessionUi>, key: Key, times: usize) -> Vec<Duration> {
    let mut took = Vec::new();
    for _ in 0..times {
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
    let mut h = big(10_000);
    h.get_by_role_and_label(Role::List, "Conversation").focus();
    h.run_ok();
    h.key_press(Key::Home);
    h.run_ok();
    let start = h.state().transcript().stats().offset;
    // Down through rows never laid out, then back up through rows whose layouts went.
    let mut took = page(&mut h, Key::PageDown, 40);
    assert!(h.state().transcript().stats().offset > start + 10_000.0);
    took.extend(page(&mut h, Key::PageUp, 20));
    // And from the end, where the window opened.
    h.key_press(Key::End);
    h.run_ok();
    took.extend(page(&mut h, Key::PageUp, 20));
    let worst = *took.iter().max().unwrap();
    let median = percentile(&mut took, 0.5);
    let p95 = percentile(&mut took, 0.95);
    eprintln!(
        "10,000 cells, {} pages: {median:?} median, {p95:?} p95, {worst:?} worst",
        took.len()
    );
    assert!(
        p95 <= PAGE_BUDGET,
        "a page took {p95:?} at the 95th percentile (budget {PAGE_BUDGET:?})"
    );
}
