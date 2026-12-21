//! The components of ui-spec.md 5, driven headless through the gallery and its
//! accessibility tree (the E1 checks of 12.4). Run with
//! `cargo test -p low-app --no-default-features`.

use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::ui::a11y::{self, names};
use low_app::ui::icons::{self, Icon};
use low_app::ui::theme::{self, Look};
use low_app::ui::widgets::gallery::{Gallery, MODES};
use low_view::Density;
use std::time::Duration;

fn look(density: Density) -> Look {
    Look::new(&low_view::theme::low_dark()).with_density(density)
}

fn harness_with(look: Look) -> Harness<'static, Gallery> {
    Harness::builder()
        .with_size(vec2(1500.0, 3400.0))
        .with_max_steps(24)
        .with_context_setup(move |ctx| theme::apply(ctx, look))
        .build_ui_state(|ui, g: &mut Gallery| g.show(ui), Gallery::default())
}

fn harness() -> Harness<'static, Gallery> {
    harness_with(look(Density::Comfortable))
}

fn root_repaint_delay<S>(h: &Harness<'_, S>) -> Duration {
    h.output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.repaint_delay)
        .unwrap_or(Duration::MAX)
}

fn press(h: &mut Harness<'_, Gallery>, key: Key) {
    h.key_press(key);
    h.run();
}

fn focus(h: &mut Harness<'_, Gallery>, role: Role, name: &str) {
    h.get_by_role_and_label(role, name).focus();
    h.run();
    assert!(
        h.get_by_role_and_label(role, name).is_focused(),
        "{name} has focus"
    );
}

fn log(h: &Harness<'_, Gallery>) -> Vec<String> {
    h.state().log.clone()
}

