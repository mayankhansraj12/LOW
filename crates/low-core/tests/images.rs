//! Images (plan-frontier 3.3, plan-finish F4-10): a message's images go to the model as
//! image blocks before its text, are counted on the message for its bubble, and are
//! refused with a notice when the model is known to take none. A model LOW knows nothing
//! of is sent them; one whose provider must be asked is asked once.
//!
//! The model is the scripted mock behind a provider that lists it with or without vision;
//! no network, a temporary `LOW_HOME`.

mod images {
    use low_core::config::{Config, Paths, SamplingProfiles};
    use low_core::engine::{EngineConfig, EngineHandle, spawn};
    use low_core::permissions::AutoBasis;
    use low_providers::mock::{MockProvider, MockReply};
    use low_providers::{CancellationToken, ChatRequest, EventStream, Provider, ProviderError};
    use low_types::{
        Capabilities, ContentBlock, Event, ImageData, Level, ModelInfo, ModelRef, Op, Origin,
        PermissionMode, ProviderKind,
    };
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    use tokio::sync::mpsc;

    const PATIENCE: Duration = Duration::from_secs(20);
    const MODEL: &str = "pixel-1";

    /// The mock, listing [`MODEL`] with `vision` (or nothing, with `None`) as `kind`.
    struct Listed {
        inner: Arc<MockProvider>,
        kind: ProviderKind,
        vision: Option<bool>,
        asked: AtomicUsize,
    }

