//! Settings (ui-spec.md 6.4), driven headless through its accessibility tree: every row's
//! control issues its key and value, an invalid rule shows the parser's message, a
//! shortcut in use shows the conflict, search dims and highlights, and choosing a theme
//! changes the look (the E7 checks of 12.4). The page runs over the app model with a stand-in
//! for the host that answers each write; one test runs the writes through the real host
//! into a temporary config.toml. Run with `cargo test -p low-app --no-default-features`.

use egui::accesskit::Role;
use egui::{Color32, Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::effects::check_rule;
use low_app::ui::UiCache;
use low_app::ui::pages::settings::settings_page;
use low_app::ui::theme::{self, Look};
use low_view::Palette;
use low_view::app::settings::{
    Facts, KeyFrom, KeyRow, Loaded, ROWS, Section, SettingsAction, SettingsEffect, SettingsOutcome,
    Store,
};
use low_view::app::{AppAction, AppModel, Effect, Outcome, Route, Step, UiAction};
use low_view::keymap::{Action, Chord, Keymap, Platform};
use serde_json::{Value, json};
use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;

/// The page over a model, with a stand-in for the host.
struct Page {
    model: AppModel,
    cache: UiCache,
    /// Every effect the page's actions led to, in order.
    effects: Vec<Effect>,
    /// The next config write fails with this.
    fail: Option<String>,
}

impl Page {
    fn frame(&mut self, ui: &mut egui::Ui) {
        let mut out = Vec::new();
        settings_page(ui, &self.model, &mut self.cache, &mut out);
        for a in out {
            let fx = self.model.apply(AppAction::Ui(a));
            self.run(fx);
        }
    }

    /// Answer effects as the host would: writes succeed (or fail once), rules are checked
    /// by the engine's parser, the choosers pick a fixed path.
    fn run(&mut self, fx: Vec<Effect>) {
        let mut queue: VecDeque<Effect> = fx.into();
        while let Some(e) = queue.pop_front() {
            self.effects.push(e.clone());
            let Effect::Settings(e) = e else { continue };
            let o = match e {
                SettingsEffect::Set { key, value } => Some(SettingsOutcome::Saved {
                    key,
                    value,
                    result: self.fail.take().map_or(Ok(()), Err),
                }),
                SettingsEffect::Prefs { .. } => Some(SettingsOutcome::Prefs(Ok(()))),
                SettingsEffect::CheckRule { list, rule } => Some(check_rule(list, rule)),
                SettingsEffect::PickFolder => Some(SettingsOutcome::FolderPicked(Some(
                    PathBuf::from("/work/shared"),
                ))),
                SettingsEffect::PickProgram => Some(SettingsOutcome::ProgramPicked(Some(
                    PathBuf::from("/opt/llama/llama-server"),
                ))),
                _ => None,
            };
            if let Some(o) = o {
                queue.extend(self.model.apply(AppAction::Done(Outcome::Settings(o))));
            }
        }
    }

    /// The writes to config.toml and ui.toml, in order.
    fn writes(&self) -> Vec<Write> {
        self.effects
            .iter()
            .filter_map(|e| match e {
                Effect::Settings(SettingsEffect::Set { key, value }) => {
                    Some(Write::Config(key.clone(), value.clone()))
                }
                Effect::Settings(SettingsEffect::Prefs { theme: Some(t), .. }) => {
                    Some(Write::Theme(t.clone()))
                }
                Effect::Settings(SettingsEffect::Prefs {
                    show_thinking: Some(on),
                    ..
                }) => Some(Write::ShowThinking(*on)),
                _ => None,
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Write {
    Config(String, Value),
    Theme(String),
    ShowThinking(bool),
}

fn builtin_themes() -> Vec<low_view::Theme> {
    low_view::theme::BUILTIN
        .iter()
        .filter_map(|n| low_view::theme::builtin(n))
        .collect()
}

/// A model with Settings open and loaded from the default configuration, a local model,
/// a key in the keychain and one in the environment.
fn model() -> AppModel {
    let mut m = AppModel::new(true);
    m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Open(
        None,
    ))));
    let mut config = serde_json::to_value(low_core::config::Config::default()).unwrap();
    config["local"]["models"] = json!([{"id": "qwen3.5-4b", "path": "/models/q.gguf"}]);
    let loaded = Loaded {
        config,
        error: None,
        keys: vec![
            KeyRow {
                provider: "anthropic".into(),
                from: KeyFrom::Keychain,
            },
            KeyRow {
                provider: "openai".into(),
                from: KeyFrom::Missing,
            },
            KeyRow {
                provider: "openrouter".into(),
                from: KeyFrom::Env("OPENROUTER_API_KEY".into()),
            },
        ],
        accounts: Vec::new(),
        themes: builtin_themes(),
        theme: "low-dark".into(),
        show_thinking: false,
        facts: Facts {
            version: "0.1.0".into(),
            server_binary: Some("/usr/local/bin/llama-server".into()),
            total_ram_mib: Some(16 * 1024),
            ..Facts::default()
        },
    };
    m.apply(AppAction::Done(Outcome::Settings(SettingsOutcome::Loaded(
        Box::new(loaded),
    ))));
    m.keymap = Keymap::new(Platform::Other);
    m
}

fn harness_with(model: AppModel) -> Harness<'static, Page> {
    Harness::builder()
        .with_size(vec2(1200.0, 2400.0))
        .with_max_steps(24)
        .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(
            |ui, p: &mut Page| p.frame(ui),
            Page {
                model,
                cache: UiCache::default(),
                effects: Vec::new(),
                fail: None,
            },
        )
}

fn harness() -> Harness<'static, Page> {
    harness_with(model())
}

