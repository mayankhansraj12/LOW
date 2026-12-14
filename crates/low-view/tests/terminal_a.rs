//! The terminal's plain Settings pages (plan-tui-settings 3.2, 3.4, 3.7, 3.8, 3.12 to
//! 3.14): Appearance, Local models, Hooks, Skills, Desktop app, Advanced and About, as
//! `low_view::app::terminal` makes them, and their outlines
//! (`tests/fixtures/ui/tui/outline-<page>.txt`, rewritten with `LOW_BLESS=1`).

/// In a module of the lane's name, so `cargo test -p low-view terminal_a` runs them.
mod terminal_a {
    use low_types::{SkillInfo, SkillSource};
    use low_view::app::settings::{
        self, Facts, Layer, Layers, Loaded, Scope, Section, SettingsAction, SettingsOutcome, Store,
    };
    use low_view::app::terminal::{
        self, Ask, Editor, Input, Item, Kind, Page, Source, Step, TerminalState, detail, input,
        items,
    };
    use low_view::app::{AppAction, AppModel, Outcome, UiAction};
    use low_view::words;
    use serde_json::{Value, json};
    use std::path::{Path, PathBuf};

    const PAGES: [Page; 7] = [
        Page::Section(Section::Appearance),
        Page::Section(Section::LocalModels),
        Page::Hooks,
        Page::Skills,
        Page::DesktopApp,
        Page::Section(Section::Advanced),
        Page::Section(Section::About),
    ];

    /// LOW's defaults for the keys of these pages, as `Config::default()` has them.
    fn defaults() -> Value {
        json!({
            "ui": {"theme": "low-dark", "reasoning": "notes", "follow_system": false,
                   "theme_light": "low-light", "theme_dark": "low-dark", "show_thinking": false},
            "app": {"reduce_motion": false, "default_view": "rich", "on_start": "reopen",
                    "send_key": "enter", "density": "comfortable", "text_scale": 100,
                    "wide_transcript": false, "tool_steps": "grouped", "wrap_code": false,
                    "motion": "auto", "intro": "always", "low_memory": "auto", "renderer": "auto",
                    "notify": {"finished": true, "needs_user": true, "failed": true,
                               "downloads": true, "background_only": true, "sound": false}},
            "local": {"keep_alive": "session", "idle_minutes": 15, "gpu_headroom_mib": 1024},
            "anthropic": {"fallbacks": "default"},
            "agents": {"enabled": true, "local": false, "max_steps": 25, "timeout_secs": 900,
                       "max_tokens": 300000, "tools": ["bash", "fetch", "glob", "grep", "read"]},
            "skills": {"disabled": []},
            "hooks": {"pre_tool_use": [], "post_tool_use": [], "stop": []},
        })
    }

    /// Every key of these pages set to something other than its default.
    fn changed() -> Value {
        json!({
            "ui": {"theme": "low-dark", "reasoning": "summaries", "follow_system": true,
                   "theme_light": "high-contrast", "theme_dark": "mono"},
            "app": {"reduce_motion": true, "default_view": "terminal", "on_start": "new",
                    "send_key": "mod_enter", "density": "compact", "text_scale": 125,
                    "wide_transcript": true, "tool_steps": "open", "wrap_code": true,
                    "motion": "reduced", "intro": "never", "low_memory": "on", "renderer": "wgpu",
                    "editor": "code -g {path}:{line}",
                    "notify": {"finished": false, "needs_user": false, "failed": false,
                               "downloads": false, "background_only": false, "sound": true}},
            "local": {"server_binary": "/opt/llama/llama-server", "keep_alive": "always",
                      "idle_minutes": 0, "port": 8080, "gpu_headroom_mib": 2048},
            "anthropic": {"fallbacks": "off"},
            "agents": {"enabled": false, "local": true, "parallel": 2, "max_steps": 40,
                       "timeout_secs": 60, "max_tokens": 0, "turn_max_tokens": 0,
                       "turn_timeout_secs": 600, "turn_max_cost_usd": 2,
                       "tools": ["read", "grep"]},
            "skills": {"disabled": ["sql-style"]},
            "shell": {"windows": "pwsh", "path": "C:/Git/bin/bash.exe", "timeout_secs": 300,
                      "max_timeout_secs": 1200, "background_max": 4},
            "rewind": {"commands": false},
        })
    }

