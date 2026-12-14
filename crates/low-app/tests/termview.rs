//! The terminal view, driven headlessly through its accessibility tree (no window, no GPU).
//! Run with `cargo test -p low-app --no-default-features`.

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, Pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::term::TuiOptions;
use low_app::{OpSink, TerminalView};
use low_tui::{KeyCode, KeyEvent, KeyModifiers, TuiSession};
use low_types::{
    BlockKind, ContentBlock, ContextMeter, ItemId, Message, ModelRef, Op, Origin, PermissionMode,
    Role as MessageRole, SessionId, SessionInfo, SessionStats, Snapshot, StopReason, TokenCount,
    TranscriptItem, TurnStats,
};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<Op>>>);

impl OpSink for Recorder {
    fn send(&self, op: Op) {
        self.0.lock().unwrap().push(op);
    }
}

impl Recorder {
    fn ops(&self) -> Vec<Op> {
        self.0.lock().unwrap().clone()
    }
}

fn snapshot() -> Snapshot {
    Snapshot {
        processes: Vec::new(),
        agents_off: None,
        agents: Vec::new(),
        inputs: None,
        profile: None,
        vision: None,
        session: SessionInfo {
            id: SessionId("terminal-test".into()),
            cwd: "/projects/demo".into(),
            title: None,
            created: "2026-11-27T10:00:00Z".into(),
        },
        items: Vec::new(),
        live: None,
        pending: Vec::new(),
        meter: ContextMeter {
            window: 32_768,
            used: 1_200,
            ..Default::default()
        },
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

fn options() -> TuiOptions {
    let dir = std::env::temp_dir().join(format!("low-app-term-test-{}", std::process::id()));
    TuiOptions {
        theme: low_view::theme::low_dark(),
        themes_dir: dir.join("themes"),
        prefs: Default::default(),
        prefs_file: dir.join("ui.toml"),
        auto_allowed: false,
        gui_available: true,
        intro: false,
    }
}

fn harness(rec: &Recorder) -> Harness<'static, TerminalView> {
    let view = TerminalView::new(&snapshot(), options(), Box::new(rec.clone()));
    Harness::builder()
        .with_size(egui::vec2(900.0, 560.0))
        .build_ui_state(
            |ui, view: &mut TerminalView| {
                view.show(ui);
            },
            view,
        )
}

fn root_repaint_delay(h: &Harness<'_, TerminalView>) -> Duration {
    h.output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.repaint_delay)
        .unwrap_or(Duration::MAX)
}

/// What the engine says after the user's message: the turn, a reply, the new mode.
fn reply(text: &str, mode: PermissionMode) -> Vec<low_types::Event> {
    use low_types::Event as E;
    let item = |id, origin, message| TranscriptItem {
        id: ItemId(id),
        epoch: 0,
        turn: 1,
        origin,
        message,
        tokens: TokenCount::default(),
        shown: Default::default(),
    };
    vec![
        E::ModeChanged { mode },
        E::ItemCommitted(item(1, Origin::User, Message::user_text("fix the test"))),
        E::TurnStarted { turn: 1 },
        E::BlockStart {
            index: 0,
            kind: BlockKind::Text,
            note: false,
        },
        E::TextDelta {
            index: 0,
            text: text.into(),
        },
        E::ItemCommitted(item(
            2,
            Origin::Assistant,
            Message::new(
                MessageRole::Assistant,
                vec![ContentBlock::Text { text: text.into() }],
            ),
        )),
        E::TurnFinished {
            reason: StopReason::EndTurn,
            stats: TurnStats::default(),
        },
    ]
}

