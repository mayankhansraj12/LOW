//! The command palette and the session switcher (ui-spec.md 6.6), and the notification
//! effect (6.7), driven headless through their accessibility tree. Run with
//! `cargo test -p low-app --no-default-features`.

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::effects::{OsNotifications, notify};
use low_app::ui::a11y::names;
use low_app::ui::theme::{self, Look};
use low_app::ui::{UiCache, palette, switcher};
use low_types::{AppEvent, OpenSession, Project, ProjectId, SessionId, SessionMeta, SessionStatus};
use low_view::app::{
    AppAction, AppModel, Effect, Notification, Outcome, Request, SavedState, UiAction, reduce,
};
use low_view::keymap::{Keymap, Platform};
use std::path::PathBuf;
use std::sync::Mutex;

/// The app as the palette and the switcher see it: the model, their cache, and every
/// effect the reducer asked for.
struct App {
    model: AppModel,
    cache: UiCache,
    effects: Vec<Effect>,
    /// The app clock, as the shell's tick gives it.
    now: f64,
}

impl App {
    fn apply(&mut self, a: AppAction) {
        let fx = reduce(&mut self.model, a);
        self.effects.extend(fx);
    }
}

fn pid(s: &str) -> ProjectId {
    ProjectId(s.into())
}
fn sid(s: &str) -> SessionId {
    SessionId(s.into())
}

fn project(id: &str, name: &str) -> Project {
    Project {
        scratch: false,
        broad: None,
        id: pid(id),
        path: PathBuf::from(format!("/work/{name}")),
        name: name.into(),
        last_opened: 0,
        pinned: false,
        trusted: false,
        trust_pending: false,
        missing: false,
    }
}

fn meta(id: &str, title: &str, updated: i64) -> SessionMeta {
    SessionMeta {
        forked_from: None,
        profile: None,
        id: sid(id),
        title: title.into(),
        model: "mock/demo".into(),
        turns: 1,
        updated,
        cost_usd: 0.0,
    }
}

/// Projects api-server (three sessions) and dotfiles (two), with "Fix flaky parser test"
/// on screen after "Speed up zsh completion".
fn app() -> App {
    let mut a = App {
        model: AppModel::new(true),
        cache: UiCache::default(),
        effects: Vec::new(),
        now: 0.0,
    };
    a.model.keymap = Keymap::new(Platform::Other);
    a.model.start(&SavedState::default());
    a.apply(AppAction::Done(Outcome::Projects(vec![
        project("api", "api-server"),
        project("dot", "dotfiles"),
    ])));
    a.apply(AppAction::Done(Outcome::Sessions {
        project: pid("api"),
        list: vec![
            meta("s1", "Fix flaky parser test", 50),
            meta("s2", "Upgrade dependencies", 40),
            meta("s3", "Document the config options", 30),
        ],
    }));
    a.apply(AppAction::Done(Outcome::Sessions {
        project: pid("dot"),
        list: vec![
            meta("s4", "Speed up zsh completion", 20),
            meta("s5", "Compare shell prompts", 10),
        ],
    }));
    for (p, s) in [("dot", "s4"), ("api", "s1")] {
        a.apply(AppAction::Ui(UiAction::SelectSession {
            project: pid(p),
            id: sid(s),
        }));
        a.apply(AppAction::Done(Outcome::Opened {
            request: OpenSession::Resume {
                project: pid(p),
                id: sid(s),
            },
            id: sid(s),
            project: pid(p),
            model: "mock/demo".into(),
        }));
    }
    a.apply(AppAction::Host(AppEvent::Status {
        agents: 0,
        id: sid("s2"),
        status: SessionStatus::Finished,
        detail: None,
    }));
    a.effects.clear();
    a
}

/// One frame as the shell will run it: the app clock, the global keys, the two overlays,
/// then their actions through the reducer.
fn frame(ui: &mut egui::Ui, a: &mut App) {
    let now = a.now;
    a.apply(AppAction::Tick { now });
    let mut out = Vec::new();
    palette::keys(ui.ctx(), &a.model, &mut out);
    switcher::keys(ui.ctx(), &a.model, &mut out);
    palette::palette(ui, &a.model, &mut a.cache, &mut out);
    switcher::switcher(ui, &a.model, &mut a.cache, &mut out);
    for action in out {
        a.apply(AppAction::Ui(action));
    }
}

fn harness() -> Harness<'static, App> {
    Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .with_max_steps(24)
        .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(frame, app())
}

fn open(h: &mut Harness<'_, App>) {
    h.key_press_modifiers(Modifiers::CTRL, Key::K);
    h.run();
    assert!(h.state().model.palette.open, "Ctrl+K opens the palette");
}