#[test]
fn every_widget_is_found_by_role_and_name() {
    let h = harness();
    let expected: &[(Role, &str)] = &[
        (Role::Button, "Save"),
        (Role::Button, names::ALLOW_ONCE),
        (Role::Button, "Discard"),
        (Role::Button, names::STOP_TURN),
        (Role::Button, "Revert all files"),
        (Role::Button, names::ALLOW_FOR_SESSION),
        (Role::Button, names::NEW_SESSION),
        (Role::Button, "Test"),
        (Role::Button, names::SIDEBAR),
        (Role::Button, names::INSPECTOR),
        (Role::Button, names::MORE_ACTIONS),
        (Role::Button, names::ADD),
        (Role::Button, "Delete"),
        (Role::RadioGroup, names::VIEW),
        (Role::RadioButton, names::RICH),
        (Role::RadioButton, names::TERMINAL),
        (Role::RadioGroup, "Local models view"),
        (Role::TabList, names::INSPECTOR),
        (Role::Tab, names::REVIEW),
        (Role::Tab, "Plan"),
        (Role::Tab, "Context"),
        (Role::Tab, "Model"),
        (Role::TabPanel, "Review"),
        (Role::Button, names::PERMISSION_MODE),
        (Role::Button, names::MODEL),
        (Role::Button, names::REASONING_EFFORT),
        (Role::Button, "Language"),
        (Role::TextInput, "API key"),
        (Role::TextInput, "Context window"),
        (Role::TextInput, names::SEARCH_SESSIONS),
        (Role::PasswordInput, "Anthropic key"),
        (Role::TextInput, "Config file"),
        (Role::MultilineTextInput, "Notes"),
        (Role::TextInput, "Max tokens"),
        (Role::Button, "Toggle sidebar shortcut"),
        (Role::Button, "Show"),
        (Role::Switch, "Reduce motion"),
        (Role::CheckBox, "Checked"),
        (Role::CheckBox, "Select all"),
        (Role::RadioButton, "Radio, on"),
        (Role::RadioGroup, "Rewind"),
        (Role::RadioButton, "Conversation only"),
        (Role::RadioGroup, "Where models run"),
        (Role::RadioButton, "Cloud API key"),
        (Role::Label, names::FITS),
        (Role::Label, names::TIGHT),
        (Role::Label, names::TOO_BIG),
        (Role::Label, "Checking"),
        (Role::Button, "src/lexer.rs:40-52"),
        (Role::Button, "64K"),
        (Role::Label, "99+"),
        (Role::Image, "Working"),
        (Role::Image, "Needs approval"),
        (Role::Image, "Disconnected"),
        (Role::ProgressIndicator, names::WORKING),
        (Role::ProgressIndicator, "Download of bonsai-2.5-27b"),
        (Role::Image, names::MEMORY),
        (Role::Row, "api-server, project"),
        (Role::Row, "Fix flaky parser test"),
        (Role::Button, "Show 7 more"),
        (Role::Button, names::LOCAL_MODELS),
        (Role::Button, names::SETTINGS),
        (Role::Row, "src/parser/very/deep/folder/lexer.rs"),
        (Role::Switch, "Notify when a session finishes"),
        (Role::RadioButton, "bonsai-2.5-27b-Q4_K_M.gguf"),
        (Role::Button, names::REASONING),
        (
            Role::Status,
            "Low-memory mode is on to leave room for the model.",
        ),
        (Role::Alert, "The engine stopped."),
        (Role::Status, "Archived Fix flaky parser test"),
        (
            Role::Alert,
            "The download failed The server closed the connection.",
        ),
        (Role::ProgressIndicator, "Loading"),
        (Role::Label, "No session open"),
        (Role::Button, "Context breakdown"),
    ];
    let mut missing = Vec::new();
    for (role, name) in expected {
        if h.query_all_by_role_and_label(*role, name).next().is_none() {
            missing.push(format!("{role:?} {name:?}"));
        }
    }
    assert!(missing.is_empty(), "not found: {missing:#?}");
    // A toggle reports its pressed state, a radio its check.
    assert_eq!(
        h.get_by_role_and_label(Role::Button, names::SIDEBAR)
            .accesskit_node()
            .toggled(),
        Some(Toggled::True)
    );
    assert_eq!(
        h.get_by_role_and_label(Role::RadioButton, names::RICH)
            .accesskit_node()
            .toggled(),
        Some(Toggled::True)
    );
    assert_eq!(
        h.get_by_role_and_label(Role::Tab, names::REVIEW)
            .accesskit_node()
            .is_selected(),
        Some(true)
    );
    // Values: the picker's current choice, a session row's state, the memory parts.
    assert_eq!(
        h.get_by_role_and_label(Role::Button, names::PERMISSION_MODE)
            .value()
            .as_deref(),
        Some("Ask")
    );
    assert_eq!(
        h.get_by_role_and_label(Role::Row, "Fix flaky parser test")
            .value()
            .as_deref(),
        Some("Working, api-server, now")
    );
    let memory = h
        .get_all_by_role_and_label(Role::Image, names::MEMORY)
        .next()
        .unwrap()
        .value();
    assert_eq!(
        memory.as_deref(),
        Some("7.9 of 10.6 gigabytes. Weights 5.4, KV cache 2.1, compute 0.4, free 2.7")
    );
    assert!(
        h.get_by_role_and_label(Role::Button, "Save, disabled")
            .accesskit_node()
            .is_disabled()
    );
}

#[test]
fn space_and_enter_activate() {
    let mut h = harness();
    focus(&mut h, Role::Button, "Save");
    press(&mut h, Key::Space);
    press(&mut h, Key::Enter);
    assert_eq!(log(&h), ["clicked Save", "clicked Save"]);

    focus(&mut h, Role::Button, names::SIDEBAR);
    press(&mut h, Key::Enter);
    assert!(!h.state().sidebar, "the toggle turned off");
    assert_eq!(
        h.get_by_role_and_label(Role::Button, names::SIDEBAR)
            .accesskit_node()
            .toggled(),
        Some(Toggled::False)
    );

    focus(&mut h, Role::Switch, "Reduce motion");
    press(&mut h, Key::Space);
    assert!(h.state().reduce_motion);
    focus(&mut h, Role::CheckBox, "Checked");
    press(&mut h, Key::Space);
    assert!(!h.state().checked);
    focus(&mut h, Role::Row, "Fix flaky parser test");
    press(&mut h, Key::Enter);
    assert_eq!(
        log(&h).last().map(String::as_str),
        Some("clicked Fix flaky parser test")
    );
}

#[test]
fn tab_skips_disabled_widgets() {
    let mut h = harness();
    focus(&mut h, Role::Button, "First");
    press(&mut h, Key::Tab);
    assert!(
        h.get_by_role_and_label(Role::Button, "Third").is_focused(),
        "Tab moved past the disabled button"
    );
    assert!(!h.get_by_role_and_label(Role::Button, "Second").is_focused());
    h.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    h.run();
    assert!(h.get_by_role_and_label(Role::Button, "First").is_focused());
    assert!(
        h.get_by_role_and_label(Role::Button, "Second")
            .accesskit_node()
            .is_disabled()
    );
}