/// The screen as ratatui's `TestBackend` prints it, without the quotes and trailing blanks.
fn dump(backend: &TestBackend) -> String {
    backend
        .to_string()
        .lines()
        .map(|line| {
            let inner = line.strip_prefix('"').expect("a quoted row");
            let row = match inner.find("\" Hidden by multi-width symbols: ") {
                Some(end) => &inner[..end],
                None => inner.strip_suffix('"').expect("a quoted row"),
            };
            row.trim_end().to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn press(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, modifiers)
}

#[test]
fn typed_keys_reach_the_engine_and_the_grid_shows_the_tui() {
    let rec = Recorder::default();
    let mut h = harness(&rec);
    h.run();
    assert!(
        h.get_by_role(Role::Terminal).is_focused(),
        "the view takes the keyboard when shown"
    );

    // Typed one key at a time, as a keyboard does: each character arrives as `Text`.
    for c in "fix the test".chars() {
        h.event(Event::Text(c.to_string()));
    }
    h.key_press(Key::Enter);
    h.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    h.run();
    let ops = rec.ops();
    let mode = PermissionMode::Ask.next(false);
    assert!(
        matches!(&ops[..], [Op::UserMessage { text, .. }, Op::SetMode { mode: m }]
            if text == "fix the test" && *m == mode),
        "{ops:?}"
    );

    let events = reply("Done: the **parser** test passes now.", mode);
    for e in &events {
        h.state_mut().apply(e);
    }
    h.run();

    // The same session, keys and events, drawn by the TUI into a plain TestBackend.
    let mut tui = TuiSession::new(&snapshot(), options());
    tui.set_truecolor(true);
    let none = |_: Op| {};
    for c in "fix the test".chars() {
        tui.on_key(press(KeyCode::Char(c), KeyModifiers::NONE), &none);
    }
    tui.on_key(press(KeyCode::Enter, KeyModifiers::NONE), &none);
    tui.on_key(press(KeyCode::BackTab, KeyModifiers::SHIFT), &none);
    for e in &events {
        tui.apply(e);
    }
    let (cols, rows) = h.state().size();
    let mut term = Terminal::new(TestBackend::new(cols, rows)).unwrap();
    term.draw(|f| tui.draw(f)).unwrap();
    let expected = dump(term.backend());

    let shown = h
        .get_by_role(Role::Terminal)
        .value()
        .expect("the grid exposes its text");
    assert_eq!(shown, expected);
    assert_eq!(h.state().text(), expected);
    assert!(shown.contains("› fix the test"), "{shown}");
    assert!(
        shown.contains("● Done: the parser test passes now."),
        "{shown}"
    );
    assert!(shown.contains(mode.as_str()), "{shown}");
    // The IME candidate window is placed at the TUI's cursor.
    assert!(h.output().platform_output.ime.is_some());
}

/// With no settings area of its own, `/settings`, `/config` and `/models` in the terminal
/// program ask for the app's pages, which the app opens (plan-tui-settings 5.7).
#[test]
fn settings_and_models_in_the_terminal_open_the_apps_pages() {
    use low_app::ui::session::terminal::link_actions;
    use low_tui::Link;
    use low_view::app::settings::SettingsAction;
    use low_view::app::{ModelsView, SettingsSection, UiAction};
    let rec = Recorder::default();
    let mut h = harness(&rec);
    h.run();
    let run = |h: &mut Harness<'_, TerminalView>, line: &str| {
        for c in line.chars() {
            h.event(Event::Text(c.to_string()));
        }
        h.key_press(Key::Enter);
        h.run();
        h.state_mut().take_links()
    };
    let id = low_types::SessionId("term-test".into());
    let links = run(&mut h, "/settings prov");
    assert_eq!(links, [Link::Settings(Some("providers".into()))]);
    assert_eq!(
        link_actions(&links[0], &id),
        [UiAction::OpenSettings(SettingsSection::Providers)]
    );
    let links = run(&mut h, "/config");
    assert_eq!(links, [Link::Settings(None)]);
    assert_eq!(
        link_actions(&links[0], &id),
        [UiAction::OpenSettings(SettingsSection::General)]
    );
    let links = run(&mut h, "/settings cache");
    assert_eq!(links, [Link::Settings(Some("cache".into()))]);
    assert_eq!(
        link_actions(&links[0], &id),
        [
            UiAction::OpenSettings(SettingsSection::General),
            UiAction::Settings(SettingsAction::Search("cache".into()))
        ]
    );
    let links = run(&mut h, "/models");
    assert_eq!(links, [Link::Models]);
    assert_eq!(
        link_actions(&links[0], &id),
        [UiAction::OpenModels(ModelsView::Library)]
    );
    // Skills live in General in the app; Usage opens on its range.
    assert_eq!(
        link_actions(&Link::Skills, &id),
        [UiAction::OpenSettings(SettingsSection::General)]
    );
    assert_eq!(
        link_actions(&Link::Usage(Some("session".into())), &id),
        [UiAction::Usage(low_view::app::usage::UsageAction::Open {
            range: None,
            session: Some(id.clone()),
        })]
    );
    assert!(rec.ops().is_empty(), "nothing reached the engine");
}

#[test]
fn an_idle_view_neither_draws_nor_repaints() {
    let rec = Recorder::default();
    let mut h = harness(&rec);
    let frames = h.run();
    assert!(frames <= 4, "settled after {frames} frames");
    let renders = h.state().renders();
    assert_eq!(renders, 1, "one drawing for the first size");
    h.hover_at(Pos2::new(200.0, 200.0));
    h.hover_at(Pos2::new(300.0, 220.0));
    h.run();
    assert_eq!(
        h.state().renders(),
        renders,
        "moving the mouse does not draw"
    );
    assert_eq!(
        root_repaint_delay(&h),
        Duration::MAX,
        "no repaint scheduled"
    );
}

fn intro_harness(rec: &Recorder, intro: bool) -> Harness<'static, TerminalView> {
    let options = TuiOptions { intro, ..options() };
    let view = TerminalView::new(&snapshot(), options, Box::new(rec.clone()));
    // 60 frames a second, as a display draws them.
    Harness::builder()
        .with_size(egui::vec2(900.0, 560.0))
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(
            |ui, view: &mut TerminalView| {
                view.show(ui);
            },
            view,
        )
}

/// The terminal's launch (ui-spec.md 6.14) in the app's terminal view: it starts once the
/// grid has its size when the shell offers it, plays at its own pace, and leaves the view
/// idle; a key or a click skips it; offered nothing, the view never plays it.
#[test]
fn the_launch_plays_when_offered_and_a_key_or_a_click_skips_it() {
    use low_types::IntroSetting;
    use low_view::UiPrefs;
    // When the shell offers it: `[ui] intro`, `intro_seen`, reduced motion.
    let seen = UiPrefs {
        intro_seen: Some(low_view::prefs::minor_version(env!("CARGO_PKG_VERSION")).into()),
        ..UiPrefs::default()
    };
    if std::env::var("LOW_INTRO").is_err() {
        assert!(TerminalView::intro_due(IntroSetting::Always, &seen, false));
        assert!(TerminalView::intro_due(
            IntroSetting::Once,
            &UiPrefs::default(),
            false
        ));
    }
    assert!(!TerminalView::intro_due(IntroSetting::Once, &seen, false));
    assert!(!TerminalView::intro_due(
        IntroSetting::Never,
        &UiPrefs::default(),
        false
    ));
    assert!(!TerminalView::intro_due(
        IntroSetting::Always,
        &UiPrefs::default(),
        true
    ));

    // Not offered: the interface from the first frame, and nothing ticks.
    let rec = Recorder::default();
    let mut h = intro_harness(&rec, false);
    h.run();
    assert!(!h.state().intro_live());
    assert_eq!(root_repaint_delay(&h), Duration::MAX);

    // Offered: it plays, frame after frame, then the interface, and the view goes idle.
    let mut h = intro_harness(&rec, true);
    h.run_steps(2);
    assert!(h.state().intro_live(), "the launch plays");
    let first = h.state().renders();
    h.run_steps(30);
    assert!(h.state().intro_live());
    assert!(h.state().renders() > first + 5, "it draws its frames");
    assert!(root_repaint_delay(&h) < Duration::from_millis(100));
    h.run_steps(120);
    assert!(!h.state().intro_live(), "it ends after its two seconds");
    // Then the header's sheen passes, a few frames a second, and stops.
    let docked = h.state().renders();
    h.run_steps(150);
    assert!(
        h.state().renders() > docked + 5,
        "the sheen draws its frames"
    );
    h.run();
    let renders = h.state().renders();
    h.run_steps(5);
    assert_eq!(h.state().renders(), renders, "idle again");
    assert_eq!(root_repaint_delay(&h), Duration::MAX);

    // A key skips it (Esc is spent on that), a click too; neither reaches the engine.
    let mut h = intro_harness(&rec, true);
    h.run_steps(2);
    assert!(h.state().intro_live());
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(!h.state().intro_live());
    let mut h = intro_harness(&rec, true);
    h.run_steps(2);
    assert!(h.state().intro_live());
    h.get_by_role(Role::Terminal).click();
    h.run_steps(2);
    assert!(!h.state().intro_live());
    assert!(rec.ops().is_empty(), "{:?}", rec.ops());
}

