//! A rewind never loses data: a file it could not put back keeps its record (so the rewind
//! can be run again or the file reverted) and is named in the notice; what it overwrites is
//! kept in the session's snapshots first; a file it recreates gets its mode back; and it
//! never writes through a symbolic link.
//!
//! Every model is the scripted mock; no network, a temporary `LOW_HOME`.

mod rewind {
    use low_core::config::{Config, Paths, SamplingProfiles};
    use low_core::engine::{EngineConfig, EngineHandle, spawn};
    use low_core::permissions::AutoBasis;
    use low_providers::mock::{MockProvider, MockReply};
    use low_types::{
        Event, FileChangeSummary, ItemId, Level, ModelRef, Op, Origin, PermissionMode, ProviderKind,
    };
    use serde_json::json;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::mpsc;

    const PATIENCE: Duration = Duration::from_secs(10);

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "low-rewind-{name}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        std::fs::create_dir_all(&d).unwrap();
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
            mode: PermissionMode::AcceptEdits,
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

    /// The user message a turn committed.
    fn user_item(events: &[Event]) -> ItemId {
        events
            .iter()
            .find_map(|e| match e {
                Event::ItemCommitted(i) if i.origin == Origin::User => Some(i.id),
                _ => None,
            })
            .expect("the turn committed its user message")
    }