fn go(h: &mut Harness<'_, Page>, section: Section) {
    h.get_by_role_and_label(Role::Button, section.title())
        .click();
    h.run();
    assert_eq!(h.state().model.settings.section, section);
}

/// One way of changing a control.
#[derive(Clone, Copy, Debug)]
enum Do {
    Toggle(&'static str),
    /// A segment of a segmented control, a radio card or a theme card.
    Choose(&'static str),
    /// Open a picker and choose an item of its menu.
    Pick(&'static str, &'static str),
    /// Replace a number field's text.
    Number(&'static str, &'static str),
    /// Type into a field, then press Enter.
    Add(&'static str, &'static str),
    Press(&'static str),
}

fn act(h: &mut Harness<'_, Page>, d: Do) {
    match d {
        Do::Toggle(label) => {
            h.get_by_role_and_label(Role::Switch, label).click();
        }
        Do::Choose(label) => {
            h.get_by_role_and_label(Role::RadioButton, label).click();
        }
        Do::Pick(picker, item) => {
            h.get_by_role_and_label(Role::Button, picker).click();
            h.run();
            let node = h
                .query_all_by(|n| {
                    matches!(n.role(), Role::MenuItemRadio | Role::MenuItem)
                        && n.label().as_deref() == Some(item)
                })
                .next()
                .unwrap_or_else(|| panic!("{item} in the {picker} menu"));
            node.click();
        }
        Do::Number(label, text) => {
            h.get_by_role_and_label(Role::TextInput, label).focus();
            h.run();
            h.key_press_modifiers(Modifiers::COMMAND, Key::A);
            h.run();
            h.get_by_role_and_label(Role::TextInput, label)
                .type_text(text);
            h.run();
            h.key_press(Key::Tab);
        }
        Do::Add(field, text) => {
            h.get_by_role_and_label(Role::TextInput, field).focus();
            h.run();
            h.get_by_role_and_label(Role::TextInput, field)
                .type_text(text);
            h.run();
            h.key_press(Key::Enter);
        }
        Do::Press(button) => press_last(h, button),
    }
    h.run();
}

/// Press the last button with this name (the field's own "Add" comes after its list's).
fn press_last(h: &mut Harness<'_, Page>, label: &str) {
    let node = h
        .query_all_by_role_and_label(Role::Button, label)
        .last()
        .unwrap_or_else(|| panic!("a {label} button"));
    node.click();
}

fn send_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "Cmd+Enter"
    } else {
        "Ctrl+Enter"
    }
}

/// Changing each row's control issues the key and value 6.4 names, in page order; every row
/// kept in config.toml or ui.toml is covered.
#[test]
fn every_row_writes_its_key_and_value() {
    use Do::*;
    let c = |k: &str, v: Value| Write::Config(k.to_string(), v);
    let cases: Vec<(Section, &str, Vec<Do>, Write)> = vec![
        (
            Section::General,
            "app.default_view",
            vec![Choose("Terminal")],
            c("app.default_view", json!("terminal")),
        ),
        (
            Section::General,
            "app.on_start",
            vec![Pick("When LOW starts", "Start with a new session")],
            c("app.on_start", json!("new")),
        ),
        (
            Section::General,
            "app.send_key",
            vec![Choose(send_label())],
            c("app.send_key", json!("mod_enter")),
        ),
        (
            Section::General,
            "app.notify.finished",
            vec![Toggle("Notify when a session finishes")],
            c("app.notify.finished", json!(false)),
        ),
        (
            Section::General,
            "app.notify.needs_user",
            vec![Toggle("Notify when a session needs approval or asks")],
            c("app.notify.needs_user", json!(false)),
        ),
        (
            Section::General,
            "app.notify.failed",
            vec![Toggle("Notify when a session fails")],
            c("app.notify.failed", json!(false)),
        ),
        (
            Section::General,
            "app.notify.downloads",
            vec![Toggle("Notify when a download finishes")],
            c("app.notify.downloads", json!(false)),
        ),
        (
            Section::General,
            "app.notify.background_only",
            vec![Toggle("Only when LOW is in the background")],
            c("app.notify.background_only", json!(false)),
        ),
        (
            Section::General,
            "app.notify.sound",
            vec![Toggle("Play a sound")],
            c("app.notify.sound", json!(true)),
        ),
        (
            Section::Appearance,
            "theme",
            vec![Choose("high-contrast")],
            Write::Theme("high-contrast".into()),
        ),
        (
            Section::Appearance,
            "ui.follow_system",
            vec![Toggle("Follow the system's light or dark setting")],
            c("ui.follow_system", json!(true)),
        ),
        (
            Section::Appearance,
            "ui.theme_light",
            vec![Pick("Light theme", "high-contrast")],
            c("ui.theme_light", json!("high-contrast")),
        ),
        (
            Section::Appearance,
            "ui.theme_dark",
            vec![Pick("Dark theme", "mono")],
            c("ui.theme_dark", json!("mono")),
        ),
        (
            Section::Appearance,
            "app.density",
            vec![Choose("Compact")],
            c("app.density", json!("compact")),
        ),
        (
            Section::Appearance,
            "app.text_scale",
            vec![Choose("110 %")],
            c("app.text_scale", json!(110)),
        ),
        (
            Section::Appearance,
            "app.wide_transcript",
            vec![Toggle("Wide transcript")],
            c("app.wide_transcript", json!(true)),
        ),
        (
            Section::Appearance,
            "show_thinking",
            vec![Toggle("Show reasoning")],
            Write::ShowThinking(true),
        ),
        (
            Section::Appearance,
            "app.tool_steps",
            vec![Pick("Tool steps", "Each on its own row")],
            c("app.tool_steps", json!("each")),
        ),
        (
            Section::Appearance,
            "app.wrap_code",
            vec![Toggle("Wrap code")],
            c("app.wrap_code", json!(true)),
        ),
        (
            Section::Appearance,
            "app.reduce_motion",
            vec![Toggle("Reduce motion")],
            c("app.reduce_motion", json!(true)),
        ),
        (
            Section::Appearance,
            "app.low_memory",
            vec![Pick("Low-memory mode", "On")],
            c("app.low_memory", json!("on")),
        ),
        (
            Section::Providers,
            "default_model",
            vec![Pick("Default model", "local/qwen3.5-4b")],
            c("default_model", json!("local/qwen3.5-4b")),
        ),
        (
            Section::Providers,
            "default_effort",
            vec![Pick("Default effort", "Extra high")],
            c("default_effort", json!("xhigh")),
        ),
        (
            Section::LocalModels,
            "local.server_binary",
            vec![Press("Locate…")],
            c("local.server_binary", json!("/opt/llama/llama-server")),
        ),
        (
            Section::LocalModels,
            "local.keep_alive",
            vec![Pick("Keep models loaded", "Always")],
            c("local.keep_alive", json!("always")),
        ),
        (
            Section::LocalModels,
            "local.port",
            vec![Pick("Port", "Fixed"), Number("Port number", "8080")],
            c("local.port", json!(8080)),
        ),
        (
            Section::LocalModels,
            "local.gpu_headroom_mib",
            vec![Number("Memory kept free for the system", "2048")],
            c("local.gpu_headroom_mib", json!(2048)),
        ),
        (
            Section::Permissions,
            "permissions.default_mode",
            vec![Choose("Accept edits")],
            c("permissions.default_mode", json!("accept-edits")),
        ),
        (
            Section::Permissions,
            "permissions.allow",
            vec![Add("New rule for Allow", "bash(cargo test*)")],
            c("permissions.allow", json!(["bash(cargo test*)"])),
        ),
        (
            Section::Permissions,
            "permissions.ask",
            vec![Add("New rule for Ask first", "edit(src/**)")],
            c("permissions.ask", json!(["edit(src/**)"])),
        ),
        (
            Section::Permissions,
            "permissions.deny",
            vec![Add("New rule for Deny", "fetch")],
            c("permissions.deny", json!(["fetch"])),
        ),
        (
            Section::Permissions,
            "permissions.add_dirs",
            vec![Press("Add a folder…")],
            c("permissions.add_dirs", json!(["/work/shared"])),
        ),
        (
            Section::Context,
            "context.auto_compact",
            vec![Toggle("Compact automatically")],
            c("context.auto_compact", json!(false)),
        ),
        (
            Section::Context,
            "context.warn_pct",
            vec![Number("Warn at", "65")],
            c("context.warn_pct", json!(65)),
        ),
        (
            Section::Context,
            "context.compact_pct_local",
            vec![Number("Compact at, local models", "85")],
            c("context.compact_pct_local", json!(85)),
        ),
        (
            Section::Context,
            "context.compact_pct_cloud",
            vec![Number("Compact at, cloud models", "75")],
            c("context.compact_pct_cloud", json!(75)),
        ),
        (
            Section::Context,
            "context.max_read_secs_per_result",
            vec![Number("Longest tool result, local models", "20")],
            c("context.max_read_secs_per_result", json!(20)),
        ),
        (
            Section::Context,
            "context.cloud_result_cap",
            vec![Number("Longest tool result, cloud models", "12000")],
            c("context.cloud_result_cap", json!(12000)),
        ),
        (
            Section::Context,
            "context.cloud_max_tokens",
            vec![Number("Largest window for cloud models", "150000")],
            c("context.cloud_max_tokens", json!(150000)),
        ),
        (
            Section::Context,
            "memory.files",
            vec![Add("New memory file", "NOTES.md")],
            c("memory.files", json!(["LOW.md", "AGENTS.md", "NOTES.md"])),
        ),
        (
            Section::Context,
            "memory.budget_local",
            vec![Number("Memory budget, local", "3000")],
            c("memory.budget_local", json!(3000)),
        ),
        (
            Section::Context,
            "memory.budget_cloud",
            vec![Number("Memory budget, cloud", "9000")],
            c("memory.budget_cloud", json!(9000)),
        ),
        (
            Section::Advanced,
            "anthropic.fallbacks",
            vec![Toggle("Fall back to another Claude model after a refusal")],
            c("anthropic.fallbacks", json!("off")),
        ),
    ];
    let stored: BTreeSet<&str> = ROWS
        .iter()
        .filter(|r| {
            matches!(
                r.store,
                Store::Config(_) | Store::PrefsTheme | Store::PrefsShowThinking
            )
        })
        .map(|r| r.id)
        .collect();
    let covered: BTreeSet<&str> = cases.iter().map(|(_, id, ..)| *id).collect();
    assert_eq!(covered, stored, "every stored row has a case");

    let mut h = harness();
    for (section, id, steps, want) in cases {
        if h.state().model.settings.section != section {
            go(&mut h, section);
        }
        let before = h.state().writes().len();
        for step in steps {
            act(&mut h, step);
        }
        let writes = h.state().writes();
        assert!(writes.len() > before, "{id}: nothing was written");
        assert_eq!(writes.last(), Some(&want), "{id}");
        assert_eq!(h.state().model.settings.pending(), 0, "{id}");
    }
}

/// Rows whose place 6.4 names but config.toml does not have cannot be changed.
#[test]
fn rows_config_toml_lacks_are_disabled() {
    let mut h = harness();
    for (section, picker) in [
        (Section::General, "Check for updates"),
        (Section::Advanced, "Renderer"),
    ] {
        go(&mut h, section);
        let node = h.get_by_role_and_label(Role::Button, picker);
        assert!(node.accesskit_node().is_disabled(), "{picker}");
    }
    assert!(h.state().writes().is_empty());
}

#[test]
fn an_invalid_rule_shows_the_parsers_message() {
    let mut h = harness();
    go(&mut h, Section::Permissions);
    act(&mut h, Do::Add("New rule for Allow", "bash(cargo test"));
    let message = "missing `)` at the end of `bash(cargo test`";
    assert!(
        h.query_by_label(message).is_some(),
        "the parser's message is shown"
    );
    let field = h.get_by_role_and_label(Role::TextInput, "New rule for Allow");
    assert_eq!(field.value().as_deref(), Some("bash(cargo test"));
    assert!(h.state().writes().is_empty(), "nothing is written");
    // Fixing the rule clears the message and adds it.
    h.get_by_role_and_label(Role::TextInput, "New rule for Allow")
        .focus();
    h.run();
    h.key_press(Key::End);
    h.run();
    h.get_by_role_and_label(Role::TextInput, "New rule for Allow")
        .type_text("*)");
    h.run();
    assert!(h.query_by_label(message).is_none());
    // The card's own "Add" (Allow's is the first).
    h.query_all_by_role_and_label(Role::Button, "Add")
        .next()
        .expect("an Add button")
        .click();
    h.run();
    assert_eq!(
        h.state().writes().last(),
        Some(&Write::Config(
            "permissions.allow".into(),
            json!(["bash(cargo test*)"])
        ))
    );
    assert!(h.query_by_label("bash(cargo test*)").is_some());
}

#[test]
fn a_shortcut_already_in_use_shows_the_conflict() {
    let mut h = harness();
    go(&mut h, Section::Keybindings);
    h.get_by_role_and_label(Role::Button, "Command palette shortcut")
        .click();
    h.run();
    h.key_press_modifiers(Modifiers::CTRL | Modifiers::SHIFT, Key::B);
    h.run();
    let kb = &h.state().model.settings.keybindings;
    let conflict = kb.conflict.expect("a conflict");
    assert_eq!(conflict.used_by, Action::ViewInspector);
    assert!(
        painted(&h)
            .iter()
            .any(|(t, _)| t == "Used by Show or hide the inspector"),
        "the field says what uses the chord"
    );
    h.get_by_role_and_label(Role::Button, "Replace").click();
    h.run();
    let state = h.state();
    assert!(state.model.settings.keybindings.conflict.is_none());
    let keymap = &state.model.keymap;
    assert_eq!(
        keymap.chord(Action::Palette),
        Some(Chord::parse("ctrl+shift+b").unwrap()),
        "the app's keymap has the new chord at once"
    );
    assert!(keymap.chords(Action::ViewInspector).is_empty());
    assert!(
        h.query_by_label("Reset Command palette").is_some(),
        "a changed row has Reset"
    );
}

/// Text painted this frame, with its colour.
fn painted<S>(h: &Harness<'_, S>) -> Vec<(String, Color32)> {
    h.output()
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Text(t) => {
                let color = t
                    .galley
                    .job
                    .sections
                    .first()
                    .map(|s| s.format.color)
                    .filter(|c| *c != Color32::PLACEHOLDER)
                    .unwrap_or(t.fallback_color);
                Some((t.galley.text().to_string(), color))
            }
            _ => None,
        })
        .collect()
}

