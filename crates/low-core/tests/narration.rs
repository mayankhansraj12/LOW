//! Narration (plan-frontier 3.2): progress notes are marked as notes, commands carry the
//! model's own label, and a long run of silent tool steps gets one append-only reminder.
//!
//! Every model is the scripted mock; no network, a temporary `LOW_HOME`.

mod narration {
    use low_core::config::{Config, Narrate, Paths, SamplingProfiles};
    use low_core::engine::{EngineConfig, EngineHandle, NARRATE_NUDGE, project_key, spawn};
    use low_core::permissions::AutoBasis;
    use low_providers::mock::{MockProvider, MockReply};
    use low_types::{
        BlockKind, ContentBlock, Event, ModelRef, Op, Origin, PermissionMode, ProviderKind,
        ThinkingDisplay,
    };
    use serde_json::{Value, json};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::mpsc;

    const PATIENCE: Duration = Duration::from_secs(10);

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "low-narration-{name}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("notes.txt"), "the secret is 42\n").unwrap();
        d
    }

    /// A Claude model that writes progress notes, on the mock.
    fn config(mock: Arc<MockProvider>, cwd: &Path) -> EngineConfig {
        let home = cwd.join(".lowhome");
        EngineConfig {
            profile: Default::default(),
            skills: Vec::new(),
            provider: mock,
            kind: ProviderKind::Anthropic,
            model: "claude-fable-5-2".into(),
            model_ref: ModelRef::new("anthropic", "claude-fable-5-2"),
            window: 200_000,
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
            max_steps: 30,
            read_tps: Some(1000.0),
            strict_history: true,
            system_extra: None,
            server: None,
            resume: None,
            pricing: None,
            sandbox_roots: Vec::new(),
        }
    }

    async fn turn(
        handle: &EngineHandle,
        rx: &mut mpsc::UnboundedReceiver<Event>,
        text: &str,
    ) -> Vec<Event> {
        handle.send(Op::user(text));
        let mut seen = Vec::new();
        tokio::time::timeout(PATIENCE, async {
            while let Some(e) = rx.recv().await {
                let end = matches!(e, Event::TurnFinished { .. });
                seen.push(e);
                if end {
                    break;
                }
            }
        })
        .await
        .expect("the turn ends in time");
        seen
    }

    fn read_call(id: &str) -> MockReply {
        MockReply::tool(id, "read", json!({"path": "notes.txt"}))
    }

    #[tokio::test]
    async fn a_note_is_marked_and_a_command_carries_its_label() {
        let dir = tmp("note");
        let mock = Arc::new(MockProvider::new([
            MockReply::tool(
                "c1",
                "bash",
                json!({"command": "cargo test -p parser", "description": "Run the parser tests"}),
            )
            .with_thinking("I'll run the parser tests first."),
            // An empty reasoning block (display "updates" leaves reasoning empty).
            MockReply::text("They pass.").with_thinking(""),
        ]));
        let cfg = config(mock.clone(), &dir);
        let paths = cfg.paths.clone();
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        let events = turn(&handle, &mut rx, "run the tests").await;

        let starts: Vec<(u32, bool)> = events
            .iter()
            .filter_map(|e| match e {
                Event::BlockStart {
                    index,
                    kind: BlockKind::Thinking,
                    note,
                } => Some((*index, *note)),
                _ => None,
            })
            .collect();
        assert_eq!(starts, [(0, true), (0, false)], "a note, then reasoning");
        // The note's start comes before its words.
        let start = events
            .iter()
            .position(|e| matches!(e, Event::BlockStart { note: true, .. }))
            .unwrap();
        let words = events
            .iter()
            .position(|e| matches!(e, Event::ThinkingDelta { .. }))
            .unwrap();
        assert!(start < words);

        let label = events.iter().find_map(|e| match e {
            Event::ToolStarted { name, label, .. } if name == "bash" => Some(label.clone()),
            _ => None,
        });
        assert_eq!(label, Some(Some("Run the parser tests".into())));

        let answers: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                Event::ItemCommitted(i) if i.origin == Origin::Assistant => Some(i.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(answers[0].shown.notes, [0]);
        assert!(answers[0].shown.is_note(0));
        assert!(
            answers[1].shown.notes.is_empty(),
            "an empty block is no note"
        );
        // Echoed back unchanged, as the thinking block it is.
        let second = mock.requests.lock().unwrap()[1].clone();
        assert!(matches!(
            &second.messages[1].content[0],
            ContentBlock::Thinking { text, .. } if text == "I'll run the parser tests first."
        ));

        // The label is kept with the call in the session log, for a rebuilt transcript.
        handle.send(Op::Shutdown);
        tokio::time::sleep(Duration::from_millis(100)).await;
        let log = paths
            .sessions_dir()
            .join(project_key(&dir))
            .join(format!("{}.jsonl", snap.session.id.0));
        let tool: Value = std::fs::read_to_string(log)
            .unwrap()
            .lines()
            .find(|l| l.starts_with(r#"{"t":"tool""#))
            .map(|l| serde_json::from_str(l).unwrap())
            .expect("a tool record");
        assert_eq!(tool["label"], "Run the parser tests");
    }

    /// A labelled command that needs approval asks in the model's words: the request
    /// carries the label (wire `PendingView::Approval.label`).
    #[tokio::test]
    async fn an_approval_carries_the_commands_label() {
        let dir = tmp("approval");
        let mock = Arc::new(MockProvider::new([
            MockReply::tool(
                "c1",
                "bash",
                json!({"command": "rm -rf build", "description": "Clear the build folder"}),
            ),
            MockReply::text("Left it."),
        ]));
        let mut cfg = config(mock, &dir);
        cfg.headless = false;
        let handle = spawn(cfg);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("clean up"));
        let asked = tokio::time::timeout(PATIENCE, async {
            while let Some(e) = rx.recv().await {
                if let Event::ApprovalRequested(r) = e {
                    return r;
                }
            }
            panic!("no approval");
        })
        .await
        .expect("asked in time");
        assert_eq!(asked.label.as_deref(), Some("Clear the build folder"));
        assert!(asked.title.starts_with("bash"), "{}", asked.title);
        handle.send(Op::Approval {
            request: asked.id,
            decision: low_types::Decision::Deny { feedback: None },
        });
        handle.send(Op::Shutdown);
    }

    #[tokio::test]
    async fn summaries_and_other_models_have_no_notes() {
        for (model, display) in [
            ("claude-fable-5-2", ThinkingDisplay::Summaries),
            ("claude-haiku-4-5", ThinkingDisplay::Notes),
        ] {
            let dir = tmp("summaries");
            let mock = Arc::new(MockProvider::new([
                MockReply::text("Done.").with_thinking("Thinking it over.")
            ]));
            let mut cfg = config(mock, &dir);
            cfg.model = model.into();
            cfg.config.ui.reasoning = display;
            let handle = spawn(cfg);
            let (_snap, mut rx) = handle.attach().await.unwrap();
            let events = turn(&handle, &mut rx, "hello").await;
            assert!(
                events.iter().any(|e| matches!(
                    e,
                    Event::BlockStart {
                        note: false,
                        kind: BlockKind::Thinking,
                        ..
                    }
                )),
                "{model}"
            );
            assert!(
                !events
                    .iter()
                    .any(|e| matches!(e, Event::BlockStart { note: true, .. }))
            );
            let answer = events.iter().find_map(|e| match e {
                Event::ItemCommitted(i) if i.origin == Origin::Assistant => Some(i.clone()),
                _ => None,
            });
            assert!(answer.unwrap().shown.notes.is_empty());
            handle.send(Op::Shutdown);
        }
    }

    /// How many requests carried the nudge, and at which request it first appeared.
    fn nudges(mock: &MockProvider) -> (usize, Option<usize>) {
        let reqs = mock.requests.lock().unwrap();
        let last = reqs.last().unwrap();
        let carrying: Vec<usize> = last
            .messages
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                m.content.iter().any(
                    |b| matches!(b, ContentBlock::Text { text } if text.contains(NARRATE_NUDGE)),
                )
            })
            .map(|(i, _)| i)
            .collect();
        let first = reqs.iter().position(|r| {
            r.messages.iter().any(|m| {
                m.content.iter().any(
                    |b| matches!(b, ContentBlock::Text { text } if text.contains(NARRATE_NUDGE)),
                )
            })
        });
        // It rides on a tool-results message, after the results, and stays there.
        for i in &carrying {
            let m = &last.messages[*i];
            assert!(matches!(m.content[0], ContentBlock::ToolResult { .. }));
        }
        (carrying.len(), first)
    }

    async fn silent_run(steps: usize, edit: impl FnOnce(&mut EngineConfig)) -> Arc<MockProvider> {
        let dir = tmp("quiet");
        let mut replies: Vec<MockReply> = (0..steps).map(|i| read_call(&format!("c{i}"))).collect();
        replies.push(MockReply::text("The secret is 42."));
        let mock = Arc::new(MockProvider::new(replies));
        let mut cfg = config(mock.clone(), &dir);
        cfg.headless = false;
        edit(&mut cfg);
        let handle = spawn(cfg);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "what is the secret?").await;
        handle.send(Op::Shutdown);
        mock
    }

    #[tokio::test]
    async fn five_silent_tool_steps_get_one_reminder_and_a_turn_at_most_two() {
        let mock = silent_run(6, |_| {}).await;
        // Steps 1-5 called tools without a word: the fifth's results carry it, so the
        // sixth request is the first to read it.
        assert_eq!(nudges(&mock), (1, Some(5)));

        let mock = silent_run(16, |_| {}).await;
        assert_eq!(nudges(&mock).0, 2, "at most two a turn");
    }

    #[tokio::test]
    async fn a_word_resets_the_count_and_headless_or_off_never_nudge() {
        let dir = tmp("said");
        let mut replies = Vec::new();
        for i in 0..8 {
            let mut r = read_call(&format!("c{i}"));
            if i == 3 {
                r.blocks.insert(
                    0,
                    ContentBlock::Text {
                        text: "Still looking.".into(),
                    },
                );
            }
            replies.push(r);
        }
        replies.push(MockReply::text("Done."));
        let mock = Arc::new(MockProvider::new(replies));
        let mut cfg = config(mock.clone(), &dir);
        cfg.headless = false;
        let handle = spawn(cfg);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "look").await;
        handle.send(Op::Shutdown);
        // Three silent, one with words, then four silent: never five in a row.
        assert_eq!(nudges(&mock).0, 0);

        let headless = silent_run(8, |c| c.headless = true).await;
        assert_eq!(nudges(&headless).0, 0);
        let off = silent_run(8, |c| c.config.agent.narrate = Narrate::Off).await;
        assert_eq!(nudges(&off).0, 0);
    }
}
