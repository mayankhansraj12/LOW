//! Working a task through: an answer that leaves todo items open is reminded of them once
//! and the turn goes on; a message that reaches its step limit ends with the model's report
//! of what is done and what is not.
//!
//! Every model is the scripted mock; no network, a temporary `LOW_HOME`.

mod work_through {
    use low_core::config::{Config, Paths, SamplingProfiles};
    use low_core::engine::{
        EngineConfig, EngineHandle, STEP_LIMIT_NUDGE, TODO_NUDGE, spawn, step_limit_notice,
    };
    use low_core::permissions::AutoBasis;
    use low_providers::mock::{MockProvider, MockReply};
    use low_types::{
        ContentBlock, Event, Message, ModelRef, Op, Origin, PermissionMode, ProviderKind,
        StopReason,
    };
    use serde_json::{Value, json};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::mpsc;

    const PATIENCE: Duration = Duration::from_secs(20);

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "low-work-through-{name}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("notes.txt"), "the secret is 42\n").unwrap();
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
            strict_history: false,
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

    fn reason(events: &[Event]) -> StopReason {
        events
            .iter()
            .find_map(|e| match e {
                Event::TurnFinished { reason, .. } => Some(reason.clone()),
                _ => None,
            })
            .unwrap()
    }

    fn todo(items: Value) -> MockReply {
        MockReply::tool("t1", "todo", json!({ "todos": items }))
    }