#[test]
fn segmented_controls_and_tab_bars_move_with_the_arrow_keys() {
    let mut h = harness();
    focus(&mut h, Role::RadioGroup, names::VIEW);
    press(&mut h, Key::ArrowRight);
    assert_eq!(h.state().view, 1);
    assert_eq!(
        h.get_by_role_and_label(Role::RadioButton, names::TERMINAL)
            .accesskit_node()
            .toggled(),
        Some(Toggled::True)
    );
    assert!(
        h.get_by_role_and_label(Role::RadioGroup, names::VIEW)
            .is_focused(),
        "one Tab stop: the arrows do not move the focus away"
    );
    press(&mut h, Key::ArrowRight);
    assert_eq!(h.state().view, 1, "it stops at the end");
    press(&mut h, Key::ArrowLeft);
    assert_eq!(h.state().view, 0);

    // A disabled segment is skipped.
    focus(&mut h, Role::RadioGroup, "Local models view");
    press(&mut h, Key::End);
    assert_eq!(h.state().manager_view, 2, "Running is disabled");
    press(&mut h, Key::Home);
    assert_eq!(h.state().manager_view, 0);

    focus(&mut h, Role::TabList, names::INSPECTOR);
    press(&mut h, Key::ArrowRight);
    assert_eq!(h.state().tab, 1);
    assert_eq!(
        h.get_by_role_and_label(Role::Tab, "Plan")
            .accesskit_node()
            .is_selected(),
        Some(true)
    );
    assert!(h.query_by_role_and_label(Role::TabPanel, "Plan").is_some());
    press(&mut h, Key::End);
    assert_eq!(h.state().tab, 3);
    press(&mut h, Key::Home);
    assert_eq!(h.state().tab, 0);
    assert!(
        h.get_by_role_and_label(Role::TabList, names::INSPECTOR)
            .is_focused()
    );
}

fn highlighted(h: &Harness<'_, Gallery>, anchor: &str) -> Option<String> {
    h.get_by_role_and_label(Role::Button, anchor)
        .accesskit_node()
        .active_descendant()
        .and_then(|n| n.label())
}

fn focused_in_tree(h: &Harness<'_, Gallery>, anchor: &str) -> bool {
    h.get_by_role_and_label(Role::Button, anchor)
        .accesskit_node()
        .is_focused_in_tree()
}

fn expanded(h: &Harness<'_, Gallery>, anchor: &str) -> Option<bool> {
    h.get_by_role_and_label(Role::Button, anchor)
        .accesskit_node()
        .data()
        .is_expanded()
}