/// Rectangles painted this frame with this fill.
fn filled<S>(h: &Harness<'_, S>, fill: Color32) -> usize {
    h.output()
        .shapes
        .iter()
        .filter(|c| matches!(&c.shape, egui::Shape::Rect(r) if r.fill == fill))
        .count()
}

#[test]
fn search_dims_sections_and_highlights_rows() {
    let mut h = harness();
    go(&mut h, Section::Appearance);
    let c = theme::look_of(&h.ctx).colors();
    assert_eq!(filled(&h, c.accent_soft), 0, "nothing is highlighted");
    h.get_by_role_and_label(Role::TextInput, "Search settings")
        .focus();
    h.run();
    h.get_by_role_and_label(Role::TextInput, "Search settings")
        .type_text("text size");
    h.run();
    h.run();
    let s = &h.state().model.settings;
    assert_eq!(s.query, "text size");
    let search = s.search(&[]);
    assert!(search.highlighted("app.text_scale"));
    assert_eq!(
        filled(&h, c.accent_soft),
        1,
        "the matching row is highlighted"
    );
    let text = painted(&h);
    let color_of = |label: &str| {
        text.iter()
            .find(|(t, _)| t == label)
            .map(|(_, c)| *c)
            .unwrap_or_else(|| panic!("{label} is drawn"))
    };
    assert_eq!(color_of("General"), c.text_disabled, "no match: dimmed");
    assert_eq!(color_of("Context"), c.text_disabled);
    assert_ne!(
        color_of("Appearance"),
        c.text_disabled,
        "a match: not dimmed"
    );
    // Esc clears the search; nothing is dimmed or highlighted.
    h.key_press(Key::Escape);
    h.run();
    h.run();
    assert_eq!(h.state().model.settings.query, "");
    assert_eq!(filled(&h, c.accent_soft), 0);
    let text = painted(&h);
    assert!(
        text.iter()
            .filter(|(t, _)| t == "General")
            .all(|(_, col)| *col != c.text_disabled)
    );
}

