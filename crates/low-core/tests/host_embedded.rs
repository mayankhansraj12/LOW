//! `low`'s own host (plan-tui-settings 5.5, 5.6): it starts only when asked, on the
//! terminal session's local models hub and file store, keeps the process's session lock
//! name, and a configuration it reads again reaches the terminal's model source (a model
//! added meanwhile can be chosen with `/model`) and its session.
//!
//! A temporary `LOW_HOME`, a mock model; no server starts.

mod host_embedded {
    use low_core::config::{Config, Paths, SamplingProfiles};
    use low_core::engine::{EngineConfig, spawn};
    use low_core::host::Embedded;
    use low_core::permissions::AutoBasis;
    use low_providers::mock::MockProvider;
    use low_types::{Event, ModelRef, PermissionMode, ProviderKind};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    fn home(name: &str) -> (PathBuf, Paths) {
        let root = std::env::temp_dir().join(format!(
            "low-host-embedded-{name}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        std::fs::create_dir_all(root.join("proj")).unwrap();
        let h = root.join("home");
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        (root, paths)
    }

    fn engine_config(paths: &Paths, cwd: PathBuf) -> EngineConfig {
        EngineConfig {
            profile: Default::default(),
            skills: Vec::new(),
            provider: Arc::new(MockProvider::new([])),
            kind: ProviderKind::Mock,
            model: "mock-model".into(),
            model_ref: ModelRef::new("mock", "mock-model"),
            window: 32_768,
            max_output: 1024,
            thinking: None,
            sampling: SamplingProfiles::default(),
            reasoning: None,
            mode: PermissionMode::Ask,
            auto_allowed: false,
            auto_basis: AutoBasis::None,
            allow_all_acked: Default::default(),
            trusted: false,
            cwd,
            config: Config::default(),
            paths: paths.clone(),
            headless: false,
            max_steps: 10,
            read_tps: Some(1000.0),
            strict_history: false,
            system_extra: None,
            server: None,
            resume: None,
            pricing: None,
            sandbox_roots: Vec::new(),
        }
    }

    #[tokio::test]
    async fn it_starts_when_asked_on_the_sessions_hub_and_follows_a_new_configuration() {
        low_core::session::lock::set_program("terminal");
        let (root, paths) = home("lazy");
        let (models, hub) = low_core::host_models::standalone(Config::default(), paths.clone());
        let shared = low_core::wiring::Shared::new(&paths, low_core::secrets::Keys::new(&paths));
        let files = low_core::attach::Store::open(&paths, &Default::default());
        let session = spawn(engine_config(&paths, root.join("proj")));
        let (_snap, mut events) = session.attach().await.unwrap();
        let embedded = Embedded::new(
            paths.clone(),
            models.clone(),
            hub.clone(),
            shared.clone(),
            files.clone(),
            session.clone(),
        );

        // Nothing runs until Settings needs it.
        assert!(embedded.started().is_none());
        assert!(embedded.take_events().is_none());
        let host = embedded.host();
        assert!(embedded.started().is_some());
        assert!(embedded.take_events().is_some());
        // One of each in the process, and the lock still says "terminal".
        assert!(Arc::ptr_eq(host.local_hub(), &hub));
        assert!(Arc::ptr_eq(&host.files(), &files));
        assert_eq!(low_core::session::lock::program(), Some("terminal"));

        // A model downloaded while `low` runs: unknown until the configuration is read
        // again, then `/model` can open it.
        let gguf = root.join("fresh.gguf");
        std::fs::write(&gguf, b"GGUF").unwrap();
        assert!(models.open_local("fresh").is_err());
        let file = paths.config_file();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            format!(
                "[context]\nwarn_pct = 40\n\n[[local.models]]\nid = \"fresh\"\npath = {}\n",
                toml::Value::String(gguf.display().to_string())
            ),
        )
        .unwrap();
        host.reload_config().unwrap();
        assert_eq!(host.config().context.warn_pct, 40);
        assert_eq!(models.config().context.warn_pct, 40);
        assert!(models.open_local("fresh").is_ok());

        // The terminal's session reads it too: its meter warns earlier at once.
        let m = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(Event::Context(m)) = events.recv().await {
                    break m;
                }
            }
        })
        .await
        .expect("the session hears of the new configuration");
        assert_eq!(m.warn_at, (m.window - m.reserved_output) * 40 / 100);

        // A file that does not read changes nothing, here or in the session.
        std::fs::write(&file, "[context\nwarn_pct = 10\n").unwrap();
        assert!(host.reload_config().is_err());
        assert_eq!(models.config().context.warn_pct, 40);

        embedded.shutdown().await;
        session.send(low_types::Op::Shutdown);
        hub.shutdown().await;
        shared.mcp.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }
}
