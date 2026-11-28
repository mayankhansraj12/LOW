//! The parity outlines (ui-spec.md 12.4, X1): each of the six mockup screens, built from
//! the state `low_view::fixtures` holds, drawn by the egui app and read back from its
//! accessibility tree as `low_view::outline` lines, equals the egui lines of
//! `tests/fixtures/ui/outline-<screen>.txt`. Run with
//! `cargo test -p low-app --no-default-features --test outline`; with `LOW_OUTLINE=print`
//! each screen's egui outline is printed as well.
//!
//! The canonical roles of [`low_view::outline::ROLES`] from AccessKit's: a button with a
//! popup is a `menu-button`, a button with a pressed state a `toggle`; elements without a
//! canonical role or without a name (layout containers) are left out and their children
//! take their place.

use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::NodeT;
use low_app::ui::UiCache;
use low_app::ui::frame::OnScreen;
use low_app::ui::inspector::{InspectorAction, InspectorUi};
use low_app::{GuiOptions, OpSink, SessionUi};
use low_types::{ContextMeter, ModelRef, Op, PermissionMode, Snapshot};
use low_view::AppState;
use low_view::app::AppModel;
use low_view::fixtures::{self, Screen};
use low_view::outline::{self, Platform};

struct Discard;

impl OpSink for Discard {
    fn send(&self, _op: Op) {}
}

/// A screen as the shell draws it: the model, the screens' cache, and the session on
/// screen with its inspector.
struct App {
    model: AppModel,
    cache: UiCache,
    session: Option<(SessionUi, InspectorUi)>,
    actions: Vec<InspectorAction>,
}

fn snapshot(state: &AppState) -> Snapshot {
    Snapshot {
        session: state.session.clone(),
        items: Vec::new(),
        live: None,
        pending: Vec::new(),
        meter: ContextMeter::default(),
        todos: Vec::new(),
        changes: Vec::new(),
        pins: Vec::new(),
        queued: Vec::new(),
        mode: PermissionMode::Ask,
        model: ModelRef::new("local", "granite-4.2-3b"),
        reasoning: None,
        reasoning_control: None,
        stats: Default::default(),
        server: None,
        busy: false,
        problem: None,
        place: None,
    }
}

/// The session view of a screen's session state.
fn session_ui(state: AppState) -> SessionUi {
    let dir = std::env::temp_dir().join(format!("low-app-outline-{}", std::process::id()));
    let mut ui = SessionUi::new(
        &snapshot(&state),
        Box::new(Discard),
        GuiOptions {
            theme: low_view::theme::low_dark(),
            themes_dir: dir.join("themes"),
            prefs: Default::default(),
            prefs_file: dir.join("ui.toml"),
            auto_allowed: false,
        },
    );
    ui.set_embedded(true);
    ui.state = state;
    ui
}

fn harness(screen: Screen) -> Harness<'static, App> {
    let st = fixtures::screen(screen);
    let app = App {
        model: st.model,
        cache: UiCache::default(),
        session: st.session.map(|s| (session_ui(s), InspectorUi::default())),
        actions: Vec::new(),
    };
    let mut h = Harness::builder()
        // The mockups' window (ui-spec.md 4.4).
        .with_size(vec2(1280.0, 800.0))
        .with_max_steps(20)
        .build_ui_state(
            |ui, app: &mut App| {
                let App {
                    model,
                    cache,
                    session,
                    actions,
                } = app;
                let on = session.as_mut().map(|(view, inspector)| OnScreen {
                    view,
                    term: None,
                    inspector,
                    actions,
                    server_log: None,
                });
                let _ = low_app::ui::frame(ui, model, cache, on);
                low_app::ui::end_frame(ui.ctx());
            },
            app,
        );
    h.run_ok();
    h
}