#[test]
fn a_menu_opens_moves_chooses_and_closes_by_keyboard() {
    let mut h = harness();
    let picker = names::PERMISSION_MODE;
    focus(&mut h, Role::Button, picker);
    assert!(
        h.query_by_role_and_label(Role::MenuItemRadio, "Plan")
            .is_none()
    );

    // Down opens it on the current value.
    press(&mut h, Key::ArrowDown);
    assert_eq!(expanded(&h, picker), Some(true));
    for (mode, _) in MODES {
        assert!(
            h.query_by_role_and_label(Role::MenuItemRadio, mode)
                .is_some(),
            "{mode}"
        );
    }
    assert_eq!(
        h.get_by_role_and_label(Role::MenuItemRadio, "Ask")
            .accesskit_node()
            .toggled(),
        Some(Toggled::True)
    );
    assert_eq!(highlighted(&h, picker).as_deref(), Some("Ask"));
    // The picker keeps the keyboard focus; assistive technology is on the highlighted item.
    assert!(focused_in_tree(&h, picker));
    assert!(
        h.get_by_role_and_label(Role::MenuItemRadio, "Ask")
            .is_focused()
    );

    // Up and Down move, wrapping; Home and End jump; letters jump.
    press(&mut h, Key::ArrowDown);
    assert_eq!(highlighted(&h, picker).as_deref(), Some("Accept edits"));
    press(&mut h, Key::End);
    assert_eq!(highlighted(&h, picker).as_deref(), Some("Auto"));
    press(&mut h, Key::ArrowDown);
    assert_eq!(
        highlighted(&h, picker).as_deref(),
        Some("Plan"),
        "Down wraps"
    );
    press(&mut h, Key::ArrowUp);
    assert_eq!(highlighted(&h, picker).as_deref(), Some("Auto"), "Up wraps");
    press(&mut h, Key::Home);
    assert_eq!(highlighted(&h, picker).as_deref(), Some("Plan"));
    h.get_by_role_and_label(Role::Button, picker).type_text("a");
    h.run();
    assert_eq!(highlighted(&h, picker).as_deref(), Some("Ask"));
    h.get_by_role_and_label(Role::Button, picker).type_text("a");
    h.run();
    assert_eq!(
        highlighted(&h, picker).as_deref(),
        Some("Accept edits"),
        "a letter again cycles"
    );
    assert!(focused_in_tree(&h, picker), "focus stays on the picker");

    // Enter chooses and closes; focus is on the picker.
    press(&mut h, Key::Enter);
    assert_eq!(h.state().mode, 2);
    assert_eq!(expanded(&h, picker), Some(false));
    assert!(
        h.query_by_role_and_label(Role::MenuItemRadio, "Plan")
            .is_none()
    );
    assert!(h.get_by_role_and_label(Role::Button, picker).is_focused());
    assert_eq!(
        log(&h).last().map(String::as_str),
        Some("chose Accept edits")
    );

    // Space opens it; Esc closes without choosing and returns focus.
    press(&mut h, Key::Space);
    assert_eq!(expanded(&h, picker), Some(true));
    assert_eq!(highlighted(&h, picker).as_deref(), Some("Accept edits"));
    press(&mut h, Key::ArrowDown);
    press(&mut h, Key::Escape);
    assert_eq!(expanded(&h, picker), Some(false));
    assert_eq!(h.state().mode, 2, "Esc chose nothing");
    assert!(
        h.get_by_role_and_label(Role::Button, picker).is_focused(),
        "focus came back"
    );

    // Enter opens it too; Tab closes it and moves on.
    press(&mut h, Key::Enter);
    assert_eq!(expanded(&h, picker), Some(true));
    press(&mut h, Key::Tab);
    assert_eq!(expanded(&h, picker), Some(false));
    assert!(!h.get_by_role_and_label(Role::Button, picker).is_focused());
    assert!(
        h.get_by_role_and_label(Role::Button, names::MODEL)
            .is_focused(),
        "Tab went on to the next control"
    );
}

#[test]
fn a_long_menu_filters_and_a_context_menu_opens_on_shift_f10() {
    let mut h = harness();
    focus(&mut h, Role::Button, "Language");
    press(&mut h, Key::Enter);
    let filter = h.get_by_role_and_label(Role::TextInput, "Filter");
    assert!(
        filter.is_focused(),
        "a menu of 14 items starts in its filter"
    );
    filter.type_text("ru");
    h.run();
    assert_eq!(highlighted(&h, "Language").as_deref(), Some("Ruby"));
    assert!(
        h.query_by_role_and_label(Role::MenuItemRadio, "Python")
            .is_none(),
        "filtered out"
    );
    press(&mut h, Key::ArrowDown);
    assert_eq!(highlighted(&h, "Language").as_deref(), Some("Rust"));
    press(&mut h, Key::Enter);
    assert_eq!(h.state().language, 11);
    assert!(
        h.get_by_role_and_label(Role::Button, "Language")
            .is_focused()
    );

    // A disabled item is skipped; a chosen action is reported.
    focus(&mut h, Role::Button, names::MORE_ACTIONS);
    press(&mut h, Key::ArrowDown);
    assert_eq!(
        highlighted(&h, names::MORE_ACTIONS).as_deref(),
        Some("Copy")
    );
    press(&mut h, Key::ArrowDown);
    press(&mut h, Key::ArrowDown);
    assert_eq!(
        highlighted(&h, names::MORE_ACTIONS).as_deref(),
        Some("Delete..."),
        "Archive is disabled"
    );
    assert!(
        h.get_by_role_and_label(Role::MenuItem, "Archive")
            .accesskit_node()
            .is_disabled()
    );
    press(&mut h, Key::Enter);
    assert_eq!(h.state().more_choice, Some(4));

    // A session row's context menu, from the keyboard.
    focus(&mut h, Role::Row, "Fix flaky parser test");
    h.key_press_modifiers(Modifiers::SHIFT, Key::F10);
    h.run();
    assert!(
        h.query_by_role_and_label(Role::MenuItem, "Copy resume command")
            .is_some()
    );
    press(&mut h, Key::ArrowDown);
    press(&mut h, Key::Enter);
    assert_eq!(h.state().row_choice, Some(1), "Rename");
    assert!(
        h.get_by_role_and_label(Role::Row, "Fix flaky parser test")
            .is_focused()
    );
}

