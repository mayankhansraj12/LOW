//! Settings written in a scope (plan-tui-settings 2.7, 5.5): your config.toml, or a
//! project's `.low/settings.local.toml` for you alone; a project's shared
//! `.low/settings.toml` is read and never written. Comments and layout stay, a refused key
//! leaves the file as it was, what is written reads back as the engine lays the layers,
//! and the editor finds a key's line.
//!
//! A temporary `LOW_HOME` and project folder; nothing else is touched.

mod settings_scope {
    use low_core::config::{self, Paths};
    use low_core::settings::{self, Scope, SetError};
    use std::path::{Path, PathBuf};

    fn temp(name: &str) -> (PathBuf, Paths, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "low-settings-scope-{name}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        let home = root.join("home");
        let project = root.join("api");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(project.join(".low")).unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        (root, paths, project)
    }

    const USER: &str = "# My LOW.\n\
                        default_model = \"local/a\"   # the one I use\n\
                        \n\
                        [context]\n\
                        # Warn me early.\n\
                        warn_pct = 60\n";

    const SHARED: &str = "# The team's settings.\n\
                          [context]\n\
                          warn_pct = 65 # agreed\n\
                          \n\
                          [[hooks.pre_tool_use]]\n\
                          match = \"bash\"\n\
                          command = \"true\"\n\
                          \n\
                          [[hooks.pre_tool_use]] # the second\n\
                          match = \"write\"\n\
                          command = \"true\"\n";

    const LOCAL: &str = "# Only mine.\n\
                         \n\
                         [memory]\n\
                         budget_cloud = 4000 # small\n";