#[test]
fn a_busy_view_ticks_a_few_times_a_second() {
    let rec = Recorder::default();
    let mut h = harness(&rec);
    h.run();
    h.state_mut()
        .apply(&low_types::Event::TurnStarted { turn: 1 });
    h.run_steps(3);
    let delay = root_repaint_delay(&h);
    assert!(
        delay >= Duration::from_millis(50) && delay <= Duration::from_millis(250),
        "next frame in {delay:?}"
    );
    // Off macOS the copy shortcut is Ctrl+C: with nothing selected, it stops the turn.
    h.ctx.set_os(egui::os::OperatingSystem::Nix);
    h.event(Event::Copy);
    h.run_steps(1);
    assert!(rec.ops().contains(&Op::Interrupt), "{:?}", rec.ops());
}

#[test]
fn dragging_selects_cells_and_copy_puts_them_on_the_clipboard() {
    let rec = Recorder::default();
    let mut h = harness(&rec);
    h.run();
    let text = h.state().text().to_string();
    let (row, line) = text
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains("Welcome to LOW."))
        .expect("the welcome line");
    let col = line.find("Welcome").unwrap();
    let origin = h.state().origin();
    assert_eq!(
        origin - h.get_by_role(Role::Terminal).rect().min,
        egui::vec2(8.0, 8.0),
        "the grid sits 8 in from the area's edges"
    );
    let cell = h.state().cell_size();
    let at = |col: usize| {
        Pos2::new(
            origin.x + (col as f32 + 0.5) * cell.width,
            origin.y + (row as f32 + 0.5) * cell.height,
        )
    };
    h.drag_at(at(col));
    h.hover_at(at(col + 7));
    h.hover_at(at(col + 14));
    h.drop_at(at(col + 14));
    h.run();
    h.event(Event::Copy);
    h.step();
    let copied: Vec<&egui::OutputCommand> = h.output().platform_output.commands.iter().collect();
    assert!(
        copied
            .iter()
            .any(|c| matches!(c, egui::OutputCommand::CopyText(t) if t == "Welcome to LOW.")),
        "{copied:?}"
    );
    assert!(rec.ops().is_empty(), "copying sends nothing to the engine");
}

/// Draw frames past the grid's limits (25 drawings and 10 new sizes a second, in egui's
/// time, which a harness moves 1/60 s a frame).
fn settle<S>(h: &mut Harness<'_, S>) {
    h.run();
    for _ in 0..8 {
        h.step();
    }
    h.run();
}

// ---------------------------------------------------------------------------------------
// The grid's size (ui-spec.md 6.2; the function itself is table-tested in low-view)

#[test]
fn the_grid_is_what_fits_8_in_from_each_side_of_the_area() {
    for (w, h_) in [
        (900.0, 560.0),
        (640.0, 300.0),
        (1280.0, 900.0),
        (333.0, 211.0),
    ] {
        let rec = Recorder::default();
        let view = TerminalView::new(&snapshot(), options(), Box::new(rec.clone()));
        let mut h = Harness::builder()
            .with_size(egui::vec2(w, h_))
            .build_ui_state(
                |ui, view: &mut TerminalView| {
                    view.show(ui);
                },
                view,
            );
        settle(&mut h);
        let area = h.get_by_role(Role::Terminal).rect();
        let cell = h.state().cell_size();
        let want =
            low_view::termgrid::grid_size(area.width(), area.height(), cell.width, cell.height);
        assert_eq!(
            h.state().size(),
            (want.cols, want.rows),
            "{w} x {h_}: {area:?} with cells of {cell:?}"
        );
        let cols = ((area.width() - 16.0) / cell.width).floor() as u16;
        let rows = ((area.height() - 16.0) / cell.height).floor() as u16;
        assert_eq!(h.state().size(), (cols, rows), "floor((w - 16) / cell)");
        assert_eq!(h.state().origin(), area.min + egui::vec2(8.0, 8.0));
    }
}

#[test]
fn an_area_too_small_for_20_by_5_cells_says_so() {
    use low_app::ui::session::terminal;
    struct Small {
        model: low_view::app::AppModel,
        view: TerminalView,
    }
    let rec = Recorder::default();
    let state = Small {
        model: low_view::app::AppModel::new(true),
        view: TerminalView::new(&snapshot(), options(), Box::new(rec.clone())),
    };
    // 20 cells of about 8 need 176 across; 5 rows of about 16 need 96 down.
    let mut h = Harness::builder()
        .with_size(egui::vec2(150.0, 300.0))
        .build_ui_state(
            |ui, s: &mut Small| {
                let id = SessionId("terminal-test".into());
                terminal::show(ui, &s.model, &id, &mut s.view, &mut Vec::new());
            },
            state,
        );
    h.run();
    assert!(
        h.query_by_label(terminal::TOO_SMALL).is_some(),
        "the empty frame's words"
    );
    assert!(h.query_by_role(Role::Terminal).is_none(), "no grid");
    assert_eq!(
        h.state().view.renders(),
        0,
        "the terminal program is not drawn"
    );
}

// ---------------------------------------------------------------------------------------
// The chat area of the frame, from a model fixture: the global keys and the pointer

use low_app::ui::frame::OnScreen;
use low_app::ui::inspector::InspectorUi;
use low_app::ui::theme::{self as look_theme, Look};
use low_app::ui::{UiCache, palette};
use low_app::{GuiOptions, SessionUi};
use low_types::{OpenSession, Project, ProjectId, SessionMeta, SessionStatus};
use low_view::app::{AppAction, AppModel, Outcome, SavedState, UiAction, ViewMode};
use low_view::keymap::{Action, Chord, Keymap, Mods, Platform};

/// The frame with one session on screen in the terminal view; what the frame asked for is
/// kept, and not carried out, so every key meets the same model.
struct Screen {
    model: AppModel,
    cache: UiCache,
    rich: SessionUi,
    term: TerminalView,
    inspector: InspectorUi,
    out: Vec<UiAction>,
}

const ON_SCREEN: &str = "s5";