    /// `b` laid over `a`.
    fn merge(a: &mut Value, b: &Value) {
        match (a, b) {
            (Value::Object(a), Value::Object(b)) => {
                for (k, v) in b {
                    merge(a.entry(k.clone()).or_insert(Value::Null), v);
                }
            }
            (a, b) => *a = b.clone(),
        }
    }

    fn facts() -> Facts {
        Facts {
            config_file: "/home/ada/.config/low/config.toml".into(),
            sessions_dir: "/home/ada/.local/state/low/sessions".into(),
            logs_dir: "/home/ada/.local/state/low/logs".into(),
            models_dir: "/home/ada/.local/share/low/models".into(),
            credentials_file: "/home/ada/.config/low/credentials.toml".into(),
            version: "0.2.0".into(),
            server_binary: Some("/opt/homebrew/bin/llama-server".into()),
            ..Facts::default()
        }
    }

    /// A model with Settings loaded from `user` (config.toml's own keys) over the defaults.
    fn loaded(user: Value, facts: Facts, project: Vec<Layer>) -> AppModel {
        let mut config = defaults();
        merge(&mut config, &user);
        let mut m = AppModel::new(true);
        m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Open(
            None,
        ))));
        m.apply(AppAction::Done(Outcome::Settings(SettingsOutcome::Loaded(
            Box::new(Loaded {
                config,
                theme: "low-dark".into(),
                facts,
                layers: Layers {
                    defaults: defaults(),
                    user,
                    project,
                    folder: Some("/work/api".into()),
                    ..Layers::default()
                },
                ..Loaded::default()
            }),
        ))));
        m.skills = vec![
            skill(
                "release-notes",
                SkillSource::User,
                "Write release notes from the commits",
            ),
            skill("review", SkillSource::Project, "Review a change for bugs"),
            skill(
                "sql-style",
                SkillSource::User,
                "House style for SQL migrations",
            ),
        ];
        m
    }

    fn skill(name: &str, source: SkillSource, description: &str) -> SkillInfo {
        SkillInfo {
            name: name.into(),
            description: description.into(),
            source,
            path: PathBuf::from(format!("/home/ada/.config/low/skills/{name}")),
        }
    }

    /// The page as Windows has it, so the shell's rows are on Advanced on every system.
    fn state(page: Page) -> TerminalState {
        TerminalState {
            page,
            os: settings::Os::Windows,
            ..TerminalState::default()
        }
    }

    fn find<'a>(items: &'a [Item], id: &str) -> &'a Item {
        items
            .iter()
            .find(|i| i.id == id)
            .unwrap_or_else(|| panic!("no item {id} in {:?}", ids(items)))
    }

    fn ids(items: &[Item]) -> Vec<&str> {
        items.iter().map(|i| i.id.as_str()).collect()
    }

    fn set(key: &str, value: Value) -> Step {
        Step::Do(vec![UiAction::Settings(SettingsAction::Set {
            key: key.into(),
            value,
        })])
    }

    /// A folder of its own under the system's temporary folder.
    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("low-terminal-a-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The labels the outline of `page` must hold for every row of `ROWS` on it, where the
    /// page words the row as `ROWS` does.
    fn row_ids(page: Page) -> Vec<&'static str> {
        terminal::layout(page)
            .iter()
            .flat_map(|g| g.slots.iter().copied())
            .filter(|s| !s.starts_with('+'))
            .collect()
    }

    #[test]
    fn every_row_of_the_plain_pages_is_on_its_page_with_its_label() {
        let m = loaded(json!({}), facts(), Vec::new());
        for page in PAGES {
            let t = state(page);
            let list = items(&m, &t, page);
            assert!(
                list.iter().all(|i| i.label != words::NOT_BUILT),
                "{page:?} is not built"
            );
            let names: Vec<&str> = list.iter().map(|i| i.label.as_str()).collect();
            for id in row_ids(page) {
                let row = terminal::row(id).unwrap();
                // Rows whose label the page words its own way (3.13, 3.14): the files are each
                // listed by name, the licence and the links are labelled one by one.
                let want: &[&str] = match id {
                    "theme" => &["low-dark", "low-light", "high-contrast", "mono"],
                    "advanced.files" => &["config.toml", "The themes folder", "Sessions", "Logs"],
                    "about.license" => &["Licence"],
                    "about.links" => &["Documentation", "Source", "Report a problem"],
                    _ => &[row.label],
                };
                for w in want {
                    assert!(names.contains(w), "{id}: no {w:?} on {page:?}: {names:?}");
                }
            }
            // Every item can be described, and its outline reads.
            for i in &list {
                let d = detail(&m, &t, i);
                assert!(!d.title.is_empty() || i.kind == Kind::Text, "{}", i.id);
            }
            let outline = terminal::outline(&list);
            assert!(low_view::outline::parse(&outline).is_ok(), "{page:?}");
        }
    }

    #[test]
    fn the_default_state_shows_the_defaults_in_words() {
        let m = loaded(json!({}), facts(), Vec::new());
        let page = |p: Page| items(&m, &state(p), p);
        let a = page(Page::Section(Section::Appearance));
        assert_eq!(find(&a, "theme#low-dark").kind, Kind::Radio(true));
        assert_eq!(find(&a, "theme#low-light").kind, Kind::Radio(false));
        assert_eq!(find(&a, "theme#low-light").value, words::BUILT_IN);
        assert_eq!(find(&a, "show_thinking").kind, Kind::Toggle(false));
        assert_eq!(find(&a, "ui.reasoning").value, "Progress notes");
        assert!(a.iter().all(|i| !i.marks.changed));

        let l = page(Page::Section(Section::LocalModels));
        assert_eq!(find(&l, "local.keep_alive").value, "Until LOW quits");
        assert_eq!(find(&l, "local.idle_minutes").value, "15 min");
        assert_eq!(find(&l, "local.port").value, words::AUTOMATIC);
        assert_eq!(find(&l, "local.gpu_headroom_mib").value, "1024 MiB");
        assert_eq!(find(&l, "local.hf_token").value, words::HF_TOKEN_UNSET);
        let server = find(&l, "local.server_binary");
        assert_eq!(server.value, "/opt/homebrew/bin/llama-server");
        assert!(!server.marks.changed);

        let d = page(Page::DesktopApp);
        assert_eq!(d[0].label, words::DESKTOP_INTRO);
        assert_eq!(find(&d, "app.density").value, "Comfortable");
        assert_eq!(find(&d, "app.text_scale").value, "100 %");
        assert_eq!(find(&d, "app.notify.sound").kind, Kind::Toggle(false));
        assert_eq!(find(&d, "app.editor").value, words::EDITOR_PLACEHOLDER);
        assert_eq!(find(&d, "ui.theme_dark").value, "low-dark");
        assert!(d.iter().all(|i| !i.marks.changed));

        let adv = page(Page::Section(Section::Advanced));
        assert_eq!(
            find(&adv, "advanced.files#config").value,
            "/home/ada/.config/low/config.toml"
        );
        assert_eq!(
            find(&adv, "advanced.files#credentials").value,
            "never opened from here"
        );
        assert_eq!(find(&adv, "advanced.engine").value, words::NO_SESSION);
        assert_eq!(find(&adv, "agents.max_tokens").value, "300000 tokens");
        assert_eq!(find(&adv, "agents.tools#read").kind, Kind::Entry);
        assert_eq!(find(&adv, "agents.tools#+").label, "Add a tool…");
        assert_eq!(find(&adv, "anthropic.fallbacks").kind, Kind::Toggle(true));

        let about = page(Page::Section(Section::About));
        assert_eq!(find(&about, "about.version").value, "0.2.0");
        assert_eq!(find(&about, "about.license").value, settings::LICENSE);
        assert_eq!(find(&about, "about.privacy").label, settings::PRIVACY);

        let sk = page(Page::Skills);
        assert_eq!(find(&sk, "skill#review").kind, Kind::Toggle(true));
        assert_eq!(
            find(&sk, "skill#review").lines,
            ["This project's · Review a change for bugs"]
        );
        let h = page(Page::Hooks);
        assert_eq!(find(&h, "+empty").label, words::HOOKS_EMPTY);
        assert_eq!(find(&h, "+example").label, "[[hooks.pre_tool_use]]");
    }

    #[test]
    fn a_state_with_every_row_changed_marks_them_and_r_takes_each_out() {
        let m = loaded(changed(), facts(), Vec::new());
        for page in PAGES {
            let mut t = state(page);
            for item in items(&m, &t, page) {
                let Some(row) = item.row() else { continue };
                let Some(key) = row.key() else { continue };
                if item.kind == Kind::Entry
                    || item.kind == Kind::AddEntry
                    || item.kind == Kind::Text
                {
                    continue;
                }
                assert!(item.marks.changed, "{} on {page:?} is not marked", item.id);
                assert_eq!(item.marks.source, Source::User, "{}", item.id);
                assert_eq!(
                    input(&m, &mut t, &item, Input::Reset),
                    set(key, Value::Null),
                    "r on {}",
                    item.id
                );
            }
        }
        let l = items(
            &m,
            &state(Page::Section(Section::LocalModels)),
            Page::Section(Section::LocalModels),
        );
        assert_eq!(find(&l, "local.idle_minutes").value, words::NEVER);
        assert_eq!(find(&l, "local.port").value, "Fixed · 8080");
        assert_eq!(
            find(&l, "local.server_binary").value,
            "/opt/llama/llama-server"
        );
        let adv = items(
            &m,
            &state(Page::Section(Section::Advanced)),
            Page::Section(Section::Advanced),
        );
        assert_eq!(find(&adv, "agents.max_tokens").value, words::NO_LIMIT);
        // A skill that is off is changed; r turns it on again.
        let mut t = state(Page::Skills);
        let sk = items(&m, &t, Page::Skills);
        let sql = find(&sk, "skill#sql-style").clone();
        assert_eq!(sql.kind, Kind::Toggle(false));
        assert!(sql.marks.changed);
        assert_eq!(
            input(&m, &mut t, &sql, Input::Reset),
            Step::Do(vec![UiAction::Settings(SettingsAction::Skill {
                name: "sql-style".into(),
                on: true,
            })])
        );
    }

    #[test]
    fn r_on_an_unchanged_or_unstored_row_says_so_or_does_nothing() {
        let m = loaded(json!({}), facts(), Vec::new());
        for page in PAGES {
            let mut t = state(page);
            for item in items(&m, &t, page) {
                if !item.selectable() {
                    continue;
                }
                let stored = item.row().is_some_and(|r| {
                    r.key().is_some()
                        || matches!(r.store, Store::PrefsTheme | Store::PrefsShowThinking)
                }) && !matches!(item.kind, Kind::Entry | Kind::AddEntry)
                    || item.id.starts_with("skill#");
                let step = input(&m, &mut t, &item, Input::Reset);
                if stored {
                    assert_eq!(
                        step,
                        Step::Say(words::ALREADY_DEFAULT.into()),
                        "r on {}",
                        item.id
                    );
                } else {
                    assert!(
                        matches!(step, Step::Nothing | Step::Say(_)),
                        "r on {} gave {step:?}",
                        item.id
                    );
                }
            }
        }
    }

    #[test]
    fn a_disabled_row_says_why() {
        let m = loaded(json!({}), facts(), Vec::new());
        let mut t = state(Page::Section(Section::About));
        let about = items(&m, &t, t.page);
        let updates = find(&about, "about.updates").clone();
        let why = "Not available: LOW has no public address yet.";
        assert_eq!(updates.disabled.as_deref(), Some(why));
        assert_eq!(
            input(&m, &mut t, &updates, Input::Enter),
            Step::Say(why.into())
        );
        assert!(detail(&m, &t, &updates).notes.contains(&why.to_string()));
        // The links open their pages, and copy their addresses.
        let docs = find(&about, "about.links#docs").clone();
        assert_eq!(docs.disabled, None);
        assert_eq!(
            input(&m, &mut t, &docs, Input::Enter),
            Step::Ask(Ask::Open(low_types::DOCS_URL.into()))
        );
        assert_eq!(
            input(&m, &mut t, &docs, Input::Act('c')),
            Step::Ask(Ask::Copy(low_types::DOCS_URL.into()))
        );
        // The licences open under their row and close again.
        let lic = find(&about, "about.licences").clone();
        assert_eq!(input(&m, &mut t, &lic, Input::Enter), Step::Nothing);
        let about = items(&m, &t, t.page);
        assert_eq!(find(&about, "about.licences").lines, [words::LICENCES_NOTE]);

        // NO_COLOR dims every theme, and says so at the top.
        let mut t = state(Page::Section(Section::Appearance));
        t.env.insert("NO_COLOR".into(), "1".into());
        let a = items(&m, &t, t.page);
        assert_eq!(a[0].label, "NO_COLOR is set: the mono theme is used.");
        let light = find(&a, "theme#low-light").clone();
        assert!(light.disabled.is_some());
        assert_eq!(
            input(&m, &mut t, &light, Input::Enter),
            Step::Say("NO_COLOR is set: the mono theme is used.".into())
        );

        // In this project, for you alone, the app's rows are your settings only.
        let mut m = loaded(json!({}), facts(), Vec::new());
        m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Scope(
            Scope::ProjectLocal,
        ))));
        let mut t = state(Page::DesktopApp);
        let d = items(&m, &t, t.page);
        let density = find(&d, "app.density").clone();
        assert_eq!(density.disabled.as_deref(), Some(words::YOUR_SETTINGS_ONLY));
        assert_eq!(
            input(&m, &mut t, &density, Input::Enter),
            Step::Say(words::YOUR_SETTINGS_ONLY.into())
        );
        let mut t = state(Page::Skills);
        let sk = items(&m, &t, t.page);
        let review = find(&sk, "skill#review").clone();
        assert_eq!(review.disabled.as_deref(), Some(words::YOUR_SETTINGS_ONLY));
        assert_eq!(
            input(&m, &mut t, &review, Input::Space),
            Step::Say(words::YOUR_SETTINGS_ONLY.into())
        );
    }

    #[test]
    fn a_theme_that_does_not_parse_is_listed_dim_with_the_reason() {
        let dir = temp("themes");
        std::fs::write(dir.join("broken.toml"), "name = \"broken\"\n[colors\n").unwrap();
        let mut f = facts();
        f.themes_dir = dir.display().to_string();
        let m = loaded(json!({}), f, Vec::new());
        let mut t = state(Page::Section(Section::Appearance));
        let a = items(&m, &t, t.page);
        let broken = find(&a, "theme#broken").clone();
        assert_eq!(broken.value, words::YOURS_THEME);
        let why = broken.disabled.clone().expect("a reason");
        assert!(why.contains("broken.toml"), "{why}");
        assert_eq!(input(&m, &mut t, &broken, Input::Enter), Step::Say(why));
        // A theme that reads is chosen with Enter; its inspector names the preview.
        let light = find(&a, "theme#low-light").clone();
        assert_eq!(
            input(&m, &mut t, &light, Input::Enter),
            Step::Do(vec![UiAction::Settings(SettingsAction::Theme(
                "low-light".into()
            ))])
        );
        let d = detail(&m, &t, &light);
        assert!(d.facts.contains(&("Preview".into(), "low-light".into())));
        assert!(d.facts.contains(&("Value".into(), "low-dark".into())));
        assert!(d.notes.iter().any(|n| n.starts_with("background")));
        let folder = find(&a, "+themes-folder").clone();
        assert_eq!(
            input(&m, &mut t, &folder, Input::Act('o')),
            Step::Ask(Ask::Reveal(dir.clone()))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_port_is_chosen_in_two_steps_and_the_program_is_checked() {
        let m = loaded(json!({}), facts(), Vec::new());
        let mut t = state(Page::Section(Section::LocalModels));
        let l = items(&m, &t, t.page);
        let port = find(&l, "local.port").clone();
        let Step::Edit(Editor::Choice { choices, at, .. }) = input(&m, &mut t, &port, Input::Enter)
        else {
            panic!("the port opens its choice");
        };
        assert_eq!(at, 0);
        assert_eq!(choices[1].0, "Fixed");
        assert!(matches!(
            input(&m, &mut t, &port, Input::Pick(1)),
            Step::Edit(Editor::Number {
                min: 1,
                max: 65535,
                ..
            })
        ));
        assert_eq!(
            input(&m, &mut t, &port, Input::Text("70000".into())),
            Step::Say("Type a whole number from 1 to 65535.".into())
        );
        assert_eq!(
            input(&m, &mut t, &port, Input::Text("8080".into())),
            set("local.port", json!(8080))
        );
        assert_eq!(input(&m, &mut t, &port, Input::Pick(0)), Step::Nothing);
        let fixed = loaded(json!({"local": {"port": 8080}}), facts(), Vec::new());
        assert_eq!(
            input(&fixed, &mut t, &port, Input::Pick(0)),
            Step::Do(vec![UiAction::Settings(SettingsAction::PortFixed(false))])
        );

        let dir = temp("program");
        let plain = dir.join("notes.txt");
        std::fs::write(&plain, "x").unwrap();
        let server = find(&l, "local.server_binary").clone();
        assert!(matches!(
            input(&m, &mut t, &server, Input::Enter),
            Step::Edit(Editor::Path { folder: false, .. })
        ));
        let say = |text: &Path, t: &mut TerminalState| {
            input(&m, t, &server, Input::Text(text.display().to_string()))
        };
        assert_eq!(
            say(&dir.join("nope"), &mut t),
            Step::Say(words::NO_FILE_THERE.into())
        );
        assert_eq!(say(&dir, &mut t), Step::Say(words::IS_FOLDER.into()));
        assert_eq!(say(&plain, &mut t), Step::Say(words::NOT_PROGRAM.into()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let program = dir.join("llama-server");
            std::fs::write(&program, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(
                say(&program, &mut t),
                set("local.server_binary", json!(program.display().to_string()))
            );
        }
        // Nothing found and nothing set: the row says so.
        let mut f = facts();
        f.server_binary = None;
        let none = loaded(json!({}), f, Vec::new());
        let l = items(&none, &t, t.page);
        assert_eq!(find(&l, "local.server_binary").lines, [words::NOT_FOUND]);
        let link = find(&l, "+open-manager").clone();
        assert!(matches!(
            input(&none, &mut t, &link, Input::Enter),
            Step::Ask(Ask::Go(Page::Models(_)))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_sub_agent_s_tool_must_be_a_tool_and_the_editor_must_name_the_file() {
        let m = loaded(json!({}), facts(), Vec::new());
        let mut t = state(Page::Section(Section::Advanced));
        let adv = items(&m, &t, t.page);
        let add = find(&adv, "agents.tools#+").clone();
        let Step::Say(no) = input(&m, &mut t, &add, Input::Text("edit".into())) else {
            panic!("edit is refused");
        };
        assert!(
            no.starts_with("edit is not a tool") && no.contains("bash, fetch"),
            "{no}"
        );
        assert_eq!(
            input(&m, &mut t, &add, Input::Text("recall".into())),
            set(
                "agents.tools",
                json!(["bash", "fetch", "glob", "grep", "read", "recall"])
            )
        );
        let config = find(&adv, "advanced.files#config").clone();
        assert_eq!(
            input(&m, &mut t, &config, Input::Enter),
            Step::Ask(Ask::Edit {
                file: "/home/ada/.config/low/config.toml".into(),
                key: None,
            })
        );
        assert_eq!(
            input(&m, &mut t, &config, Input::Act('c')),
            Step::Ask(Ask::Copy("/home/ada/.config/low/config.toml".into()))
        );
        let setup = find(&adv, "advanced.setup").clone();
        assert_eq!(
            input(&m, &mut t, &setup, Input::Enter),
            Step::Ask(Ask::Setup)
        );
        let copy = find(&adv, "advanced.diagnostics#copy").clone();
        assert_eq!(
            input(&m, &mut t, &copy, Input::Enter),
            Step::Do(vec![UiAction::Settings(SettingsAction::CopyDiagnostics)])
        );

        let mut t = state(Page::DesktopApp);
        let d = items(&m, &t, t.page);
        let editor = find(&d, "app.editor").clone();
        assert_eq!(
            input(&m, &mut t, &editor, Input::Text("code -g".into())),
            Step::Say(words::PUT_PATH.into())
        );
        assert_eq!(
            input(
                &m,
                &mut t,
                &editor,
                Input::Text("code -g {path}:{line}".into())
            ),
            set("app.editor", json!("code -g {path}:{line}"))
        );
        let dark = find(&d, "ui.theme_dark").clone();
        let Step::Edit(Editor::Choice { choices, at, .. }) = input(&m, &mut t, &dark, Input::Enter)
        else {
            panic!("a theme picker opens its choice");
        };
        assert_eq!(choices[at].0, "low-dark");
        assert_eq!(choices[at].1.as_deref(), Some("default"));
        assert_eq!(
            input(&m, &mut t, &dark, Input::Pick(2)),
            set("ui.theme_dark", json!("high-contrast"))
        );
    }

    #[test]
    fn hooks_come_from_every_layer_and_open_their_file() {
        let user = json!({"hooks": {
            "pre_tool_use": [{"match": "bash(git push*)", "command": "scripts/check-push.sh"}],
            "stop": [{"command": "scripts/notify.sh"}],
        }});
        let project = Layer {
            scope: Scope::Project,
            file: "/work/api/.low/settings.toml".into(),
            values: json!({"hooks": {"pre_tool_use": [
                {"command": "scripts/audit.sh", "timeout_secs": 5}
            ]}}),
            trusted: false,
            error: None,
        };
        let m = loaded(user, facts(), vec![project]);
        let mut t = state(Page::Hooks);
        let h = items(&m, &t, t.page);
        let headings: Vec<&str> = h
            .iter()
            .filter(|i| i.kind == Kind::Heading)
            .map(|i| i.label.as_str())
            .collect();
        assert_eq!(headings, [words::HOOK_BEFORE_GROUP, words::HOOK_STOP_GROUP]);
        let push = find(&h, "hook#pre_tool_use#user#0").clone();
        assert_eq!(
            (push.kind, push.label.as_str(), push.value.as_str()),
            (Kind::Block, "bash(git push*)", "scripts/check-push.sh")
        );
        assert_eq!(push.lines, ["30 s · yours"]);
        let audit = find(&h, "hook#pre_tool_use#project#0").clone();
        assert_eq!(audit.label, words::EVERY_TOOL);
        assert_eq!(audit.lines, ["5 s · this project"]);
        assert_eq!(audit.tag.as_deref(), Some("Needs trust"));
        assert_eq!(find(&h, "hook#stop#user#0").label, words::EVERY_TURN);
        let d = detail(&m, &t, &audit);
        assert_eq!(d.title, words::HOOK_BEFORE_GROUP);
        assert_eq!(d.help, words::HOOK_BEFORE);
        assert!(d.notes.contains(&words::TRUST_AGAIN.to_string()));
        assert_eq!(
            input(&m, &mut t, &audit, Input::Act('e')),
            Step::Ask(Ask::Edit {
                file: "/work/api/.low/settings.toml".into(),
                key: Some("hooks.pre_tool_use[0]".into()),
            })
        );
        assert_eq!(input(&m, &mut t, &push, Input::Reset), Step::Nothing);
        assert_eq!(input(&m, &mut t, &push, Input::Space), Step::Nothing);
    }

    #[test]
    fn a_skill_switches_with_space_and_shows_its_folder() {
        let m = loaded(json!({}), facts(), Vec::new());
        let mut t = state(Page::Skills);
        let sk = items(&m, &t, t.page);
        let notes = find(&sk, "skill#release-notes").clone();
        assert_eq!(
            input(&m, &mut t, &notes, Input::Space),
            Step::Do(vec![UiAction::Settings(SettingsAction::Skill {
                name: "release-notes".into(),
                on: false,
            })])
        );
        assert_eq!(
            input(&m, &mut t, &notes, Input::Act('o')),
            Step::Ask(Ask::Reveal(
                "/home/ada/.config/low/skills/release-notes".into()
            ))
        );
        let d = detail(&m, &t, &notes);
        assert!(d.facts.iter().any(|(_, v)| v == "[skills] disabled"));
        let mut empty = m;
        empty.skills.clear();
        let sk = items(&empty, &t, t.page);
        assert_eq!(find(&sk, "+empty").label, words::SKILLS_EMPTY);
    }

    // ---------------------------------------------------------------------------------------
    // The outlines
    // ---------------------------------------------------------------------------------------

    #[cfg(feature = "fixtures")]
    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../tests/fixtures/ui/{name}"))
    }

    /// Compare `want` with the fixture, writing it with `LOW_BLESS=1`.
    #[cfg(feature = "fixtures")]
    fn check(name: &str, want: &str) {
        let path = fixture(name);
        if std::env::var_os("LOW_BLESS").is_some() {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).unwrap();
            }
            std::fs::write(&path, want).unwrap();
        }
        let have = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            have == want,
            "{name} is not what low_view::app::terminal says; run LOW_BLESS=1 cargo test -p \
         low-view --features fixtures --test terminal_a"
        );
    }

    /// The text outlines of the plain pages, on the settings mockup's state, as
    /// `outline-general.txt` and `outline-context.txt` are written.
    #[cfg(feature = "fixtures")]
    #[test]
    fn the_outlines_of_the_plain_pages_are_the_pages() {
        use low_view::fixtures::{Screen, screen};
        let m = screen(Screen::SettingsProviders).model;
        for page in PAGES {
            let body = terminal::outline(&items(&m, &state(page), page));
            let text = format!(
                "# The terminal's Settings › {} (plan-tui-settings 3), on the settings mockup's \
             state (low_view::fixtures, Screen::SettingsProviders).\n# Format: \
             low_view::outline. Written by low_view's terminal outline test (LOW_BLESS=1).\n\n{body}",
                page.title()
            );
            check(&format!("tui/outline-{}.txt", page.slug()), &text);
            let lines = low_view::outline::parse(&body).unwrap();
            assert!(lines.iter().all(|l| low_view::outline::is_role(&l.role)));
        }
    }
}