#[test]
fn a_row_opened_from_the_palette_is_highlighted() {
    let mut m = model();
    m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Open(
        Some(low_view::app::settings::Target {
            section: Section::Context,
            row: Some("context.warn_pct".into()),
        }),
    ))));
    let h = harness_with(m);
    assert_eq!(h.state().model.settings.section, Section::Context);
    let c = theme::look_of(&h.ctx).colors();
    assert_eq!(filled(&h, c.accent_soft), 1);
}

#[test]
fn choosing_a_theme_changes_the_look() {
    let mut h = harness();
    go(&mut h, Section::Appearance);
    let dark = Palette::resolve(&low_view::theme::low_dark());
    assert_eq!(theme::look_of(&h.ctx).palette, dark);
    h.get_by_role_and_label(Role::RadioButton, "low-light")
        .click();
    h.run();
    let light = Palette::resolve(&low_view::theme::low_light());
    assert_eq!(theme::look_of(&h.ctx).palette, light, "the look is light");
    assert_eq!(
        h.state().writes().last(),
        Some(&Write::Theme("low-light".into()))
    );
    assert_eq!(h.state().model.settings.theme, "low-light");
    // Density and text size change the look too.
    h.get_by_role_and_label(Role::RadioButton, "Compact")
        .click();
    h.run();
    assert_eq!(theme::look_of(&h.ctx).density, low_view::Density::Compact);
    assert_eq!(theme::look_of(&h.ctx).palette, light);
}