/// Nine sessions in one project, the fifth on screen in the terminal view and the second
/// waiting for the user; the sidebar hidden (so each global key has something to do).
fn fixture(platform: Platform) -> AppModel {
    let mut m = AppModel::new(true);
    m.start(&SavedState::default());
    m.keymap = Keymap::new(platform);
    let p = ProjectId("p1".into());
    m.apply(AppAction::Done(Outcome::Projects(vec![Project {
        scratch: false,
        broad: None,
        id: p.clone(),
        path: "/projects/demo".into(),
        name: "demo".into(),
        last_opened: 0,
        pinned: false,
        trusted: false,
        trust_pending: false,
        missing: false,
    }])));
    let list = (1..=9)
        .map(|i| SessionMeta {
            forked_from: None,
            profile: None,
            id: SessionId(format!("s{i}")),
            title: format!("Session {i}"),
            model: "mock/demo".into(),
            turns: 1,
            updated: 1_795_000_000 - i64::from(i) * 60,
            cost_usd: 0.0,
        })
        .collect();
    m.apply(AppAction::Done(Outcome::Sessions {
        project: p.clone(),
        list,
    }));
    let id = SessionId(ON_SCREEN.into());
    m.apply(AppAction::Ui(UiAction::SelectSession {
        project: p.clone(),
        id: id.clone(),
    }));
    m.apply(AppAction::Done(Outcome::Opened {
        request: OpenSession::Resume {
            project: p.clone(),
            id: id.clone(),
        },
        id: id.clone(),
        project: p,
        model: "mock/demo".into(),
    }));
    m.apply(AppAction::Host(low_types::AppEvent::Status {
        agents: 0,
        id: SessionId("s2".into()),
        status: SessionStatus::NeedsApproval,
        detail: None,
    }));
    m.apply(AppAction::Ui(UiAction::SetView {
        id,
        view: ViewMode::Terminal,
    }));
    if m.layout.sidebar.visible {
        m.apply(AppAction::Ui(UiAction::ToggleSidebar));
    }
    m
}

fn screen_snapshot() -> Snapshot {
    let mut s = snapshot();
    s.session.id = SessionId(ON_SCREEN.into());
    s
}

fn gui_options() -> GuiOptions {
    let o = options();
    GuiOptions {
        theme: o.theme,
        themes_dir: o.themes_dir,
        prefs: o.prefs,
        prefs_file: o.prefs_file,
        auto_allowed: false,
    }
}

fn screen(platform: Platform, rec: &Recorder) -> Harness<'static, Screen> {
    let mut rich = SessionUi::new(&screen_snapshot(), Box::new(rec.clone()), gui_options());
    rich.set_embedded(true);
    let state = Screen {
        model: fixture(platform),
        cache: UiCache::default(),
        rich,
        term: TerminalView::new(&screen_snapshot(), options(), Box::new(rec.clone())),
        inspector: InspectorUi::default(),
        out: Vec::new(),
    };
    let os = match platform {
        Platform::Mac => egui::os::OperatingSystem::Mac,
        Platform::Other => egui::os::OperatingSystem::Nix,
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(1200.0, 800.0))
        .with_max_steps(12)
        .with_context_setup(move |ctx| {
            ctx.set_os(os);
            look_theme::apply(ctx, Look::new(&low_view::theme::low_dark()));
        })
        .build_ui_state(
            |ui, s: &mut Screen| {
                let mut inspected = Vec::new();
                let on = OnScreen {
                    view: &mut s.rich,
                    term: Some(&mut s.term),
                    inspector: &mut s.inspector,
                    actions: &mut inspected,
                    server_log: None,
                };
                let out = low_app::ui::frame(ui, &s.model, &mut s.cache, Some(on));
                s.out.extend(out);
                low_app::ui::end_frame(ui.ctx());
            },
            state,
        );
    settle(&mut h);
    h
}

/// egui's modifiers for a chord's: Mod is `command` (Cmd on macOS, Ctrl elsewhere).
fn egui_mods(m: Mods, platform: Platform) -> Modifiers {
    let mac = platform == Platform::Mac;
    Modifiers {
        alt: m.alt,
        ctrl: m.ctrl,
        shift: m.shift,
        mac_cmd: m.cmd,
        command: if mac { m.cmd } else { m.ctrl },
    }
}

fn key_event(key: Key, modifiers: Modifiers, pressed: bool) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    }
}

/// Press and release a key with the grid focused, and draw a frame.
fn press_in_grid(h: &mut Harness<'_, Screen>, events: &[Event]) {
    h.state_mut().term.request_focus();
    h.step();
    h.state_mut().out.clear();
    for e in events {
        h.event(e.clone());
    }
    h.step();
}

fn chord_events(chord: Chord, platform: Platform) -> Vec<Event> {
    let key = palette::shortcut(chord).expect("an egui key").logical_key;
    let m = egui_mods(chord.mods, platform);
    vec![key_event(key, m, true), key_event(key, m, false)]
}

fn k(key: Key, m: Modifiers) -> Vec<Event> {
    vec![key_event(key, m, true), key_event(key, m, false)]
}

fn kev(code: KeyCode, m: KeyModifiers) -> Option<KeyEvent> {
    Some(KeyEvent::new(code, m))
}