    #[test]
    fn comments_and_layout_stay_and_the_shared_file_is_never_written() {
        let (root, paths, project) = temp("layout");
        let p = Some(project.as_path());
        let user = paths.config_file();
        std::fs::create_dir_all(user.parent().unwrap()).unwrap();
        std::fs::write(&user, USER).unwrap();
        let shared = config::project::settings_file(&project);
        let local = config::project::local_file(&project);
        std::fs::write(&shared, SHARED).unwrap();
        std::fs::write(&local, LOCAL).unwrap();
        let int = toml::Value::Integer;

        settings::set_in(&paths, Scope::User, p, "context.warn_pct", int(55)).unwrap();
        let text = std::fs::read_to_string(&user).unwrap();
        assert_eq!(text, USER.replace("warn_pct = 60", "warn_pct = 55"));

        settings::set_in(
            &paths,
            Scope::ProjectLocal,
            p,
            "memory.budget_cloud",
            int(5000),
        )
        .unwrap();
        settings::set_in(&paths, Scope::ProjectLocal, p, "context.warn_pct", int(50)).unwrap();
        let text = std::fs::read_to_string(&local).unwrap();
        assert!(text.starts_with("# Only mine.\n\n[memory]\n"), "{text}");
        assert!(text.contains("budget_cloud = 5000 # small\n"), "{text}");
        assert!(text.contains("[context]\nwarn_pct = 50\n"), "{text}");

        // The shared file: refused, by name, and not a byte changes.
        for e in [
            settings::set_in(&paths, Scope::Project, p, "context.warn_pct", int(1)),
            settings::unset_in(&paths, Scope::Project, p, "context.warn_pct"),
        ] {
            assert!(matches!(&e, Err(SetError::Key(w)) if w.contains(".low/settings.toml")));
        }
        assert_eq!(std::fs::read_to_string(&shared).unwrap(), SHARED);

        // Taken out again, the rest stays.
        settings::unset_in(&paths, Scope::ProjectLocal, p, "context.warn_pct").unwrap();
        let text = std::fs::read_to_string(&local).unwrap();
        assert!(!text.contains("warn_pct"), "{text}");
        assert!(text.contains("budget_cloud = 5000 # small\n"), "{text}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_refused_key_leaves_the_file_as_it_was() {
        let (root, paths, project) = temp("refused");
        let p = Some(project.as_path());
        let local = config::project::local_file(&project);
        std::fs::write(&local, LOCAL).unwrap();
        // A key a project may not hold, a key the schema does not have, a value of the
        // wrong kind: each refused, the file untouched.
        for (key, value) in [
            ("app.density", toml::Value::String("compact".into())),
            ("secrets.store", toml::Value::String("file".into())),
            ("context.no_such_key", toml::Value::Integer(1)),
            ("context.warn_pct", toml::Value::String("many".into())),
        ] {
            let e = settings::set_in(&paths, Scope::ProjectLocal, p, key, value);
            assert!(e.is_err(), "{key} was taken");
            assert_eq!(std::fs::read_to_string(&local).unwrap(), LOCAL, "{key}");
        }
        // Outside a project there is no project scope, and nothing is made.
        let e = settings::set_in(
            &paths,
            Scope::ProjectLocal,
            None,
            "context.warn_pct",
            toml::Value::Integer(50),
        );
        assert!(matches!(e, Err(SetError::Key(_))));
        assert!(!paths.config_file().exists());
        let _ = std::fs::remove_dir_all(root);
    }

    /// The project's config as a session in it reads it (trusted).
    fn session_config(paths: &Paths, project: &Path) -> config::Config {
        let user = config::load_user(paths).unwrap();
        config::project::layered(&user, project, true).unwrap()
    }

    #[test]
    fn what_is_written_for_the_project_reads_back_as_the_engine_lays_it() {
        let (root, paths, project) = temp("reads-back");
        let p = Some(project.as_path());
        std::fs::write(config::project::settings_file(&project), SHARED).unwrap();
        let int = toml::Value::Integer;
        settings::set_in(&paths, Scope::User, p, "context.warn_pct", int(60)).unwrap();
        // The shared file wins over yours, yours alone over the shared one.
        assert_eq!(session_config(&paths, &project).context.warn_pct, 65);
        settings::set_in(&paths, Scope::ProjectLocal, p, "context.warn_pct", int(45)).unwrap();
        settings::set_in(
            &paths,
            Scope::ProjectLocal,
            p,
            "permissions.allow",
            toml::Value::Array(vec![toml::Value::String("bash(cargo test*)".into())]),
        )
        .unwrap();
        let cfg = session_config(&paths, &project);
        assert_eq!(cfg.context.warn_pct, 45);
        assert!(
            cfg.permissions
                .allow
                .contains(&"bash(cargo test*)".to_string())
        );
        // The engine's own reading of the files says the same.
        let layers = config::project::layers(&project).unwrap();
        assert_eq!(layers.len(), 2);
        // And the settings area says who set it.
        let l = settings::layers(&paths, p);
        assert_eq!(l.project.len(), 2);
        assert_eq!(l.project[0].scope, Scope::Project);
        assert_eq!(l.project[1].scope, Scope::ProjectLocal);
        assert_eq!(l.project[1].values["context"]["warn_pct"], 45);
        assert_eq!(l.user["context"]["warn_pct"], 60);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_editor_finds_a_keys_line() {
        let (root, paths, project) = temp("lines");
        let user = paths.config_file();
        std::fs::create_dir_all(user.parent().unwrap()).unwrap();
        std::fs::write(
            &user,
            "default_model = \"local/a\"\n\
             \n\
             [context]\n\
             warn_pct = 60\n\
             \n\
             [mcp.servers.files]\n\
             command = \"files-mcp\"\n",
        )
        .unwrap();
        let shared = config::project::settings_file(&project);
        std::fs::write(&shared, SHARED).unwrap();
        // A top-level key, a table's key, a key not set (its table), a server.
        assert_eq!(settings::line_of(&user, "default_model"), Some(1));
        assert_eq!(settings::line_of(&user, "context.warn_pct"), Some(4));
        assert_eq!(settings::line_of(&user, "context.auto_compact"), Some(3));
        assert_eq!(settings::line_of(&user, "mcp.servers.files"), Some(6));
        assert_eq!(settings::line_of(&user, "memory.files"), None);
        // The nth hook, from 0, a comment after its header or not.
        assert_eq!(settings::line_of(&shared, "hooks.pre_tool_use[0]"), Some(5));
        assert_eq!(settings::line_of(&shared, "hooks.pre_tool_use[1]"), Some(9));
        assert_eq!(settings::line_of(&shared, "hooks.pre_tool_use[2]"), None);
        assert_eq!(settings::line_of(&shared, "hooks.pre_tool_use"), Some(5));
        assert_eq!(settings::line_of(&shared, "hooks.post_tool_use[0]"), None);
        // A file that is not there.
        assert_eq!(
            settings::line_of(&config::project::local_file(&project), "context"),
            None
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
