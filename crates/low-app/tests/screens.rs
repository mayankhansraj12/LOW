//! The design review's captures of the egui app (the design pass, D14), as
//! `research/screens/` was first made: the mockup screens of `low_view::fixtures`, drawn
//! by `egui_kittest`'s wgpu renderer at 2x and written as PNG. Ignored, since it needs a
//! GPU and writes files:
//!
//! ```text
//! LOW_SCREENS_DIR=/tmp/screens cargo test -p low-app --no-default-features \
//!     --test screens -- --ignored
//! ```
//!
//! Each screen goes to `$LOW_SCREENS_DIR/full/egui-<name>.png` at full size and to
//! `$LOW_SCREENS_DIR/egui-<name>.png` scaled to 900 px on its long side, the Mac set's
//! (`LowApp --screens DIR`) names and sizes. Without `LOW_SCREENS_DIR` they go to
//! `target/screens`.

use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use low_app::TerminalView;
use low_app::term::TuiOptions;
use low_app::ui::UiCache;
use low_app::ui::frame::OnScreen;
use low_app::ui::inspector::{InspectorAction, InspectorUi};
use low_app::{GuiOptions, OpSink, SessionUi};
use low_types::{ContextMeter, ModelRef, Op, PermissionMode, Snapshot};
use low_view::AppState;
use low_view::app::review::ReviewAction;
use low_view::app::{
    AppAction, AppModel, InspectorTab, ModelsAction, ModelsView, UiAction, ViewMode,
};
use low_view::fixtures::{self, Screen};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Draw in the built-in light theme instead of the dark one (the `light-` captures).
static LIGHT: AtomicBool = AtomicBool::new(false);

fn theme() -> low_view::theme::Theme {
    if LIGHT.load(Ordering::Relaxed) {
        low_view::theme::low_light()
    } else {
        low_view::theme::low_dark()
    }
}

/// The longest side of the scaled copies, in pixels.
const SCALED_SIDE: u32 = 900;

struct Discard;

impl OpSink for Discard {
    fn send(&self, _op: Op) {}
}

/// A screen as the shell draws it (as `tests/outline.rs` builds it).
struct App {
    model: AppModel,
    cache: UiCache,
    session: Option<(SessionUi, InspectorUi, Option<TerminalView>)>,
    actions: Vec<InspectorAction>,
}

