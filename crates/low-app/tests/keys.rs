//! `[keys]` in config.toml is the one source of key bindings: the same table gives the app
//! and the terminal interface their keys, and Settings › Keybindings writes it in place
//! (comments kept) through the real host. "Default" effort leaves the file the same way.

use low_app::effects::{Executor, NoPicker};
use low_app::setup::Setup;
use low_core::config::Paths;
use low_core::host::{Host, HostConfig};
use low_core::secrets::{Keys, MemoryKeyStore};
use low_tui::{KeyCode, KeyEvent, KeyModifiers, OpSender, TuiOptions, TuiSession};
use low_types::{
    ContextMeter, ModelRef, Op, PermissionMode, SessionId, SessionInfo, SessionStats, Snapshot,
};
use low_view::app::settings::SettingsAction;
use low_view::app::{AppAction, AppModel, Effect, UiAction};
use low_view::keymap::{Action, Chord, Keymap, Platform};
use serde_json::Value;
use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

const MINE: &str = "# my settings\n\
default_effort = \"high\" # think hard\n\
\n\
[keys]\n\
# Reasoning on Ctrl+R, as in my editor.\n\
\"reasoning.toggle\" = \"ctrl+r\"\n";

fn snapshot() -> Snapshot {
    Snapshot {
        processes: Vec::new(),
        agents_off: None,
        agents: Vec::new(),
        inputs: None,
        profile: None,
        vision: None,
        session: SessionInfo {
            id: SessionId("k".into()),
            cwd: "/work/app".into(),
            title: None,
            created: "now".into(),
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
        model: ModelRef::new("local", "bonsai"),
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

#[derive(Default)]
struct Sent(RefCell<Vec<Op>>);

impl OpSender for Sent {
    fn send(&self, op: Op) {
        self.0.borrow_mut().push(op);
    }
}

/// The terminal interface with the keys of config.toml, as `low` starts it.
fn tui(paths: &Paths, home: &std::path::Path) -> TuiSession {
    let mut t = TuiSession::new(
        &snapshot(),
        TuiOptions {
            theme: low_view::theme::low_dark(),
            themes_dir: paths.themes_dir(),
            prefs: Default::default(),
            prefs_file: home.join("ui-test.toml"),
            auto_allowed: false,
            gui_available: false,
            intro: false,
        },
    );
    t.configure(paths, home);
    t
}

fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

#[test]
fn one_keys_table_gives_the_app_and_the_terminal_their_keys_and_settings_writes_it() {
    let home = std::env::temp_dir().join(format!("low-app-keys-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let h = home.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    std::fs::create_dir_all(&paths.config).unwrap();
    std::fs::write(paths.config_file(), MINE).unwrap();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let store = Arc::new(MemoryKeyStore::new());
    let mut hc = HostConfig::new(paths.clone());
    hc.key_store = Some(store.clone());
    hc.endpoints = low_core::setup::Endpoints::all_at("http://127.0.0.1:9");
    let (host, _events) = {
        let _g = rt.enter();
        Host::start(hc)
    };
    let keys = Keys::with_store(&paths, Some(store)).with_env(|_| None);
    let setup = Arc::new(Setup::new(paths.clone(), keys));
    let (bus, inbox) = low_app::bus::Bus::new();
    let exec = Executor::new(
        host.clone(),
        rt.handle().clone(),
        bus,
        setup,
        Arc::new(NoPicker),
    );
    let ctx = egui::Context::default();
    let run = |m: &mut AppModel, fx: Vec<Effect>| {
        for e in fx {
            if let Some(o) = exec.run(e, &ctx) {
                m.apply(AppAction::Done(o));
            }
        }
    };
    let wait = |m: &mut AppModel, done: &dyn Fn(&AppModel) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(m) {
            assert!(Instant::now() < deadline, "timed out");
            if let Ok(low_app::bus::Inbound::Action(a)) =
                inbox.recv_timeout(Duration::from_millis(50))
            {
                m.apply(a);
            }
        }
    };
    let settings = |m: &mut AppModel, a: SettingsAction| {
        let fx = m.apply(AppAction::Ui(UiAction::Settings(a)));
        run(m, fx);
        wait(m, &|m| m.settings.pending() == 0);
    };
    let chord = |c: &str| Chord::parse(c).unwrap();

    // The app: Settings reads config.toml, and the keymap follows `[keys]`.
    let mut m = AppModel::new(true);
    m.keymap = Keymap::new(Platform::current());
    let fx = m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Open(
        None,
    ))));
    run(&mut m, fx);
    wait(&mut m, &|m| m.settings.loaded);
    assert_eq!(
        m.keymap.action(chord("ctrl+r")),
        Some(Action::ToggleReasoning)
    );
    assert_eq!(m.keymap.action(chord("ctrl+t")), None);

    // The terminal interface: the same table.
    let mut t = tui(&paths, &home);
    let sent = Sent::default();
    t.on_key(ctrl('t'), &sent);
    assert!(!t.state().show_thinking, "Ctrl+T is no longer the key");
    t.on_key(ctrl('r'), &sent);
    assert!(t.state().show_thinking, "Ctrl+R is");

    // Settings › Keybindings: Ctrl+O stops being the last tool's key and becomes the
    // reasoning's. Written in place, read back by the host and by the terminal interface.
    settings(
        &mut m,
        SettingsAction::Capture {
            action: Action::ToggleReasoning,
            chord: Some(chord("ctrl+o")),
        },
    );
    settings(&mut m, SettingsAction::ReplaceShortcut);
    assert_eq!(m.settings.error, None);
    let text = std::fs::read_to_string(paths.config_file()).unwrap();
    assert!(
        text.contains(
            "# Reasoning on Ctrl+R, as in my editor.\n\"reasoning.toggle\" = \"ctrl+o\"\n"
        ),
        "{text}"
    );
    assert!(text.contains("\"tool.toggle_last\" = []"), "{text}");
    assert!(text.starts_with("# my settings\n"), "{text}");
    assert_eq!(host.config().keys["reasoning.toggle"].chords(), ["ctrl+o"]);
    let mut t = tui(&paths, &home);
    t.on_key(ctrl('o'), &sent);
    assert!(
        t.state().show_thinking,
        "the terminal interface has the new key"
    );

    // Reset: the entry leaves `[keys]`.
    settings(
        &mut m,
        SettingsAction::ResetShortcut(Action::ToggleReasoning),
    );
    assert!(!host.config().keys.contains_key("reasoning.toggle"));
    // "Default" effort: the key leaves config.toml, its neighbours kept.
    settings(
        &mut m,
        SettingsAction::Set {
            key: "default_effort".into(),
            value: Value::Null,
        },
    );
    assert_eq!(m.settings.error, None);
    let text = std::fs::read_to_string(paths.config_file()).unwrap();
    assert!(!text.contains("default_effort"), "{text}");
    assert!(text.contains("# my settings\n"), "{text}");
    assert_eq!(host.config().default_effort, None);

    rt.block_on(host.shutdown());
    let _ = std::fs::remove_dir_all(&home);
}