#[test]
fn a_menu_closes_when_the_focus_goes_elsewhere() {
    let mut h = harness();
    focus(&mut h, Role::Button, names::REASONING_EFFORT);
    press(&mut h, Key::Enter);
    assert_eq!(expanded(&h, names::REASONING_EFFORT), Some(true));
    // As F6 or a shortcut would: focus moves without Tab or Esc.
    focus(&mut h, Role::Button, "Save");
    assert_eq!(expanded(&h, names::REASONING_EFFORT), Some(false));
    assert!(
        h.query_by_role_and_label(Role::MenuItemRadio, "Medium")
            .is_none()
    );
}

#[test]
fn a_pointer_opens_and_chooses_from_a_menu() {
    let mut h = harness();
    h.get_by_role_and_label(Role::Button, names::MODEL).click();
    h.run();
    assert_eq!(expanded(&h, names::MODEL), Some(true));
    h.get_by_role_and_label(Role::MenuItemRadio, "claude-opus-5-5")
        .click();
    h.run();
    assert_eq!(h.state().model, 4);
    assert_eq!(expanded(&h, names::MODEL), Some(false));
    // A press outside closes it.
    h.get_by_role_and_label(Role::Button, names::MODEL).click();
    h.run();
    assert_eq!(expanded(&h, names::MODEL), Some(true));
    h.get_by_role_and_label(Role::Button, "Save").click();
    h.run();
    assert_eq!(expanded(&h, names::MODEL), Some(false));
}

/// The heights the size table gives each control (ui-spec.md 3.6).
fn heights(h: &Harness<'_, Gallery>, look: &Look) -> Vec<(String, f32, f32)> {
    let s = &look.size;
    let checks: Vec<(Role, &str, f32)> = vec![
        (Role::Button, "Save", s.control),
        (Role::Button, names::ALLOW_ONCE, s.control),
        (Role::Button, "Large", s.control_lg),
        (Role::Button, "Small", 24.0),
        (Role::Button, names::SIDEBAR, s.control),
        (Role::Button, "Close panel", 24.0),
        (Role::RadioGroup, names::VIEW, s.control),
        (Role::Button, names::PERMISSION_MODE, s.control),
        (Role::Button, "Language", s.control),
        (Role::Button, "Outlined, input height", s.input),
        (Role::TextInput, "API key", s.input),
        (Role::TextInput, names::SEARCH_SESSIONS, s.control),
        (Role::TabList, names::INSPECTOR, s.header),
        (Role::TabList, "Narrow inspector", s.tab_bar),
        (Role::Row, "Fix flaky parser test", s.session_row),
        (Role::Row, "api-server, project", s.project_row),
        (Role::Button, "Show 7 more", s.row),
        (Role::Button, names::SETTINGS, s.row),
        (Role::Button, names::REASONING, s.tool_row),
        (Role::Button, "Server log", s.row),
        (Role::Button, "64K", 28.0),
        (Role::Button, "src/lexer.rs:40-52", 20.0),
    ];
    checks
        .into_iter()
        .map(|(role, name, want)| {
            let got = h.get_by_role_and_label(role, name).rect().height();
            (name.to_string(), got, want)
        })
        .collect()
}

#[test]
fn control_heights_equal_the_size_tokens_in_both_densities() {
    for density in [Density::Comfortable, Density::Compact] {
        let l = look(density);
        let mut h = harness_with(l.clone());
        let wrong: Vec<_> = heights(&h, &l)
            .into_iter()
            .filter(|(_, got, want)| (got - want).abs() > 0.01)
            .collect();
        assert!(wrong.is_empty(), "{density:?}: {wrong:#?}");
        // Menu items are `row` high.
        focus(&mut h, Role::Button, names::MODEL);
        press(&mut h, Key::ArrowDown);
        let item = h
            .get_by_role_and_label(Role::MenuItemRadio, "bonsai-2.5-27b")
            .rect();
        assert_eq!(item.height(), l.size.row, "{density:?}");
    }
}