fn type_text(h: &mut Harness<'_, App>, text: &str) {
    h.event(Event::Text(text.into()));
    h.run();
}

/// The options of the list, in order.
fn options(h: &Harness<'_, App>) -> Vec<String> {
    h.query_all_by_role(Role::ListBoxOption)
        .filter_map(|n| n.accesskit_node().label())
        .collect()
}

fn selected(h: &Harness<'_, App>) -> Vec<String> {
    h.query_all_by_role(Role::ListBoxOption)
        .filter(|n| n.accesskit_node().is_selected() == Some(true))
        .filter_map(|n| n.accesskit_node().label())
        .collect()
}

#[test]
fn the_palette_has_its_dialog_field_and_list_and_starts_on_recent() {
    let mut h = harness();
    assert!(h.query_by_label(names::COMMAND_PALETTE).is_none());
    open(&mut h);
    assert!(
        h.query_all_by_role_and_label(Role::Dialog, names::COMMAND_PALETTE)
            .next()
            .is_some()
    );
    let field = h.get_by_role_and_label(Role::TextInput, names::SEARCH);
    assert!(field.is_focused(), "focus starts in the input");
    assert!(
        h.query_all_by_role_and_label(Role::ListBox, names::RESULTS)
            .next()
            .is_some()
    );
    let rows = options(&h);
    // Recent: the session used before this one, then the others by their last write.
    assert_eq!(
        rows[..4],
        [
            "Speed up zsh completion",
            "Upgrade dependencies",
            "Document the config options",
            "Compare shell prompts",
        ]
    );
    assert!(rows.contains(&"New session".to_string()));
    assert_eq!(selected(&h), ["Speed up zsh completion"]);
    // The group heads.
    for head in ["Recent", "Suggested"] {
        assert!(
            h.query_all_by_role_and_label(Role::Heading, head)
                .next()
                .is_some(),
            "{head}"
        );
    }
}

#[test]
fn typing_ranks_the_groups_and_enter_runs_the_current_row() {
    let mut h = harness();
    open(&mut h);
    type_text(&mut h, "com");
    assert_eq!(h.state().model.palette.query, "com");
    let rows = options(&h);
    assert_eq!(
        rows[..2],
        ["Compare shell prompts", "Speed up zsh completion"],
        "{rows:?}"
    );
    for head in ["Sessions", "Actions", "Commands", "Settings"] {
        assert!(
            h.query_all_by_role_and_label(Role::Heading, head)
                .next()
                .is_some(),
            "{head}"
        );
    }
    // Down twice, Up once: the second row; Enter shows that session and closes.
    for key in [Key::ArrowDown, Key::ArrowDown, Key::ArrowUp] {
        h.key_press(key);
        h.run();
    }
    assert_eq!(selected(&h), ["Speed up zsh completion"]);
    h.key_press(Key::Enter);
    h.run();
    assert!(!h.state().model.palette.open);
    assert_eq!(h.state().model.active, Some(sid("s4")));
    // Up from the first row goes round to the last.
    open(&mut h);
    h.key_press(Key::ArrowUp);
    h.run();
    let last = options(&h).last().cloned().unwrap();
    assert_eq!(selected(&h), [last]);
    // Page Down stops at the end.
    h.key_press(Key::PageUp);
    h.run();
    assert_eq!(h.state().model.palette.current, 0);
}

#[test]
fn a_command_runs_in_the_session_on_screen() {
    let mut h = harness();
    open(&mut h);
    type_text(&mut h, "/co");
    assert_eq!(options(&h), ["/context", "/compact"]);
    h.key_press(Key::ArrowDown);
    h.run();
    h.key_press(Key::Enter);
    h.run();
    assert!(h.state().effects.contains(&Effect::Request(Request::Slash {
        session: sid("s1"),
        line: "/compact".into()
    })));
}

#[test]
fn the_palette_has_the_measures_of_the_spec() {
    let mut h = harness();
    open(&mut h);
    type_text(&mut h, "com");
    let rows: Vec<_> = h
        .query_all_by_role(Role::ListBoxOption)
        .map(|n| n.accesskit_node().bounding_box().unwrap())
        .collect();
    let first = rows[0];
    // 600 wide and centred: 1 of outline and 4 of padding inside each side.
    assert_eq!(first.x0.round(), (1280.0 - 600.0) / 2.0 + 5.0);
    assert_eq!(first.width().round(), 600.0 - 10.0);
    // 96 from the top, then the outline, the input row (48), the padding and a group head.
    assert_eq!(first.y0.round(), 96.0 + 1.0 + 48.0 + 4.0 + 24.0);
    assert!(rows.iter().all(|r| r.height().round() == 36.0));
    // At most 440 high: the rows that do not fit scroll.
    let bottom = rows.iter().map(|r| r.y1).fold(0.0, f64::max);
    let field = h
        .get_by_role_and_label(Role::TextInput, names::SEARCH)
        .accesskit_node()
        .bounding_box()
        .unwrap();
    assert!(field.y0 > 96.0 && field.y1 < 96.0 + 48.0);
    assert!(bottom > 96.0 + 440.0, "the list is longer than the window");
    let visible = h
        .query_all_by_role(Role::ListBoxOption)
        .filter(|n| n.accesskit_node().bounding_box().unwrap().y1 <= 96.0 + 440.0 - 28.0)
        .count();
    assert!(visible >= 6, "{visible}");
}