    /// Files back to the start of the turn `to` began, conversation kept: the events up to
    /// the change list it sends.
    async fn rewind_files(
        handle: &EngineHandle,
        rx: &mut mpsc::UnboundedReceiver<Event>,
        to: ItemId,
    ) -> Vec<Event> {
        handle.send(Op::Rewind {
            to,
            conversation: false,
            files: true,
        });
        collect(rx, |e| matches!(e, Event::Changes { .. })).await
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

    fn changes(events: &[Event]) -> Vec<FileChangeSummary> {
        events
            .iter()
            .rev()
            .find_map(|e| match e {
                Event::Changes { files } => Some(files.clone()),
                _ => None,
            })
            .expect("a change list")
    }

    /// A first turn that changes nothing, then one that reads and rewrites `path`: the
    /// second turn's user message is the point to rewind to.
    async fn session(
        dir: &Path,
        path: &str,
        content: &str,
    ) -> (EngineHandle, mpsc::UnboundedReceiver<Event>, ItemId) {
        let mock = Arc::new(MockProvider::new([
            MockReply::text("Hello."),
            MockReply::tool("r1", "read", json!({"path": path})),
            MockReply::tool("w1", "write", json!({"path": path, "content": content})),
            MockReply::text("Done."),
        ]));
        let handle = spawn(config(mock, dir));
        let (_snap, mut rx) = handle.attach().await.unwrap();
        turn(&handle, &mut rx, "hi").await;
        let second = turn(&handle, &mut rx, "change it").await;
        let to = user_item(&second);
        (handle, rx, to)
    }

    /// Every file in the session's snapshot store, by content.
    fn snapshots(dir: &Path) -> Vec<Vec<u8>> {
        fn walk(d: &Path, out: &mut Vec<Vec<u8>>) {
            let Ok(rd) = std::fs::read_dir(d) else { return };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    if p.file_name().is_some_and(|n| n == "snapshots") {
                        for f in std::fs::read_dir(&p).unwrap().flatten() {
                            out.push(std::fs::read(f.path()).unwrap());
                        }
                    } else {
                        walk(&p, out);
                    }
                }
            }
        }
        let mut out = Vec::new();
        walk(&dir.join(".lowhome"), &mut out);
        out
    }

    /// The session's log on disk.
    fn session_log(dir: &Path) -> PathBuf {
        fn walk(d: &Path) -> Option<PathBuf> {
            for e in std::fs::read_dir(d).ok()?.flatten() {
                let p = e.path();
                if p.is_dir() {
                    if let Some(f) = walk(&p) {
                        return Some(f);
                    }
                } else if p.extension().is_some_and(|x| x == "jsonl")
                    && p.parent()
                        .is_some_and(|d| d.file_name().is_some_and(|n| n != "usage"))
                    && std::fs::read_to_string(&p).is_ok_and(|s| s.contains("\"t\":\"session\""))
                {
                    return Some(p);
                }
            }
            None
        }
        walk(&dir.join(".lowhome")).expect("a session log")
    }

    #[tokio::test]
    async fn a_file_that_could_not_be_put_back_keeps_its_record() {
        let dir = tmp("failed");
        let a = dir.join("a.txt");
        std::fs::write(&a, "one\n").unwrap();
        let (handle, mut rx, to) = session(&dir, "a.txt", "two\n").await;

        // A folder where the file was: the rewind cannot write it.
        std::fs::remove_file(&a).unwrap();
        std::fs::create_dir(&a).unwrap();
        let events = rewind_files(&handle, &mut rx, to).await;
        let said = notices(&events);
        assert!(
            said.iter()
                .any(|(l, t)| *l == Level::Warn && t.contains("could not restore a.txt")),
            "{said:?}"
        );
        let rows = changes(&events);
        assert_eq!(
            rows.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(),
            ["a.txt"],
            "the file is still listed as changed"
        );

        // The folder goes; the same rewind run again now puts the file back.
        std::fs::remove_dir(&a).unwrap();
        std::fs::write(&a, "three\n").unwrap();
        let events = rewind_files(&handle, &mut rx, to).await;
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "one\n");
        assert!(changes(&events).is_empty());
        assert!(
            notices(&events)
                .iter()
                .any(|(l, t)| *l == Level::Info && t == low_view::words::REWOUND_RESTORED_ONE),
            "{:?}",
            notices(&events)
        );
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_kept_record_survives_a_resume() {
        let dir = tmp("resume");
        let a = dir.join("a.txt");
        std::fs::write(&a, "one\n").unwrap();
        let (handle, mut rx, to) = session(&dir, "a.txt", "two\n").await;
        std::fs::remove_file(&a).unwrap();
        std::fs::create_dir(&a).unwrap();
        rewind_files(&handle, &mut rx, to).await;
        handle.send(Op::Shutdown);
        tokio::time::sleep(Duration::from_millis(200)).await;

        let loaded = low_core::session::load(&session_log(&dir)).unwrap();
        let paths: Vec<&Path> = loaded.changes.iter().map(|c| c.path.as_path()).collect();
        assert_eq!(paths.len(), 1, "{:?}", loaded.changes);
        assert!(paths[0].ends_with("a.txt"));
        let keep = loaded.checkpoints.iter().find(|c| c.0 == to).unwrap().1;
        assert_eq!(
            keep, 0,
            "the record is after the checkpoint, so a rewind redoes it"
        );
        #[cfg(unix)]
        assert!(loaded.changes[0].mode.is_some(), "the file's mode is kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_rewind_keeps_what_it_overwrites() {
        let dir = tmp("keeps");
        let a = dir.join("a.txt");
        std::fs::write(&a, "one\n").unwrap();
        let (handle, mut rx, to) = session(&dir, "a.txt", "two\n").await;

        // The user edits the file by hand after the model did.
        std::fs::write(&a, "my own edit\n").unwrap();
        rewind_files(&handle, &mut rx, to).await;
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "one\n");
        assert!(
            snapshots(&dir).contains(&b"my own edit\n".to_vec()),
            "the content the rewind replaced is in the snapshots"
        );
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_recreated_file_gets_its_mode_back() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp("mode");
        let a = dir.join("run.sh");
        std::fs::write(&a, "#!/bin/sh\necho one\n").unwrap();
        std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (handle, mut rx, to) = session(&dir, "run.sh", "#!/bin/sh\necho two\n").await;

        std::fs::remove_file(&a).unwrap();
        rewind_files(&handle, &mut rx, to).await;
        assert_eq!(
            std::fs::read_to_string(&a).unwrap(),
            "#!/bin/sh\necho one\n"
        );
        let mode = std::fs::metadata(&a).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755, "the script is executable again");
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_rewind_never_writes_through_a_link() {
        let dir = tmp("link");
        let a = dir.join("a.txt");
        let outside = dir.join("outside.txt");
        std::fs::write(&a, "one\n").unwrap();
        let (handle, mut rx, to) = session(&dir, "a.txt", "two\n").await;

        // Someone put a link where the file was.
        std::fs::write(&outside, "elsewhere\n").unwrap();
        std::fs::remove_file(&a).unwrap();
        std::os::unix::fs::symlink(&outside, &a).unwrap();
        let events = rewind_files(&handle, &mut rx, to).await;
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "elsewhere\n");
        assert!(
            std::fs::symlink_metadata(&a)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let said = notices(&events);
        assert!(
            said.iter().any(|(l, t)| *l == Level::Warn
                && t.contains("could not restore a.txt")
                && t.contains("symbolic link")),
            "{said:?}"
        );
        assert_eq!(changes(&events).len(), 1, "the record is kept");
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
