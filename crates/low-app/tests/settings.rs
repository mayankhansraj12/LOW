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
use low_app::ui::pages::settings::{general, settings_page};
use low_app::ui::theme::{self, Look};
use low_types::{AccountInfo, AppEvent, JobEvent, JobId, SignInState};
use low_view::Palette;
use low_view::app::settings::{
    AccountRow, Facts, KeyChecked, KeyFrom, KeyRow, Loaded, Os, Section, SettingsAction,
    SettingsEffect, SettingsJob, SettingsOutcome, Store, app_rows, shown_on,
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
    /// The accounts `LoadAccounts` reads, and the id of the next job started.
    accounts: Vec<AccountRow>,
    next_job: u64,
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
                SettingsEffect::LoadAccounts => {
                    Some(SettingsOutcome::Accounts(self.accounts.clone()))
                }
                SettingsEffect::SignIn { provider, .. } => {
                    Some(self.started(SettingsJob::SignIn(provider)))
                }
                SettingsEffect::SignOut(provider) => {
                    Some(self.started(SettingsJob::SignOut(provider)))
                }
                SettingsEffect::PlanModels(provider) => {
                    Some(self.started(SettingsJob::PlanModels(provider)))
                }
                _ => None,
            };
            if let Some(o) = o {
                queue.extend(self.model.apply(AppAction::Done(Outcome::Settings(o))));
            }
        }
    }

    fn started(&mut self, job: SettingsJob) -> SettingsOutcome {
        self.next_job += 1;
        SettingsOutcome::JobStarted {
            id: JobId(self.next_job),
            job,
        }
    }

    /// An event of the host's job `id`, and the effects it leads to.
    fn job(&mut self, id: u64, event: JobEvent) {
        let fx = self.model.apply(AppAction::Host(AppEvent::Job {
            id: JobId(id),
            event,
        }));
        self.run(fx);
    }

    /// The pages opened in the browser, in order.
    fn opened(&self) -> Vec<String> {
        self.effects
            .iter()
            .filter_map(|e| match e {
                Effect::OpenUrl(u) => Some(u.clone()),
                _ => None,
            })
            .collect()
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
                checked: None,
            },
            KeyRow {
                provider: "openai".into(),
                from: KeyFrom::Missing,
                checked: None,
            },
            KeyRow {
                provider: "openrouter".into(),
                from: KeyFrom::Env("OPENROUTER_API_KEY".into()),
                checked: None,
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
        layers: Default::default(),
    };
    m.apply(AppAction::Done(Outcome::Settings(SettingsOutcome::Loaded(
        Box::new(loaded),
    ))));
    // The models to choose, as the host lists them for this configuration.
    m.apply(AppAction::Done(Outcome::ModelRows(vec![
        low_types::ModelRow {
            hint: None,
            id: "local/qwen3.5-4b".into(),
            name: "qwen3.5-4b".into(),
            provider: "local".into(),
            group: "Local models".into(),
            source: low_types::ModelRowSource::Local,
            state: None,
            fit: None,
            read_tps: None,
        },
    ])));
    m.keymap = Keymap::new(Platform::Other);
    m
}