#[test]
fn a_failed_write_shows_why_and_the_control_returns() {
    let mut h = harness();
    h.state_mut().fail = Some("cannot write config.toml: read-only".into());
    h.get_by_role_and_label(Role::Switch, "Play a sound")
        .click();
    h.run();
    h.run();
    assert!(
        h.query_by_label_contains("cannot write config.toml: read-only")
            .is_some(),
        "the banner says why"
    );
    assert!(!h.state().model.settings.bool("app.notify.sound"));
    let node = h.get_by_role_and_label(Role::Switch, "Play a sound");
    assert_eq!(
        node.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::False)
    );
}

#[test]
fn providers_show_where_keys_come_from_and_take_a_new_key_hidden() {
    let mut h = harness();
    go(&mut h, Section::Providers);
    let text: Vec<String> = painted(&h).into_iter().map(|(t, _)| t).collect();
    for line in [
        "Key in the keychain",
        "No key",
        "Key from OPENROUTER_API_KEY in your environment",
    ] {
        assert!(text.iter().any(|t| t == line), "{line}");
    }
    h.get_by_role_and_label(Role::Button, "Add key").click();
    h.run();
    let field = h.get_by_role_and_label(Role::PasswordInput, "OpenAI API key");
    field.focus();
    h.run();
    h.get_by_role_and_label(Role::PasswordInput, "OpenAI API key")
        .type_text("sk-secret-1");
    h.run();
    let shown: Vec<String> = painted(&h).into_iter().map(|(t, _)| t).collect();
    assert!(
        !shown.iter().any(|t| t.contains("sk-secret-1")),
        "the key is drawn as dots"
    );
    h.get_by_role_and_label(Role::Button, "Save and test")
        .click();
    h.run();
    let saved = h.state().effects.iter().any(|e| {
        matches!(e, Effect::Settings(SettingsEffect::SaveKey { provider, key })
            if provider == "openai" && key.expose() == "sk-secret-1")
    });
    assert!(saved, "Save and test stores the key");
    assert!(!format!("{:?}", h.state().effects).contains("sk-secret-1"));
}