    fn texts(m: &Message) -> String {
        m.content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Runs one message against `replies` and returns the requests the model saw and the
    /// turn's events.
    async fn run(
        name: &str,
        replies: Vec<MockReply>,
        mode: PermissionMode,
    ) -> (Vec<low_providers::ChatRequest>, Vec<Event>) {
        let dir = tmp(name);
        let mock = Arc::new(MockProvider::new(replies));
        let mut cfg = config(mock.clone(), &dir);
        cfg.mode = mode;
        let handle = spawn(cfg);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        let events = turn(&handle, &mut rx, "make the report").await;
        handle.send(Op::Shutdown);
        let reqs = mock.requests.lock().unwrap().clone();
        let _ = std::fs::remove_dir_all(&dir);
        (reqs, events)
    }

    #[tokio::test]
    async fn an_answer_with_open_todo_items_is_reminded_once_and_the_turn_goes_on() {
        let (reqs, events) = run(
            "open",
            vec![
                todo(json!([
                    {"text": "Draft the report", "status": "done"},
                    {"text": "Check the figures", "status": "in_progress"},
                    {"text": "Add the summary", "status": "pending"},
                ])),
                MockReply::text("Here is the draft."),
                // Reminded, it goes on with a tool call, then answers again.
                MockReply::tool("r1", "read", json!({"path": "notes.txt"})),
                MockReply::text("The figures check out; the summary is left for you."),
            ],
            PermissionMode::Ask,
        )
        .await;
        assert_eq!(reqs.len(), 4, "the turn went on after the reminder");
        // The third request ends with the reminder, after the answer it follows.
        let third = &reqs[2].messages;
        let last = third.last().unwrap();
        assert_eq!(last.role, low_types::Role::User);
        let said = texts(last);
        assert!(said.starts_with("<system-reminder>"), "{said}");
        assert!(said.contains("[~] Check the figures"), "{said}");
        assert!(said.contains("[ ] Add the summary"), "{said}");
        assert!(
            !said.contains("Draft the report"),
            "done items are not named"
        );
        assert!(said.contains(TODO_NUDGE));
        assert_eq!(texts(&third[third.len() - 2]), "Here is the draft.");
        // Append-only: the earlier request is the later one's prefix.
        assert_eq!(reqs[1].messages[..], third[..reqs[1].messages.len()]);
        // The reminder is an item of its own, not shown as the user's.
        let reminders = events
            .iter()
            .filter(|e| matches!(e, Event::ItemCommitted(i) if i.origin == Origin::Reminder))
            .count();
        assert_eq!(reminders, 1);
        // Reminded once: the second text-only answer ends the turn, the list still open.
        assert_eq!(reason(&events), StopReason::EndTurn);
    }

    #[tokio::test]
    async fn a_second_text_answer_ends_the_turn() {
        let (reqs, events) = run(
            "twice",
            vec![
                todo(json!([{"text": "Write it", "status": "pending"}])),
                MockReply::text("Done, I think."),
                MockReply::text("Still done."),
            ],
            PermissionMode::Ask,
        )
        .await;
        assert_eq!(reqs.len(), 3);
        assert_eq!(reason(&events), StopReason::EndTurn);
    }

    #[tokio::test]
    async fn no_reminder_when_every_item_is_done_there_is_no_list_or_the_answer_asks() {
        let (reqs, _) = run(
            "done",
            vec![
                todo(json!([{"text": "Write it", "status": "done"}])),
                MockReply::text("Written."),
            ],
            PermissionMode::Ask,
        )
        .await;
        assert_eq!(reqs.len(), 2, "every item is done");

        let (reqs, _) = run(
            "none",
            vec![MockReply::text("Nothing to do.")],
            PermissionMode::Ask,
        )
        .await;
        assert_eq!(reqs.len(), 1, "no list");

        let (reqs, _) = run(
            "asks",
            vec![
                todo(json!([{"text": "Write it", "status": "pending"}])),
                MockReply::text("Which format do you want, PDF or HTML?"),
            ],
            PermissionMode::Ask,
        )
        .await;
        assert_eq!(reqs.len(), 2, "a question waits for the user");

        let (reqs, _) = run(
            "plan",
            vec![
                todo(json!([{"text": "Write it", "status": "pending"}])),
                MockReply::text("The plan: write it."),
            ],
            PermissionMode::Plan,
        )
        .await;
        assert_eq!(reqs.len(), 2, "not in plan mode");
    }

    fn read(id: &str) -> MockReply {
        MockReply::tool(id, "read", json!({"path": "notes.txt"}))
    }

    fn results(m: &Message) -> Vec<(String, String, bool)> {
        m.content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::ToolResult {
                    tool_use_id,
                    content,
                    is_error,
                } => Some((
                    tool_use_id.clone(),
                    low_types::result_text(content),
                    *is_error,
                )),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn at_the_step_limit_the_model_reports_and_its_calls_do_not_run() {
        let dir = tmp("limit");
        let mock = Arc::new(MockProvider::new([
            read("r1"),
            read("r2"),
            // Asked for its report, it calls a tool anyway: the call does not run.
            MockReply {
                blocks: vec![
                    ContentBlock::Text {
                        text: "Read the notes twice; the summary is not written.".into(),
                    },
                    ContentBlock::ToolUse {
                        id: "r3".into(),
                        name: "read".into(),
                        input: json!({"path": "notes.txt"}),
                        raw: None,
                    },
                ],
                stop: StopReason::ToolUse,
            },
            MockReply::text("Next message."),
        ]));
        let mut cfg = config(mock.clone(), &dir);
        cfg.max_steps = 2;
        let handle = spawn(cfg);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        let events = turn(&handle, &mut rx, "summarise the notes").await;
        assert_eq!(
            reason(&events),
            StopReason::Other {
                detail: "max_steps".into()
            }
        );
        let reqs = mock.requests.lock().unwrap().clone();
        assert_eq!(reqs.len(), 3, "two steps and the closing request");
        // The closing request rides on the last step's results, with the same tools.
        let last = reqs[2].messages.last().unwrap();
        assert_eq!(results(last).len(), 1);
        assert!(texts(last).contains(STEP_LIMIT_NUDGE));
        assert_eq!(reqs[2].tools, reqs[0].tools, "the cached tool list stays");
        let notices: Vec<String> = events
            .iter()
            .filter_map(|e| match e {
                Event::Notice { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(notices, [step_limit_notice(2)]);
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::ToolStarted { call, .. } if call == "r3")),
            "the closing answer's call does not run"
        );

        // The next message's request is whole: the unrun call has its result.
        turn(&handle, &mut rx, "go on").await;
        let reqs = mock.requests.lock().unwrap().clone();
        assert_eq!(reqs.len(), 4);
        let msgs = &reqs[3].messages;
        let unrun = msgs.iter().flat_map(results).find(|r| r.0 == "r3").unwrap();
        assert!(
            unrun.2 && unrun.1.contains("Not run: the step limit"),
            "{unrun:?}"
        );
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_step_limit_is_agent_max_steps_unless_the_flag_sets_it() {
        let dir = tmp("config-limit");
        let mock = Arc::new(MockProvider::new([
            read("r1"),
            MockReply::text("One step was all I had."),
        ]));
        let mut cfg = config(mock.clone(), &dir);
        cfg.max_steps = 0;
        cfg.config.agent.max_steps = 1;
        let handle = spawn(cfg);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        let events = turn(&handle, &mut rx, "summarise the notes").await;
        assert_eq!(
            reason(&events),
            StopReason::Other {
                detail: "max_steps".into()
            }
        );
        assert_eq!(mock.request_count(), 2);
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(low_core::config::Config::default().agent.max_steps, 200);
        assert_eq!(
            low_core::wiring::SessionOptions::new(PathBuf::from("/p")).max_steps,
            None
        );
    }

    #[tokio::test]
    async fn a_claude_model_may_write_32000_tokens_and_others_8192_unless_asked() {
        for (kind, model, asked, sent) in [
            (ProviderKind::Anthropic, "claude-fable-5-2", 0, 32_000),
            (ProviderKind::Mock, "mock-model", 0, 8_192),
            (ProviderKind::Anthropic, "claude-fable-5-2", 4_000, 4_000),
        ] {
            let dir = tmp("output");
            let mock = Arc::new(MockProvider::new([MockReply::text("Hi.")]));
            let mut cfg = config(mock.clone(), &dir);
            (cfg.kind, cfg.model, cfg.max_output) = (kind, model.into(), asked);
            let handle = spawn(cfg);
            let (_snap, mut rx) = handle.attach().await.unwrap();
            turn(&handle, &mut rx, "hi").await;
            handle.send(Op::Shutdown);
            let req = mock.requests.lock().unwrap()[0].clone();
            assert_eq!(req.max_output, sent, "{kind:?} asked {asked}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
