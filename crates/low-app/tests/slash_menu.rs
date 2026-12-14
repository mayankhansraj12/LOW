//! The composer's command menu (ui-spec.md 5.17) as the terminal and the Mac app have it:
//! `/` opens it at once, typing filters, Enter on a command typed in full runs it, a name
//! no command has is said on the status line, Enter keeps it, and Tab lists every command.
//!
//! The captures (`egui-menu-*.png`) are drawn by the ignored test:
//! `LOW_SCREENS_DIR=<dir> cargo test -p low-app --no-default-features --test slash_menu -- --ignored`

use egui::accesskit::Role;
use egui::{Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::OpSink;
use low_app::ui::session::completion::CommandItem;
use low_app::ui::session::composer::{self, ComposerProps, DockAction};
use low_app::ui::session::pickers::Place;
use low_app::ui::theme::{self, Look};
use low_types::{
    ContextMeter, ModelRef, Op, PermissionMode, SessionId, SessionInfo, SessionStats, Snapshot,
};
use low_view::AppState;
use low_view::slash;

struct Sink;

impl OpSink for Sink {
    fn send(&self, _: Op) {}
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
            id: SessionId("menu-test".into()),
            cwd: "/projects/demo".into(),
            title: None,
            created: "2026-12-01T10:00:00Z".into(),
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
        model: ModelRef::new("anthropic", "claude-opus-5-5"),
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

struct Session {
    state: AppState,
    draft: String,
    dock: Vec<DockAction>,
    commands: Vec<CommandItem>,
}

impl Session {
    fn submitted(&self) -> Vec<String> {
        self.dock
            .iter()
            .filter_map(|a| match a {
                DockAction::Submit(t) => Some(t.clone()),
                _ => None,
            })
            .collect()
    }
}

fn draw(ui: &mut egui::Ui, s: &mut Session) {
    let Session {
        state,
        draft,
        dock,
        commands,
    } = s;
    egui::Panel::bottom("dock").show(ui, |ui| {
        let mut props = ComposerProps::new(state);
        props.place = Place::Cloud;
        props.commands = commands;
        props.chat_height = 700.0;
        composer::dock(ui, draft, &props, &Sink, dock);
    });
    egui::CentralPanel::default().show(ui, |_| {});
}

fn harness() -> Harness<'static, Session> {
    let look = Look::new(&low_view::theme::low_dark());
    let s = Session {
        state: AppState::new(&snapshot(), false),
        draft: String::new(),
        dock: Vec::new(),
        commands: vec![CommandItem::new("/review", "<file>", "review the diff")],
    };
    let mut h = Harness::builder()
        .with_size(vec2(900.0, 700.0))
        .with_max_steps(40)
        .with_context_setup(move |ctx| theme::apply(ctx, look))
        .build_ui_state(draw, s);
    h.run();
    h.get_by_role_and_label(Role::MultilineTextInput, "Message")
        .focus();
    h.run();
    h
}

fn type_in(h: &mut Harness<'_, Session>, s: &str) {
    h.get_by_role_and_label(Role::MultilineTextInput, "Message")
        .type_text(s);
    h.run();
}

fn press(h: &mut Harness<'_, Session>, key: Key) {
    h.key_press_modifiers(Modifiers::NONE, key);
    h.run();
}

fn options(h: &Harness<'_, Session>) -> Vec<String> {
    h.query_all_by_role(Role::ListBoxOption)
        .filter_map(|n| n.accesskit_node().label())
        .collect()
}

fn status(h: &Harness<'_, Session>) -> String {
    h.get_by_role(Role::Status)
        .accesskit_node()
        .label()
        .unwrap_or_default()
}

#[test]
fn a_slash_opens_every_command_and_enter_runs_one_typed_in_full() {
    let mut h = harness();
    type_in(&mut h, "/");
    let all = options(&h);
    assert_eq!(all.first().map(String::as_str), Some("/help"));
    assert_eq!(all.last().map(String::as_str), Some("/review"));
    assert_eq!(all.len(), 28);
    // Enter on a name typed in part puts the command in; on one typed in full, sends it.
    type_in(&mut h, "mod");
    press(&mut h, Key::Enter);
    assert_eq!(h.state().draft, "/mode ");
    assert!(h.state().submitted().is_empty());
    h.state_mut().draft.clear();
    h.run();
    type_in(&mut h, "/compact");
    press(&mut h, Key::Enter);
    assert_eq!(h.state().submitted(), ["/compact"]);
    assert_eq!(h.state().draft, "");
}

#[test]
fn a_command_no_one_has_is_said_and_enter_keeps_it() {
    let mut h = harness();
    type_in(&mut h, "/xyz");
    assert_eq!(options(&h), [slash::NO_MATCH]);
    assert_eq!(status(&h), slash::unknown_hint("/xyz"));
    press(&mut h, Key::Enter);
    assert!(h.state().submitted().is_empty());
    assert_eq!(h.state().draft, "/xyz");
    assert_eq!(status(&h), slash::unknown_note("/xyz"));
    // Tab lists every command; the choice takes the name's place.
    press(&mut h, Key::Tab);
    assert_eq!(options(&h).len(), 28);
    press(&mut h, Key::ArrowDown);
    press(&mut h, Key::Enter);
    assert_eq!(h.state().draft, "/mode ");
    // With arguments, the caret after them: Tab lists them too and keeps the arguments.
    h.state_mut().draft.clear();
    h.run();
    type_in(&mut h, "/xyz now");
    assert!(options(&h).is_empty());
    assert_eq!(status(&h), slash::unknown_hint("/xyz"));
    press(&mut h, Key::Enter);
    assert!(h.state().submitted().is_empty());
    press(&mut h, Key::Tab);
    assert_eq!(options(&h).len(), 28);
    press(&mut h, Key::Enter);
    assert_eq!(h.state().draft, "/help now");
    // `//` is text.
    h.state_mut().draft.clear();
    h.run();
    type_in(&mut h, "//xyz");
    press(&mut h, Key::Enter);
    assert_eq!(h.state().submitted(), ["//xyz"]);
}

#[test]
fn an_alias_or_a_users_command_is_known() {
    let mut h = harness();
    type_in(&mut h, "/ask");
    assert!(options(&h).is_empty(), "no menu for an alias");
    assert!(!status(&h).contains("No command"));
    press(&mut h, Key::Enter);
    assert_eq!(h.state().submitted(), ["/ask"]);
    type_in(&mut h, "/review src/lib.rs");
    assert!(!status(&h).contains("No command"));
    press(&mut h, Key::Enter);
    assert_eq!(h.state().submitted(), ["/ask", "/review src/lib.rs"]);
}

/// The captures for the report: the menu on `/`, filtered, and an unknown command.
#[test]
#[ignore = "draws captures: needs a GPU, writes PNGs"]
fn the_menu_is_drawn_to_png() {
    let dir = std::path::PathBuf::from(
        std::env::var("LOW_SCREENS_DIR").unwrap_or_else(|_| "target/screens".into()),
    );
    std::fs::create_dir_all(&dir).unwrap();
    let shot = |h: &mut Harness<'_, Session>, name: &str| {
        for _ in 0..4 {
            h.run();
        }
        let image = h.render().unwrap_or_else(|e| panic!("{name}: {e}"));
        image
            .save(dir.join(format!("egui-menu-{name}.png")))
            .unwrap();
    };
    let mut h = harness();
    type_in(&mut h, "/");
    shot(&mut h, "slash");
    type_in(&mut h, "co");
    shot(&mut h, "filter");
    h.state_mut().draft.clear();
    h.run();
    type_in(&mut h, "/xyz");
    shot(&mut h, "unknown");
    press(&mut h, Key::Enter);
    shot(&mut h, "unknown-enter");
    h.state_mut().draft.clear();
    h.run();
    type_in(&mut h, "/compact now");
    shot(&mut h, "known");
}