#[test]
fn back_and_run_setup_again_leave_settings() {
    let mut h = harness();
    go(&mut h, Section::Advanced);
    h.get_by_role_and_label(Role::Button, "Run setup again")
        .click();
    h.run();
    assert_eq!(h.state().model.route, Route::Onboarding(Step::Welcome));
    let mut h = harness();
    h.get_by_role_and_label(Role::Button, "Back to sessions")
        .click();
    h.run();
    assert_eq!(h.state().model.route, Route::Workspace);
    let mut h = harness();
    go(&mut h, Section::LocalModels);
    h.get_by_role_and_label(Role::Button, "Open the model manager")
        .click();
    h.run();
    assert_eq!(
        h.state().model.route,
        Route::Models(low_view::app::ModelsView::Installed)
    );
    assert!(
        h.state().effects.contains(&Effect::LoadModels),
        "the model manager loads its overview"
    );
}

/// The real host: a change goes through the effects into config.toml, in place, keeping
/// the user's comments, and the host reads it back.
#[test]
fn writes_reach_config_toml_through_the_host() {
    use low_app::effects::{Executor, NoPicker};
    use low_app::setup::Setup;
    use low_core::config::Paths;
    use low_core::host::{Host, HostConfig};
    use low_core::secrets::{Keys, MemoryKeyStore};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let home = std::env::temp_dir().join(format!("low-app-settings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let h = home.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    std::fs::create_dir_all(&paths.config).unwrap();
    std::fs::write(
        paths.config_file(),
        "# my settings\n[context]\nwarn_pct = 70 # warn early\n",
    )
    .unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let store = Arc::new(MemoryKeyStore::new());
    let mut hc = HostConfig::new(paths.clone());
    hc.key_store = Some(store.clone());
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
    let mut m = AppModel::new(true);
    let run = |m: &mut AppModel, fx: Vec<Effect>| {
        for e in fx {
            if let Some(o) = exec.run(e, &ctx) {
                let more = m.apply(AppAction::Done(o));
                assert!(more.is_empty());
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
    let fx = m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Open(
        None,
    ))));
    run(&mut m, fx);
    wait(&mut m, &|m| m.settings.loaded);
    assert_eq!(m.settings.int("context.warn_pct"), Some(70));
    assert_eq!(m.settings.theme, "low-dark");
    assert_eq!(m.settings.themes.len(), 4);
    let fx = m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Set {
        key: "context.warn_pct".into(),
        value: json!(60),
    })));
    run(&mut m, fx);
    wait(&mut m, &|m| m.settings.pending() == 0);
    assert_eq!(m.settings.error, None);
    let text = std::fs::read_to_string(paths.config_file()).unwrap();
    assert!(
        text.contains("# my settings") && text.contains("# warn early"),
        "{text}"
    );
    assert_eq!(host.config().context.warn_pct, 60, "the host reads it back");
    // A value the schema refuses is not written, and the control goes back.
    let fx = m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Set {
        key: "context.warn_pct".into(),
        value: json!("lots"),
    })));
    run(&mut m, fx);
    wait(&mut m, &|m| m.settings.pending() == 0);
    assert!(m.settings.error.is_some());
    assert_eq!(m.settings.int("context.warn_pct"), Some(60));
    assert_eq!(host.config().context.warn_pct, 60);
    // A theme goes to ui.toml.
    let fx = m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Theme(
        "light".into(),
    ))));
    run(&mut m, fx);
    let ui_toml = paths.state.join("ui.toml");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ui_toml.exists() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    wait(&mut m, &|_| {
        std::fs::read_to_string(&ui_toml).is_ok_and(|t| t.contains("low-light"))
    });
    rt.block_on(host.shutdown());
    let _ = std::fs::remove_dir_all(&home);
}

