//! The screens of `--self-test`'s cases (ui-spec.md 10.5), put up headless the way the
//! self-test puts them up ([`low_app::selftest::Screens`]), against a real host whose
//! sessions talk to the self-test's scripted model on 127.0.0.1. Once settled, none of
//! them asks for a frame within the idle window; the background case's only wake-ups are
//! the inbox's (the background session's state changes). In low-memory mode the palette
//! and a toast cast no shadow. The history case scrolls a long session to its first cell
//! and back. A session opens with its view's state built off the UI thread. Run with
//! `cargo test -p low-app --no-default-features`.
//!
//! The window itself, its frames and timings are the self-test's; only the lead runs it.

use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use low_app::bus::{Inbound, OpenedView};
use low_app::selftest::{self, Pace, Screens};
use low_app::setup::Setup;
use low_app::ui::theme;
use low_app::{Shell, ShellOptions, ShellParts};
use low_core::config::{self, Paths};
use low_core::host::{Host, HostConfig};
use low_core::models::Machine;
use low_core::secrets::Keys;
use low_core::wiring::{ModelRequest, Target};
use low_types::{AppEvent, Level, OpenSession, ProjectId};
use low_view::app::{AppAction, AppModel, PaletteAction, SavedState, UiAction};
use low_view::selftest::{Case, HISTORY_DRIFT_MAX_PT, IDLE_WINDOW_SECS, Report};
use low_view::{AppState, CellKind, Phase};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_secs(IDLE_WINDOW_SECS as u64);

/// The first turn quickly; the background session's turn long enough to hold its case.
const FAST: Pace = Pace {
    read: Duration::from_millis(80),
    read_every: Duration::from_millis(20),
    stream: Duration::from_millis(150),
    word_every: Duration::from_millis(5),
};
const LONG: Pace = Pace {
    read: Duration::from_millis(100),
    read_every: Duration::from_millis(20),
    stream: Duration::from_millis(8_000),
    word_every: Duration::from_millis(10),
};

/// The shell, and the shadows its last frame drew.
struct App {
    shell: Shell,
    shadows: u32,
}

struct Env {
    home: PathBuf,
    host: Host,
    rt: tokio::runtime::Runtime,
    project: ProjectId,
}

