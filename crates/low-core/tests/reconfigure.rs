//! Settings reaching an open session (`Op::Reconfigure`, plan-tui-settings 2.8, 5.5).
//!
//! The engine reads config.toml again: rules and context limits apply at once; what is in
//! the requests' prefix (the reasoning display, the cache lifetimes, memory, skills, the
//! sub-agents' tool) waits for the next context epoch, so the requests of one epoch keep
//! the same head byte for byte; the default mode and model stay the session's. An
//! unchanged file changes nothing, and one that does not read changes nothing and is told
//! once.
//!
//! The scripted mock, recording each request; a temporary `LOW_HOME`; no network.

mod reconfigure {
    use low_core::config::{Config, Paths, SamplingProfiles};
    use low_core::engine::{EngineConfig, EngineHandle, spawn};
    use low_core::permissions::AutoBasis;
    use low_providers::mock::{MockProvider, MockReply};
    use low_providers::{CancellationToken, ChatRequest, EventStream, Provider, ProviderError};
    use low_types::{
        CachePlan, CacheTtl, Command, Decision, Event, Level, ModelRef, Op, PermissionMode,
        ProviderKind, ThinkingDisplay,
    };
    use serde_json::json;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::sync::mpsc;

    const PATIENCE: Duration = Duration::from_secs(20);
    const DENY: Decision = Decision::Deny { feedback: None };

    /// The mock, keeping every request it is sent.
    struct Recording {
        inner: Arc<MockProvider>,
        seen: Mutex<Vec<ChatRequest>>,
    }

    #[async_trait::async_trait]
    impl Provider for Recording {
        fn id(&self) -> &str {
            "mock"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::Mock
        }
        async fn list_models(&self) -> Result<Vec<low_types::ModelInfo>, ProviderError> {
            self.inner.list_models().await
        }
        async fn stream(
            &self,
            req: ChatRequest,
            cancel: CancellationToken,
        ) -> Result<EventStream, ProviderError> {
            self.seen.lock().unwrap().push(req.clone());
            self.inner.stream(req, cancel).await
        }
        fn cache_profile(&self) -> low_providers::CacheProfile {
            self.inner.cache_profile()
        }
    }

    struct Session {
        root: PathBuf,
        cwd: PathBuf,
        paths: Paths,
        rec: Arc<Recording>,
        handle: EngineHandle,
        rx: mpsc::UnboundedReceiver<Event>,
    }