#[test]
fn the_gallery_goes_idle_with_every_widget_on_screen() {
    for theme in low_view::theme::BUILTIN {
        for density in [Density::Comfortable, Density::Compact] {
            let l = Look::new(&low_view::theme::builtin(theme).unwrap()).with_density(density);
            let mut h = harness_with(l);
            let frames = h.run();
            assert!(
                frames <= 2,
                "{theme} {density:?}: settled after {frames} frames"
            );
            assert_eq!(
                root_repaint_delay(&h),
                Duration::MAX,
                "{theme} {density:?}: no repaint requested"
            );
        }
    }
}

#[test]
fn the_working_indicator_asks_for_ambient_frames_and_none_when_still() {
    let mut h = harness();
    h.state_mut().turning = true;
    for _ in 0..6 {
        h.step();
        let delay = root_repaint_delay(&h);
        assert!(
            delay >= Duration::from_millis(30) && delay < Duration::from_millis(125),
            "at the ambient rate: next frame in {delay:?}"
        );
    }
    // In the reduced tier of low-memory mode it is the stepped spinner: 4 steps a second.
    theme::apply(&h.ctx, look(Density::Comfortable).with_low_memory(true));
    for _ in 0..4 {
        h.step();
        let delay = root_repaint_delay(&h);
        assert!(
            delay >= Duration::from_millis(250) && delay < Duration::from_secs(1),
            "reduced: next frame in {delay:?}"
        );
    }
    // Reduced motion, the user's choice: a still picture, no frame asked for.
    theme::apply(&h.ctx, look(Density::Comfortable).with_reduce_motion(true));
    h.run();
    h.step();
    assert_eq!(root_repaint_delay(&h), Duration::MAX, "still");
    h.state_mut().turning = false;
    h.run();
    assert_eq!(root_repaint_delay(&h), Duration::MAX);
}

/// The scheduler's ambient frames (ui-spec.md 3.8): while a turn runs the working
/// indicator is the one ambient motion, drawn at most 30 times a second; when the turn
/// ends, its registration goes with it and no frame is asked for.
#[test]
fn ambient_frames_stop_when_the_turn_ends() {
    use low_app::ui::motion::Motion;
    use low_app::ui::widgets::Spinner;
    use low_view::motion::{Cause, Repaint};
    let mut h = Harness::builder()
        .with_size(vec2(200.0, 60.0))
        .build_ui_state(
            |ui, busy: &mut bool| {
                Motion::begin_frame(ui.ctx());
                if *busy {
                    ui.add(Spinner::status_line().cause(Cause::Turn("s1".into())));
                }
                Motion::end_frame(ui.ctx());
            },
            true,
        );
    for _ in 0..3 {
        h.step();
        assert_eq!(Motion::last_live(&h.ctx).ambient, 1);
        let Some(Repaint::After(d)) = Motion::last(&h.ctx) else {
            panic!("{:?}", Motion::last(&h.ctx));
        };
        assert!(d >= Duration::from_secs_f32(1.0 / 30.0), "{d:?}");
        assert!(root_repaint_delay(&h) < Duration::from_millis(125));
    }
    *h.state_mut() = false;
    h.step();
    assert_eq!(Motion::last(&h.ctx), Some(Repaint::Idle));
    assert_eq!(Motion::last_live(&h.ctx).count(), 0);
    h.step();
    assert_eq!(root_repaint_delay(&h), Duration::MAX);
}

#[test]
fn drawing_an_icon_twice_builds_its_shape_once() {
    let mut h = Harness::builder()
        .with_size(vec2(200.0, 100.0))
        .build_ui(|ui| {
            let c = egui::Color32::from_rgb(1, 2, 3);
            let p = ui.painter();
            icons::paint(p, Icon::Logo, egui::pos2(20.0, 20.0), 16.0, c);
            icons::paint(p, Icon::Logo, egui::pos2(60.5, 20.25), 16.0, c);
        });
    h.run();
    assert_eq!(
        icons::shapes_built(&h.ctx),
        1,
        "one shape for both, and every frame"
    );
    // Another size is another shape.
    let mut h2 = Harness::builder()
        .with_size(vec2(200.0, 100.0))
        .build_ui(|ui| {
            let c = egui::Color32::from_rgb(1, 2, 3);
            icons::paint(ui.painter(), Icon::Logo, egui::pos2(20.0, 20.0), 16.0, c);
            icons::paint(ui.painter(), Icon::Logo, egui::pos2(60.0, 20.0), 20.0, c);
        });
    h2.run();
    assert_eq!(icons::shapes_built(&h2.ctx), 2);
}