impl Drop for Env {
    fn drop(&mut self) {
        self.rt.block_on(self.host.shutdown());
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn machine() -> Machine {
    Machine {
        free_mib: 8_000,
        about: "a test machine".into(),
    }
}

/// A host on a temporary LOW_HOME with the scripted model as every session's model, and
/// the shell on it, in a harness.
fn start(tag: &str) -> (Env, Harness<'static, App>) {
    start_with(tag, FAST, LONG)
}

/// [`start`], the scripted model answering the first turn at `first` and the others at
/// `later`.
fn start_with(tag: &str, first: Pace, later: Pace) -> (Env, Harness<'static, App>) {
    let home = std::env::temp_dir().join(format!("low-app-selftest-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("project")).unwrap();
    let h = home.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    config::edit::set_string(&paths, None, "default_model", "mock/self-test").unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let url = rt.block_on(selftest::serve_with(first, later)).unwrap();
    let mut hc = HostConfig::new(paths.clone());
    hc.targets = Some(Arc::new(move |_req: &ModelRequest| {
        Ok::<Target, anyhow::Error>(selftest::target(&url))
    }));
    hc.machine = Some(machine());
    let (host, events) = {
        let _g = rt.enter();
        Host::start(hc)
    };
    let project = host.add_project(&home.join("project")).unwrap().id;
    let keys = Keys::with_store(&paths, None).with_env(|_| None);
    let shell = Shell::new(
        AppModel::new(true),
        &SavedState::default(),
        ShellParts {
            host: host.clone(),
            host_events: events,
            rt: rt.handle().clone(),
            setup: Arc::new(Setup::new(paths.clone(), keys).with_machine(machine())),
            picker: Arc::new(low_app::effects::NoPicker),
            options: ShellOptions {
                theme: low_view::theme::low_dark(),
                themes_dir: home.join("themes"),
                prefs: Default::default(),
                prefs_file: home.join("ui.toml"),
                auto_allowed: false,
                intro: false,
            },
            state_file: None,
        },
    );
    let harness = Harness::builder()
        .with_size(vec2(1120.0, 760.0))
        .with_max_steps(60)
        .build_ui_state(
            |ui, app: &mut App| {
                app.shell.show(ui);
                app.shadows = selftest::count_shadows(ui.ctx());
            },
            App { shell, shadows: 0 },
        );
    let env = Env {
        home,
        host,
        rt,
        project,
    };
    (env, harness)
}

/// Draw frames until `done`, or fail after `timeout`.
fn until(
    h: &mut Harness<'static, App>,
    what: &str,
    timeout: Duration,
    mut done: impl FnMut(&mut Shell) -> bool,
) {
    let start = Instant::now();
    loop {
        h.step();
        if done(&mut h.state_mut().shell) {
            return;
        }
        assert!(start.elapsed() < timeout, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The first session, its scripted turn done.
fn first_turn(env: &Env, h: &mut Harness<'static, App>) -> Screens {
    h.state_mut()
        .shell
        .dispatch(AppAction::Ui(UiAction::NewSession(Some(
            env.project.clone(),
        ))));
    until(h, "the session to open", Duration::from_secs(20), |s| {
        s.active_view().is_some()
    });
    let mut screens = Screens::new(env.project.clone());
    screens.first = h.state().shell.model().active.clone();
    h.state_mut()
        .shell
        .active_view()
        .unwrap()
        .send_user_text(selftest::MESSAGE);
    until(h, "the reply", Duration::from_secs(20), |s| {
        let v = s.active_view().unwrap();
        !v.state.busy && v.state.cells.iter().any(|c| c.kind == CellKind::Assistant)
    });
    screens
}

/// Put up a case's screen, as the self-test does, and let it settle.
fn put_up(h: &mut Harness<'static, App>, screens: &mut Screens, case: Case) {
    let start = Instant::now();
    let mut step = 0;
    loop {
        h.step();
        let ctx = h.ctx.clone();
        match screens.prepare(case, step, &mut h.state_mut().shell, &ctx) {
            Some(true) => break,
            Some(false) => step += 1,
            None => std::thread::sleep(Duration::from_millis(10)),
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "{}: the screen did not appear",
            case.name()
        );
    }
    // What the screen asked the host for comes back.
    let settle = Instant::now();
    while settle.elapsed() < Duration::from_millis(400) {
        h.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    h.run_ok();
}

fn repaint_delay(h: &Harness<'static, App>) -> Duration {
    h.output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.repaint_delay)
        .unwrap_or(Duration::MAX)
}

/// What asked for each of a few frames drawn 50 ms apart, past the first, with no input;
/// `allowed` causes are left out.
fn causes(h: &mut Harness<'static, App>, allowed: fn(&egui::RepaintCause) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    h.step();
    for _ in 0..6 {
        std::thread::sleep(Duration::from_millis(50));
        h.step();
        out.extend(
            h.ctx
                .repaint_causes()
                .iter()
                .filter(|c| !allowed(c))
                .map(selftest::cause_name),
        );
    }
    out
}

/// The settle case's last step (ui-spec.md 10.5): the pointer comes to rest on the line
/// under the reply (its "Copy reply" button's hover layer fades in), and the screen is left
/// `settle_ms` (and a little) to finish what that moved.
fn hover_a_row(h: &mut Harness<'static, App>) {
    let row = h
        .query_by_label("Copy reply")
        .map(|n| n.rect().center())
        .expect("the reply's line");
    h.hover_at(row);
    let settle = Duration::from_millis(u64::from(low_view::Tokens::get().motion.settle_ms + 50));
    let start = Instant::now();
    while start.elapsed() < settle {
        h.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    h.run_ok();
}

/// Each still screen asks for nothing within the idle window.
#[test]
fn the_self_test_cases_ask_for_no_frame_while_still() {
    let (env, mut h) = start("still");
    let mut screens = first_turn(&env, &mut h);
    for case in [
        Case::Workspace,
        Case::Terminal,
        Case::Models,
        Case::Settings,
        Case::Usage,
        Case::Settle,
        Case::Review,
        Case::Launch,
        Case::AttachDrop,
        Case::Agents,
        Case::AgentSheet,
    ] {
        put_up(&mut h, &mut screens, case);
        if case == Case::AgentSheet {
            // The sheet on the selected sub-agent, its watch answered through the shell
            // (its log read, or what stands in for it while the engine's watch is a seam).
            let first = screens.first.clone().unwrap();
            let view = h.state_mut().shell.view(&first).unwrap();
            let sheet = view.agent_sheet().expect("the sub-agent sheet is open");
            assert_eq!(sheet.call(), low_app::selftest::AGENTS_SELECTED);
            assert!(sheet.answered());
            if let Some(guest) = sheet.guest() {
                assert!(
                    guest.cells.iter().any(|c| c.text.contains("All 14")),
                    "its conversation is its log's"
                );
            }
            assert_eq!(screens.agent_problem, None);
            assert!(h.query_by_role(egui::accesskit::Role::Dialog).is_some());
        }
        if case == Case::Agents {
            // The finished batch, its second sub-agent selected, the tab on screen.
            let first = screens.first.clone().unwrap();
            let shell = &mut h.state_mut().shell;
            assert_eq!(
                shell.model().inspector_shown(),
                Some(low_view::app::InspectorTab::Agents)
            );
            assert_eq!(shell.view(&first).unwrap().state.agents.len(), 4);
            let selected = shell.inspector(&first).unwrap().agents.selected();
            assert_eq!(
                selected,
                Some(format!("agent/{}", low_app::selftest::AGENTS_SELECTED).as_str())
            );
        }
        if case == Case::Review {
            // The edge moved by the whole 200 pt: the inspector's range allows it.
            assert_eq!(screens.review_moved, Some(200.0));
            assert!(!h.state().shell.model().review.mode);
        }
        if case == Case::Settle {
            hover_a_row(&mut h);
        }
        if case == Case::Models {
            let m = &h.state().shell.model().models;
            assert!(
                m.downloads
                    .iter()
                    .any(|d| d.facts().starts_with("Paused at")),
                "a paused download shows"
            );
        }
        let asked = causes(&mut h, |_| false);
        assert!(
            asked.is_empty(),
            "{}: frames asked for by {asked:?}",
            case.name()
        );
        let delay = repaint_delay(&h);
        assert!(
            delay >= IDLE,
            "{}: a frame is asked for in {delay:?}",
            case.name()
        );
        assert_eq!(
            low_app::ui::motion::Motion::last_live(&h.ctx).count(),
            0,
            "{}: motion still live",
            case.name()
        );
    }

    // The background case: another session runs a turn while the first one is on screen.
    put_up(&mut h, &mut screens, Case::Background);
    let other = screens.background.clone().unwrap();
    let asked = causes(&mut h, selftest::from_the_inbox);
    assert!(
        asked.is_empty(),
        "background: frames asked for by {asked:?}"
    );
    assert!(
        h.state_mut().shell.view(&other).unwrap().state.busy,
        "the background turn is still running"
    );
    assert_eq!(h.state().shell.model().active, screens.first);
}

/// The sub-agent sheet is the session's on screen: the palette (one modal), another
/// session and a page close it, and it does not reopen on return. An answer for a sheet
/// that closed is left aside.
#[test]
fn the_palette_a_session_switch_and_a_page_close_the_sub_agent_sheet() {
    use low_app::bus::AgentOpened;
    use low_app::ui::session::agent_sheet::AgentSource;
    let (env, mut h) = start("sheet");
    let mut screens = first_turn(&env, &mut h);
    put_up(&mut h, &mut screens, Case::AgentSheet);
    let first = screens.first.clone().unwrap();
    let call = low_app::selftest::AGENTS_SELECTED;
    let open = |h: &mut Harness<'static, App>| {
        h.state_mut()
            .shell
            .view(&first)
            .unwrap()
            .agent_sheet()
            .is_some()
    };
    assert!(open(&mut h));
    // The palette.
    h.state_mut()
        .shell
        .dispatch(AppAction::Ui(UiAction::Palette(PaletteAction::Open(None))));
    h.run_ok();
    assert!(!open(&mut h), "the palette is the one modal");
    h.state_mut()
        .shell
        .dispatch(AppAction::Ui(UiAction::Palette(PaletteAction::Close)));
    h.run_ok();
    // Another session.
    let ctx = h.ctx.clone();
    h.state_mut()
        .shell
        .view(&first)
        .unwrap()
        .open_agent(&ctx, call);
    h.run_ok();
    assert!(open(&mut h));
    h.state_mut()
        .shell
        .dispatch(AppAction::Ui(UiAction::NewSession(Some(
            env.project.clone(),
        ))));
    until(&mut h, "the new session", Duration::from_secs(20), |s| {
        s.model().active.as_ref().is_some_and(|a| *a != first)
    });
    assert!(!open(&mut h), "a session switch closes it");
    h.state_mut()
        .shell
        .dispatch(AppAction::Ui(UiAction::SelectSession {
            project: env.project.clone(),
            id: first.clone(),
        }));
    h.run_ok();
    assert_eq!(h.state().shell.model().active, Some(first.clone()));
    assert!(!open(&mut h), "it does not reopen on return");
    // A page.
    h.state_mut()
        .shell
        .view(&first)
        .unwrap()
        .open_agent(&ctx, call);
    h.run_ok();
    assert!(open(&mut h));
    h.state_mut()
        .shell
        .dispatch(AppAction::Ui(UiAction::OpenSettings(
            low_view::app::SettingsSection::General,
        )));
    h.run_ok();
    assert!(!open(&mut h), "Settings closes it");
    // An answer that comes late finds no sheet: it is dropped.
    h.state()
        .shell
        .bus()
        .send(Inbound::Agent(Box::new(AgentOpened {
            session: first.clone(),
            call: call.into(),
            ticket: u64::MAX,
            source: AgentSource::Missing,
        })));
    h.run_ok();
    assert!(!open(&mut h));
}

/// The palette and a toast cast shadows, and none in low-memory mode.
#[test]
fn low_memory_mode_draws_no_shadow() {
    let (_env, mut h) = start("shadows");
    h.run_ok();
    let shell = &mut h.state_mut().shell;
    shell.dispatch(AppAction::Host(AppEvent::Notice {
        level: Level::Info,
        text: "A toast with a shadow.".into(),
    }));
    shell.dispatch(AppAction::Ui(UiAction::Palette(PaletteAction::Open(None))));
    h.run_ok();
    h.step();
    assert!(
        h.state().shadows > 0,
        "the palette and the toast cast shadows"
    );
    let look = (*theme::look_of(&h.ctx)).clone();
    theme::apply(&h.ctx, look.with_low_memory(true));
    h.run_ok();
    h.step();
    assert_eq!(h.state().shadows, 0, "no shadow in low-memory mode");
}

/// Changes a second between the first and the last of `times`; 0 with fewer than two.
fn per_second(times: &[Instant]) -> f64 {
    match (times.first(), times.last()) {
        (Some(a), Some(b)) if times.len() >= 2 && b > a => {
            (times.len() - 1) as f64 / (*b - *a).as_secs_f64()
        }
        _ => 0.0,
    }
}

/// Drawn 60 times a second, as the follow glide and the working indicator draw it, a reply
/// read for a second and streamed for two is laid out at most 30 times a second
/// (`motion.stream_fps`) and shows a new reading value at most 4 times a second
/// (`motion.spinner_fps_reading`); the frames between reuse the laid-out text.
#[test]
fn motion_frames_lay_out_streamed_text_and_reading_no_more_often() {
    let pace = Pace {
        read: Duration::from_millis(1_000),
        read_every: Duration::from_millis(20),
        stream: Duration::from_millis(2_000),
        word_every: Duration::from_millis(5),
    };
    let (env, mut h) = start_with("rates", pace, LONG);
    h.state_mut()
        .shell
        .dispatch(AppAction::Ui(UiAction::NewSession(Some(
            env.project.clone(),
        ))));
    until(
        &mut h,
        "the session to open",
        Duration::from_secs(20),
        |s| s.active_view().is_some(),
    );
    h.state_mut()
        .shell
        .active_view()
        .unwrap()
        .send_user_text(selftest::MESSAGE);

    let frame = Duration::from_secs_f64(1.0 / 60.0);
    let start = Instant::now();
    let mut next = start;
    let (mut reads, mut layouts) = (Vec::new(), Vec::new());
    let (mut read_value, mut stream_frames) = (None, 0u32);
    loop {
        let now = Instant::now();
        h.step();
        let v = h.state_mut().shell.active_view().unwrap();
        let s = &v.state;
        if s.busy && s.phase == Phase::Reading {
            let value = s.reading.as_ref().map(|r| r.processed);
            if value.is_some() && value != read_value {
                reads.push(now);
            }
            read_value = value;
        } else if s
            .cells
            .iter()
            .any(|c| c.streaming && c.kind == CellKind::Assistant)
        {
            stream_frames += 1;
            if v.transcript().stats().fresh > 0 {
                layouts.push(now);
            }
        }
        if !s.busy && s.cells.iter().any(|c| c.kind == CellKind::Assistant) {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "the turn ended");
        next += frame;
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }

    let (read, laid) = (per_second(&reads), per_second(&layouts));
    let t = &low_view::Tokens::get().motion;
    // A frame's own time moves where it is counted by a few milliseconds.
    assert!(
        read <= f64::from(t.spinner_fps_reading) + 0.5,
        "{read:.1} reading updates a second"
    );
    assert!(reads.len() >= 2, "the reading progress shows: {reads:?}");
    assert!(
        laid <= f64::from(t.stream_fps) + 1.0,
        "{laid:.1} text layouts a second"
    );
    assert!(laid >= 10.0, "and the text keeps coming: {laid:.1}");
    assert!(
        stream_frames as usize > layouts.len() + 10,
        "frames between layouts reuse the text: {stream_frames} frames, {} layouts",
        layouts.len()
    );
}

/// The history case (the plan for seamless history, 6.1): a session of its own holds the
/// long session, scrolled up a step a frame to its first cell, then back to the latest.
/// The row at the top moves with each step and no more as rows above are first laid out,
/// no frame shows a gap (every cell is in the scroll range), and the screen then asks for
/// nothing.
#[test]
fn the_history_case_scrolls_a_long_session_to_its_first_cell_and_back() {
    let (env, mut h) = start("history");
    let mut screens = first_turn(&env, &mut h);
    screens.history = Some(Arc::new(low_view::fixtures::long_session(60)));
    put_up(&mut h, &mut screens, Case::History);
    let run = screens.history_run.clone();
    assert_eq!(run.problem, None);
    assert_eq!(run.cells, 420);
    assert!(run.reached_top, "the first cell was reached");
    assert!(
        run.frame_ms.len() > 10,
        "{} frames scrolled",
        run.frame_ms.len()
    );
    assert!(
        run.drift_pt <= HISTORY_DRIFT_MAX_PT,
        "the row at the top moved {} pt beyond the scroll",
        run.drift_pt
    );
    let id = run.session.clone().unwrap();
    assert_ne!(Some(&id), screens.first.as_ref());
    assert_eq!(h.state().shell.model().active, Some(id.clone()));
    let view = h.state_mut().shell.view(&id).unwrap();
    assert!(view.transcript().follow().following(), "back at the latest");
    assert!(view.transcript().stats().rows > 0);
    let asked = causes(&mut h, |_| false);
    assert!(asked.is_empty(), "history: frames asked for by {asked:?}");
    // The report's fields.
    let mut r = Report::default();
    run.report(&mut r);
    assert_eq!(r.history_cells, Some(420));
    assert_eq!(r.history_gap_frames, Some(0));
    assert!(
        r.history_drift_pt
            .is_some_and(|d| d <= HISTORY_DRIFT_MAX_PT)
    );
    assert!(r.history_hitch_ms.is_some() && r.history_page_ms_p95.is_some());
    assert_eq!(r.history_cuts_main, None);
    // A case after it is put up on the first session again.
    put_up(&mut h, &mut screens, Case::Workspace);
    assert_eq!(h.state().shell.model().active, screens.first);
}

/// Without a long session to scroll, the history case says so.
#[test]
fn the_history_case_without_a_long_session_says_so() {
    let (env, mut h) = start("history-none");
    let mut screens = first_turn(&env, &mut h);
    put_up(&mut h, &mut screens, Case::History);
    assert!(screens.history_run.problem.is_some());
    let mut r = Report::default();
    screens.history_run.report(&mut r);
    assert_eq!(r.history_cells, None);
}

/// A session's view is made from the state the open built off the UI thread
/// (`Executor::open`, `OpenedView`): the shell does not replay the snapshot again.
#[test]
fn an_opened_session_arrives_with_its_state_built() {
    let (env, mut h) = start("opened");
    h.run_ok();
    // A session opened as `Executor::open` opens one, its state built here with a mark
    // the engine's snapshot does not have.
    let request = OpenSession::New {
        profile: None,
        project: env.project.clone(),
        model: None,
    };
    let handle = env.rt.block_on(env.host.open(request.clone())).unwrap();
    let (snapshot, events) = env.rt.block_on(handle.engine.attach()).unwrap();
    let mut state = AppState::new(&snapshot, false);
    state.note(Level::Info, "built off the UI thread");
    let id = handle.id.clone();
    // The user starts a session; the one opened above answers first (the shell's own
    // open, still on its way, is closed when it arrives).
    h.state_mut()
        .shell
        .dispatch(AppAction::Ui(UiAction::NewSession(Some(
            env.project.clone(),
        ))));
    h.state()
        .shell
        .bus()
        .send(Inbound::Opened(Box::new(OpenedView {
            request,
            id: id.clone(),
            project: handle.project,
            model: handle.model,
            engine: handle.engine,
            state,
            events,
        })));
    until(&mut h, "the view", Duration::from_secs(20), |s| {
        s.view(&id).is_some()
    });
    let view = h.state_mut().shell.view(&id).unwrap();
    assert!(
        view.state
            .cells
            .iter()
            .any(|c| c.text == "built off the UI thread"),
        "the view is the state that arrived"
    );
    assert_eq!(h.state().shell.model().active, Some(id));
}
