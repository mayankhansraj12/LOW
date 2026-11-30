//! Skills (plan-frontier 3.3, plan-finish F4-07): one sorted line per skill in block B,
//! fixed for the epoch, and a read-only `skill` tool that returns the body as a tool
//! result, so loading one only appends. Skills come from the user's config folder and,
//! only when the project is trusted, from its `.low/skills`.
//!
//! The model is the scripted mock; no network, a temporary `LOW_HOME`.

mod skills {
    use low_core::config::{Config, Paths, SamplingProfiles};
    use low_core::engine::{EngineConfig, spawn};
    use low_core::permissions::AutoBasis;
    use low_core::skills::{self, INDEX_HEAD, Skill};
    use low_providers::mock::{MockProvider, MockReply};
    use low_types::{ContentBlock, Event, ModelRef, Op, PermissionMode, ProviderKind};
    use serde_json::json;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;

    const PATIENCE: Duration = Duration::from_secs(20);

    /// A project and a LOW home with one skill of the user's and one of the project's.
    fn rig(name: &str) -> (PathBuf, Paths) {
        let root = std::env::temp_dir().join(format!(
            "low-skills-{name}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        let (cwd, home) = (root.join("proj"), root.join("home"));
        std::fs::create_dir_all(&cwd).unwrap();
        let paths = Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None);
        let write = |dir: PathBuf, folder: &str, text: &str| {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
            std::fs::write(dir.join(folder).join(skills::FILE), text).unwrap();
        };
        write(
            skills::user_dir(&paths),
            "notes",
            "---\nname: release-notes\ndescription: Write release notes from the commits\n---\nList each commit since the last tag.\n",
        );
        write(
            skills::project_dir(&cwd),
            "style",
            "---\nname: house-style\ndescription: The project's naming rules\n---\nNames are nouns.\n",
        );
        (cwd, paths)
    }

    fn names(v: &[Skill]) -> Vec<&str> {
        v.iter().map(|s| s.info.name.as_str()).collect()
    }

    #[test]
    fn a_project_s_skills_are_listed_only_when_it_is_trusted() {
        let (cwd, paths) = rig("trust");
        let untrusted = skills::discover(&paths, &cwd, false);
        assert_eq!(names(&untrusted), ["release-notes"]);
        let index = skills::index(&untrusted);
        assert!(!index.contains("house-style"), "{index}");
        let trusted = skills::discover(&paths, &cwd, true);
        assert_eq!(names(&trusted), ["house-style", "release-notes"]);
        assert_eq!(
            skills::index(&trusted),
            format!(
                "{INDEX_HEAD}\n- house-style: The project's naming rules\n- release-notes: Write release notes from the commits"
            )
        );
        let _ = std::fs::remove_dir_all(cwd.parent().unwrap());
    }

    fn config(
        mock: Arc<MockProvider>,
        cwd: &Path,
        paths: Paths,
        skills: Vec<Skill>,
    ) -> EngineConfig {
        EngineConfig {
            profile: Default::default(),
            skills,
            provider: mock,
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
            config: Config::default(),
            paths,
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

    #[tokio::test]
    async fn the_index_is_in_block_b_and_the_skill_tool_appends_the_body() {
        let (cwd, paths) = rig("tool");
        let found = skills::discover(&paths, &cwd, false);
        let mock = Arc::new(MockProvider::new([
            MockReply::tool("s1", "skill", json!({"name": "release-notes"})),
            MockReply::text("Here are the notes."),
            MockReply::text("Again."),
        ]));
        let handle = spawn(config(mock.clone(), &cwd, paths.clone(), found));
        let (_snap, mut rx) = handle.attach().await.unwrap();
        for text in ["write the release notes", "and again"] {
            handle.send(Op::user(text));
            tokio::time::timeout(PATIENCE, async {
                while let Some(e) = rx.recv().await {
                    if matches!(e, Event::TurnFinished { .. }) {
                        break;
                    }
                }
            })
            .await
            .unwrap();
        }
        let reqs = mock.requests.lock().unwrap().clone();
        assert_eq!(reqs.len(), 3);
        let rest = &reqs[0].system_parts[1];
        assert!(rest.contains(&format!(
            "{INDEX_HEAD}\n- release-notes: Write release notes from the commits"
        )));
        assert!(!reqs[0].system_parts[0].contains("release-notes"));
        assert!(reqs[0].tools.iter().any(|t| t.name == "skill"));
        for r in &reqs[1..] {
            assert_eq!(r.system_parts, reqs[0].system_parts, "fixed for the epoch");
            assert_eq!(r.tools, reqs[0].tools);
        }
        let body = reqs[1]
            .messages
            .last()
            .unwrap()
            .content
            .iter()
            .find_map(|b| match b {
                ContentBlock::ToolResult { content, .. } => Some(low_types::result_text(content)),
                _ => None,
            })
            .unwrap();
        assert!(
            body.starts_with("[#1.1]\nList each commit since the last tag.\n"),
            "{body}"
        );
        assert!(!body.contains("description:"), "no front matter");
        // The second request only appended to the first.
        let (a, b) = (&reqs[0].messages, &reqs[1].messages);
        assert_eq!(a[..], b[..a.len()]);
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(cwd.parent().unwrap());
    }

    #[test]
    fn a_profile_that_names_skills_offers_only_those() {
        let (cwd, paths) = rig("profile");
        let found = skills::discover(&paths, &cwd, true);
        let mut profile = low_core::profiles::ProfileSpec {
            skills: vec!["house-style".into()],
            ..Default::default()
        };
        assert_eq!(
            names(&skills::for_profile(&found, &profile)),
            ["house-style"]
        );
        profile.skills.clear();
        assert_eq!(names(&skills::for_profile(&found, &profile)).len(), 2);
        let _ = std::fs::remove_dir_all(cwd.parent().unwrap());
    }
}
