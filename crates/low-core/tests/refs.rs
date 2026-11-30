//! Handles (plan-frontier 3.5, plan-finish F4-09): every tool result reaches the model with
//! its handle on its first line (`[#6.3]`), written once and never changed, so requests
//! only grow; `recall` reads a result back by its handle, also after a compaction; and the
//! compaction is asked to keep the handles it cites.
//!
//! The model is the scripted mock; no network, a temporary `LOW_HOME`.

mod refs {
    use low_core::config::{Config, Paths, SamplingProfiles};
    use low_core::engine::{EngineConfig, EngineHandle, spawn};
    use low_core::permissions::AutoBasis;
    use low_providers::mock::{MockProvider, MockReply};
    use low_types::{
        Command, ContentBlock, Event, Message, ModelRef, Op, Origin, PermissionMode, ProviderKind,
        StopReason,
    };
    use serde_json::json;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::mpsc;

    const PATIENCE: Duration = Duration::from_secs(20);

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "low-refs-{name}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.txt"), "alpha\n").unwrap();
        std::fs::write(d.join("b.txt"), "bravo\n").unwrap();
        d
    }

    fn config(mock: Arc<MockProvider>, cwd: &Path) -> EngineConfig {
        let home = cwd.join(".lowhome");
        EngineConfig {
            profile: Default::default(),
            skills: Vec::new(),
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

    async fn turn(handle: &EngineHandle, rx: &mut mpsc::UnboundedReceiver<Event>, text: &str) {
        handle.send(Op::user(text));
        until(rx, |e| matches!(e, Event::TurnFinished { .. })).await;
    }

    fn read(id: &str, path: &str) -> ContentBlock {
        ContentBlock::ToolUse {
            id: id.into(),
            name: "read".into(),
            input: json!({ "path": path }),
            raw: None,
        }
    }

    fn calls(blocks: Vec<ContentBlock>) -> MockReply {
        MockReply {
            blocks,
            stop: StopReason::ToolUse,
        }
    }

    /// The tool results' texts of a message, in order.
    fn results(m: &Message) -> Vec<String> {
        m.content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::ToolResult { content, .. } => Some(low_types::result_text(content)),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn each_result_starts_with_its_handle_counted_per_turn() {
        let dir = tmp("prefix");
        let mock = Arc::new(MockProvider::new([
            calls(vec![read("r1", "a.txt"), read("r2", "b.txt")]),
            calls(vec![read("r3", "a.txt")]),
            MockReply::text("Read."),
            calls(vec![read("r4", "b.txt")]),
            MockReply::text("Again."),
        ]));
        let handle = spawn(config(mock.clone(), &dir));
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "read them").await;
        turn(&handle, &mut rx, "once more").await;

        let reqs = mock.requests.lock().unwrap().clone();
        assert_eq!(reqs.len(), 5);
        let first = results(reqs[1].messages.last().unwrap());
        assert!(first[0].starts_with("[#1.1]\n"), "{first:?}");
        assert!(first[1].starts_with("[#1.2]\n"), "{first:?}");
        assert!(results(reqs[2].messages.last().unwrap())[0].starts_with("[#1.3]\n"));
        assert!(results(reqs[4].messages.last().unwrap())[0].starts_with("[#2.1]\n"));
        // Written once: each request is the one before it with more at the end.
        for w in reqs.windows(2) {
            assert_eq!(w[0].messages[..], w[1].messages[..w[0].messages.len()]);
        }
        // The prompt says how to cite.
        assert!(reqs[0].system_parts[0].contains("Cite evidence by its handle"));
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn recall_reads_a_result_back_after_a_compaction() {
        let dir = tmp("recall");
        let mock = Arc::new(MockProvider::new([
            calls(vec![read("r1", "a.txt")]),
            MockReply::text("It says alpha."),
            // The summary.
            MockReply::text(
                "The user asked to read a.txt (#1.1); it says alpha. Nothing else is open.",
            ),
            calls(vec![ContentBlock::ToolUse {
                id: "c1".into(),
                name: "recall".into(),
                input: json!({"ref": "#1.1"}),
                raw: None,
            }]),
            calls(vec![ContentBlock::ToolUse {
                id: "c2".into(),
                name: "recall".into(),
                input: json!({"ref": "#9.9"}),
                raw: None,
            }]),
            MockReply::text("Still alpha."),
        ]));
        let handle = spawn(config(mock.clone(), &dir));
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "read a.txt").await;
        handle.send(Op::Command {
            command: Command::Compact,
        });
        until(&mut rx, |e| matches!(e, Event::CompactionFinished { .. })).await;
        handle.send(Op::user("what did a.txt say, exactly?"));
        let events = until(&mut rx, |e| matches!(e, Event::TurnFinished { .. })).await;

        let reqs = mock.requests.lock().unwrap().clone();
        assert_eq!(reqs.len(), 6);
        let summary = reqs[2].messages.last().unwrap().text();
        assert!(summary.contains("Keep the handles of the evidence you cite (`#6.3`)"));
        // After the compaction, the read is no longer in the conversation; recall brings
        // it back, under the recall's own handle.
        assert!(!reqs[3].messages.iter().any(|m| !results(m).is_empty()));
        let recalled = results(reqs[4].messages.last().unwrap());
        assert!(recalled[0].starts_with("[#2.1]\n"), "{recalled:?}");
        assert!(recalled[0].contains("alpha"), "{recalled:?}");
        assert!(
            !recalled[0].contains("[#1.1]"),
            "the old handle line is not repeated"
        );
        let missing = results(reqs[5].messages.last().unwrap());
        assert!(missing[0].contains("has the handle #9.9"), "{missing:?}");
        // Its row is titled by the handle.
        assert!(events.iter().any(|e| matches!(
            e,
            Event::ToolStarted { title, .. } if title == "recall #1.1"
        )));
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::ItemCommitted(i) if i.origin == Origin::ToolResults))
        );
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
