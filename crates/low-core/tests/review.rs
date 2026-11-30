//! The Review and Plan tabs' ops (plan-frontier 5.2): `Op::RevertHunks` undoes single hunks
//! of a changed file's diff, refuses when the file moved on from the diff's `rev`, and is
//! recorded as a change a rewind undoes; `Op::EditTodos` replaces the list, numbers new
//! items and tells the model, at the next step boundary when a turn runs.
//!
//! Every model is the scripted mock; no network, a temporary `LOW_HOME`.

mod review {
    use low_core::config::{Config, Paths, SamplingProfiles};
    use low_core::engine::{EngineConfig, EngineHandle, spawn};
    use low_core::permissions::AutoBasis;
    use low_providers::mock::{MockProvider, MockReply};
    use low_types::{
        Decision, Event, FileChangeSummary, Level, ModelRef, Op, PermissionMode, ProviderKind,
        Todo, TodoStatus,
    };
    use serde_json::json;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::mpsc;

    const PATIENCE: Duration = Duration::from_secs(10);
    const LEXER: &str = "src/lexer.rs";

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "low-review-{name}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        std::fs::create_dir_all(d.join("src")).unwrap();
        d
    }

    fn config(mock: Arc<MockProvider>, cwd: &Path, mode: PermissionMode) -> EngineConfig {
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
            mode,
            auto_allowed: false,
            auto_basis: AutoBasis::None,
            allow_all_acked: Default::default(),
            trusted: false,
            cwd: cwd.to_path_buf(),
            config: Config::default(),
            paths: Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None),
            headless: false,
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

    /// The lexer of `review.jsonl`, 61 lines, before the session.
    fn lexer_before() -> String {
        let mut lines: Vec<String> = (1..=61).map(|i| format!("// line {i}")).collect();
        let set = |lines: &mut Vec<String>, at: usize, text: &str| lines[at - 1] = text.into();
        set(&mut lines, 40, "    /// Look at the next token.");
        set(
            &mut lines,
            41,
            "    pub fn peek(&mut self) -> Option<&Token> {",
        );
        set(&mut lines, 42, "        if self.buf.is_empty() {");
        set(&mut lines, 43, "            let tok = self.next()?;");
        set(&mut lines, 44, "            self.buf.push_back(tok);");
        set(&mut lines, 45, "        }");
        set(&mut lines, 46, "        self.buf.front()");
        set(&mut lines, 47, "    }");
        set(
            &mut lines,
            58,
            "    fn next_token(&mut self) -> Option<Token> {",
        );
        set(&mut lines, 59, "        self.skip_whitespace();");
        set(&mut lines, 60, "        self.scan()");
        set(&mut lines, 61, "    }");
        lines.join("\n") + "\n"
    }

    /// The model's change: line 43, and three lines after 59.
    fn lexer_after() -> String {
        lexer_before()
            .replace("self.next()?", "self.scan()?")
            .replace(
                "        self.skip_whitespace();\n",
                "        self.skip_whitespace();\n        if self.at_comment() {\n            return self.comment();\n        }\n",
            )
    }

    fn read_lexer() -> MockReply {
        MockReply::tool("r1", "read", json!({"path": LEXER}))
    }

    fn write_lexer() -> MockReply {
        MockReply::tool(
            "w1",
            "write",
            json!({"path": LEXER, "content": lexer_after()}),
        )
    }

    async fn collect(
        rx: &mut mpsc::UnboundedReceiver<Event>,
        mut done: impl FnMut(&Event) -> bool,
    ) -> Vec<Event> {
        let mut seen = Vec::new();
        let waited = tokio::time::timeout(PATIENCE, async {
            while let Some(e) = rx.recv().await {
                let end = done(&e);
                seen.push(e);
                if end {
                    break;
                }
            }
        })
        .await;
        assert!(
            waited.is_ok(),
            "the engine did not answer in time: {seen:#?}"
        );
        seen
    }

    async fn turn(
        handle: &EngineHandle,
        rx: &mut mpsc::UnboundedReceiver<Event>,
        text: &str,
    ) -> Vec<Event> {
        handle.send(Op::user(text));
        collect(rx, |e| matches!(e, Event::TurnFinished { .. })).await
    }

    /// The diff of `path` now, and its rev.
    async fn diff(
        handle: &EngineHandle,
        rx: &mut mpsc::UnboundedReceiver<Event>,
        path: &str,
    ) -> (String, String) {
        handle.send(Op::FileDiff { path: path.into() });
        match collect(rx, |e| matches!(e, Event::Diff { .. })).await.pop() {
            Some(Event::Diff { unified, rev, .. }) => (unified, rev),
            other => panic!("no diff: {other:?}"),
        }
    }

    fn notices(events: &[Event]) -> Vec<(Level, String)> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Notice { level, text } => Some((*level, text.clone())),
                _ => None,
            })
            .collect()
    }

    fn changes(events: &[Event]) -> Option<Vec<FileChangeSummary>> {
        events.iter().rev().find_map(|e| match e {
            Event::Changes { files } => Some(files.clone()),
            _ => None,
        })
    }

    /// What the model was last sent, as text.
    fn last_request(mock: &MockProvider) -> String {
        let reqs = mock.requests.lock().unwrap();
        serde_json::to_string(&*reqs.last().unwrap().messages).unwrap()
    }

    /// A row of one hunk, as what is left after reverting the other is.
    fn row(path: &str, added: u32, removed: u32, edits: u32) -> FileChangeSummary {
        FileChangeSummary {
            path: path.into(),
            created: false,
            added,
            removed,
            edits,
            hunks: Some(1),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn a_hunk_reverts_alone_and_the_model_is_told() {
        let dir = tmp("one");
        std::fs::write(dir.join(LEXER), lexer_before()).unwrap();
        let mock = Arc::new(MockProvider::new([
            read_lexer(),
            write_lexer(),
            MockReply::text("Done."),
            MockReply::text("Seen."),
        ]));
        let handle = spawn(config(mock.clone(), &dir, PermissionMode::AcceptEdits));
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "fix peek").await;
        let (unified, rev) = diff(&handle, &mut rx, LEXER).await;
        assert_eq!(unified.matches("\n@@").count(), 2, "{unified}");
        assert_eq!(rev, low_core::changes::rev(Some(lexer_after().as_bytes())));

        handle.send(Op::RevertHunks {
            path: LEXER.into(),
            rev: rev.clone(),
            hunks: vec![1],
        });
        let events = collect(&mut rx, |e| matches!(e, Event::Notice { .. })).await;
        assert_eq!(
            notices(&events),
            [(
                Level::Info,
                "reverted lines 60\u{2013}62 of src/lexer.rs".into()
            )]
        );
        assert_eq!(changes(&events), Some(vec![row(LEXER, 1, 1, 2)]));
        let fresh = events.iter().find_map(|e| match e {
            Event::Diff { rev, unified, .. } => Some((rev.clone(), unified.clone())),
            _ => None,
        });
        let (new_rev, new_diff) = fresh.expect("a fresh diff");
        assert_ne!(new_rev, rev);
        assert_eq!(new_diff.matches("\n@@").count(), 1, "{new_diff}");
        let now = std::fs::read_to_string(dir.join(LEXER)).unwrap();
        assert_eq!(now, lexer_before().replace("self.next()?", "self.scan()?"));
        assert_eq!(new_rev, low_core::changes::rev(Some(now.as_bytes())));

        // The model hears of it with its next request.
        turn(&handle, &mut rx, "and now?").await;
        assert!(
            last_request(&mock).contains("The user reverted lines 60\u{2013}62 of src/lexer.rs"),
            "{}",
            last_request(&mock)
        );

        // The last hunk takes the file back to where the session found it.
        let (_, rev) = diff(&handle, &mut rx, LEXER).await;
        handle.send(Op::RevertHunks {
            path: LEXER.into(),
            rev,
            hunks: vec![0],
        });
        let events = collect(&mut rx, |e| matches!(e, Event::Notice { .. })).await;
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::FileReverted { path } if path == LEXER)),
            "{events:?}"
        );
        assert_eq!(
            notices(&events),
            [(Level::Info, "reverted line 43 of src/lexer.rs".into())]
        );
        assert_eq!(
            std::fs::read_to_string(dir.join(LEXER)).unwrap(),
            lexer_before()
        );
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_file_that_moved_on_from_its_diff_is_left_alone() {
        let dir = tmp("stale");
        std::fs::write(dir.join(LEXER), lexer_before()).unwrap();
        let mock = Arc::new(MockProvider::new([
            read_lexer(),
            write_lexer(),
            MockReply::text("Done."),
        ]));
        let handle = spawn(config(mock.clone(), &dir, PermissionMode::AcceptEdits));
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "fix peek").await;
        let (_, rev) = diff(&handle, &mut rx, LEXER).await;
        // Someone else changes it.
        let theirs = lexer_after() + "// theirs\n";
        std::fs::write(dir.join(LEXER), &theirs).unwrap();
        handle.send(Op::RevertHunks {
            path: LEXER.into(),
            rev: rev.clone(),
            hunks: vec![0],
        });
        let events = collect(&mut rx, |e| matches!(e, Event::Diff { .. })).await;
        assert_eq!(
            notices(&events),
            [(
                Level::Warn,
                "src/lexer.rs changed since its diff was made; nothing was reverted".into()
            )]
        );
        assert_eq!(changes(&events).map(|c| c.len()), Some(1));
        let Some(Event::Diff { rev: fresh, .. }) = events.last() else {
            panic!("no diff");
        };
        assert_eq!(*fresh, low_core::changes::rev(Some(theirs.as_bytes())));
        assert_eq!(std::fs::read_to_string(dir.join(LEXER)).unwrap(), theirs);
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_rewind_undoes_a_hunk_revert() {
        let dir = tmp("rewind");
        std::fs::write(dir.join(LEXER), lexer_before()).unwrap();
        let mock = Arc::new(MockProvider::new([
            read_lexer(),
            write_lexer(),
            MockReply::text("Done."),
            MockReply::text("Ok."),
        ]));
        let handle = spawn(config(mock.clone(), &dir, PermissionMode::AcceptEdits));
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "fix peek").await;
        let second = turn(&handle, &mut rx, "thanks").await;
        let (_, rev) = diff(&handle, &mut rx, LEXER).await;
        handle.send(Op::RevertHunks {
            path: LEXER.into(),
            rev,
            hunks: vec![0],
        });
        collect(&mut rx, |e| matches!(e, Event::Notice { .. })).await;
        assert_ne!(
            std::fs::read_to_string(dir.join(LEXER)).unwrap(),
            lexer_after()
        );
        // Back to the second message: the revert came after it, so it is undone.
        let to = second
            .iter()
            .find_map(|e| match e {
                Event::ItemCommitted(i) if i.origin == low_types::Origin::User => Some(i.id),
                _ => None,
            })
            .unwrap();
        handle.send(Op::Rewind {
            to,
            conversation: false,
            files: true,
        });
        collect(&mut rx, |e| matches!(e, Event::Changes { .. })).await;
        assert_eq!(
            std::fs::read_to_string(dir.join(LEXER)).unwrap(),
            lexer_after()
        );
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn todo(id: u32, text: &str, status: TodoStatus) -> Todo {
        Todo {
            id,
            ..Todo::new(text, status)
        }
    }

    fn plan_call() -> MockReply {
        MockReply::tool(
            "t1",
            "todo",
            json!({"todos": [
                {"text": "Reproduce the failure", "status": "done"},
                {"text": "Make peek() scan without advancing", "status": "in_progress"},
                {"text": "Run the parser tests"},
            ]}),
        )
    }

    fn edited() -> Vec<Todo> {
        vec![
            todo(1, "Reproduce the failure", TodoStatus::Done),
            todo(
                2,
                "Make peek() scan without advancing",
                TodoStatus::InProgress,
            ),
            todo(0, "Update the changelog", TodoStatus::Pending),
            todo(3, "Run the parser tests", TodoStatus::Pending),
        ]
    }

    #[tokio::test]
    async fn an_edited_plan_replaces_the_list_and_numbers_new_items() {
        let dir = tmp("todos");
        let mock = Arc::new(MockProvider::new([
            plan_call(),
            MockReply::text("Planned."),
            MockReply::text("Noted."),
        ]));
        let handle = spawn(config(mock.clone(), &dir, PermissionMode::AcceptEdits));
        let (_snap, mut rx) = handle.attach().await.unwrap();
        let events = turn(&handle, &mut rx, "plan it").await;
        let ids: Vec<u32> = events
            .iter()
            .find_map(|e| match e {
                Event::Todos { todos } => Some(todos.iter().map(|t| t.id).collect()),
                _ => None,
            })
            .unwrap();
        assert_eq!(ids, [1, 2, 3]);

        handle.send(Op::EditTodos { todos: edited() });
        let events = collect(&mut rx, |e| matches!(e, Event::Todos { .. })).await;
        let Some(Event::Todos { todos }) = events.last() else {
            panic!("no list");
        };
        let mut want = edited();
        want[2].id = 4;
        assert_eq!(*todos, want);
        // The same list again changes nothing.
        handle.send(Op::EditTodos {
            todos: want.clone(),
        });
        turn(&handle, &mut rx, "go on").await;
        let sent = last_request(&mock);
        assert!(
            sent.contains(
                "The user edited the todo list:\\n[x] Reproduce the failure\\n[~] Make peek() scan without advancing\\n[ ] Update the changelog\\n[ ] Run the parser tests"
            ),
            "{sent}"
        );
        assert_eq!(sent.matches("The user edited the todo list").count(), 1);
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// During a turn, an edit to the plan goes in at the next step, and a hunk revert waits
    /// for the turn to end.
    #[tokio::test]
    async fn during_a_turn_the_plan_applies_at_the_next_step_and_a_revert_waits() {
        let dir = tmp("turn");
        std::fs::write(dir.join(LEXER), lexer_before()).unwrap();
        let mock = Arc::new(MockProvider::new([
            read_lexer(),
            write_lexer(),
            plan_call(),
            MockReply::text("Planned."),
            MockReply::tool("b1", "bash", json!({"command": "echo hi > out.txt"})),
            MockReply::text("Ran."),
        ]));
        let handle = spawn(config(mock.clone(), &dir, PermissionMode::AcceptEdits));
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "fix and plan").await;
        let (_, rev) = diff(&handle, &mut rx, LEXER).await;

        handle.send(Op::user("run it"));
        // The bash call asks; while it waits, the user edits the plan and reverts a hunk.
        let asked = collect(&mut rx, |e| matches!(e, Event::ApprovalRequested(_))).await;
        let Some(Event::ApprovalRequested(req)) = asked.last() else {
            panic!("no approval");
        };
        handle.send(Op::EditTodos { todos: edited() });
        handle.send(Op::RevertHunks {
            path: LEXER.into(),
            rev,
            hunks: vec![1],
        });
        handle.send(Op::Approval {
            request: req.id,
            decision: Decision::AllowOnce,
        });
        let events = collect(&mut rx, |e| matches!(e, Event::TurnFinished { .. })).await;
        let todos_at = events
            .iter()
            .position(|e| matches!(e, Event::Todos { .. }))
            .expect("the edit applies in the turn");
        let answered_at = events
            .iter()
            .position(|e| matches!(e, Event::ItemCommitted(i) if i.origin == low_types::Origin::Assistant))
            .unwrap();
        assert!(todos_at < answered_at, "before the step that answers");
        assert!(
            last_request(&mock).contains("The user edited the todo list:"),
            "the step after the edit carries it"
        );
        // The revert waits for the turn's end: its notice comes after it.
        assert!(notices(&events).is_empty(), "{:?}", notices(&events));
        let after = collect(&mut rx, |e| matches!(e, Event::Notice { .. })).await;
        assert_eq!(
            notices(&after),
            [(
                Level::Info,
                "reverted lines 60\u{2013}62 of src/lexer.rs".into()
            )]
        );
        assert_eq!(
            std::fs::read_to_string(dir.join(LEXER)).unwrap(),
            lexer_before().replace("self.next()?", "self.scan()?")
        );
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