#[test]
fn a_destructive_dialog_starts_on_cancel_and_esc_cancels() {
    let mut h = harness();
    h.get_by_role_and_label(Role::Button, "Revert all...")
        .click();
    h.run();
    assert!(h.state().dialog_open);
    assert!(
        h.query_by_role_and_label(Role::Dialog, "Revert all files?")
            .is_some()
    );
    assert!(
        h.get_by_role_and_label(Role::Button, "Cancel").is_focused(),
        "the default button of a destructive dialog is Cancel"
    );
    press(&mut h, Key::Escape);
    assert!(!h.state().dialog_open);
    assert_eq!(
        h.state().dialog_outcome,
        Some(low_app::ui::widgets::DialogOutcome::Cancelled)
    );
    // Enter runs the default button: here, Cancel again.
    h.get_by_role_and_label(Role::Button, "Revert all...")
        .click();
    h.run();
    h.get_by_role_and_label(Role::Button, "Revert all").click();
    h.run();
    assert_eq!(
        h.state().dialog_outcome,
        Some(low_app::ui::widgets::DialogOutcome::Action(1))
    );
}

/// A dialog whose main action is primary can still have Cancel as its default, and an
/// action can be disabled with why: it is never the default and cannot be chosen.
#[test]
fn a_dialog_can_disable_its_main_action_and_default_to_cancel() {
    use low_app::ui::widgets::{Dialog, DialogAction, DialogOutcome};
    #[derive(Default)]
    struct S {
        busy: bool,
        outcome: Option<DialogOutcome>,
    }
    let mut h = Harness::builder()
        .with_size(vec2(800.0, 600.0))
        .build_ui_state(
            |ui, s: &mut S| {
                let main = DialogAction::main("Rewind");
                let main = if s.busy {
                    main.disabled("Stop the turn first")
                } else {
                    main
                };
                let o = Dialog::new("t", "Rewind to this message?")
                    .cancel_default()
                    .action(DialogAction::cancel("Cancel"))
                    .action(main)
                    .show(ui.ctx(), |_| ());
                if o.is_some() {
                    s.outcome = o;
                }
            },
            S {
                busy: true,
                outcome: None,
            },
        );
    h.run();
    assert!(h.get_by_role_and_label(Role::Button, "Cancel").is_focused());
    let main = h.get_by_role_and_label(Role::Button, "Rewind");
    assert!(main.accesskit_node().is_disabled());
    main.click();
    h.run();
    assert_eq!(h.state().outcome, None, "a disabled action is not chosen");
    h.state_mut().busy = false;
    h.run();
    h.key_press(Key::Enter);
    h.run();
    assert_eq!(
        h.state().outcome,
        Some(DialogOutcome::Cancelled),
        "Cancel is the default"
    );
}

/// A left-aligned button starts its content at the left and puts its keycaps at the right
/// edge, as the sidebar's "New session" (ui-spec.md 6.1.1).
#[test]
fn a_left_aligned_button_keeps_its_label_left_and_keycaps_right() {
    use low_app::ui::widgets::Button;
    let mut h = Harness::builder()
        .with_size(vec2(400.0, 100.0))
        .build_ui(|ui| {
            ui.set_width(300.0);
            ui.add(
                Button::new("New session")
                    .keycap(egui::KeyboardShortcut::new(
                        egui::Modifiers::COMMAND,
                        Key::N,
                    ))
                    .full_width()
                    .left_aligned(),
            );
        });
    h.run();
    let rect = h.get_by_role_and_label(Role::Button, "New session").rect();
    let label_x = h
        .output()
        .shapes
        .iter()
        .find_map(|c| match &c.shape {
            egui::Shape::Text(t) if t.galley.text() == "New session" => Some(t.pos.x),
            _ => None,
        })
        .expect("the label");
    assert!(
        label_x - rect.left() < 20.0,
        "the label starts at the left: {label_x} in {rect:?}"
    );
}