    impl Drop for Session {
        fn drop(&mut self) {
            self.handle.send(Op::Shutdown);
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    impl Session {
        /// config.toml says `text`.
        fn write_config(&self, text: &str) {
            let file = self.paths.config_file();
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }

        /// The requests sent so far.
        fn requests(&self) -> Vec<ChatRequest> {
            self.rec.seen.lock().unwrap().clone()
        }

        /// Say `text` and answer every approval with `decision`; the turn's events.
        async fn turn(&mut self, text: &str, decision: Decision) -> Vec<Event> {
            self.handle.send(Op::user(text));
            self.until(|e| matches!(e, Event::TurnFinished { .. }), decision)
                .await
        }

        /// Events until one `done` says so, answering approvals with `decision`.
        async fn until(&mut self, done: impl Fn(&Event) -> bool, decision: Decision) -> Vec<Event> {
            let mut seen = Vec::new();
            let (handle, rx) = (&self.handle, &mut self.rx);
            tokio::time::timeout(PATIENCE, async {
                while let Some(e) = rx.recv().await {
                    if let Event::ApprovalRequested(r) = &e {
                        handle.send(Op::Approval {
                            request: r.id,
                            decision: decision.clone(),
                        });
                    }
                    let end = done(&e);
                    seen.push(e);
                    if end {
                        break;
                    }
                }
            })
            .await
            .expect("the events come in time");
            seen
        }

        /// Read the configuration again, and wait until the engine has (a report after it).
        async fn reconfigure(&mut self) -> Vec<Event> {
            self.handle.send(Op::Reconfigure);
            self.handle.send(Op::Command {
                command: Command::Stats,
            });
            self.until(|e| matches!(e, Event::Report { .. }), DENY)
                .await
        }
    }

    /// A session in a new folder on the mock's `replies`, with `config` as it started.
    async fn session(name: &str, replies: Vec<MockReply>, config: Config) -> Session {
        let root = std::env::temp_dir().join(format!(
            "low-reconfigure-{name}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        let cwd = root.join("proj");
        std::fs::create_dir_all(&cwd).unwrap();
        let home = root.join("home");
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| home.clone()), None);
        let rec = Arc::new(Recording {
            inner: Arc::new(MockProvider::new(replies)),
            seen: Mutex::new(Vec::new()),
        });
        let cfg = engine_config(rec.clone(), &cwd, &paths, config);
        let handle = spawn(cfg);
        let (_snap, rx) = handle.attach().await.unwrap();
        Session {
            root,
            cwd,
            paths,
            rec,
            handle,
            rx,
        }
    }

    fn engine_config(
        provider: Arc<dyn Provider>,
        cwd: &Path,
        paths: &Paths,
        config: Config,
    ) -> EngineConfig {
        EngineConfig {
            profile: Default::default(),
            skills: Vec::new(),
            provider,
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
            cwd: cwd.to_path_buf(),
            config,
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

    fn asked(events: &[Event]) -> usize {
        events
            .iter()
            .filter(|e| matches!(e, Event::ApprovalRequested(_)))
            .count()
    }

    fn notices(events: &[Event]) -> Vec<String> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Notice { level, text } if *level != Level::Info => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn bash(id: &str, command: &str) -> MockReply {
        MockReply::tool(id, "bash", json!({ "command": command }))
    }

    /// What a request's prefix is made of besides its messages.
    fn head(r: &ChatRequest) -> String {
        format!(
            "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
            r.system_parts,
            r.tools,
            r.server_tools,
            r.cache,
            r.thinking_display,
            r.extra,
            r.echo_reasoning
        )
    }

    #[tokio::test]
    async fn a_rule_added_mid_session_allows_the_next_call_without_asking() {
        // A rule the session was given besides its files (`--allow`) outlives the reload.
        let mut given = Config::default();
        given.permissions.allow = vec!["bash(mkdir*)".into()];
        let replies = vec![
            bash("c1", "touch one.txt"),
            MockReply::text("one done"),
            bash("c2", "touch two.txt"),
            MockReply::text("two done"),
            bash("c3", "mkdir three"),
            MockReply::text("three done"),
        ];
        let mut s = session("rules", replies, given).await;
        let events = s.turn("touch one", Decision::AllowOnce).await;
        assert_eq!(asked(&events), 1, "asked before the rule");

        // The default mode in the file stays a new session's: this one keeps its own.
        s.write_config(
            "[permissions]\ndefault_mode = \"accept-edits\"\nallow = [\"bash(touch*)\"]\n",
        );
        let events = s.reconfigure().await;
        assert!(notices(&events).is_empty(), "{events:?}");
        let events = s.turn("touch two", DENY).await;
        assert_eq!(asked(&events), 0, "the new rule allows it");
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::ToolFinished { .. }))
        );
        let events = s.turn("mkdir three", DENY).await;
        assert_eq!(asked(&events), 0, "the given rule stays");
        let (snap, _) = s.handle.attach().await.unwrap();
        assert_eq!(snap.mode, PermissionMode::Ask);
    }

    #[tokio::test]
    async fn context_limits_apply_at_once() {
        let mut s = session("limits", vec![MockReply::text("hi")], Config::default()).await;
        let (before, _) = s.handle.attach().await.unwrap();
        s.write_config("[context]\nwarn_pct = 40\ncompact_pct_cloud = 50\n");
        let events = s.reconfigure().await;
        let meter = events
            .iter()
            .find_map(|e| match e {
                Event::Context(m) => Some(m.clone()),
                _ => None,
            })
            .expect("the meter is told at once");
        let usable = meter.window - meter.reserved_output;
        assert_eq!(meter.warn_at, usable * 40 / 100);
        assert_eq!(meter.compact_at, usable * 50 / 100);
        assert_ne!(meter.warn_at, before.meter.warn_at);
        // Nothing was sent for it.
        assert!(s.requests().is_empty());
    }

