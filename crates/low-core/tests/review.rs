//! The Review and Plan tabs' ops (plan-frontier 5.2): `Op::RevertHunks` undoes single hunks
//! of a changed file's diff, refuses when the file moved on from the diff's `rev`, and is
//! recorded as a change a rewind undoes; `Op::EditTodos` replaces the list, numbers new
//! items and tells the model, at the next step boundary when a turn runs.
//!
//! What `bash` commands change (the command checkpoints, plan-windows-shell 2.4) is listed
//! in Review "by a command", undone by a rewind with the preview's notes, and never blamed
//! for the user's own edits between commands; a bound turns tracking off with its notice.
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
            // Both answers ask, so the open items bring no reminder.
            MockReply::text("Planned. Shall I run it?"),
            MockReply::tool("b1", "bash", json!({"command": "echo hi > out.txt"})),
            MockReply::text("Ran. Shall I update the changelog?"),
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

    // -----------------------------------------------------------------------------------
    // What commands change (plan-windows-shell 2.4). Unix: the commands are `sh`'s.

    /// A turn, allowing every command it asks for.
    #[cfg(unix)]
    async fn turn_allowing(
        handle: &EngineHandle,
        rx: &mut mpsc::UnboundedReceiver<Event>,
        text: &str,
    ) -> Vec<Event> {
        handle.send(Op::user(text));
        let mut seen = Vec::new();
        loop {
            let got = collect(rx, |e| {
                matches!(e, Event::ApprovalRequested(_) | Event::TurnFinished { .. })
            })
            .await;
            let ask = match got.last() {
                Some(Event::ApprovalRequested(req)) => Some(req.id),
                _ => None,
            };
            seen.extend(got);
            match ask {
                Some(request) => handle.send(Op::Approval {
                    request,
                    decision: Decision::AllowOnce,
                }),
                None => return seen,
            }
        }
    }

    #[cfg(unix)]
    fn user_item(events: &[Event]) -> low_types::ItemId {
        events
            .iter()
            .find_map(|e| match e {
                Event::ItemCommitted(i) if i.origin == low_types::Origin::User => Some(i.id),
                _ => None,
            })
            .expect("the turn committed its user message")
    }

    /// Review's rows now, by path.
    #[cfg(unix)]
    async fn review_rows(handle: &EngineHandle) -> Vec<FileChangeSummary> {
        let (snap, _rx) = handle.attach().await.unwrap();
        let mut rows = snap.changes;
        rows.sort_by(|a, b| a.path.cmp(&b.path));
        rows
    }

    #[cfg(unix)]
    async fn preview(
        handle: &EngineHandle,
        rx: &mut mpsc::UnboundedReceiver<Event>,
        to: low_types::ItemId,
    ) -> (Vec<FileChangeSummary>, Vec<String>) {
        handle.send(Op::RewindPreview { to });
        match collect(rx, |e| matches!(e, Event::RewindPreview { .. }))
            .await
            .pop()
        {
            Some(Event::RewindPreview { files, notes, .. }) => (files, notes),
            other => panic!("no preview: {other:?}"),
        }
    }

    #[cfg(unix)]
    async fn rewind_files(
        handle: &EngineHandle,
        rx: &mut mpsc::UnboundedReceiver<Event>,
        to: low_types::ItemId,
    ) -> Vec<Event> {
        handle.send(Op::Rewind {
            to,
            conversation: false,
            files: true,
        });
        collect(rx, |e| matches!(e, Event::Changes { .. })).await
    }

    #[cfg(unix)]
    fn mode(p: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).unwrap().permissions().mode() & 0o777
    }

    #[cfg(unix)]
    fn bash(id: &str, command: &str) -> MockReply {
        MockReply::tool(id, "bash", json!({ "command": command }))
    }

    /// A command's create, change, delete, chmod and link: each listed in Review by one
    /// command, named in the rewind's preview, and undone by the rewind, the folder it made
    /// with them.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_commands_changes_are_in_review_and_a_rewind_undoes_them() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp("commands");
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        std::fs::write(dir.join("gone.txt"), "bye\n").unwrap();
        std::fs::write(dir.join("run.sh"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(dir.join("run.sh"), std::fs::Permissions::from_mode(0o644))
            .unwrap();
        // git's HEAD, moved by the command below.
        std::fs::create_dir_all(dir.join(".git/refs/heads")).unwrap();
        std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(dir.join(".git/refs/heads/main"), "aaaa\n").unwrap();
        let mock = Arc::new(MockProvider::new([
            MockReply::text("Hello."),
            bash(
                "b1",
                "mkdir -p out/deep && printf 'new\\n' > out/deep/made.txt && printf 'two\\n' >> a.txt && rm gone.txt && chmod 755 run.sh && ln -s a.txt link.txt && printf 'bbbb\\n' > .git/refs/heads/main",
            ),
            MockReply::text("Ran."),
        ]));
        let handle = spawn(config(mock, &dir, PermissionMode::AcceptEdits));
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "hi").await;
        let events = turn_allowing(&handle, &mut rx, "run it").await;
        let to = user_item(&events);
        assert!(notices(&events).is_empty(), "{:?}", notices(&events));
        assert!(dir.join("out/deep/made.txt").exists(), "the command ran");

        let rows = review_rows(&handle).await;
        assert_eq!(
            rows.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(),
            [
                "a.txt",
                "gone.txt",
                "link.txt",
                "out/deep/made.txt",
                "run.sh"
            ]
        );
        assert!(
            rows.iter().all(|r| r.commands == 1 && r.edits == 1),
            "{rows:?}"
        );
        let gone = &rows[1];
        assert!(gone.deleted && !gone.created);
        assert!(rows[2].created && rows[3].created);
        assert_eq!((rows[0].added, rows[0].removed), (1, 0));
        assert_eq!((rows[4].added, rows[4].removed), (0, 0), "its mode alone");

        let (files, notes) = preview(&handle, &mut rx, to).await;
        assert_eq!(files.len(), 5);
        assert_eq!(
            notes,
            [
                "Also undoes what 1 command changed (5 files).",
                "Not undone: build output and other ignored files.",
                "A command in this range made a commit or changed the branch. Rewind puts the files back but does not change git history.",
            ]
        );

        let events = rewind_files(&handle, &mut rx, to).await;
        assert!(
            notices(&events).iter().any(|(l, t)| *l == Level::Info
                && t == "restored 5 files. What they held is kept with this session."),
            "{:?}",
            notices(&events)
        );
        assert_eq!(changes(&events), Some(Vec::new()));
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "one\n");
        assert_eq!(
            std::fs::read_to_string(dir.join("gone.txt")).unwrap(),
            "bye\n"
        );
        assert_eq!(mode(&dir.join("run.sh")), 0o644);
        assert!(std::fs::symlink_metadata(dir.join("link.txt")).is_err());
        assert!(
            !dir.join("out").exists(),
            "the folders it made, emptied, go"
        );
        // History is not touched.
        assert_eq!(
            std::fs::read_to_string(dir.join(".git/refs/heads/main")).unwrap(),
            "bbbb\n"
        );
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A folder on the way to a changed file that became a link to a folder outside the
    /// project (a command can do that): a rewind and a revert put nothing through it, and
    /// say why; the outside folder is left as it was.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_rewind_puts_nothing_through_a_folder_that_became_a_link() {
        let dir = tmp("linked");
        let outside = tmp("linked-outside");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/a.txt"), "old\n").unwrap();
        std::fs::write(outside.join("a.txt"), "outside\n").unwrap();
        let mock = Arc::new(MockProvider::new([
            MockReply::tool("r1", "read", json!({"path": "sub/a.txt"})),
            MockReply::tool(
                "w1",
                "write",
                json!({"path": "sub/a.txt", "content": "new\n"}),
            ),
            MockReply::text("Done."),
        ]));
        let handle = spawn(config(mock, &dir, PermissionMode::AcceptEdits));
        let (_snap, mut rx) = handle.attach().await.unwrap();
        let events = turn(&handle, &mut rx, "change it").await;
        let to = user_item(&events);
        assert_eq!(
            std::fs::read_to_string(dir.join("sub/a.txt")).unwrap(),
            "new\n"
        );

        std::fs::rename(dir.join("sub"), dir.join("moved")).unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("sub")).unwrap();
        let (files, notes) = preview(&handle, &mut rx, to).await;
        assert!(files.is_empty(), "{files:?}");
        assert_eq!(
            notes,
            ["Cannot be put back: sub/a.txt (a folder on its way is a symbolic link now)."]
        );
        let events = rewind_files(&handle, &mut rx, to).await;
        assert_eq!(
            notices(&events),
            [(
                Level::Warn,
                "restored 0 of 1 file(s); could not restore sub/a.txt: a folder on its way is a symbolic link now".into()
            )]
        );
        handle.send(Op::RevertFile {
            path: "sub/a.txt".into(),
        });
        let events = collect(&mut rx, |e| matches!(e, Event::Notice { .. })).await;
        assert_eq!(
            notices(&events),
            [(
                Level::Error,
                "cannot revert sub/a.txt: a folder on its way is a symbolic link now".into()
            )]
        );
        assert_eq!(
            std::fs::read_to_string(outside.join("a.txt")).unwrap(),
            "outside\n"
        );
        assert_eq!(
            std::fs::read_dir(&outside).unwrap().count(),
            2,
            "a.txt and src"
        );

        // With the folder back, the same rewind puts the file back.
        std::fs::remove_file(dir.join("sub")).unwrap();
        std::fs::rename(dir.join("moved"), dir.join("sub")).unwrap();
        let events = rewind_files(&handle, &mut rx, to).await;
        assert!(
            notices(&events)
                .iter()
                .any(|(l, t)| *l == Level::Info && t.starts_with("restored 1 file.")),
            "{:?}",
            notices(&events)
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("sub/a.txt")).unwrap(),
            "old\n"
        );
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&outside);
    }

    /// What the user changes by hand between two commands is theirs: not listed, and not
    /// undone by rewinding the second command.
    #[cfg(unix)]
    #[tokio::test]
    async fn your_edit_between_two_commands_is_never_blamed_on_one() {
        let dir = tmp("yours");
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        let mock = Arc::new(MockProvider::new([
            bash("b1", "printf 1 > one.txt"),
            MockReply::text("Done."),
            bash("b2", "printf 2 > two.txt"),
            MockReply::text("Done."),
        ]));
        let handle = spawn(config(mock, &dir, PermissionMode::AcceptEdits));
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn_allowing(&handle, &mut rx, "first").await;
        std::fs::write(dir.join("a.txt"), "mine\n").unwrap();
        std::fs::write(dir.join("mine.txt"), "mine\n").unwrap();
        let events = turn_allowing(&handle, &mut rx, "second").await;
        let to = user_item(&events);

        let rows = review_rows(&handle).await;
        assert_eq!(
            rows.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(),
            ["one.txt", "two.txt"]
        );
        let (_, notes) = preview(&handle, &mut rx, to).await;
        assert_eq!(notes[0], "Also undoes what 1 command changed (1 file).");
        rewind_files(&handle, &mut rx, to).await;
        assert!(!dir.join("two.txt").exists() && dir.join("one.txt").exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "mine\n"
        );
        assert!(dir.join("mine.txt").exists());
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A command's file the rewind cannot remove keeps its record, and the same rewind run
    /// again removes it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_commands_file_that_could_not_be_put_back_keeps_its_record() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp("held");
        let mock = Arc::new(MockProvider::new([
            MockReply::text("Hello."),
            bash("b1", "mkdir sub && printf x > sub/made.txt"),
            MockReply::text("Ran."),
        ]));
        let handle = spawn(config(mock, &dir, PermissionMode::AcceptEdits));
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "hi").await;
        let to = user_item(&turn_allowing(&handle, &mut rx, "run it").await);
        // Its folder cannot be written: the file cannot be removed.
        let sub = dir.join("sub");
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o555)).unwrap();
        let events = rewind_files(&handle, &mut rx, to).await;
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
        let said = notices(&events);
        assert!(
            said.iter().any(|(l, t)| *l == Level::Warn
                && t.starts_with("restored 0 of 1 file(s); could not restore sub/made.txt")),
            "{said:?}"
        );
        let rows = changes(&events).unwrap();
        assert_eq!(rows.len(), 1, "the record is kept");
        assert_eq!(rows[0].commands, 1);

        let events = rewind_files(&handle, &mut rx, to).await;
        assert_eq!(changes(&events), Some(Vec::new()));
        assert!(!sub.exists());
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Past `[rewind] max_files`, commands are not tracked, and the session is told once.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_bound_turns_tracking_off_with_its_notice() {
        let dir = tmp("bound");
        for f in ["a", "b", "c"] {
            std::fs::write(dir.join(f), f).unwrap();
        }
        let mock = Arc::new(MockProvider::new([
            bash("b1", "printf 1 > one.txt"),
            MockReply::text("Done."),
            bash("b2", "printf 2 > two.txt"),
            MockReply::text("Done."),
        ]));
        let mut cfg = config(mock, &dir, PermissionMode::AcceptEdits);
        cfg.config.rewind.max_files = 2;
        let handle = spawn(cfg);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        let events = turn_allowing(&handle, &mut rx, "first").await;
        assert_eq!(
            notices(&events),
            [(
                Level::Warn,
                "Changes made by commands are not tracked in this project: it has more than 2 files that are not ignored. Rewind and Review cover edits only.".to_string()
            )]
        );
        let events = turn_allowing(&handle, &mut rx, "second").await;
        assert!(notices(&events).is_empty(), "once a session");
        assert!(review_rows(&handle).await.is_empty());
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