fn harness_with(model: AppModel) -> Harness<'static, Page> {
    Harness::builder()
        .with_size(vec2(1200.0, 2400.0))
        .with_max_steps(24)
        .with_context_setup(|ctx| {
            theme::apply(ctx, Look::new(&low_view::theme::low_dark()));
            // The tests run with LOW_KEYCHAIN=off; the page is drawn as without it.
            low_app::ui::pages::settings::set_keychain_off(ctx, false);
        })
        .build_ui_state(
            |ui, p: &mut Page| p.frame(ui),
            Page {
                model,
                cache: UiCache::default(),
                effects: Vec::new(),
                fail: None,
                accounts: Vec::new(),
                next_job: 40,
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
    let mut cases: Vec<(Section, &str, Vec<Do>, Write)> = vec![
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
            "tools.web_search",
            vec![Toggle("Let cloud models search the web")],
            c("tools.web_search", json!(false)),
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
            Section::General,
            "attachments.image_detail",
            vec![Pick("Image detail", "Standard")],
            c("attachments.image_detail", json!("standard")),
        ),
        (
            Section::General,
            "attachments.pdf",
            vec![Pick("PDFs", "Always as text")],
            c("attachments.pdf", json!("text")),
        ),
        (
            Section::General,
            "attachments.strip_metadata",
            vec![Toggle("Remove location and camera details from images")],
            c("attachments.strip_metadata", json!(false)),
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
            "ui.reasoning",
            vec![Pick("What reasoning shows", "Summaries")],
            c("ui.reasoning", json!("summaries")),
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
            "app.motion",
            vec![Pick("Motion", "Reduced")],
            c("app.motion", json!("reduced")),
        ),
        (
            Section::Appearance,
            "app.intro",
            vec![Pick("Launch animation", "Never")],
            c("app.intro", json!("never")),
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
            vec![Pick("Default model", "qwen3.5-4b")],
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
            Section::Context,
            "cache.stable_ttl",
            vec![Pick("Keep the instructions cached for", "5 minutes")],
            c("cache.stable_ttl", json!("5m")),
        ),
        (
            Section::Context,
            "cache.tail_ttl",
            vec![Pick("Keep the conversation cached for", "1 hour")],
            c("cache.tail_ttl", json!("1h")),
        ),
        (
            Section::Context,
            "agent.narrate",
            vec![Toggle("Remind the model to say what it is doing")],
            c("agent.narrate", json!("off")),
        ),
        (
            Section::Context,
            "agent.max_steps",
            vec![Number("Most steps for one message", "300")],
            c("agent.max_steps", json!(300)),
        ),
        (
            Section::Permissions,
            "sandbox.enabled",
            vec![Toggle("Run commands in the OS sandbox")],
            c("sandbox.enabled", json!(true)),
        ),
        (
            Section::Permissions,
            "sandbox.network",
            // Windows offers the allowlist greyed out (no sandbox there holds commands to
            // the proxy): it picks On.
            if cfg!(windows) {
                vec![Pick("Network for sandboxed commands", "On")]
            } else {
                vec![Pick("Network for sandboxed commands", "Allowlist")]
            },
            if cfg!(windows) {
                c("sandbox.network", json!(true))
            } else {
                c("sandbox.network", json!("allowlist"))
            },
        ),
        // The allowlist's lists (plan-windows-shell 2.5): a switch a set, a list of domains.
        (
            Section::Permissions,
            "sandbox.allow_sets",
            vec![Toggle("GitHub")],
            c("sandbox.allow_sets", json!(["github"])),
        ),
        (
            Section::Permissions,
            "sandbox.allow_domains",
            vec![Add("New entry for Other domains", "internal.example.com")],
            c("sandbox.allow_domains", json!(["internal.example.com"])),
        ),
        (
            Section::Advanced,
            "advanced.renderer",
            vec![Pick("Renderer", "OpenGL")],
            c("app.renderer", json!("opengl")),
        ),
        (
            Section::Advanced,
            "anthropic.fallbacks",
            vec![Toggle("Fall back to another Claude model after a refusal")],
            c("anthropic.fallbacks", json!("off")),
        ),
        // The terminal round's rows the apps took (plan-tui-settings 1.5, owner Q2).
        (
            Section::General,
            "attachments.max_file_mb",
            vec![Number("Largest file", "50")],
            c("attachments.max_file_mb", json!(50)),
        ),
        (
            Section::General,
            "attachments.keep_days",
            vec![Number("Remove unused files after", "14")],
            c("attachments.keep_days", json!(14)),
        ),
        (
            Section::General,
            "usage.record",
            vec![Toggle("Keep the usage history")],
            c("usage.record", json!(false)),
        ),
        (
            Section::Providers,
            "secrets.store",
            // It asks first; the answer is the choice's label.
            vec![Choose("A private file"), Press("A private file")],
            c("secrets.store", json!("file")),
        ),
        (
            Section::LocalModels,
            "local.idle_minutes",
            vec![Number("Stop an idle model after", "30")],
            c("local.idle_minutes", json!(30)),
        ),
        (
            Section::Mcp,
            "mcp.max_tools_full",
            vec![Number("Most tools offered to cloud models", "30")],
            c("mcp.max_tools_full", json!(30)),
        ),
        (
            Section::Mcp,
            "mcp.max_tokens_full",
            vec![Number(
                "Most tokens for their descriptions, cloud models",
                "5000",
            )],
            c("mcp.max_tokens_full", json!(5000)),
        ),
        (
            Section::Mcp,
            "mcp.max_tools_lean",
            vec![Number("Most tools offered to local models", "4")],
            c("mcp.max_tools_lean", json!(4)),
        ),
        (
            Section::Mcp,
            "mcp.max_tokens_lean",
            vec![Number(
                "Most tokens for their descriptions, local models",
                "800",
            )],
            c("mcp.max_tokens_lean", json!(800)),
        ),
        (
            Section::Mcp,
            "mcp.idle_minutes",
            vec![Number("Stop an idle server after", "20")],
            c("mcp.idle_minutes", json!(20)),
        ),
        (
            Section::Advanced,
            "agents.enabled",
            vec![Toggle("Let the model start sub-agents")],
            c("agents.enabled", json!(false)),
        ),
        (
            Section::Advanced,
            "agents.local",
            vec![Toggle("Also for local models")],
            c("agents.local", json!(true)),
        ),
        (
            Section::Advanced,
            "agents.max_steps",
            vec![Number("Most steps", "60")],
            c("agents.max_steps", json!(60)),
        ),
        (
            Section::Advanced,
            "agents.timeout_secs",
            vec![Number("Time limit", "600")],
            c("agents.timeout_secs", json!(600)),
        ),
        (
            Section::Advanced,
            "agents.max_tokens",
            vec![Number("Most input tokens", "200000")],
            c("agents.max_tokens", json!(200000)),
        ),
        (
            Section::Advanced,
            "agents.parallel",
            vec![Number("Run at once", "24")],
            c("agents.parallel", json!(24)),
        ),
        (
            Section::Advanced,
            "agents.turn_max_tokens",
            vec![Number("Most input tokens per turn", "500000")],
            c("agents.turn_max_tokens", json!(500000)),
        ),
        (
            Section::Advanced,
            "agents.turn_timeout_secs",
            vec![Number("Time limit per turn", "600")],
            c("agents.turn_timeout_secs", json!(600)),
        ),
        (
            Section::Advanced,
            "agents.turn_max_cost_usd",
            vec![Number("Most cost per turn", "2")],
            c("agents.turn_max_cost_usd", json!(2)),
        ),
        (
            Section::Advanced,
            "agents.tools",
            vec![Add("New entry for Tools", "ls")],
            c(
                "agents.tools",
                json!(["bash", "fetch", "glob", "grep", "read", "ls"]),
            ),
        ),
        (
            Section::Advanced,
            "app.editor",
            vec![Add("Open files with", "code -g {path}:{line}")],
            c("app.editor", json!("code -g {path}:{line}")),
        ),
        // A command's limits and rewind of commands (plan-windows-shell 2.3, 2.4).
        (
            Section::Advanced,
            "shell.timeout_secs",
            vec![Number("A command's time limit", "300")],
            c("shell.timeout_secs", json!(300)),
        ),
        (
            Section::Advanced,
            "shell.max_timeout_secs",
            vec![Number("The longest a command may ask for", "1200")],
            c("shell.max_timeout_secs", json!(1200)),
        ),
        (
            Section::Advanced,
            "shell.background_max",
            vec![Number("Background commands at once", "4")],
            c("shell.background_max", json!(4)),
        ),
        (
            Section::Advanced,
            "rewind.commands",
            vec![Toggle("Rewind covers commands")],
            c("rewind.commands", json!(false)),
        ),
    ];
    // The shell itself is drawn on Windows only (plan-windows-shell 2.1).
    if cfg!(windows) {
        cases.extend([
            (
                Section::Advanced,
                "shell.windows",
                vec![Pick("Shell on Windows", "PowerShell 7")],
                c("shell.windows", json!("pwsh")),
            ),
            (
                Section::Advanced,
                "shell.path",
                vec![Add("Where the shell is", r"C:\Git\bin\bash.exe")],
                c("shell.path", json!(r"C:\Git\bin\bash.exe")),
            ),
        ]);
    }
    let stored: BTreeSet<&str> = app_rows()
        .filter(|r| shown_on(r, Os::current()))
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

/// Advanced › Renderer is kept in `[app] renderer` (12.7), so it can be changed.
#[test]
fn the_renderer_is_written_to_app_renderer() {
    let mut h = harness();
    go(&mut h, Section::Advanced);
    let node = h.get_by_role_and_label(Role::Button, "Renderer");
    assert!(!node.accesskit_node().is_disabled(), "Renderer");
    act(&mut h, Do::Pick("Renderer", "OpenGL"));
    assert_eq!(
        h.state().writes().last(),
        Some(&Write::Config("app.renderer".into(), json!("opengl")))
    );
    act(&mut h, Do::Pick("Renderer", "Automatic"));
    assert_eq!(
        h.state().writes().last(),
        Some(&Write::Config("app.renderer".into(), json!("auto")))
    );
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
    // The card's own "Add" (the sandbox's other domains have the first; Allow's is next).
    h.query_all_by_role_and_label(Role::Button, "Add")
        .nth(1)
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
        assert!(text.iter().any(|t| t == line), "{line}: {text:?}");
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

/// "Remove" on a custom server takes its `[providers.<id>]` table out of config.toml
/// (`settings.unset`), and its stored key with it.
#[test]
fn a_custom_server_is_removed_with_its_key() {
    let mut m = model();
    let mut config = m.settings.config.clone();
    config["providers"]["lab"] = json!({
        "type": "openai-compatible",
        "base_url": "http://10.0.0.5:8000/v1",
    });
    let loaded = Loaded {
        config,
        error: None,
        keys: vec![KeyRow {
            provider: "lab".into(),
            from: KeyFrom::Keychain,
            checked: None,
        }],
        accounts: Vec::new(),
        themes: builtin_themes(),
        theme: "low-dark".into(),
        show_thinking: false,
        facts: Facts::default(),
        layers: Default::default(),
    };
    m.apply(AppAction::Done(Outcome::Settings(SettingsOutcome::Loaded(
        Box::new(loaded),
    ))));
    let mut h = harness_with(m);
    go(&mut h, Section::Providers);
    assert!(painted(&h).iter().any(|(t, _)| t.contains("10.0.0.5")));
    press_last(&mut h, "Remove");
    h.run();
    let fx = &h.state().effects;
    assert!(
        fx.contains(&Effect::Settings(SettingsEffect::Unset(
            "providers.lab".into()
        ))),
        "{fx:?}"
    );
    assert!(fx.contains(&Effect::Settings(SettingsEffect::RemoveKey("lab".into()))));
    assert!(
        !painted(&h).iter().any(|(t, _)| t.contains("10.0.0.5")),
        "the row goes at once"
    );
}

/// "Copy diagnostics" makes `low doctor`'s report off the UI thread, then copies it.
#[test]
fn copy_diagnostics_copies_what_low_doctor_prints() {
    let mut h = harness();
    go(&mut h, Section::Advanced);
    h.get_by_role_and_label(Role::Button, "Copy diagnostics")
        .click();
    h.run();
    assert!(
        h.state()
            .effects
            .contains(&Effect::Settings(SettingsEffect::Diagnostics))
    );
    assert!(h.state().model.settings.diagnosing);
    let fx = h.state_mut().model.apply(AppAction::Done(Outcome::Settings(
        SettingsOutcome::Diagnostics("low 0.1.0\n".into()),
    )));
    assert_eq!(fx, [Effect::Copy("low 0.1.0\n".into())]);
    assert!(!h.state().model.settings.diagnosing);
    assert!(
        h.state()
            .model
            .toasts
            .iter()
            .any(|t| t.text == low_view::app::settings::COPIED_DIAGNOSTICS)
    );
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
        Route::Models(low_view::app::ModelsView::Library)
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
    // Nothing answers here: a sign-in started below never leaves this computer.
    hc.endpoints = low_core::setup::Endpoints::all_at("http://127.0.0.1:9");
    let (host, mut events) = {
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
    // The three keys settings::locate once refused write through too (plan-tui-settings
    // 1.3, finding 5).
    for (key, value) in [
        ("secrets.store", json!("file")),
        ("usage.record", json!(false)),
        ("app.editor", json!("code -g {path}:{line}")),
    ] {
        let fx = m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Set {
            key: key.into(),
            value: value.clone(),
        })));
        run(&mut m, fx);
        wait(&mut m, &|m| m.settings.pending() == 0);
        assert_eq!(m.settings.error, None, "{key}");
        assert_eq!(m.settings.value(key), Some(&value), "{key}");
    }
    let c = host.config();
    assert_eq!(c.secrets.store, low_core::config::SecretStore::File);
    assert!(!c.usage.record);
    assert_eq!(c.app.editor.as_deref(), Some("code -g {path}:{line}"));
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
    // Another ChatGPT account: its slot is written, the accounts are read again, and that
    // slot signs in.
    for a in [
        SettingsAction::AddAccount,
        SettingsAction::AccountName("chatgpt-work".into()),
        SettingsAction::SaveAccount,
    ] {
        let fx = m.apply(AppAction::Ui(UiAction::Settings(a)));
        run(&mut m, fx);
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while !(m.settings.account_draft.is_none()
        && m.settings
            .accounts
            .iter()
            .any(|a| a.provider == "chatgpt-work")
        && m.settings
            .sign_ins
            .get("chatgpt-work")
            .is_some_and(|w| w.job.is_some()))
    {
        assert!(
            Instant::now() < deadline,
            "timed out: {:?}",
            m.settings.account_draft
        );
        if let Ok(low_app::bus::Inbound::Action(a)) = inbox.recv_timeout(Duration::from_millis(50))
        {
            let fx = m.apply(a);
            run(&mut m, fx);
        }
    }
    let text = std::fs::read_to_string(paths.config_file()).unwrap();
    assert!(
        text.contains("[providers.chatgpt-work]") && text.contains("type = \"chatgpt\""),
        "{text}"
    );
    assert!(text.contains("# my settings"), "comments kept");
    let fx = m.apply(AppAction::Ui(UiAction::Settings(
        SettingsAction::CancelSignIn("chatgpt-work".into()),
    )));
    run(&mut m, fx);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !m.settings.sign_ins.is_empty() {
        assert!(Instant::now() < deadline, "the sign-in did not stop");
        match events.try_recv() {
            Ok(e) => {
                let fx = m.apply(AppAction::Host(e));
                run(&mut m, fx);
            }
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    assert!(
        m.settings.account_notes.is_empty(),
        "Cancel says nothing: {:?}",
        m.settings.account_notes
    );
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

// ---------------------------------------------------------------------------------------
// ChatGPT accounts (Providers)

const START: &str = "http://127.0.0.1:49153/auth/start?a=Qm8sLx2nVd0aYe";

fn ada(state: SignInState, plan: bool) -> AccountInfo {
    AccountInfo {
        state,
        label: Some("ada@example.com".into()),
        email: Some("ada@example.com".into()),
        plan_usage: plan,
    }
}

fn finished(ok: bool, message: &str, data: Value) -> JobEvent {
    JobEvent::Finished {
        ok,
        message: message.into(),
        data: (!data.is_null()).then_some(data),
    }
}

fn button_enabled<S>(h: &Harness<'_, S>, label: &str) -> bool {
    !h.get_by_role_and_label(Role::Button, label)
        .accesskit_node()
        .is_disabled()
}

/// From "Use your ChatGPT plan" to signed in, then signed out with OpenAI not confirming,
/// and "Register again": the page opens once per job, and no token is ever shown.
#[test]
fn a_chatgpt_account_signs_in_and_out_from_providers() {
    let mut h = harness();
    go(&mut h, Section::Providers);
    assert!(
        h.query_by_role_and_label(Role::Group, "Use your ChatGPT plan")
            .is_some()
    );
    assert!(
        h.query_by_label(
            "Complete eligible AI requests in LOW with usage included in your ChatGPT plan \
             or credits balance. LOW is free and adds no charge."
        )
        .is_some()
    );
    assert!(
        h.query_by_role_and_label(Role::Button, "Sign out")
            .is_none()
    );
    h.get_by_role_and_label(Role::Button, "Continue with ChatGPT")
        .click();
    h.run();
    assert!(
        h.state()
            .effects
            .contains(&Effect::Settings(SettingsEffect::SignIn {
                provider: "chatgpt".into(),
                consent: false,
                fresh: false,
            }))
    );
    assert!(
        h.query_by_label("Finish signing in in your browser.")
            .is_some()
    );
    assert!(!button_enabled(&h, "Open the page again"), "no page yet");
    assert!(button_enabled(&h, "Cancel"));
    // The job's page opens in the browser, once.
    h.state_mut()
        .job(41, JobEvent::OpenUrl { url: START.into() });
    h.state_mut()
        .job(41, JobEvent::OpenUrl { url: START.into() });
    h.run();
    assert_eq!(h.state().opened(), [START]);
    h.get_by_role_and_label(Role::Button, "Open the page again")
        .click();
    h.run();
    assert_eq!(h.state().opened(), [START, START]);
    // Signed in: the card gives way to the account's row.
    h.state_mut().accounts = vec![AccountRow {
        search_refused: Vec::new(),
        provider: "chatgpt".into(),
        account: ada(SignInState::SignedIn, true),
        stored: Some(KeyFrom::Keychain),
    }];
    let result = json!({"provider": "chatgpt", "first_time": true,
        "account": {"state": "signed_in", "label": "ada@example.com",
                    "email": "ada@example.com", "plan_usage": true}});
    h.state_mut()
        .job(41, finished(true, "Signed in as ada@example.com", result));
    h.run();
    assert!(h.state().model.plan_welcome, "the first time");
    assert!(
        h.query_by_role_and_label(Role::Group, "Use your ChatGPT plan")
            .is_none()
    );
    assert!(h.query_by_label("Signed in as ada@example.com").is_some());
    assert!(
        h.query_all_by_label("ChatGPT plan").count() >= 2,
        "its chip, and the tile"
    );
    h.get_by_role_and_label(Role::Button, "Manage usage")
        .click();
    h.run();
    assert_eq!(
        h.state().opened().last().map(String::as_str),
        Some(low_types::CHATGPT_USAGE_URL)
    );
    // Web search on the plan: off by default, a toggle that writes the provider's setting
    // (its type first, a built-in slot having no table yet).
    assert!(
        h.query_by_label("Uses ChatGPT's own web search. Off by default.")
            .is_some()
    );
    h.get_by_label("Let ChatGPT search the web").click();
    h.run();
    for (key, value) in [
        ("providers.chatgpt.type", json!("chatgpt")),
        ("providers.chatgpt.web_search", json!(true)),
    ] {
        assert!(
            h.state()
                .effects
                .contains(&Effect::Settings(SettingsEffect::Set {
                    key: key.into(),
                    value,
                })),
            "{key}"
        );
    }
    // A model that refused it, as refusals.toml remembers: the card says so.
    h.state_mut().model.settings.accounts[0].search_refused = vec!["gpt-6-luna".into()];
    h.run();
    assert!(
        h.query_by_label("ChatGPT plan: web search is not available for gpt-6-luna.")
            .is_some()
    );
    // Sign out: OpenAI does not confirm, so the row says so; the account stays listed.
    h.get_by_role_and_label(Role::Button, "Sign out").click();
    h.run();
    assert!(h.query_by_label("Signing out").is_some());
    let job = h.state().next_job;
    h.state_mut().accounts[0].account = ada(SignInState::SignedOut, false);
    h.state_mut().accounts[0].stored = None;
    let result = json!({"provider": "chatgpt", "revoked": false,
        "account": {"state": "signed_out", "label": "ada@example.com",
                    "email": "ada@example.com", "plan_usage": false}});
    h.state_mut()
        .job(job, finished(true, "Signed out of ChatGPT", result));
    h.run();
    assert!(h.query_by_label("Not signed in").is_some());
    assert!(
        h.query_by_label(
            "Signed out on this computer. OpenAI did not confirm it; you can disconnect LOW \
             in ChatGPT settings."
        )
        .is_some()
    );
    h.get_by_role_and_label(Role::Button, "Register again")
        .click();
    h.run();
    assert!(
        h.state()
            .effects
            .contains(&Effect::Settings(SettingsEffect::SignIn {
                provider: "chatgpt".into(),
                consent: false,
                fresh: true,
            }))
    );
    // Nothing on the page looks like a token.
    let labels: Vec<String> = h
        .query_all_by(|n| n.label().is_some())
        .filter_map(|n| n.accesskit_node().label())
        .collect();
    assert!(
        labels
            .iter()
            .all(|l| !l.contains("auth/start") && !l.contains("Bearer"))
    );
}

/// A sign-in that fails says why in the plan's words; Cancel says nothing.
#[test]
fn a_chatgpt_sign_in_that_fails_or_is_cancelled() {
    let mut h = harness();
    go(&mut h, Section::Providers);
    h.get_by_role_and_label(Role::Button, "Continue with ChatGPT")
        .click();
    h.run();
    h.state_mut()
        .job(41, JobEvent::OpenUrl { url: START.into() });
    h.run();
    h.get_by_role_and_label(Role::Button, "Cancel").click();
    h.run();
    assert!(
        h.state().effects.contains(&Effect::CancelJob(JobId(41))),
        "the job is cancelled"
    );
    h.state_mut()
        .job(41, finished(false, "Cancelled.", Value::Null));
    h.run();
    assert!(h.query_by_label("Cancelled.").is_none());
    assert!(
        h.query_by_role_and_label(Role::Button, "Register again")
            .is_none()
    );
    // Timed out: the sentence, and "Register again".
    h.get_by_role_and_label(Role::Button, "Continue with ChatGPT")
        .click();
    h.run();
    let timeout = "Sign-in timed out. Try again. If the browser showed an error from OpenAI, \
                   choose Register again.";
    h.state_mut().job(42, finished(false, timeout, Value::Null));
    h.run();
    assert!(h.query_by_label(timeout).is_some());
    assert!(button_enabled(&h, "Register again"));
}

/// The states of an account's row: plan use off asks for consent, an expired sign-in asks
/// to sign in again.
#[test]
fn chatgpt_rows_offer_what_their_state_needs() {
    let mut m = model();
    m.apply(AppAction::Done(Outcome::Settings(
        SettingsOutcome::Accounts(vec![
            AccountRow {
                search_refused: Vec::new(),
                provider: "chatgpt".into(),
                account: ada(SignInState::SignedIn, false),
                stored: Some(KeyFrom::File),
            },
            AccountRow {
                search_refused: Vec::new(),
                provider: "chatgpt-work".into(),
                account: AccountInfo {
                    label: Some("ada@work.example (chatgpt-work)".into()),
                    ..ada(SignInState::Expired, false)
                },
                stored: None,
            },
        ]),
    )));
    let mut h = harness_with(m);
    go(&mut h, Section::Providers);
    assert!(
        h.query_by_label(
            "Signed in as ada@example.com, but ChatGPT plan use isn't enabled for LOW. Enable \
             it, or use an API key."
        )
        .is_some()
    );
    assert!(
        h.query_by_label("Your ChatGPT sign-in has expired or was disconnected. Sign in again.")
            .is_some()
    );
    assert!(
        h.query_by_role_and_label(Role::Group, "chatgpt-work")
            .is_some()
    );
    assert!(
        h.query_by_role_and_label(Role::Group, "Use your ChatGPT plan")
            .is_none()
    );
    h.get_by_role_and_label(Role::Button, "Enable ChatGPT plan usage")
        .click();
    h.run();
    assert!(
        h.state()
            .effects
            .contains(&Effect::Settings(SettingsEffect::SignIn {
                provider: "chatgpt".into(),
                consent: true,
                fresh: false,
            }))
    );
    // The expired slot signs in again under its own id.
    h.get_by_role_and_label(Role::Button, "Continue with ChatGPT")
        .click();
    h.run();
    assert!(
        h.state()
            .effects
            .contains(&Effect::Settings(SettingsEffect::SignIn {
                provider: "chatgpt-work".into(),
                consent: false,
                fresh: false,
            }))
    );
}

/// "You're using your ChatGPT plan" over the app once, closed by "Got it".
#[test]
fn the_first_plan_sign_in_shows_the_welcome_once() {
    let mut m = model();
    m.route = Route::Workspace;
    m.plan_welcome = true;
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
    assert!(h.query_by_label("You're using your ChatGPT plan").is_some());
    assert!(
        h.query_by_label(
            "Eligible AI requests in LOW use your ChatGPT plan. You can manage usage in \
             ChatGPT settings."
        )
        .is_some()
    );
    h.get_by_role_and_label(Role::Button, "Got it").click();
    h.run();
    assert!(!h.state().model.plan_welcome);
    assert!(h.query_by_label("You're using your ChatGPT plan").is_none());
}

/// "Add another ChatGPT account": a name that is not taken, then "Save and sign in"
/// writes its slot and signs in to it alone; the help line says LOW never switches.
#[test]
fn another_chatgpt_account_is_added_from_providers() {
    let mut h = harness();
    // What the host reads back once the slot is in config.toml.
    h.state_mut().accounts = vec![AccountRow {
        search_refused: Vec::new(),
        provider: "chatgpt-work".into(),
        account: AccountInfo::default(),
        stored: None,
    }];
    go(&mut h, Section::Providers);
    // "Add a provider" › "ChatGPT plan": another account, as one is listed already.
    h.get_by_role_and_label(Role::Button, "ChatGPT plan")
        .click();
    h.run();
    assert!(
        h.query_by_label_contains(
            "Requests use the account of the model you choose; LOW never switches accounts by \
             itself."
        )
        .is_some()
    );
    h.get_by_role_and_label(Role::TextInput, "Account name")
        .focus();
    h.run();
    h.get_by_role_and_label(Role::TextInput, "Account name")
        .type_text("anthropic");
    h.run();
    h.get_by_role_and_label(Role::Button, "Save and sign in")
        .click();
    h.run();
    assert!(
        h.query_by_label_contains("anthropic is taken already.")
            .is_some()
    );
    h.get_by_role_and_label(Role::TextInput, "Account name")
        .focus();
    h.run();
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run();
    h.get_by_role_and_label(Role::TextInput, "Account name")
        .type_text("chatgpt-work");
    h.run();
    h.get_by_role_and_label(Role::Button, "Save and sign in")
        .click();
    h.run();
    let fx = &h.state().effects;
    let set = Effect::Settings(SettingsEffect::Set {
        key: "providers.chatgpt-work.type".into(),
        value: json!("chatgpt"),
    });
    let sign_in = Effect::Settings(SettingsEffect::SignIn {
        provider: "chatgpt-work".into(),
        consent: false,
        fresh: false,
    });
    let at = |e: &Effect| fx.iter().position(|x| x == e);
    assert!(at(&set).is_some() && at(&set) < at(&sign_in), "{fx:?}");
    assert!(fx.contains(&Effect::Settings(SettingsEffect::LoadAccounts)));
    assert!(
        !fx.iter().any(|e| matches!(e,
            Effect::Settings(SettingsEffect::SignIn { provider, .. }) if provider == "chatgpt")),
        "only the new slot signs in"
    );
    assert!(
        h.query_by_role_and_label(Role::TextInput, "Account name")
            .is_none()
    );
    assert!(
        h.query_by_role_and_label(Role::Group, "chatgpt-work")
            .is_some(),
        "its row"
    );
    assert!(
        h.query_by_label("Finish signing in in your browser.")
            .is_some()
    );
}

/// The providers page of plan-frontier 5.4: a card's state line comes from its last key
/// test, "Models" hides a model from the pickers (starting a built-in provider's table
/// with its type), "Usage this month" opens Usage, and "Add a provider" opens each setup
/// in place. Nothing is tested until Test is pressed.
#[test]
fn provider_cards_say_their_last_test_and_hide_models() {
    let mut m = model();
    let day = 86_400_000i64;
    m.clock.unix = 1_795_773_600;
    let now_ms = m.clock.unix * 1000;
    m.settings.keys[0].checked = Some(KeyChecked {
        at_ms: now_ms - 3_600_000,
        ok: true,
        latency_ms: Some(420),
    });
    m.settings.keys[2].checked = Some(KeyChecked {
        at_ms: now_ms - day - 3_600_000,
        ok: false,
        latency_ms: None,
    });
    let cloud = |id: &str, name: &str| low_types::ModelRow {
        hint: None,
        id: format!("anthropic/{id}"),
        name: name.into(),
        provider: "anthropic".into(),
        group: "Anthropic".into(),
        source: low_types::ModelRowSource::ApiKey,
        state: None,
        fit: None,
        read_tps: None,
    };
    let mut rows = m.models.rows.clone();
    rows.push(cloud("claude-opus-5-5", "Claude Opus 5.5"));
    rows.push(cloud("claude-haiku-5-5", "Claude Haiku 5.5"));
    m.apply(AppAction::Done(Outcome::ModelRows(rows)));
    let mut h = harness_with(m);
    go(&mut h, Section::Providers);
    let text: Vec<String> = painted(&h).into_iter().map(|(t, _)| t).collect();
    for line in [
        "Connected · tested today, 420 ms",
        "Key in the keychain · 2 models",
        "No key",
        "Not working · the last test failed yesterday",
    ] {
        assert!(text.iter().any(|t| t == line), "{line}: {text:?}");
    }
    assert!(
        !h.state()
            .effects
            .iter()
            .any(|e| matches!(e, Effect::Settings(SettingsEffect::TestKey(_)))),
        "nothing is tested until Test is pressed"
    );

    // "Models": both shown; switching one off writes the table's type, then `hide`.
    let models = h
        .query_all_by_role_and_label(Role::Button, "Models")
        .next()
        .unwrap();
    models.click();
    h.run();
    let checked: Vec<(String, bool)> = h
        .query_all_by(|n| n.role() == Role::MenuItemCheckBox)
        .map(|n| {
            let a = n.accesskit_node();
            (
                a.label().unwrap_or_default(),
                a.toggled() == Some(egui::accesskit::Toggled::True),
            )
        })
        .collect();
    assert_eq!(
        checked,
        [
            ("Claude Opus 5.5".to_string(), true),
            ("Claude Haiku 5.5".to_string(), true)
        ]
    );
    h.query_all_by_label("Claude Haiku 5.5")
        .find(|n| n.accesskit_node().role() == Role::MenuItemCheckBox)
        .unwrap()
        .click();
    h.run();
    assert_eq!(
        h.state().writes(),
        [
            Write::Config("providers.anthropic.type".into(), json!("anthropic")),
            Write::Config(
                "providers.anthropic.hide".into(),
                json!(["claude-haiku-5-5"])
            ),
        ]
    );
    assert_eq!(
        h.state().model.settings.hidden_models("anthropic"),
        ["claude-haiku-5-5"]
    );

    // "Usage this month".
    h.get_by_role_and_label(Role::Button, "Usage this month")
        .click();
    h.run();
    assert_eq!(h.state().model.route, Route::Usage);
}

#[test]
fn add_a_provider_opens_each_setup_in_place() {
    let mut h = harness();
    go(&mut h, Section::Providers);
    let tiles: Vec<String> = h
        .query_by_role_and_label(Role::Group, "Add a provider")
        .unwrap()
        .children_recursive()
        .filter(|n| n.accesskit_node().role() == Role::Button)
        .filter_map(|n| n.accesskit_node().label())
        .collect();
    assert_eq!(
        tiles,
        [
            "ChatGPT plan",
            "Anthropic key",
            "OpenAI key",
            "OpenRouter",
            "Venice",
            "A server I run"
        ]
    );
    h.get_by_role_and_label(Role::Button, "OpenAI key").click();
    h.run();
    assert!(
        h.query_by_role_and_label(Role::PasswordInput, "OpenAI API key")
            .is_some()
    );
    h.get_by_role_and_label(Role::Button, "Cancel").click();
    h.run();
    // The mockup's screen has no Venice card (the host always lists one): the tile asks for
    // Venice's key all the same.
    h.get_by_role_and_label(Role::Button, "Venice").click();
    h.run();
    assert_eq!(
        h.state()
            .model
            .settings
            .key_edit
            .as_ref()
            .map(|e| e.provider.as_str()),
        Some("venice")
    );
    h.get_by_role_and_label(Role::Button, "A server I run")
        .click();
    h.run();
    assert!(
        h.query_by_role_and_label(Role::TextInput, "Address")
            .is_some()
    );
}

/// General's cards have group titles; the profile and web search rows are among them; a
/// long note is one line with the rest behind an info button; the skills are read once
/// and each has a toggle that writes `[skills] disabled`.
#[test]
fn general_has_group_titles_a_short_note_and_the_skills() {
    let mut h = harness();
    go(&mut h, Section::General);
    for title in ["Start", "Notifications", "The low command", "Skills"] {
        assert!(
            h.query_by_role_and_label(Role::Heading, title).is_some(),
            "{title}"
        );
    }
    let asked = h
        .state()
        .effects
        .iter()
        .filter(|e| matches!(e, Effect::LoadSkills(_)))
        .count();
    assert_eq!(asked, 1, "read once");
    let text: Vec<String> = painted(&h).into_iter().map(|(t, _)| t).collect();
    assert!(
        text.iter()
            .any(|t| t == "The rich view is the accessible one.")
    );
    assert!(
        !text
            .iter()
            .any(|t| t.contains("Screen readers get the terminal view")),
        "the rest is behind the info button"
    );
    h.get_by_role_and_label(Role::Button, "About Default view")
        .click();
    h.run();
    assert!(
        h.query_by_label_contains("Screen readers get the terminal view")
            .is_some()
    );
    h.key_press(Key::Escape);
    h.run();
    assert!(h.query_by_label_contains(general::NO_SKILLS).is_some());

    // Skills arrive: each a toggle.
    h.state_mut().model.apply(AppAction::Done(Outcome::Skills {
        project: None,
        skills: vec![low_types::SkillInfo {
            name: "release-notes".into(),
            description: "Write the release notes".into(),
            source: low_types::SkillSource::User,
            path: PathBuf::from("/skills/release-notes"),
        }],
    }));
    h.run();
    act(&mut h, Do::Toggle("release-notes"));
    assert_eq!(
        h.state().writes().last(),
        Some(&Write::Config(
            "skills.disabled".into(),
            json!(["release-notes"])
        ))
    );
}

/// The lane's capture of General (D2-11, F5-04), which the screen list does not draw.
/// Ignored: it needs a GPU and writes a PNG to `LOW_SCREENS_DIR`.
#[test]
#[ignore = "draws a capture: needs a GPU, writes a PNG"]
fn general_is_drawn_to_png() {
    let mut m = model();
    m.apply(AppAction::Done(Outcome::Skills {
        project: None,
        skills: vec![low_types::SkillInfo {
            name: "release-notes".into(),
            description: "Write the release notes from the changelog".into(),
            source: low_types::SkillSource::User,
            path: PathBuf::from("/skills/release-notes"),
        }],
    }));
    let mut h = harness_with(m);
    go(&mut h, Section::General);
    let dir =
        PathBuf::from(std::env::var("LOW_SCREENS_DIR").unwrap_or_else(|_| "target/screens".into()));
    std::fs::create_dir_all(&dir).unwrap();
    let image = h.render().unwrap();
    image.save(dir.join("egui-settings-general.png")).unwrap();
}

/// Permissions › Allow everything: how many projects are confirmed, and "Forget
/// confirmations", off until the count is known and at 0, asked before it runs.
#[test]
fn forget_confirmations_asks_first_and_is_off_at_zero() {
    use low_app::ui::pages::settings::permissions::Acks;
    use low_view::app::permissions::PermissionsEffect;
    use low_view::words;
    let mut h = harness();
    go(&mut h, Section::Permissions);
    assert!(
        !button_enabled(&h, words::FORGET_CONFIRMATIONS),
        "off while the count is not known"
    );
    Acks::put(&h.ctx, Acks { count: Some(0) });
    h.run();
    assert!(h.query_by_label(words::NOT_CONFIRMED).is_some());
    assert!(!button_enabled(&h, words::FORGET_CONFIRMATIONS), "off at 0");
    Acks::put(&h.ctx, Acks { count: Some(3) });
    h.run();
    assert!(h.query_by_label("Confirmed in 3 projects").is_some());
    assert!(button_enabled(&h, words::FORGET_CONFIRMATIONS));
    h.get_by_role_and_label(Role::Button, words::FORGET_CONFIRMATIONS)
        .click();
    h.run();
    assert!(
        h.query_by_label(words::FORGET_QUESTION).is_some(),
        "it asks"
    );
    let forgets = |h: &Harness<'_, Page>| {
        h.state()
            .effects
            .iter()
            .filter(|e| matches!(e, Effect::Permissions(PermissionsEffect::Forget)))
            .count()
    };
    assert_eq!(forgets(&h), 0, "nothing before the answer");
    press_last(&mut h, words::FORGET_CONFIRMATIONS);
    h.run();
    assert_eq!(forgets(&h), 1);
    assert!(h.query_by_label(words::FORGET_QUESTION).is_none());
}

/// With `[secrets] store = "file"` the intro and a key's help name credentials.toml, not
/// the keychain; with LOW_KEYCHAIN=off the store cannot be changed here, and says why.
#[test]
fn providers_name_the_store_keys_really_go_to() {
    let mut m = model();
    m.settings.config["secrets"] = json!({"store": "file"});
    let mut h = harness_with(m);
    go(&mut h, Section::Providers);
    let text: Vec<String> = painted(&h).into_iter().map(|(t, _)| t).collect();
    let file = low_view::app::settings::providers_intro(true);
    assert!(text.iter().any(|t| t == file), "{text:?}");
    assert!(!text.iter().any(|t| t.contains("system keychain or")));
    h.get_by_role_and_label(Role::Button, "Add key").click();
    h.run();
    let text: Vec<String> = painted(&h).into_iter().map(|(t, _)| t).collect();
    let help = low_view::app::settings::key_help(true);
    assert!(text.iter().any(|t| t == help), "{text:?}");

    let mut h = harness();
    low_app::ui::pages::settings::set_keychain_off(&h.ctx, true);
    go(&mut h, Section::Providers);
    let text: Vec<String> = painted(&h).into_iter().map(|(t, _)| t).collect();
    assert!(
        text.iter().any(|t| t == low_view::words::KEYCHAIN_OFF),
        "{text:?}"
    );
    let file = h.get_by_role_and_label(Role::RadioButton, "A private file");
    assert!(file.accesskit_node().is_disabled());
}

/// Search finds the rows the apps took from the terminal round, and Allow everything.
#[test]
fn search_finds_the_new_rows() {
    let mut m = model();
    m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Search(
        "sub-agents".into(),
    ))));
    let r = m.settings.search(&[]);
    assert!(r.rows.contains("agents.enabled"), "{:?}", r.rows);
    assert!(r.sections.contains(&Section::Advanced));
    m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Search(
        "forget confirmations".into(),
    ))));
    let r = m.settings.search(&[]);
    assert!(r.rows.contains("permissions.allow_all"), "{:?}", r.rows);
    // The terminal's own rows are not the apps'.
    m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Search(
        "wheel scrolls".into(),
    ))));
    assert!(m.settings.search(&[]).rows.is_empty());
}
