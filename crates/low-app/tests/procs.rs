//! Background commands in the egui app (plan-windows-shell 2.3), driven headless through the
//! accessibility tree: the Agents tab's "Background commands" section and its actions, the
//! output read from a command's log, the clock that moves only while one runs and the tab
//! shows it, the `bash` row's tag and its start card, "Keep running in the background", and
//! the status line's count. Run with `cargo test -p low-app --no-default-features`.

use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::ui::inspector::{
    InspectorAction, InspectorInput, InspectorTab, InspectorUi, inspector,
};
use low_app::ui::theme::{self, Look};
use low_app::{GuiOptions, OpSink, SessionUi};
use low_types::{
    ContextMeter, Event, ModelRef, Op, PermissionMode, ProcessNode, ProcessState, SessionId,
    SessionInfo, SessionStats, Snapshot, ToolSummary,
};
use low_view::AppState;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The clock the tests read the times at.
const NOW: u64 = 1_796_217_165_000;

fn snapshot(processes: Vec<ProcessNode>, busy: bool) -> Snapshot {
    Snapshot {
        processes,
        agents_off: None,
        agents: Vec::new(),
        inputs: None,
        profile: None,
        vision: None,
        session: SessionInfo {
            id: SessionId("procs-test".into()),
            cwd: "/projects/web".into(),
            title: Some("Run the site".into()),
            created: "2026-12-14T10:00:00Z".into(),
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
        problem: None,
        place: None,
        auto_allowed: None,
        modes: Vec::new(),
        billing: None,
        price: None,
    }
}

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("low-app-procs-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// `npm run dev` labelled "Start the dev server", running 3:12 with 42 lines.
fn server(log: Option<String>) -> ProcessNode {
    ProcessNode {
        id: "b1".into(),
        call: "toolu_07".into(),
        command: "npm run dev".into(),
        label: Some("Start the dev server".into()),
        state: ProcessState::Running,
        started_ms: NOW - 192_000,
        lines: 42,
        bytes: 3120,
        log,
        ..Default::default()
    }
}

fn tests_run() -> ProcessNode {
    ProcessNode {
        id: "b2".into(),
        call: "toolu_08".into(),
        command: "npm test".into(),
        state: ProcessState::Exited,
        exit: Some(0),
        started_ms: NOW - 90_000,
        ended_ms: Some(NOW - 18_000),
        lines: 310,
        ..Default::default()
    }
}

fn watcher() -> ProcessNode {
    ProcessNode {
        id: "b3".into(),
        call: "toolu_09".into(),
        command: "cargo watch -x check".into(),
        state: ProcessState::Running,
        started_ms: NOW - 7_000,
        lines: 1,
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------------------
// The Agents tab

struct Fx {
    state: AppState,
    tab: InspectorTab,
    ui: InspectorUi,
    out: Vec<InspectorAction>,
}

fn tab(processes: Vec<ProcessNode>, tab: InspectorTab) -> Harness<'static, Fx> {
    let fx = Fx {
        state: AppState::new(&snapshot(processes, false), false),
        tab,
        ui: InspectorUi::default(),
        out: Vec::new(),
    };
    let mut h = Harness::builder()
        .with_size(vec2(420.0, 760.0))
        .with_max_steps(24)
        .with_step_dt(1.0 / 4.0)
        .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(
            |ui, f: &mut Fx| {
                let mut input = InspectorInput::new(&f.state, f.tab);
                input.now_ms = NOW;
                let mut out = Vec::new();
                inspector(ui, &input, &mut f.ui, &mut out);
                for a in &out {
                    if let InspectorAction::Tab(t) = a {
                        f.tab = *t;
                    }
                }
                f.out.extend(out);
            },
            fx,
        );
    h.run();
    h
}

fn ops(h: &Harness<'_, Fx>) -> Vec<Op> {
    h.state()
        .out
        .iter()
        .filter_map(|a| match a {
            InspectorAction::Op(op) => Some(op.clone()),
            _ => None,
        })
        .collect()
}

/// The tree's items: `name = value`.
fn items(h: &Harness<'_, Fx>) -> Vec<String> {
    h.query_all_by_role(Role::TreeItem)
        .map(|n| {
            let a = n.accesskit_node();
            format!(
                "{} = {}",
                a.label().unwrap_or_default(),
                a.value().unwrap_or_default()
            )
        })
        .collect()
}

fn select(h: &mut Harness<'_, Fx>, key: &str) {
    let f = h.state_mut();
    f.ui.agents.select(&f.state.agents, key);
    h.run();
}

fn click(h: &mut Harness<'_, Fx>, label: &str) {
    h.query_all_by_role_and_label(Role::Button, label)
        .next()
        .unwrap_or_else(|| panic!("no button {label:?}"))
        .click();
    h.run();
}

fn repaint_delay<S>(h: &Harness<'_, S>) -> Duration {
    h.output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.repaint_delay)
        .unwrap_or(Duration::MAX)
}

/// A session with background commands and no sub-agent has the Agents tab, with the
/// section first: its name and how many run, then each command, its label or command,
/// what it is doing and for how long.
#[test]
fn the_agents_tab_lists_the_background_commands() {
    let h = tab(vec![server(None), tests_run()], InspectorTab::Agents);
    assert!(h.state().ui.agents.has_tab(&h.state().state));
    assert!(
        h.query_by_role_and_label(Role::Tab, "Agents").is_some(),
        "the tab is there"
    );
    assert_eq!(
        items(&h),
        vec![
            "Background commands = 1 running",
            "Start the dev server = running, 3:12, 42 lines",
            "npm test = exited 0, 1:12",
        ]
    );
    assert!(
        h.query_all_by_role(Role::Heading).any(|n| n
            .value()
            .is_some_and(|v| v == "1 background command running")),
        "the head says how many run"
    );
}

/// Stop, without asking; Copy command; Show in chat is not offered when the call is not in
/// the transcript; Stop all on the section once two run.
#[test]
fn stop_copy_and_stop_all() {
    let mut h = tab(vec![server(None), watcher()], InspectorTab::Agents);
    select(&mut h, "proc/b1");
    assert!(
        h.query_by_role_and_label(Role::Button, "Show in chat")
            .is_none()
    );
    click(&mut h, "Stop");
    assert_eq!(ops(&h), vec![Op::StopProcess { id: "b1".into() }]);
    click(&mut h, "Copy command");
    assert!(
        h.state()
            .out
            .iter()
            .any(|a| *a == InspectorAction::Copy("npm run dev".into()))
    );
    h.state_mut().out.clear();
    select(&mut h, "procs");
    click(&mut h, "Stop all");
    assert_eq!(
        ops(&h),
        vec![
            Op::StopProcess { id: "b1".into() },
            Op::StopProcess { id: "b3".into() },
        ]
    );
}

/// Show output reads the log's last lines, and reads it again only when an update changed
/// the command's counters.
#[test]
fn show_output_reads_the_log_again_only_when_it_grew() {
    let dir = tmp("output");
    let log = dir.join("b1.txt");
    std::fs::write(&log, "> web@1.0.0 dev\nready on http://localhost:5173\n").unwrap();
    let node = server(Some(log.to_string_lossy().into_owned()));
    let mut h = tab(vec![node.clone()], InspectorTab::Agents);
    select(&mut h, "proc/b1");
    click(&mut h, "Show output");
    let says = |h: &Harness<'_, Fx>, text: &str| {
        h.query_all(egui_kittest::kittest::by().label_contains(text))
            .next()
            .is_some()
    };
    assert!(says(&h, "ready on http://localhost:5173"));
    assert!(
        h.query_by_role_and_label(Role::Button, "Hide output")
            .is_some()
    );
    // The log grows, but no update said so: nothing is read.
    std::fs::write(
        &log,
        "> web@1.0.0 dev\nready on http://localhost:5173\nGET /\n",
    )
    .unwrap();
    h.run();
    assert!(!says(&h, "GET /"));
    // An update with new counters: read again.
    let mut grown = node;
    grown.lines = 43;
    grown.bytes = 3126;
    h.state_mut().state.apply(&Event::Process(grown));
    h.run();
    assert!(says(&h, "GET /"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// While a command runs and the Agents tab shows it, its time moves once a second; ended
/// commands, or another tab, schedule nothing.
#[test]
fn the_clock_moves_only_while_one_runs_and_the_tab_shows() {
    let h = tab(vec![server(None)], InspectorTab::Agents);
    let d = repaint_delay(&h);
    assert!(d <= Duration::from_secs(1), "ticks: {d:?}");
    let h = tab(vec![tests_run()], InspectorTab::Agents);
    assert_eq!(
        repaint_delay(&h),
        Duration::MAX,
        "an ended command is still"
    );
    let h = tab(vec![server(None)], InspectorTab::Plan);
    assert_eq!(repaint_delay(&h), Duration::MAX, "another tab is still");
}

// ---------------------------------------------------------------------------------------
// The chat

#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<Op>>>);

impl OpSink for Recorder {
    fn send(&self, op: Op) {
        self.0.lock().unwrap().push(op);
    }
}

fn session(tag: &str, rec: Recorder, snap: Snapshot) -> Harness<'static, SessionUi> {
    let dir = tmp(tag);
    let options = GuiOptions {
        theme: low_view::theme::low_dark(),
        themes_dir: dir.join("themes"),
        prefs: Default::default(),
        prefs_file: dir.join("ui.toml"),
        auto_allowed: false,
    };
    let ui = SessionUi::new(&snap, Box::new(rec), options);
    Harness::builder()
        .with_size(vec2(1000.0, 760.0))
        .with_max_steps(40)
        .build_ui_state(|ui, s: &mut SessionUi| s.show(ui), ui)
}

fn started(s: &mut SessionUi, call: &str, title: &str) {
    s.apply(&Event::ToolStarted {
        call: call.into(),
        name: "bash".into(),
        title: title.into(),
        label: None,
    });
}

fn has_button(h: &Harness<'_, SessionUi>, label: &str) -> bool {
    h.query_all_by_role_and_label(Role::Button, label)
        .next()
        .is_some()
}

/// The `bash` call that started a command says "started · b1" in its row, and its card
/// "Started in the background · b1" with Show output, which asks the Agents tab for it.
#[test]
fn the_start_card_names_the_command() {
    let mut h = session("start", Recorder::default(), snapshot(Vec::new(), true));
    started(h.state_mut(), "toolu_07", "bash npm run dev");
    h.state_mut().apply(&Event::ToolOutput {
        call: "toolu_07".into(),
        chunk: "Started in the background as b1 (pid 48213).".into(),
    });
    h.state_mut().apply(&Event::ToolFinished {
        call: "toolu_07".into(),
        summary: ToolSummary {
            ok: true,
            title: "bash npm run dev".into(),
            detail: Some("exit 0".into()),
            elapsed_ms: 40,
            ..Default::default()
        },
    });
    h.state_mut().apply(&Event::Process(server(None)));
    h.run();
    assert!(
        h.query_all_by_role(Role::Button)
            .any(|n| n.value().is_some_and(|v| v == "done, started · b1")),
        "the row's tag"
    );
    assert!(
        h.query_all(egui_kittest::kittest::by().label_contains("Started in the background · b1"))
            .next()
            .is_some(),
        "the card's line"
    );
    h.query_all_by_role_and_label(Role::Button, "Show output")
        .next()
        .expect("Show output")
        .click();
    h.run();
    let asked = low_app::ui::session::tool::take_asks(
        &h.ctx,
        low_app::ui::session::tool::OUTPUT_ASKS,
        |_| true,
    );
    assert_eq!(asked, vec!["toolu_07".to_string()]);
}

/// A running foreground `bash` call's card offers "Keep running in the background": the
/// session sends `Op::BackgroundCall` for it, once.
#[test]
fn a_running_command_can_keep_running_in_the_background() {
    let rec = Recorder::default();
    let mut h = session("keep", rec.clone(), snapshot(Vec::new(), true));
    started(h.state_mut(), "toolu_09", "bash cargo build");
    h.state_mut().apply(&Event::ToolOutput {
        call: "toolu_09".into(),
        chunk: "   Compiling low-view v0.2.3\n".into(),
    });
    h.run();
    assert!(has_button(&h, "Keep running in the background"));
    h.query_all_by_role_and_label(Role::Button, "Keep running in the background")
        .next()
        .unwrap()
        .click();
    h.run();
    h.run();
    let sent: Vec<Op> = rec
        .0
        .lock()
        .unwrap()
        .iter()
        .filter(|o| matches!(o, Op::BackgroundCall { .. }))
        .cloned()
        .collect();
    assert_eq!(
        sent,
        vec![Op::BackgroundCall {
            call: "toolu_09".into()
        }]
    );
}

/// An idle session with a command running says so first in its status line; it has no
/// clock, so nothing is scheduled for it.
#[test]
fn the_status_line_counts_what_runs() {
    let h = session(
        "status",
        Recorder::default(),
        snapshot(vec![server(None), watcher()], false),
    );
    let status = h
        .query_all_by_role(Role::Status)
        .map(|n| n.accesskit_node().label().unwrap_or_default())
        .collect::<Vec<_>>();
    assert!(
        status.iter().any(|s| s == "2 background commands running"),
        "{status:?}"
    );
}