/// 7.1 and 6.2: in the terminal view the app takes every global key (G) before the
/// terminal program sees it, and every other key goes to the terminal program; on macOS
/// every Cmd chord stays with the app.
#[test]
fn every_global_key_is_the_apps_and_every_other_key_reaches_the_terminal_program() {
    for platform in [Platform::Other, Platform::Mac] {
        let rec = Recorder::default();
        let mut h = screen(platform, &rec);
        assert!(h.state().term.has_focus(&h.ctx), "the grid has the focus");
        let keymap = h.state().model.keymap.clone();
        let mut checked = 0;
        for &action in Action::ALL.iter().filter(|a| a.global()) {
            for &chord in keymap.chords(action) {
                let before = h.state().term.inputs();
                press_in_grid(&mut h, &chord_events(chord, platform));
                let s = h.state();
                assert_eq!(
                    s.term.inputs(),
                    before,
                    "{platform:?} {} ({chord}) reached the terminal program",
                    action.name()
                );
                assert!(
                    !s.out.is_empty(),
                    "{platform:?} {} ({chord}) did nothing in the app",
                    action.name()
                );
                checked += 1;
            }
        }
        assert!(checked >= 30, "{checked} chords");

        let none = Modifiers::NONE;
        let ctrl = Modifiers::CTRL
            | if platform == Platform::Other {
                Modifiers::COMMAND
            } else {
                Modifiers::NONE
            };
        let km = KeyModifiers::NONE;
        let kc = KeyModifiers::CONTROL;
        let text = |t: &str| vec![Event::Text(t.into())];
        let mut rows: Vec<(&str, Vec<Event>, Option<KeyEvent>)> = vec![
            ("Enter", k(Key::Enter, none), kev(KeyCode::Enter, km)),
            ("Esc", k(Key::Escape, none), kev(KeyCode::Esc, km)),
            ("Tab", k(Key::Tab, none), kev(KeyCode::Tab, km)),
            (
                "Shift+Tab",
                k(Key::Tab, Modifiers::SHIFT),
                kev(KeyCode::BackTab, KeyModifiers::SHIFT),
            ),
            (
                "Shift+Enter",
                k(Key::Enter, Modifiers::SHIFT),
                kev(KeyCode::Enter, KeyModifiers::ALT),
            ),
            ("Ctrl+T", k(Key::T, ctrl), kev(KeyCode::Char('t'), kc)),
            ("Ctrl+O", k(Key::O, ctrl), kev(KeyCode::Char('o'), kc)),
            ("Ctrl+J", k(Key::J, ctrl), kev(KeyCode::Char('j'), kc)),
            ("Ctrl+U", k(Key::U, ctrl), kev(KeyCode::Char('u'), kc)),
            ("Up", k(Key::ArrowUp, none), kev(KeyCode::Up, km)),
            ("Down", k(Key::ArrowDown, none), kev(KeyCode::Down, km)),
            ("Left", k(Key::ArrowLeft, none), kev(KeyCode::Left, km)),
            ("Right", k(Key::ArrowRight, none), kev(KeyCode::Right, km)),
            (
                "Alt+Up",
                k(Key::ArrowUp, Modifiers::ALT),
                kev(KeyCode::Up, KeyModifiers::ALT),
            ),
            (
                "Alt+Down",
                k(Key::ArrowDown, Modifiers::ALT),
                kev(KeyCode::Down, KeyModifiers::ALT),
            ),
            ("Home", k(Key::Home, none), kev(KeyCode::Home, km)),
            ("End", k(Key::End, none), kev(KeyCode::End, km)),
            ("Page Up", k(Key::PageUp, none), kev(KeyCode::PageUp, km)),
            (
                "Page Down",
                k(Key::PageDown, none),
                kev(KeyCode::PageDown, km),
            ),
            (
                "Backspace",
                k(Key::Backspace, none),
                kev(KeyCode::Backspace, km),
            ),
            ("Delete", k(Key::Delete, none), kev(KeyCode::Delete, km)),
            ("F1", k(Key::F1, none), kev(KeyCode::F(1), km)),
            ("F3", k(Key::F3, none), kev(KeyCode::F(3), km)),
            ("F12", k(Key::F12, none), kev(KeyCode::F(12), km)),
            ("y", text("y"), kev(KeyCode::Char('y'), km)),
            ("@", text("@"), kev(KeyCode::Char('@'), km)),
            ("é", text("é"), kev(KeyCode::Char('é'), km)),
            ("1", text("1"), kev(KeyCode::Char('1'), km)),
            ("Ctrl+C", k(Key::C, ctrl), kev(KeyCode::Char('c'), kc)),
            ("Ctrl+D", k(Key::D, ctrl), kev(KeyCode::Char('d'), kc)),
        ];
        match platform {
            // The session's and the approvals' keys of the rich view are not global.
            Platform::Other => rows.extend([
                ("Ctrl+L", k(Key::L, ctrl), kev(KeyCode::Char('l'), kc)),
                ("Ctrl+Enter", k(Key::Enter, ctrl), kev(KeyCode::Enter, kc)),
                (
                    "Ctrl+Shift+Enter",
                    k(Key::Enter, ctrl | Modifiers::SHIFT),
                    kev(KeyCode::Enter, kc | KeyModifiers::SHIFT),
                ),
                (
                    "Ctrl+Shift+Backspace",
                    k(Key::Backspace, ctrl | Modifiers::SHIFT),
                    kev(KeyCode::Backspace, kc | KeyModifiers::SHIFT),
                ),
                ("Ctrl+End", k(Key::End, ctrl), kev(KeyCode::End, kc)),
            ]),
            // Every Cmd chord stays with the app, global or not.
            Platform::Mac => {
                let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
                rows.extend([
                    ("Cmd+L", k(Key::L, cmd), None),
                    ("Cmd+Enter", k(Key::Enter, cmd), None),
                    (
                        "Cmd+Shift+Enter",
                        k(Key::Enter, cmd | Modifiers::SHIFT),
                        None,
                    ),
                    (
                        "Cmd+Shift+Backspace",
                        k(Key::Backspace, cmd | Modifiers::SHIFT),
                        None,
                    ),
                    ("Cmd+Down", k(Key::ArrowDown, cmd), None),
                    ("Cmd+Shift+C", k(Key::C, cmd | Modifiers::SHIFT), None),
                ]);
            }
        }
        for (name, events, want) in rows {
            let before = h.state().term.inputs();
            press_in_grid(&mut h, &events);
            let s = h.state();
            match want {
                Some(key) => {
                    assert_eq!(s.term.inputs(), before + 1, "{platform:?} {name}");
                    assert_eq!(s.term.last_key(), Some(key), "{platform:?} {name}");
                    assert!(
                        !s.out.iter().any(|a| !matches!(a, UiAction::SetView { .. })),
                        "{platform:?} {name}: the app acted too: {:?}",
                        s.out
                    );
                }
                None => assert_eq!(s.term.inputs(), before, "{platform:?} {name}"),
            }
        }
    }
}