/// The shell's route mounts the page: Mod+, (`OpenSettings`) loads Settings, the frame draws
/// it, and Esc leaves.
#[test]
fn the_settings_route_draws_the_page_and_esc_leaves() {
    use low_view::app::SettingsSection;
    let mut m = model();
    m.route = Route::Workspace;
    let fx = m.apply(AppAction::Ui(UiAction::OpenSettings(
        SettingsSection::Context,
    )));
    assert_eq!(m.route, Route::Settings(SettingsSection::Context));
    assert_eq!(m.settings.section, Section::Context);
    assert_eq!(fx, [Effect::Settings(SettingsEffect::Load)]);
    struct Shell {
        model: AppModel,
        cache: UiCache,
    }
    let mut h = Harness::builder()
        .with_size(vec2(1200.0, 1600.0))
        .with_max_steps(24)
        .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(
            |ui, s: &mut Shell| {
                for a in low_app::ui::frame(ui, &s.model, &mut s.cache, None) {
                    s.model.apply(AppAction::Ui(a));
                }
            },
            Shell {
                model: m,
                cache: UiCache::default(),
            },
        );
    assert!(h.query_by_label("Search settings").is_some());
    assert!(
        h.query_by_role_and_label(Role::TextInput, "Warn at")
            .is_some(),
        "the Context section"
    );
    h.get_by_role_and_label(Role::Button, "Providers").click();
    h.run();
    assert_eq!(
        h.state().model.route,
        Route::Settings(SettingsSection::Providers)
    );
    h.key_press(Key::Escape);
    h.run();
    assert_eq!(h.state().model.route, Route::Workspace);
}
