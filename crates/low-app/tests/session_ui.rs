//! The session view, driven headlessly through its accessibility tree (no window, no GPU).
//! Run with `cargo test -p low-app --no-default-features`.

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::{GuiOptions, OpSink, SessionUi};
use low_types::{
    ApprovalRequest, ContextMeter, Event, ModelRef, Op, PermissionMode, PreviewKind, RequestId,
    SessionId, SessionInfo, SessionStats, Snapshot, ToolCall, ToolKind,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<Op>>>);

impl OpSink for Recorder {
    fn send(&self, op: Op) {
        self.0.lock().unwrap().push(op);
    }
}

fn snapshot(busy: bool) -> Snapshot {
    Snapshot {
        session: SessionInfo {
            id: SessionId("test-session".into()),
            cwd: "/projects/demo".into(),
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
        busy,
    }
}

fn options() -> GuiOptions {
    let dir = std::env::temp_dir().join(format!("low-app-ui-test-{}", std::process::id()));
    GuiOptions {
        theme: low_view::theme::low_dark(),
        themes_dir: dir.join("themes"),
        prefs: Default::default(),
        prefs_file: dir.join("ui.toml"),
        auto_allowed: false,
        can_switch_to_tui: false,
    }
}

fn harness(busy: bool, rec: &Recorder) -> Harness<'static, SessionUi> {
    let ui = SessionUi::new(&snapshot(busy), Box::new(rec.clone()), options());
    Harness::builder()
        .with_size(egui::vec2(1100.0, 720.0))
        .build_ui_state(|ui, s: &mut SessionUi| s.show(ui), ui)
}

fn root_repaint_delay(h: &Harness<'_, SessionUi>) -> Duration {
    h.output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.repaint_delay)
        .unwrap_or(Duration::MAX)
}

#[test]
fn send_is_enabled_only_with_text_and_sends_the_message() {
    let rec = Recorder::default();
    let mut h = harness(false, &rec);
    h.run();
    assert!(h.get_by_label("Send").accesskit_node().is_disabled());

    h.get_by_role(Role::MultilineTextInput).focus();
    h.run();
    h.get_by_role(Role::MultilineTextInput)
        .type_text("fix the failing test");
    h.run();
    assert!(!h.get_by_label("Send").accesskit_node().is_disabled());

    h.get_by_label("Send").click();
    h.run();
    let ops = rec.0.lock().unwrap();
    assert!(
        matches!(&ops[..], [Op::UserMessage { text }] if text == "fix the failing test"),
        "{ops:?}"
    );
    drop(ops);
    // The composer is empty again.
    assert!(h.get_by_label("Send").accesskit_node().is_disabled());
}

#[test]
fn an_idle_session_stops_drawing() {
    let rec = Recorder::default();
    let mut h = harness(false, &rec);
    // `run` panics if the UI keeps asking for frames.
    let frames = h.run();
    assert!(frames <= 4, "settled after {frames} frames");
    assert_eq!(
        root_repaint_delay(&h),
        Duration::MAX,
        "no repaint scheduled"
    );
}

#[test]
fn a_busy_session_redraws_at_a_few_frames_a_second() {
    let rec = Recorder::default();
    let mut h = harness(true, &rec);
    h.run_steps(3);
    assert!(h.query_by_label("Working").is_some(), "spinner shown");
    let delay = root_repaint_delay(&h);
    assert!(
        delay >= Duration::from_millis(100) && delay < Duration::from_secs(1),
        "next frame in {delay:?}"
    );
    h.get_by_label("Stop").click();
    h.run_steps(2);
    assert!(
        rec.0
            .lock()
            .unwrap()
            .iter()
            .any(|op| matches!(op, Op::Interrupt))
    );
}

#[test]
fn a_session_waiting_for_approval_does_not_redraw() {
    let rec = Recorder::default();
    let mut h = harness(true, &rec);
    let request = ApprovalRequest {
        id: RequestId(1),
        call: ToolCall {
            id: "call-1".into(),
            name: "write".into(),
            input: serde_json::json!({"path": "notes.txt", "content": "hi"}),
        },
        kind: ToolKind::Edit,
        title: "write notes.txt".into(),
        preview: Some("+hi".into()),
        preview_kind: PreviewKind::Diff,
        risk: Vec::new(),
        suggested_rule: None,
    };
    h.state_mut().apply(&Event::ApprovalRequested(request));
    h.run();
    assert!(h.query_by_label("Allow once").is_some(), "approval shown");
    assert!(h.query_by_label("Working").is_none(), "no spinner");
    assert_eq!(root_repaint_delay(&h), Duration::MAX, "no timer");
}