fn snapshot(state: &AppState) -> Snapshot {
    Snapshot {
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

fn scratch() -> PathBuf {
    std::env::temp_dir().join(format!("low-app-screens-{}", std::process::id()))
}

fn session_ui(state: AppState) -> SessionUi {
    let dir = scratch();
    let mut ui = SessionUi::new(
        &snapshot(&state),
        Box::new(Discard),
        GuiOptions {
            theme: theme(),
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
    let dir = scratch();
    TerminalView::from_state(
        state,
        TuiOptions {
            theme: theme(),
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

/// A screen in a harness that renders with wgpu at 2x, after `set` changed its model.
fn harness(screen: Screen, set: impl FnOnce(&mut AppModel)) -> Harness<'static, App> {
    harness_with(screen, set, |_| {})
}

/// [`harness`], after `session` changed the session on screen.
fn harness_with(
    screen: Screen,
    set: impl FnOnce(&mut AppModel),
    session: impl FnOnce(&mut AppState),
) -> Harness<'static, App> {
    let mut st = fixtures::screen(screen);
    set(&mut st.model);
    if let Some(s) = st.session.as_mut() {
        session(s);
    }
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
            (session_ui(s), InspectorUi::default(), term)
        }),
        actions: Vec::new(),
    };
    let (w, h) = screen.size();
    let mut h = Harness::builder()
        .with_size(vec2(w, h))
        .with_pixels_per_point(2.0)
        .with_max_steps(40)
        .wgpu()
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
    low_app::ui::theme::apply(&h.ctx, low_app::ui::theme::Look::new(&theme()));
    // Long enough for the diff's skeleton to give way and transitions to end.
    for _ in 0..30 {
        h.step();
    }
    h.run_ok();
    h
}

fn out_dir() -> PathBuf {
    std::env::var_os("LOW_SCREENS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/screens"))
}

/// Draw the harness and write `egui-<name>.png`, full size and scaled.
fn write(h: &mut Harness<'static, App>, name: &str) {
    let dir = out_dir();
    std::fs::create_dir_all(dir.join("full")).unwrap();
    let image = h.render().unwrap_or_else(|e| panic!("{name}: {e}"));
    let file = format!("egui-{name}.png");
    image.save(dir.join("full").join(&file)).unwrap();
    let (w, h) = image.dimensions();
    let k = (SCALED_SIDE as f32 / w.max(h) as f32).min(1.0);
    let scaled = image::imageops::resize(
        &image,
        (w as f32 * k).round() as u32,
        (h as f32 * k).round() as u32,
        image::imageops::FilterType::Lanczos3,
    );
    scaled.save(dir.join(&file)).unwrap();
    println!("wrote {}", dir.join(&file).display());
}

#[test]
#[ignore = "draws the design review's captures: needs a GPU, writes PNGs (see the header)"]
fn the_screens_are_drawn_to_png() {
    for screen in Screen::ALL {
        let mut h = harness(screen, |_| {});
        write(&mut h, screen.name());
    }
    // The workspace with the inspector on Plan, and in review mode.
    let mut h = harness(Screen::Workspace, |m| {
        let _ = low_view::app::reduce(m, AppAction::Ui(UiAction::InspectorTab(InspectorTab::Plan)));
    });
    write(&mut h, "workspace-plan");
    let mut h = harness(Screen::Workspace, |m| {
        let _ = low_view::app::reduce(m, AppAction::Ui(UiAction::Review(ReviewAction::Mode(true))));
    });
    write(&mut h, "workspace-review-mode");
    // The finish round's screens (plan-finish FS-8): the model manager's three views and
    // a model's detail panel, the new-session state with the profile choice, and the
    // composer with its queued row. The providers page is `settings-providers` above.
    for (name, view) in [
        ("models-library", ModelsView::Library),
        ("models-discover", ModelsView::Discover),
        ("models-activity", ModelsView::Activity),
    ] {
        let mut h = harness(Screen::Models, |m| {
            let _ =
                low_view::app::reduce(m, AppAction::Ui(UiAction::Models(ModelsAction::Tab(view))));
        });
        write(&mut h, name);
    }
    let mut h = harness(Screen::Models, |m| {
        let _ = low_view::app::reduce(
            m,
            AppAction::Ui(UiAction::Models(ModelsAction::Tab(ModelsView::Library))),
        );
    });
    low_app::ui::pages::models::open_details(&mut h.state_mut().cache, fixtures::LOCAL);
    for _ in 0..30 {
        h.step();
    }
    h.run_ok();
    write(&mut h, "models-detail");
    // An opened empty session: the new-session state, with the profile choice.
    let mut h = harness_with(
        Screen::Workspace,
        |m| {
            if let Some(id) = m.active.clone() {
                m.facts.remove(&id);
            }
        },
        |s| *s = AppState::new(&snapshot(s), false),
    );
    write(&mut h, "new-session");
    let mut h = harness(Screen::Workspace, |m| {
        let _ = low_view::app::reduce(m, AppAction::Ui(UiAction::ToggleInspector));
    });
    write(&mut h, "composer-queued");
    // The light theme, as the Mac set's `mac-light-` captures.
    LIGHT.store(true, Ordering::Relaxed);
    for screen in [Screen::Workspace, Screen::Models, Screen::SettingsProviders] {
        let mut h = harness(screen, |_| {});
        write(&mut h, &format!("light-{}", screen.name()));
    }
    LIGHT.store(false, Ordering::Relaxed);
}

/// The search step (`low_view::fixtures::search_session` on the workspace screen), its step
/// and first search opened: `egui-search-step.png` and `egui-light-search-step.png`.
#[test]
#[ignore = "draws a capture: needs a GPU, writes PNGs (see the header)"]
fn the_search_step_is_drawn_to_png() {
    for (light, name) in [(false, "search-step"), (true, "light-search-step")] {
        LIGHT.store(light, Ordering::Relaxed);
        let mut h = harness_with(
            Screen::Workspace,
            |_| {},
            |s| *s = fixtures::search_session(),
        );
        h.get_by_label("Searched the web 2 times").click();
        h.run_ok();
        h.get_by_label("Web search: rust 2027 edition release")
            .click();
        // Long enough for the messages to finish rising in.
        for _ in 0..240 {
            h.step();
        }
        h.run_ok();
        write(&mut h, name);
    }
    LIGHT.store(false, Ordering::Relaxed);
}

/// Attached files (plan-attachments 10, the review against `mockup-attachments.html`): the
/// attach screen (`Screen::Attach`, a message with two images and a PDF) as
/// `egui-attach-composer.png`, `egui-attach-choice.png` and `egui-attach-transcript.png`,
/// and their `light-` forms. The tray of `fixtures::attach_tray` and its choice row come
/// with EGUI-DOCK, the group above the bubble with EGUI-CHAT; until then all three show
/// the screen as it is.
#[test]
#[ignore = "draws the attachment captures: needs a GPU, writes PNGs (see the header)"]
fn the_attach_screens_are_drawn_to_png() {
    for light in [false, true] {
        LIGHT.store(light, Ordering::Relaxed);
        let prefix = if light { "light-" } else { "" };
        for name in ["attach-composer", "attach-choice", "attach-transcript"] {
            let mut h = harness(Screen::Attach, |_| {});
            write(&mut h, &format!("{prefix}{name}"));
        }
    }
    LIGHT.store(false, Ordering::Relaxed);
}