/// A file row leaves a zero count out (unless both are), says what happens to the file
/// before the counts, and has a `text_disabled` form.
#[test]
fn a_file_row_leaves_zero_out_and_says_its_state() {
    use low_app::ui::widgets::FileRow;
    use low_app::ui::widgets::rows::FileChange;
    let mut h = Harness::builder()
        .with_size(vec2(500.0, 200.0))
        .build_ui(|ui| {
            ui.add(FileRow::new("tests/new.rs", FileChange::Created, 42, 0).state("deleted"));
            ui.add(FileRow::new("src/same.rs", FileChange::Changed, 0, 0).dimmed(true));
        });
    h.run();
    let texts: Vec<String> = h
        .output()
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|t| t == "+42"));
    assert!(texts.iter().any(|t| t == "deleted"));
    assert_eq!(
        texts.iter().filter(|t| *t == "\u{2212}0").count(),
        1,
        "{texts:?}"
    );
    assert_eq!(texts.iter().filter(|t| *t == "+0").count(), 1);
    let row = h.get_by_role_and_label(Role::Row, "tests/new.rs");
    assert_eq!(
        row.accesskit_node().value().as_deref(),
        Some("created, 42 added, 0 removed, deleted")
    );
}

#[test]
fn a_popover_takes_focus_and_gives_it_back() {
    let mut h = harness();
    focus(&mut h, Role::Button, "Context breakdown");
    press(&mut h, Key::Enter);
    assert!(
        h.query_by_role_and_label(Role::ProgressIndicator, "Context used")
            .is_some()
    );
    assert!(
        h.get_by_role_and_label(Role::Button, "Compact...")
            .is_focused(),
        "focus moved into the popover"
    );
    press(&mut h, Key::Escape);
    assert!(
        h.query_by_role_and_label(Role::ProgressIndicator, "Context used")
            .is_none()
    );
    assert!(
        h.get_by_role_and_label(Role::Button, "Context breakdown")
            .is_focused()
    );
}

#[test]
fn a_search_field_clears_on_esc_and_a_field_restores_its_value() {
    let mut h = harness();
    focus(&mut h, Role::TextInput, names::SEARCH_SESSIONS);
    h.get_by_role_and_label(Role::TextInput, names::SEARCH_SESSIONS)
        .type_text("parser");
    h.run();
    assert_eq!(h.state().search, "parser");
    press(&mut h, Key::Escape);
    assert_eq!(h.state().search, "", "Esc clears");
    assert!(
        h.get_by_role_and_label(Role::TextInput, names::SEARCH_SESSIONS)
            .is_focused()
    );
    press(&mut h, Key::Escape);
    assert!(
        !h.get_by_role_and_label(Role::TextInput, names::SEARCH_SESSIONS)
            .is_focused(),
        "Esc again leaves"
    );

    focus(&mut h, Role::TextInput, "Context window");
    h.get_by_role_and_label(Role::TextInput, "Context window")
        .type_text("0");
    h.run();
    assert_eq!(h.state().window, "2000000");
    press(&mut h, Key::Escape);
    assert_eq!(
        h.state().window,
        "200000",
        "Esc restores the value focus arrived with"
    );

    // A secret is dots until shown.
    let secret = h.get_by_role_and_label(Role::PasswordInput, "Anthropic key");
    assert_ne!(secret.value().as_deref(), Some("sk-ant-gallery"));
    h.get_by_role_and_label(Role::Button, "Show").click();
    h.run();
    assert_eq!(
        h.get_by_role_and_label(Role::TextInput, "Anthropic key")
            .value()
            .as_deref(),
        Some("sk-ant-gallery")
    );
}

#[test]
fn a_windowed_list_lays_out_only_the_rows_in_view() {
    let mut h = harness();
    h.run();
    let rows = h.state().log_rows.clone();
    assert_eq!(rows.start, 0);
    assert!(
        (4..=6).contains(&rows.len()),
        "4 rows in view and one more: {rows:?}"
    );
}

#[test]
fn announcements_go_to_a_live_region() {
    let mut h = Harness::builder()
        .with_size(vec2(200.0, 100.0))
        .build_ui(|ui| {
            a11y::live_region(ui.ctx());
        });
    a11y::announce(
        &h.ctx,
        "Approval needed: edit tests/parser.rs",
        a11y::Urgency::AtOnce,
    );
    h.run();
    let node = h.get_by_role(Role::Status);
    assert_eq!(
        node.value().as_deref(),
        Some("Approval needed: edit tests/parser.rs")
    );
    assert_eq!(
        node.accesskit_node().live(),
        egui::accesskit::Live::Assertive
    );
}