#[test]
fn a_click_in_the_area_gives_the_grid_the_focus() {
    let rec = Recorder::default();
    let mut h = screen(Platform::Other, &rec);
    let area = h.get_by_role(Role::Terminal).rect();
    h.ctx.memory_mut(|m| m.surrender_focus(h.state().term.id()));
    h.run();
    assert!(!h.state().term.has_focus(&h.ctx));
    // In the 8 of padding, outside every cell.
    let at = area.min + egui::vec2(3.0, 3.0);
    h.hover_at(at);
    h.event(Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.event(Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run();
    assert!(h.state().term.has_focus(&h.ctx));
    assert!(
        h.query_by_role(Role::MultilineTextInput).is_none(),
        "the composer is not drawn"
    );
}

#[test]
fn the_context_menu_copies_pastes_selects_all_and_switches_back() {
    let rec = Recorder::default();
    let mut h = screen(Platform::Other, &rec);
    let open = |h: &mut Harness<'_, Screen>| {
        let at = h.get_by_role(Role::Terminal).rect().center();
        h.hover_at(at);
        h.event(Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed: true,
            modifiers: Modifiers::NONE,
        });
        h.event(Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed: false,
            modifiers: Modifiers::NONE,
        });
        h.run();
    };
    open(&mut h);
    assert!(
        h.get_by_label("Copy").accesskit_node().is_disabled(),
        "nothing selected"
    );
    for item in ["Paste", "Select all", "Switch to the rich view"] {
        assert!(h.query_by_label(item).is_some(), "{item}");
    }
    // The menu has the keys while it is open.
    let before = h.state().term.inputs();
    h.key_press(Key::ArrowDown);
    h.run();
    assert_eq!(h.state().term.inputs(), before, "the arrow moved the menu");

    h.get_by_label("Select all").click();
    settle(&mut h);
    assert!(h.state().term.has_selection());
    open(&mut h);
    h.get_by_label("Copy").click();
    h.step();
    let copied =
        h.output().platform_output.commands.iter().any(
            |c| matches!(c, egui::OutputCommand::CopyText(t) if t.contains("Welcome to LOW.")),
        );
    assert!(copied, "{:?}", h.output().platform_output.commands);

    open(&mut h);
    h.get_by_label("Paste").click();
    h.step();
    let asked = h
        .output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .is_some_and(|v| {
            v.commands
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::RequestPaste))
        });
    assert!(asked, "the clipboard is asked for");
    // It arrives as one paste.
    h.event(Event::Paste("pasted words".into()));
    settle(&mut h);
    assert!(h.state().term.draft().contains("pasted words"));

    open(&mut h);
    h.state_mut().out.clear();
    h.get_by_label("Switch to the rich view").click();
    h.run();
    assert!(h.state().out.contains(&UiAction::SetView {
        id: SessionId(ON_SCREEN.into()),
        view: ViewMode::Rich,
    }));
    assert!(rec.ops().is_empty(), "{:?}", rec.ops());
}

#[derive(Debug)]
struct Dropped(std::path::PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        Err("not read".into())
    }
}

#[test]
fn files_dropped_on_the_grid_are_pasted_as_mentions() {
    let rec = Recorder::default();
    let mut h = screen(Platform::Other, &rec);
    let at = h.get_by_role(Role::Terminal).rect().center();
    h.hover_at(at);
    h.input_mut().hovered_files = vec![
        egui::HoveredFile {
            path: Some("/projects/demo/src/lexer.rs".into()),
            mime: String::new(),
        },
        egui::HoveredFile {
            path: Some("/tmp/notes.txt".into()),
            mime: String::new(),
        },
    ];
    h.step();
    assert!(h.query_by_label("Drop to mention 2 files").is_some());
    h.input_mut().hovered_files.clear();
    h.input_mut().dropped_files = vec![
        std::sync::Arc::new(Dropped("/projects/demo/src/lexer.rs".into())),
        std::sync::Arc::new(Dropped("/tmp/notes.txt".into())),
    ];
    settle(&mut h);
    assert_eq!(h.state().term.draft(), "@src/lexer.rs @/tmp/notes.txt ");
    assert!(h.query_by_label("Drop to mention 2 files").is_none());
    let shown = h.get_by_role(Role::Terminal).value().unwrap_or_default();
    assert!(shown.contains("@src/lexer.rs @/tmp/notes.txt"), "{shown}");
}

// ---------------------------------------------------------------------------------------
// The app's shell, against a real host whose sessions talk to scripted models

use low_app::effects::Picker;
use low_app::setup::Setup;
use low_app::{Shell, ShellOptions, ShellParts};
use low_core::config::{self, Paths};
use low_core::host::{Host, HostConfig};
use low_core::models::Machine;
use low_core::secrets::{Keys, MemoryKeyStore};
use low_core::setup::Endpoints;
use low_core::wiring::{ModelRequest, Target};
use low_providers::mock::{MockProvider, MockReply};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

struct NoFolder;

impl Picker for NoFolder {
    fn pick_folder(&self) -> Option<PathBuf> {
        None
    }
    fn pick_model_file(&self) -> Option<PathBuf> {
        None
    }
}

fn machine() -> Machine {
    Machine {
        free_mib: 8_000,
        about: "a test machine".into(),
    }
}

/// A temporary LOW_HOME, a host whose sessions get the scripts in order, no keychain and no
/// network (the providers' addresses point at a closed local port).
struct Env {
    home: PathBuf,
    paths: Paths,
    host: Host,
    events: Option<tokio::sync::mpsc::UnboundedReceiver<low_types::AppEvent>>,
    rt: tokio::runtime::Runtime,
}

