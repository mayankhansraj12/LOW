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
use low_app::TerminalView;
use low_app::term::TuiOptions;
use low_app::ui::UiCache;
use low_app::ui::frame::OnScreen;
use low_app::ui::inspector::{InspectorAction, InspectorUi};
use low_app::{GuiOptions, OpSink, SessionUi};
use low_types::{ContextMeter, ModelRef, Op, PermissionMode, Snapshot};
use low_view::AppState;
use low_view::app::{AppAction, AppModel, PaletteAction, UiAction, ViewMode};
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
    session: Option<(SessionUi, InspectorUi, Option<TerminalView>)>,
    actions: Vec<InspectorAction>,
}

fn snapshot(state: &AppState) -> Snapshot {
    Snapshot {
        agents: Vec::new(),
        inputs: None,
        profile: None,
        vision: None,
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
        auto_allowed: None,
        modes: Vec::new(),
        billing: None,
        price: None,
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

fn terminal_view(state: AppState) -> TerminalView {
    let dir = std::env::temp_dir().join(format!("low-app-outline-{}", std::process::id()));
    TerminalView::from_state(
        state,
        TuiOptions {
            theme: low_view::theme::low_dark(),
            themes_dir: dir.join("themes"),
            prefs: Default::default(),
            prefs_file: dir.join("ui.toml"),
            auto_allowed: false,
            gui_available: true,
            intro: false,
        },
        Box::new(Discard),
    )
}

fn harness(screen: Screen) -> Harness<'static, App> {
    let st = fixtures::screen(screen);
    // The terminal view, while the session shows in it (as the shell keeps one).
    let terminal = st
        .model
        .active
        .as_ref()
        .is_some_and(|id| st.model.view(id) == ViewMode::Terminal);
    let app = App {
        model: st.model,
        cache: UiCache::default(),
        session: st.session.map(|s| {
            let term = terminal.then(|| terminal_view(s.clone()));
            let mut ui = session_ui(s);
            // The attach screen's tray: a pasted image, and a PDF that waits for a choice.
            if screen == Screen::Attach {
                ui.set_tray(fixtures::attach_tray());
            }
            (ui, InspectorUi::default(), term)
        }),
        actions: Vec::new(),
    };
    let mut h = Harness::builder()
        // The window the mockup draws.
        .with_size({
            let (w, h) = screen.size();
            vec2(w, h)
        })
        .with_max_steps(20)
        .build_ui_state(
            |ui, app: &mut App| {
                let App {
                    model,
                    cache,
                    session,
                    actions,
                } = app;
                let on = session.as_mut().map(|(view, inspector, term)| OnScreen {
                    view,
                    term: term.as_mut(),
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

/// The fit chips (8.3): the one plain text the outlines list.
const FIT_WORDS: [&str; 4] = ["Fits", "Tight", "Too big", "Unknown"];

/// What an outline lists of a node, by the rules of the fixtures' header (ui-spec.md
/// 12.4): the controls and the elements of 8.3, headings, and groups; plain text only for
/// the fit chips. `None`: left out (its children may be listed in its place).
fn listed<'t>(n: &impl NodeT<'t>) -> Option<(&'static str, String)> {
    let a = n.accesskit_node();
    let mut role = role_of(n)?;
    let name = name_of(n);
    if name.is_empty() {
        return None;
    }
    match role {
        "text" if !FIT_WORDS.contains(&name.as_str()) => return None,
        // A read-only text field is a text area (the diff view).
        "text-field" if a.is_read_only() => role = "text-area",
        _ => {}
    }
    Some((role, name))
}

/// Whether what is inside an element is listed under it: lists, radio groups, tab lists,
/// tab panels, groups and dialogs nest their content; the rest are read as one.
fn nests(role: &str) -> bool {
    matches!(
        role,
        "list" | "radio-group" | "tab-list" | "tab-panel" | "group" | "dialog"
    )
}

fn walk<'t, N: NodeT<'t> + 't>(n: &N, depth: usize, out: &mut Vec<String>) {
    let a = n.accesskit_node();
    if a.is_hidden() {
        return;
    }
    let below = match listed(n) {
        Some((role, name)) => {
            out.push(format!("{}{role} {name}", "  ".repeat(depth)));
            if role == "item" {
                // A message's own groups nest in its item (a message's files, plan 7.14);
                // what its prose holds (links, references) is not listed.
                for g in n
                    .children_recursive()
                    .filter(|c| listed(c).is_some_and(|(r, _)| r == "group"))
                {
                    walk(&g, depth + 1, out);
                }
                return;
            }
            if !nests(role) {
                return;
            }
            depth + 1
        }
        None => depth,
    };
    for c in n.children() {
        walk(&c, below, out);
    }
}

/// The first modal dialog under `n`, in tree order.
fn dialog<'t, N: NodeT<'t> + 't>(n: &N) -> Option<N> {
    n.children_recursive()
        .find(|c| matches!(c.accesskit_node().role(), Role::Dialog | Role::AlertDialog))
}

/// The egui app's outline of what the harness shows: while a modal dialog is open, the
/// dialog alone.
fn egui_outline(h: &Harness<'static, App>) -> String {
    let mut out = Vec::new();
    match dialog(&h.root()) {
        Some(d) => walk(&d, 0, &mut out),
        None => walk(&h.root(), 0, &mut out),
    }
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

/// An outline under construction (`outline-paused.txt`) is compared only with
/// `LOW_OUTLINE_ALL=1`.
fn skipped(name: &str) -> bool {
    let skip = outline::paused(name);
    if skip {
        eprintln!("outline-{name}.txt is paused (outline-paused.txt); LOW_OUTLINE_ALL=1 checks it");
    }
    skip
}

fn check(screen: Screen) {
    if skipped(screen.name()) {
        return;
    }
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
    // The Review tab's contents are outline-review.txt's (`the_review_tab_outline`).
    let got = outline::without_subtree(&got, outline::REVIEW_PANEL);
    assert!(
        want == got,
        "{}: the egui outline differs from outline-{}.txt at {}\n--- the app's\n{got}",
        screen.name(),
        screen.name(),
        first_difference(&want, &got)
    );
}

/// The transcript as steps (ui-spec.md 5.20) and the brand row.
#[test]
fn the_workspace_outline() {
    check(Screen::Workspace);
}

#[test]
fn the_terminal_outline() {
    check(Screen::Terminal);
}

/// The workspace screen with the inspector on Plan (frontier S3): the `tab-panel Plan`
/// subtree equals `outline-plan.txt`.
#[test]
fn the_plan_tab_outline() {
    if skipped("plan") {
        return;
    }
    let mut h = harness(Screen::Workspace);
    // Saving the window state is the shell's; nothing else comes of it.
    let _ = low_view::app::reduce(
        &mut h.state_mut().model,
        AppAction::Ui(UiAction::InspectorTab(low_view::app::InspectorTab::Plan)),
    );
    h.run_ok();
    let panel = h
        .root()
        .children_recursive()
        .find(|n| {
            n.accesskit_node().role() == Role::TabPanel
                && n.accesskit_node().label().as_deref() == Some("Plan")
        })
        .expect("the Plan tab panel");
    let mut out = Vec::new();
    walk(&panel, 0, &mut out);
    let got = out.join("\n");
    if std::env::var("LOW_OUTLINE").as_deref() == Ok("print") {
        eprintln!("--- plan (egui)\n{got}\n");
    }
    let lines = outline::parse(&fixture("plan")).expect("outline-plan.txt");
    let want = outline::for_platform(&lines, Platform::Egui);
    assert!(
        want == got,
        "the Plan tab differs from outline-plan.txt at {}\n--- the app's\n{got}",
        first_difference(&want, &got)
    );
}

/// The workspace screen's Review tab panel equals `outline-review.txt` (the design pass,
/// wave D1). REVIEW-EGUI takes the `ignore` off when its Review tab is redone.
#[test]
fn the_review_tab_outline() {
    if skipped("review") {
        return;
    }
    let mut h = harness(Screen::Workspace);
    h.run_ok();
    let got = outline::subtree(&egui_outline(&h), outline::REVIEW_PANEL);
    if std::env::var("LOW_OUTLINE").as_deref() == Ok("print") {
        eprintln!("--- review (egui)\n{got}\n");
    }
    let lines = outline::parse(&fixture("review")).expect("outline-review.txt");
    let want = outline::for_platform(&lines, Platform::Egui);
    assert!(
        want == got,
        "the Review tab differs from outline-review.txt at {}\n--- the app's\n{got}",
        first_difference(&want, &got)
    );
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

/// Attached files (plan-attachments 7.14): paused in `outline-paused.txt` until the dock
/// and transcript lanes draw the tray, the choice row and the group above the bubble.
#[test]
fn the_attach_outline() {
    check(Screen::Attach);
}

/// The palette's groups and rows, as the egui palette shows them on the palette screen for
/// each query of `tests/fixtures/ui/palette.json` (ui-spec.md 12.4, E9): group heads and
/// rows in order, each row's title and subtitle.
#[test]
fn the_palette_shows_what_palette_json_lists() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/ui/palette.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let doc: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut h = harness(Screen::Palette);
    for q in doc["queries"].as_array().unwrap() {
        let query = q["query"].as_str().unwrap();
        let fx = low_view::app::reduce(
            &mut h.state_mut().model,
            AppAction::Ui(UiAction::Palette(PaletteAction::Query(query.into()))),
        );
        assert!(fx.is_empty(), "{query:?}: {fx:?}");
        h.run_ok();
        let want: Vec<serde_json::Value> = q["groups"].as_array().unwrap().clone();
        let got = palette_groups(&h);
        assert_eq!(
            serde_json::Value::Array(got.clone()),
            serde_json::Value::Array(want),
            "{query:?}: the egui palette shows {got:#?}"
        );
    }
}

/// The groups of the palette's Results list: a heading starts one, its items are its rows.
fn palette_groups(h: &Harness<'static, App>) -> Vec<serde_json::Value> {
    use egui_kittest::kittest::Queryable;
    let results = h.get_by_role_and_label(Role::ListBox, "Results");
    let mut groups: Vec<serde_json::Value> = Vec::new();
    for n in results.children_recursive() {
        let a = n.accesskit_node();
        match a.role() {
            Role::Heading => groups.push(serde_json::json!({
                "group": a.label().unwrap_or_default(),
                "rows": [],
            })),
            Role::ListItem | Role::ListBoxOption => {
                let mut row = serde_json::json!({"title": a.label().unwrap_or_default()});
                if let Some(s) = a
                    .description()
                    .or_else(|| a.value())
                    .filter(|s| !s.is_empty())
                {
                    row["subtitle"] = s.into();
                }
                if let Some(g) = groups.last_mut() {
                    g["rows"].as_array_mut().unwrap().push(row);
                }
            }
            _ => {}
        }
    }
    groups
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

/// The workspace as the shell draws it hands the Review tab what the user noted: a hunk
/// kept through the reducer shows in the tab's summary, and review mode shows pressed.
#[test]
fn the_frame_gives_review_its_kept_hunks_and_mode() {
    use low_view::app::review::{ReviewAction, hunks};
    let mut h = harness(Screen::Workspace);
    let (session, diff) = {
        let (view, _, _) = h.state().session.as_ref().expect("a session");
        let d = view.state.diff.clone().expect("the workspace shows a diff");
        (view.state.session.id.clone(), d)
    };
    let all = hunks(&diff.unified);
    assert!(!all.is_empty());
    let said = |h: &Harness<'static, App>, text: &str| {
        h.root().children_recursive().any(|n| {
            let a = n.accesskit_node();
            a.label().is_some_and(|l| l.contains(text))
                || a.value().is_some_and(|v| v.contains(text))
        })
    };
    let before = low_view::app::review::summary(0, all.len(), 0);
    assert!(said(&h, &before), "{before}");
    let model = &mut h.state_mut().model;
    let _ = low_view::app::reduce(
        model,
        AppAction::Ui(UiAction::Review(ReviewAction::Keep {
            session: session.clone(),
            hunks: vec![(diff.path.clone(), all[0].key.clone())],
        })),
    );
    let _ = low_view::app::reduce(
        model,
        AppAction::Ui(UiAction::Review(ReviewAction::Mode(true))),
    );
    h.run_ok();
    let after = low_view::app::review::summary(1, all.len(), 0);
    assert!(said(&h, &after), "the kept hunk reaches the tab: {after}");
    let mode = h
        .root()
        .children_recursive()
        .find(|n| n.accesskit_node().label().as_deref() == Some("Review mode"))
        .expect("the Review mode toggle");
    assert_eq!(
        mode.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    // Review mode takes the chat area's width: the conversation gives way, and a hunk's
    // lines are wide enough to be side by side.
    let panel_w = |h: &Harness<'static, App>| {
        h.root()
            .children_recursive()
            .find(|n| {
                n.accesskit_node()
                    .label()
                    .is_some_and(|l| l.starts_with("Diff of "))
            })
            .and_then(|n| n.accesskit_node().raw_bounds())
            .map_or(0.0, |b| b.width())
    };
    let conversation = |h: &Harness<'static, App>| {
        h.root().children_recursive().any(|n| {
            n.accesskit_node().role() == Role::List
                && n.accesskit_node().label().as_deref() == Some("Conversation")
        })
    };
    assert!(!conversation(&h), "the chat gives way to Review");
    // The kept hunk folds; shown again, its lines are drawn.
    let _ = low_view::app::reduce(
        &mut h.state_mut().model,
        AppAction::Ui(UiAction::Review(ReviewAction::Unkeep {
            session: session.clone(),
            hunk: (diff.path.clone(), all[0].key.clone()),
        })),
    );
    h.run_ok();
    assert!(
        panel_w(&h) >= f64::from(low_app::ui::inspector::changes::SIDE_BY_SIDE_FROM),
        "{}",
        panel_w(&h)
    );
    let _ = low_view::app::reduce(
        &mut h.state_mut().model,
        AppAction::Ui(UiAction::Review(ReviewAction::Mode(false))),
    );
    h.run_ok();
    assert!(conversation(&h), "Esc or the toggle brings the chat back");
    assert!(panel_w(&h) < 900.0);
}