#[test]
fn esc_and_the_opening_shortcut_close_it() {
    let mut h = harness();
    open(&mut h);
    h.key_press(Key::Escape);
    h.run();
    assert!(!h.state().model.palette.open);
    assert!(h.query_by_label(names::COMMAND_PALETTE).is_none());
    open(&mut h);
    h.key_press_modifiers(Modifiers::CTRL, Key::K);
    h.run();
    assert!(!h.state().model.palette.open);
    // Ctrl+Shift+P is the other chord of the same action.
    h.key_press_modifiers(Modifiers::CTRL | Modifiers::SHIFT, Key::P);
    h.run();
    assert!(h.state().model.palette.open);
}

#[test]
fn a_step_shows_its_chip_and_backspace_goes_back() {
    let mut h = harness();
    open(&mut h);
    type_text(&mut h, "set mode");
    assert_eq!(selected(&h), ["Set mode"]);
    h.key_press(Key::Enter);
    h.run();
    assert!(h.state().model.palette.open);
    assert!(
        h.query_all_by_role_and_label(Role::Label, "Mode")
            .next()
            .is_some(),
        "the chip names the step"
    );
    assert_eq!(
        options(&h),
        ["Plan", "Ask", "Accept edits", "Allow everything"]
    );
    h.key_press(Key::Backspace);
    h.run();
    assert_eq!(h.state().model.palette.step, None);
    assert_eq!(h.state().model.palette.query, "set mode");
    // Into the step again, and choose.
    h.key_press(Key::Enter);
    h.run();
    h.key_press(Key::Enter);
    h.run();
    assert!(!h.state().model.palette.open);
    assert!(h.state().effects.contains(&Effect::Request(Request::Slash {
        session: sid("s1"),
        line: "/mode plan".into()
    })));
}

#[test]
fn nothing_matching_is_said_in_one_row() {
    let mut h = harness();
    open(&mut h);
    type_text(&mut h, "xyzzy");
    assert!(options(&h).is_empty());
    assert!(
        h.query_all_by_role_and_label(Role::Label, "Nothing matches 'xyzzy'")
            .next()
            .is_some()
    );
    // Enter does nothing; the palette stays.
    h.key_press(Key::Enter);
    h.run();
    assert!(h.state().model.palette.open);
}

#[test]
fn the_open_palette_goes_idle() {
    let mut h = harness();
    open(&mut h);
    type_text(&mut h, "com");
    h.run();
    let delay = h
        .output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.repaint_delay)
        .unwrap();
    assert_eq!(delay, std::time::Duration::MAX, "no repaint asked for");
}

/// Ctrl down, Tab pressed with it, kept down.
fn ctrl_tab(h: &mut Harness<'_, App>, shift: bool) {
    let mods = if shift {
        Modifiers::CTRL | Modifiers::SHIFT
    } else {
        Modifiers::CTRL
    };
    h.event(Event::ModifiersChanged(mods));
    h.event(Event::Key {
        key: Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: mods,
    });
    h.run();
}

fn release_ctrl(h: &mut Harness<'_, App>) {
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run();
}

#[test]
fn a_quick_ctrl_tab_goes_to_the_previous_session_and_draws_nothing() {
    let mut h = harness();
    ctrl_tab(&mut h, false);
    assert!(h.state().model.switcher.is_open());
    assert!(options(&h).is_empty(), "nothing drawn before 150 ms");
    h.state_mut().now = 0.1;
    release_ctrl(&mut h);
    assert!(!h.state().model.switcher.is_open());
    assert_eq!(h.state().model.active, Some(sid("s4")));
}