impl Env {
    fn new(tag: &str, scripts: Vec<Vec<MockReply>>) -> Self {
        let home =
            std::env::temp_dir().join(format!("low-app-termview-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let scripts = Arc::new(Mutex::new(scripts));
        let n = Arc::new(AtomicUsize::new(0));
        let mut hc = HostConfig::new(paths.clone());
        hc.targets = Some(Arc::new(move |_req: &ModelRequest| {
            let i = n.fetch_add(1, Ordering::SeqCst);
            let script = scripts.lock().unwrap().get(i).cloned().unwrap_or_default();
            Ok(Target {
                provider: Arc::new(MockProvider::new(script)),
                model: "demo".into(),
                kind: low_types::ProviderKind::Mock,
                label: "mock/demo".into(),
                thinking: None,
                sampling: Default::default(),
                window: 32_768,
                read_tps: None,
                server: None,
                owned_server: None,
                pricing: None,
            })
        }));
        hc.endpoints = Endpoints::all_at("http://127.0.0.1:9");
        hc.key_store = Some(Arc::new(MemoryKeyStore::new()));
        hc.machine = Some(machine());
        let (host, events) = {
            let _g = rt.enter();
            Host::start(hc)
        };
        config::edit::set_string(&paths, None, "default_model", "mock/demo").unwrap();
        host.reload_config().unwrap();
        Self {
            home,
            paths,
            host,
            events: Some(events),
            rt,
        }
    }

    /// The shell with a new session open in a project folder.
    fn shell_with_session(&mut self) -> Harness<'static, Shell> {
        let folder = self.home.join("project");
        std::fs::create_dir_all(&folder).unwrap();
        let project = self.host.add_project(&folder).unwrap();
        let keys =
            Keys::with_store(&self.paths, Some(Arc::new(MemoryKeyStore::new()))).with_env(|_| None);
        let mut shell = Shell::new(
            AppModel::new(true),
            &SavedState::default(),
            ShellParts {
                host: self.host.clone(),
                host_events: self.events.take().expect("one shell per host"),
                rt: self.rt.handle().clone(),
                setup: Arc::new(Setup::new(self.paths.clone(), keys).with_machine(machine())),
                picker: Arc::new(NoFolder),
                options: ShellOptions {
                    theme: low_view::theme::low_dark(),
                    themes_dir: self.home.join("themes"),
                    prefs: Default::default(),
                    prefs_file: self.home.join("ui.toml"),
                    auto_allowed: false,
                    intro: false,
                },
                state_file: None,
            },
        );
        shell.dispatch(AppAction::Ui(UiAction::NewSession(Some(project.id))));
        let mut h = Harness::builder()
            .with_size(egui::vec2(1400.0, 860.0))
            .with_max_steps(16)
            .build_ui_state(|ui, s: &mut Shell| s.show(ui), shell);
        wait(&mut h, "the session", |h| {
            h.query_by_label("Send").is_some()
        });
        // The inspector opens by itself only once files change.
        if !h
            .state()
            .model()
            .layout
            .shown(low_view::group::Pane::Inspector)
        {
            h.state_mut()
                .dispatch(AppAction::Ui(UiAction::ToggleInspector));
            settle(&mut h);
        }
        h
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        self.rt.block_on(self.host.shutdown());
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// Draw frames until `ready` holds (the host and the sessions answer on other threads).
fn wait(h: &mut Harness<'_, Shell>, what: &str, ready: impl Fn(&Harness<'_, Shell>) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        settle(h);
        if ready(h) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn composer_text(h: &Harness<'_, Shell>) -> Option<String> {
    h.query_by_role(Role::MultilineTextInput)
        .and_then(|n| n.accesskit_node().value())
}

fn grid_text(h: &Harness<'_, Shell>) -> Option<String> {
    h.query_by_role(Role::Terminal).and_then(|n| n.value())
}

fn type_in_composer(h: &mut Harness<'_, Shell>, text: &str) {
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run();
    h.get_by_role(Role::MultilineTextInput).type_text(text);
    h.run();
}

/// `/mode allow-all` in the app's terminal view asks the host: `y` in its confirmation
/// records the project's confirmation there (`HostAllowAll`, installed when the view is
/// built), and the session takes the mode.
#[test]
fn allow_everything_in_the_terminal_view_is_confirmed_through_the_host() {
    let mut env = Env::new("allow-all", Vec::new());
    let mut h = env.shell_with_session();
    let id = h.state().model().active.clone().unwrap();
    let project = h.state().model().current_project().cloned().unwrap();
    assert!(!env.host.allow_all_info(&project).unwrap().acked);
    h.key_press(Key::F2);
    settle(&mut h);
    assert_eq!(view_of(&h), ViewMode::Terminal);
    type_in_grid(&mut h, "/mode allow-all");
    h.key_press(Key::Enter);
    settle(&mut h);
    type_in_grid(&mut h, "y");
    wait(&mut h, "the confirmation", |_| {
        env.host.allow_all_info(&project).unwrap().acked
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while h.state_mut().view(&id).map(|v| v.state.mode) != Some(PermissionMode::AllowAll) {
        assert!(Instant::now() < deadline, "timed out waiting for the mode");
        settle(&mut h);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn type_in_grid(h: &mut Harness<'_, Shell>, text: &str) {
    for c in text.chars() {
        h.event(Event::Text(c.to_string()));
    }
    settle(h);
}

fn view_of(h: &Harness<'_, Shell>) -> ViewMode {
    let m = h.state().model();
    m.view(m.active.as_ref().expect("a session on screen"))
}

fn segment<'h>(h: &'h Harness<'_, Shell>, name: &'h str) -> egui_kittest::Node<'h> {
    h.query_all_by_role_and_label(Role::RadioButton, name)
        .next()
        .unwrap_or_else(|| panic!("the header's {name} segment"))
}

/// The sidebar, the header and the inspector stay while the terminal view is on.
fn frame_is_there(h: &Harness<'_, Shell>) {
    assert!(h.query_by_role(Role::Terminal).is_some(), "the grid");
    assert!(
        h.query_by_role(Role::MultilineTextInput).is_none(),
        "the composer is replaced"
    );
    assert!(
        h.query_by_label("Send").is_none() && h.query_by_label("Stop").is_none(),
        "the dock is replaced"
    );
    segment(h, "Rich");
    assert!(
        h.query_all_by_role_and_label(Role::TabList, "Inspector")
            .next()
            .is_some(),
        "the inspector"
    );
    assert!(
        h.query_all_by_label_contains("New session")
            .next()
            .is_some(),
        "the sidebar"
    );
}

fn context_meter(h: &Harness<'_, Shell>) -> Option<String> {
    h.query_all_by_role_and_label(Role::Meter, low_app::ui::a11y::names::CONTEXT)
        .next()
        .and_then(|n| n.value())
}

/// 12.4 E10: F2 switches the view and back in the middle of a turn, keeping the draft;
/// while the terminal view is on, the inspector's Changes, Plan and Context follow the
/// session, and an approval is answered in the terminal program's own prompt.
#[test]
fn f2_switches_mid_turn_keeping_the_draft_while_the_inspector_follows() {
    let todo = MockReply::tool(
        "call-1",
        "todo",
        serde_json::json!({"todos": [{"text": "Write the notes", "status": "in_progress"}]}),
    );
    let write = MockReply::tool(
        "call-2",
        "write",
        serde_json::json!({"path": "notes.txt", "content": "hello\n"}),
    );
    let mut env = Env::new("f2", vec![vec![todo, write, MockReply::text("written")]]);
    let mut h = env.shell_with_session();
    let id = h.state().model().active.clone().unwrap();
    type_in_composer(&mut h, "plan it and write the notes");
    h.get_by_label("Send").click();
    wait(&mut h, "the approval", |h| {
        h.state().model().status(&id) == SessionStatus::NeedsApproval
    });
    type_in_composer(&mut h, "a draft for later");
    let inspector_tab = |h: &mut Harness<'_, Shell>, tab| {
        h.state_mut()
            .dispatch(AppAction::Ui(UiAction::InspectorTab(tab)));
        settle(h);
    };
    use low_view::app::InspectorTab;
    inspector_tab(&mut h, InspectorTab::Context);
    let meter_before = context_meter(&h).expect("the Context tab's meter");

    // Mid-turn, waiting for the approval: F2.
    h.key_press(Key::F2);
    settle(&mut h);
    assert_eq!(view_of(&h), ViewMode::Terminal);
    frame_is_there(&h);
    assert!(
        h.state().model().status(&id).is_active(),
        "the turn goes on"
    );
    assert!(
        h.get_by_role(Role::Terminal).is_focused(),
        "focus in the grid"
    );
    let shown = grid_text(&h).unwrap();
    assert!(
        shown.contains("a draft for later"),
        "the draft came along:\n{shown}"
    );
    assert!(shown.contains("plan it and write the notes"), "{shown}");
    inspector_tab(&mut h, InspectorTab::Plan);
    assert!(
        h.query_all_by_label_contains("Write the notes")
            .next()
            .is_some(),
        "Plan follows the session"
    );

    // The approval, answered in the terminal program's prompt.
    type_in_grid(&mut h, "y");
    wait(&mut h, "the reply", |h| {
        grid_text(h).is_some_and(|t| t.contains("written"))
            && !h.state().model().status(&id).is_active()
    });
    assert!(
        env.home.join("project/notes.txt").exists(),
        "the file was written"
    );
    inspector_tab(&mut h, InspectorTab::Review);
    assert!(
        h.query_all_by_label_contains("notes.txt").next().is_some(),
        "Changes follows the session"
    );
    inspector_tab(&mut h, InspectorTab::Context);
    let meter_after = context_meter(&h).expect("the Context tab's meter");
    assert_ne!(meter_after, meter_before, "Context follows the session");
    assert_eq!(view_of(&h), ViewMode::Terminal, "still the terminal view");
    assert!(
        !grid_text(&h).unwrap().contains("Allow"),
        "the prompt is gone"
    );

    // F2 again: the rich view, the draft in the composer, the reply in the transcript, no
    // approval card left over.
    h.key_press(Key::F2);
    settle(&mut h);
    assert_eq!(view_of(&h), ViewMode::Rich);
    assert!(h.query_by_role(Role::Terminal).is_none());
    assert_eq!(composer_text(&h).as_deref(), Some("a draft for later"));
    assert!(h.query_all_by_label_contains("written").next().is_some());
    assert!(h.query_by_label("Allow once").is_none());

    // And back once more in the middle of nothing: no frames while idle.
    h.key_press(Key::F2);
    settle(&mut h);
    std::thread::sleep(Duration::from_millis(300));
    settle(&mut h);
    assert_eq!(view_of(&h), ViewMode::Terminal);
    assert_eq!(
        h.output()
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay)
            .unwrap_or(Duration::MAX),
        Duration::MAX,
        "an idle terminal view asks for no frame"
    );
}

/// The header's Rich | Terminal control switches too, mid-turn and with the draft going
/// both ways; ending the terminal program (`/gui`, `/tui`, `/quit`, Ctrl+D or Ctrl+C on an
/// empty prompt) returns to the rich view and keeps the session.
#[test]
fn the_header_control_switches_and_ending_the_terminal_program_returns_to_rich() {
    let write = MockReply::tool(
        "call-1",
        "write",
        serde_json::json!({"path": "a.txt", "content": "a\n"}),
    );
    let mut env = Env::new("header", vec![vec![write, MockReply::text("done")]]);
    let mut h = env.shell_with_session();
    let id = h.state().model().active.clone().unwrap();
    type_in_composer(&mut h, "write a");
    h.get_by_label("Send").click();
    wait(&mut h, "the approval", |h| {
        h.state().model().status(&id) == SessionStatus::NeedsApproval
    });
    type_in_composer(&mut h, "hello");

    segment(&h, "Terminal").click();
    settle(&mut h);
    assert_eq!(view_of(&h), ViewMode::Terminal);
    frame_is_there(&h);
    // An approval waits: the prompt takes `n`, which denies; type the rest after it.
    type_in_grid(&mut h, "n");
    wait(&mut h, "the end of the turn", |h| {
        !h.state().model().status(&id).is_active()
    });
    h.key_press(Key::End);
    type_in_grid(&mut h, " world");
    assert!(grid_text(&h).unwrap().contains("hello world"));
    segment(&h, "Rich").click();
    settle(&mut h);
    assert_eq!(view_of(&h), ViewMode::Rich);
    assert_eq!(composer_text(&h).as_deref(), Some("hello world"));

    let ends: [(&str, &[Event]); 5] = [
        (
            "/gui",
            &[Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        ),
        (
            "/tui",
            &[Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        ),
        (
            "/quit",
            &[Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        ),
        (
            "",
            &[Event::Key {
                key: Key::D,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::CTRL,
            }],
        ),
        (
            "",
            &[Event::Key {
                key: Key::C,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::CTRL,
            }],
        ),
    ];
    // Leave the composer empty, so the prompt is.
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run();
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.key_press(Key::Backspace);
    h.run();
    assert_eq!(composer_text(&h).as_deref(), Some(""));
    for (typed, keys) in ends {
        h.key_press(Key::F2);
        settle(&mut h);
        assert_eq!(view_of(&h), ViewMode::Terminal, "{typed:?}");
        type_in_grid(&mut h, typed);
        for e in keys {
            h.event(e.clone());
        }
        settle(&mut h);
        settle(&mut h);
        assert_eq!(view_of(&h), ViewMode::Rich, "{typed:?} {keys:?}");
        assert!(h.query_by_role(Role::Terminal).is_none());
        assert_eq!(
            h.state().model().active.as_ref(),
            Some(&id),
            "the same session"
        );
        assert_eq!(h.state().view_count(), 1, "still open");
        assert!(h.query_by_label("Send").is_some(), "the composer is back");
    }
}

/// The wheel over the grid scrolls the transcript through `TuiSession::on_scroll` (plan
/// 4.1): following stops, and what is typed in the prompt stays as it was.
#[test]
fn the_wheel_scrolls_the_transcript_and_keeps_the_draft() {
    let rec = Recorder::default();
    let mut h = harness(&rec);
    h.run_ok();
    for i in 0..60 {
        h.state_mut().apply(&low_types::Event::Notice {
            level: low_types::Level::Info,
            text: format!("line {i}"),
        });
    }
    h.state_mut().set_draft("half a thought");
    h.run_ok();
    assert!(h.state().session().transcript_view().following);
    h.hover_at(egui::pos2(300.0, 200.0));
    for _ in 0..3 {
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 3.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Default::default(),
        });
        h.step();
    }
    h.run_ok();
    assert!(!h.state().session().transcript_view().following);
    assert_eq!(h.state().draft(), "half a thought");
}