/// An AccessKit node's canonical role, when it has one.
fn role_of<'t>(n: &impl NodeT<'t>) -> Option<&'static str> {
    let a = n.accesskit_node();
    Some(match a.role() {
        Role::Button | Role::Link | Role::MenuItem => {
            if a.has_popup().is_some() {
                "menu-button"
            } else if a.toggled().is_some() {
                "toggle"
            } else {
                "button"
            }
        }
        Role::Switch => "toggle",
        Role::CheckBox => "checkbox",
        Role::RadioGroup => "radio-group",
        Role::RadioButton | Role::MenuItemRadio => "radio",
        Role::TextInput | Role::SearchInput | Role::MultilineTextInput => "text-field",
        Role::Terminal | Role::Document => "text-area",
        Role::List | Role::ListBox | Role::Log | Role::Tree => "list",
        Role::Row | Role::TreeItem => "row",
        Role::ListItem | Role::ListBoxOption => "item",
        Role::Heading => "heading",
        Role::Label => "text",
        Role::TabList => "tab-list",
        Role::Tab => "tab",
        Role::TabPanel => "tab-panel",
        Role::ProgressIndicator | Role::Meter => "progress",
        Role::Splitter => "splitter",
        Role::Group => "group",
        Role::Dialog | Role::AlertDialog => "dialog",
        Role::Status => "status",
        Role::Alert => "alert",
        Role::Image => "image",
        _ => return None,
    })
}

/// Its name: the label, or a text's words.
fn name_of<'t>(n: &impl NodeT<'t>) -> String {
    let a = n.accesskit_node();
    let label = a.label().unwrap_or_default();
    let name = if label.trim().is_empty() && a.role() == Role::Label {
        a.value().unwrap_or_default()
    } else {
        label
    };
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn walk<'t, N: NodeT<'t> + 't>(n: &N, depth: usize, out: &mut Vec<String>) {
    let a = n.accesskit_node();
    if a.is_hidden() {
        return;
    }
    let name = name_of(n);
    let shown = role_of(n).filter(|_| !name.is_empty());
    let below = match shown {
        Some(role) => {
            out.push(format!("{}{role} {name}", "  ".repeat(depth)));
            depth + 1
        }
        None => depth,
    };
    // A text's words are its name: nothing inside it is read apart.
    if shown == Some("text") {
        return;
    }
    for c in n.children() {
        walk(&c, below, out);
    }
}

/// The egui app's outline of what the harness shows.
fn egui_outline(h: &Harness<'static, App>) -> String {
    let mut out = Vec::new();
    walk(&h.root(), 0, &mut out);
    out.join("\n")
}

fn fixture(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/ui")
        .join(format!("outline-{name}.txt"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The first line where two outlines part, for the failure message.
fn first_difference(want: &str, got: &str) -> String {
    let (w, g): (Vec<&str>, Vec<&str>) = (want.lines().collect(), got.lines().collect());
    let i = w.iter().zip(&g).take_while(|(a, b)| a == b).count();
    format!(
        "line {}: expected {:?}, the app has {:?}",
        i + 1,
        w.get(i).copied().unwrap_or("(the end)"),
        g.get(i).copied().unwrap_or("(the end)")
    )
}

fn check(screen: Screen) {
    let h = harness(screen);
    let got = egui_outline(&h);
    if std::env::var("LOW_OUTLINE").as_deref() == Ok("print") {
        eprintln!("--- {} (egui)\n{got}\n", screen.name());
    }
    // What the app prints reads as an outline: canonical roles and names.
    if let Err(e) = outline::parse(&got) {
        panic!(
            "{}: the egui outline does not read: {e}\n{got}",
            screen.name()
        );
    }
    let lines = outline::parse(&fixture(screen.name()))
        .unwrap_or_else(|e| panic!("outline-{}.txt: {e}", screen.name()));
    if lines.is_empty() {
        // Seam S4: the fixture is filled in by the parity work (plan 2.8, FIX).
        eprintln!(
            "outline-{}.txt is empty: nothing to compare yet",
            screen.name()
        );
        return;
    }
    let want = outline::for_platform(&lines, Platform::Egui);
    assert!(
        want == got,
        "{}: the egui outline differs from outline-{}.txt at {}\n--- the app's\n{got}",
        screen.name(),
        screen.name(),
        first_difference(&want, &got)
    );
}

#[test]
fn the_workspace_outline() {
    check(Screen::Workspace);
}

#[test]
fn the_terminal_outline() {
    check(Screen::Terminal);
}

#[test]
fn the_onboarding_outline() {
    check(Screen::Onboarding);
}

#[test]
fn the_settings_providers_outline() {
    check(Screen::SettingsProviders);
}

#[test]
fn the_models_outline() {
    check(Screen::Models);
}

#[test]
fn the_palette_outline() {
    check(Screen::Palette);
}

#[test]
fn roles_map_to_the_canonical_set() {
    for (role, _) in outline::ROLES {
        assert!(outline::is_role(role));
    }
    // The tree read back from a screen nests and names its lines.
    let got = egui_outline(&harness(Screen::Workspace));
    assert!(got.lines().any(|l| l == "button New session"), "{got}");
}