#[test]
fn held_ctrl_tab_lists_sessions_by_recent_use() {
    let mut h = harness();
    ctrl_tab(&mut h, false);
    h.state_mut().now = 0.2;
    h.run();
    // The one on screen first, the one used before it current, then by last write.
    assert_eq!(
        options(&h),
        [
            "Fix flaky parser test",
            "Speed up zsh completion",
            "Upgrade dependencies",
            "Document the config options",
            "Compare shell prompts",
        ]
    );
    assert_eq!(selected(&h), ["Speed up zsh completion"]);
    ctrl_tab(&mut h, false);
    assert_eq!(selected(&h), ["Upgrade dependencies"]);
    ctrl_tab(&mut h, true);
    ctrl_tab(&mut h, true);
    assert_eq!(selected(&h), ["Fix flaky parser test"]);
    ctrl_tab(&mut h, true);
    assert_eq!(selected(&h), ["Compare shell prompts"], "round the top");
    release_ctrl(&mut h);
    assert_eq!(h.state().model.active, Some(sid("s5")));
    assert!(options(&h).is_empty());
    // Esc closes it without switching.
    ctrl_tab(&mut h, false);
    h.key_press(Key::Escape);
    h.run();
    assert!(!h.state().model.switcher.is_open());
    release_ctrl(&mut h);
    assert_eq!(h.state().model.active, Some(sid("s5")));
}

/// Records what reaches the operating system.
#[derive(Default)]
struct Recorder(Mutex<Vec<String>>);

impl OsNotifications for Recorder {
    fn post(&self, n: &Notification) {
        self.0
            .lock()
            .unwrap()
            .push(format!("post {}: {}", n.title, n.body));
    }
    fn withdraw(&self, session: &SessionId) {
        self.0.lock().unwrap().push(format!("withdraw {session}"));
    }
}

#[test]
fn a_notification_posts_withdraws_and_asks_for_attention_in_the_background() {
    let ctx = egui::Context::default();
    let os = Recorder::default();
    let n = Notification {
        title: "Approval needed".into(),
        body: "Fix flaky parser test (api-server)".into(),
        session: Some(sid("s1")),
        post: true,
        withdraw: vec![sid("s2")],
        sound: false,
    };
    let attention = |focused: bool| {
        let input = egui::RawInput {
            focused,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| notify(ui.ctx(), &n, &os));
        out.textures_delta.clear();
        out.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .iter()
            .any(|c| matches!(c, egui::ViewportCommand::RequestUserAttention(_)))
    };
    assert!(!attention(true));
    assert!(attention(false));
    assert_eq!(
        *os.0.lock().unwrap(),
        [
            "withdraw s2",
            "post Approval needed: Fix flaky parser test (api-server)",
            "withdraw s2",
            "post Approval needed: Fix flaky parser test (api-server)",
        ]
    );
}

/// D2-13: the field shows its placeholder while empty; a session row leads with its status
/// glyph and has its project and state at the right; the list is a whole number of heads
/// and rows high, so the last row is never half under the foot.
#[test]
fn the_list_is_a_whole_number_of_rows_and_the_field_has_a_placeholder() {
    let mut h = harness();
    open(&mut h);
    let painted: Vec<String> = h
        .output()
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect();
    assert!(
        painted.iter().any(|t| t == palette::PLACEHOLDER),
        "{painted:?}"
    );
    type_text(&mut h, "s");
    // The list starts under the outline, the input (48) and the padding (4), and has at
    // most 440 less those, the foot (28) and the padding below.
    let top = 96.0 + 1.0 + 48.0 + 4.0;
    let room = 440.0 - 48.0 - 28.0 - 2.0 - 8.0;
    let results = h.state().model.palette_results();
    let shown = palette::list_height(&results, 24.0, 36.0, room);
    assert!(shown <= room && shown > room - 36.0, "{shown} of {room}");
    let clip_bottom = f64::from(top + shown);
    let first = h
        .query_all_by_role(Role::ListBoxOption)
        .next()
        .unwrap()
        .accesskit_node()
        .bounding_box()
        .unwrap();
    assert!(first.y0 < clip_bottom);
    // Every option is either wholly inside the list's visible part or wholly outside it.
    for n in h.query_all_by_role(Role::ListBoxOption) {
        let r = n.accesskit_node().bounding_box().unwrap();
        assert!(
            r.y1 <= clip_bottom + 0.5 || r.y0 >= clip_bottom - 0.5,
            "cut: {:?} at {clip_bottom}",
            n.accesskit_node().label()
        );
    }
    // A session's meta is at the right of its row.
    let meta = h
        .output()
        .shapes
        .iter()
        .find_map(|c| match &c.shape {
            egui::Shape::Text(t) if t.galley.text() == "api-server · finished" => {
                Some(t.pos.x + t.galley.size().x)
            }
            _ => None,
        })
        .expect("a session's meta");
    assert!(
        meta > (1280.0 + 600.0) / 2.0 - 80.0,
        "right-aligned: {meta}"
    );
}