    #[async_trait::async_trait]
    impl Provider for Listed {
        fn id(&self) -> &str {
            "mock"
        }
        fn kind(&self) -> ProviderKind {
            self.kind
        }
        async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            Ok(self
                .vision
                .map(|vision| ModelInfo {
                    caps: Capabilities {
                        vision,
                        ..Default::default()
                    },
                    ..ModelInfo::simple(MODEL, 32_768)
                })
                .into_iter()
                .collect())
        }
        async fn stream(
            &self,
            req: ChatRequest,
            cancel: CancellationToken,
        ) -> Result<EventStream, ProviderError> {
            self.inner.stream(req, cancel).await
        }
        fn cache_profile(&self) -> low_providers::CacheProfile {
            self.inner.cache_profile()
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "low-images-{name}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn config(provider: Arc<dyn Provider>, kind: ProviderKind, cwd: &Path) -> EngineConfig {
        let home = cwd.join(".lowhome");
        EngineConfig {
            profile: Default::default(),
            skills: Vec::new(),
            provider,
            kind,
            model: MODEL.into(),
            model_ref: ModelRef::new("mock", MODEL),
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
            config: Config::default(),
            paths: Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None),
            headless: true,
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

    struct Rig {
        dir: PathBuf,
        mock: Arc<MockProvider>,
        listed: Arc<Listed>,
        handle: EngineHandle,
    }

    fn start(name: &str, kind: ProviderKind, vision: Option<bool>) -> Rig {
        let dir = tmp(name);
        let mock = Arc::new(MockProvider::new([MockReply::text("A small red square.")]));
        let listed = Arc::new(Listed {
            inner: mock.clone(),
            kind,
            vision,
            asked: AtomicUsize::new(0),
        });
        let handle = spawn(config(listed.clone(), kind, &dir));
        Rig {
            dir,
            mock,
            listed,
            handle,
        }
    }

    fn png() -> ImageData {
        ImageData {
            media_type: "image/png".into(),
            // The PNG signature and a little more, base64.
            data: "iVBORw0KGgoAAAANSUhEUg==".into(),
        }
    }

    fn with_images(text: &str, n: usize) -> Op {
        Op::UserMessage {
            files: Vec::new(),
            text: text.into(),
            images: (0..n).map(|_| png()).collect(),
        }
    }

    async fn until(
        rx: &mut mpsc::UnboundedReceiver<Event>,
        stop: impl Fn(&Event) -> bool,
    ) -> Vec<Event> {
        let mut seen = Vec::new();
        tokio::time::timeout(PATIENCE, async {
            while let Some(e) = rx.recv().await {
                let end = stop(&e);
                seen.push(e);
                if end {
                    break;
                }
            }
        })
        .await
        .expect("the engine answers in time");
        seen
    }

    fn finished(e: &Event) -> bool {
        matches!(e, Event::TurnFinished { .. })
    }

    #[tokio::test]
    async fn images_go_before_the_text_and_are_counted_on_the_message() {
        let rig = start("vision", ProviderKind::Mock, Some(true));
        let (snap, mut rx) = rig.handle.attach().await.unwrap();
        assert_eq!(
            snap.vision,
            Some(true),
            "the snapshot says the model takes images"
        );
        rig.handle.send(with_images("what is this?", 2));
        let events = until(&mut rx, finished).await;

        let reqs = rig.mock.requests.lock().unwrap().clone();
        assert_eq!(reqs.len(), 1);
        let content = &reqs[0].messages.last().unwrap().content;
        assert!(
            matches!(&content[0], ContentBlock::Image { media_type, .. } if media_type == "image/png")
        );
        assert!(matches!(&content[1], ContentBlock::Image { .. }));
        assert_eq!(
            content[2],
            ContentBlock::Text {
                text: "what is this?".into()
            }
        );
        let user = events
            .iter()
            .find_map(|e| match e {
                Event::ItemCommitted(i) if i.origin == Origin::User => Some(i.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(user.shown.images, 2);
        rig.handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&rig.dir);
    }

    #[tokio::test]
    async fn a_message_of_images_alone_has_no_text_block() {
        let rig = start("alone", ProviderKind::Mock, Some(true));
        let (_snap, mut rx) = rig.handle.attach().await.unwrap();
        rig.handle.send(with_images("", 1));
        until(&mut rx, finished).await;
        let reqs = rig.mock.requests.lock().unwrap().clone();
        let content = &reqs[0].messages.last().unwrap().content;
        assert_eq!(content.len(), 1);
        assert!(matches!(content[0], ContentBlock::Image { .. }));
        rig.handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&rig.dir);
    }

    #[tokio::test]
    async fn a_model_that_takes_no_images_gets_no_message_and_a_notice() {
        let rig = start("blind", ProviderKind::Mock, Some(false));
        let (snap, mut rx) = rig.handle.attach().await.unwrap();
        assert_eq!(snap.vision, Some(false));
        rig.handle.send(with_images("what is this?", 1));
        let events = until(&mut rx, |e| matches!(e, Event::Notice { .. })).await;
        let Some(Event::Notice { level, text }) = events.last() else {
            unreachable!()
        };
        assert_eq!(*level, Level::Warn);
        assert!(text.starts_with("pixel-1 does not take images"), "{text}");
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::TurnStarted { .. }))
        );
        // A message without images still goes.
        rig.handle.send(Op::user("then just say hi"));
        until(&mut rx, finished).await;
        assert_eq!(rig.mock.requests.lock().unwrap().len(), 1);
        rig.handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&rig.dir);
    }

    #[tokio::test]
    async fn a_model_known_to_nobody_is_sent_the_images() {
        let rig = start("unknown", ProviderKind::Mock, None);
        let (snap, mut rx) = rig.handle.attach().await.unwrap();
        assert_eq!(snap.vision, None);
        rig.handle.send(with_images("what is this?", 1));
        until(&mut rx, finished).await;
        let reqs = rig.mock.requests.lock().unwrap().clone();
        assert!(matches!(
            reqs[0].messages.last().unwrap().content[0],
            ContentBlock::Image { .. }
        ));
        rig.handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&rig.dir);
    }

    #[tokio::test]
    async fn a_remote_provider_is_asked_once_when_images_first_come() {
        // Not a mock, so nothing is known until the provider is asked.
        let rig = start("remote", ProviderKind::OpenAiCompat, Some(false));
        let (snap, mut rx) = rig.handle.attach().await.unwrap();
        assert_eq!(snap.vision, None, "nobody was asked yet");
        assert_eq!(rig.listed.asked.load(Ordering::SeqCst), 0);
        for _ in 0..2 {
            rig.handle.send(with_images("what is this?", 1));
            until(&mut rx, |e| matches!(e, Event::Notice { .. })).await;
        }
        assert_eq!(rig.listed.asked.load(Ordering::SeqCst), 1);
        assert!(rig.mock.requests.lock().unwrap().is_empty());
        let (snap, _rx) = rig.handle.attach().await.unwrap();
        assert_eq!(snap.vision, Some(false));
        rig.handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&rig.dir);
    }
}