    #[tokio::test]
    async fn what_is_in_the_prefix_waits_for_the_next_epoch() {
        let replies = vec![
            MockReply::text("first"),
            MockReply::text("second"),
            MockReply::text("third"),
        ];
        let mut s = session("epoch", replies, Config::default()).await;
        // A memory file only the new configuration names, and a skill it turns off.
        std::fs::write(s.cwd.join("NOTES.md"), "Always answer in haiku.\n").unwrap();
        let skill = low_core::skills::user_dir(&s.paths).join("style");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(
            skill.join(low_core::skills::FILE),
            "---\nname: house-style\ndescription: How names are written\n---\nNouns.\n",
        )
        .unwrap();
        s.turn("hello", DENY).await;

        s.write_config(
            "[ui]\nreasoning = \"off\"\n\n\
             [cache]\ntail_ttl = \"1h\"\n\n\
             [memory]\nfiles = [\"NOTES.md\"]\n\n\
             [agents]\nenabled = false\n\n\
             [skills]\ndisabled = [\"other\"]\n",
        );
        let events = s.reconfigure().await;
        assert!(notices(&events).is_empty(), "{events:?}");
        s.turn("again", DENY).await;
        let r = s.requests();
        assert_eq!(r.len(), 2);
        // The same epoch: the head of its requests is unchanged.
        assert_eq!(head(&r[0]), head(&r[1]));
        assert_eq!(r[1].cache, CachePlan::default());
        assert_eq!(r[1].thinking_display, ThinkingDisplay::Notes);

        // A new epoch takes it all.
        s.handle.send(Op::Command {
            command: Command::Clear,
        });
        s.turn("third", DENY).await;
        let r = s.requests();
        assert_eq!(r.len(), 3);
        assert_eq!(r[2].cache.tail_ttl, CacheTtl::Long);
        assert_eq!(r[2].thinking_display, ThinkingDisplay::Off);
        assert!(!r[0].system.contains("haiku"));
        assert!(r[2].system.contains("haiku"), "{}", r[2].system);
        let names = |r: &ChatRequest| r.tools.iter().map(|t| t.name.clone()).collect::<Vec<_>>();
        assert!(names(&r[0]).contains(&"task".to_string()));
        assert!(!names(&r[2]).contains(&"task".to_string()));

        // The skills are read again with it: the one added meanwhile is in the index; turned
        // off, it leaves it from the next epoch.
        assert!(!r[1].system.contains("house-style"));
        assert!(r[2].system.contains("house-style"), "{}", r[2].system);
        s.write_config("[skills]\ndisabled = [\"house-style\"]\n");
        s.reconfigure().await;
        s.handle.send(Op::Command {
            command: Command::Clear,
        });
        s.rec.inner.push(MockReply::text("fourth"));
        s.turn("fourth", DENY).await;
        let r = s.requests();
        assert!(!r[3].system.contains("house-style"), "{}", r[3].system);
    }

    #[tokio::test]
    async fn before_anything_is_sent_a_change_applies_at_once() {
        let mut s = session("unsent", vec![MockReply::text("hi")], Config::default()).await;
        s.write_config("[cache]\ntail_ttl = \"1h\"\n");
        s.reconfigure().await;
        s.turn("hello", DENY).await;
        assert_eq!(s.requests()[0].cache.tail_ttl, CacheTtl::Long);
    }

    #[tokio::test]
    async fn an_unchanged_file_changes_nothing() {
        let replies = vec![MockReply::text("one"), MockReply::text("two")];
        let mut s = session("unchanged", replies, Config::default()).await;
        s.write_config("[context]\nwarn_pct = 70\n");
        s.turn("one", DENY).await;
        let events = s.reconfigure().await;
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::Context(_) | Event::Notice { .. })),
            "{events:?}"
        );
        s.turn("two", DENY).await;
        let r = s.requests();
        assert_eq!(head(&r[0]), head(&r[1]));
    }

    #[tokio::test]
    async fn a_file_that_does_not_read_changes_nothing_and_is_told_once() {
        let replies = vec![
            bash("c1", "touch one.txt"),
            MockReply::text("one done"),
            MockReply::text("two"),
        ];
        let mut s = session("broken", replies, Config::default()).await;
        let (before, _) = s.handle.attach().await.unwrap();
        s.write_config("[permissions]\nallow = [\"bash(touch*)\"]\n[context\nwarn_pct = 40\n");
        let mut events = s.reconfigure().await;
        events.extend(s.reconfigure().await);
        let told = notices(&events);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains("do not apply"), "{told:?}");
        assert!(!events.iter().any(|e| matches!(e, Event::Context(_))));
        let (after, _) = s.handle.attach().await.unwrap();
        assert_eq!(after.meter.warn_at, before.meter.warn_at);
        // The rule in the broken file does not apply.
        let events = s.turn("touch one", Decision::AllowOnce).await;
        assert_eq!(asked(&events), 1);
    }
}
