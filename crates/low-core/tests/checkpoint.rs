//! Command checkpoints (plan-windows-shell 2.4), on every OS: what a "command" (here, the
//! test itself between `before` and `after`) creates, changes, deletes, chmods and links is
//! found, listed as Review lists it, and undone by a rewind's plan; the user's own edit
//! between two commands is never blamed on one; each bound turns tracking off with its
//! notice; the pool keeps one copy linked into the snapshots; a change in the same second
//! is found; on Windows a file held open is reported and can be retried.
//!
//! The engine's side (Review rows, the rewind and its preview) is in `tests/review.rs`;
//! a sub-agent's command, scanned by its parent's scanner into its parent's list, is here.

#[cfg(unix)]
#[path = "support/subagents.rs"]
mod support;

mod checkpoint {
    use low_core::changes;
    use low_core::checkpoint::Checkpoints;
    use low_core::config::RewindConfig;
    use low_core::tools::FileChange;
    use std::path::{Path, PathBuf};

    /// A project and a session folder laid out as LOW's: the pool is beside the sessions.
    struct Setup {
        root: PathBuf,
        project: PathBuf,
        session: PathBuf,
    }

    impl Setup {
        fn new(name: &str) -> Setup {
            let root = std::env::temp_dir().join(format!(
                "low-checkpoint-{name}-{}-{}",
                std::process::id(),
                fastrand::u32(..)
            ));
            let project = root.join("project");
            let session = root.join("state/sessions/project/s1");
            std::fs::create_dir_all(&project).unwrap();
            Setup {
                root,
                project,
                session,
            }
        }

        fn scanner(&self, cfg: &RewindConfig) -> Checkpoints {
            Checkpoints::new(&self.project, &self.session, cfg)
        }

        fn store(&self) -> PathBuf {
            self.session.join("snapshots")
        }

        fn pool(&self) -> PathBuf {
            self.root.join("state/sessions/project/pool")
        }

        fn file(&self, rel: &str) -> PathBuf {
            self.project.join(rel)
        }

        fn write(&self, rel: &str, text: &str) {
            let p = self.file(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }

        fn read(&self, rel: &str) -> Option<String> {
            std::fs::read_to_string(self.file(rel)).ok()
        }
    }

    impl Drop for Setup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn cfg() -> RewindConfig {
        RewindConfig {
            // Slow disks on CI runners: only the bound under test stops a walk.
            max_scan_ms: 60_000,
            ..RewindConfig::default()
        }
    }

    /// The changes of one "command": `run` between the scans.
    async fn command(c: &Checkpoints, id: &str, run: impl FnOnce()) -> Vec<FileChange> {
        let guard = c.before(id).await.expect("commands are tracked");
        run();
        guard.after().await
    }

    fn paths(changes: &[FileChange], project: &Path) -> Vec<String> {
        let mut out: Vec<String> = changes
            .iter()
            .map(|c| {
                c.path
                    .strip_prefix(project)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        out.sort();
        out
    }

    /// Undo every change, as a rewind to before them does.
    fn rewind_all(s: &Setup, all: &[FileChange], by: &dyn Fn(&str) -> bool) {
        let (restores, failed) = changes::rewind_plan_with(all, 0, &s.store(), by);
        assert!(failed.is_empty(), "{failed:?}");
        for r in &restores {
            changes::restore(r, &[]).unwrap_or_else(|e| panic!("{}: {e}", r.path.display()));
        }
    }

    #[tokio::test]
    async fn a_commands_create_change_and_delete_are_found_listed_and_undone() {
        let s = Setup::new("basic");
        s.write("a.txt", "one\n");
        s.write("gone.txt", "bye\n");
        s.write(".hidden", "h\n");
        let c = s.scanner(&cfg());
        let found = command(&c, "b1", || {
            s.write("a.txt", "one\ntwo\n");
            s.write("made/deep/new.txt", "new\n");
            std::fs::remove_file(s.file("gone.txt")).unwrap();
            s.write(".hidden", "H\n");
        })
        .await;
        assert_eq!(
            paths(&found, &s.project),
            [".hidden", "a.txt", "gone.txt", "made/deep/new.txt"]
        );
        assert!(found.iter().all(|c| c.call_id == "b1"));
        let created = found.iter().find(|c| c.path.ends_with("new.txt")).unwrap();
        assert_eq!(created.pre, None, "it did not exist");
        assert!(c.commands().contains("b1"));
        assert!(c.made_dir(&s.file("made/deep")) && c.made_dir(&s.file("made")));

        // Review lists them, each by one command.
        let cmds = c.commands();
        let by = |id: &str| cmds.contains(id);
        let rows = changes::summaries_with(&found, &s.store(), &s.project, &by);
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().all(|r| r.commands == 1 && r.edits == 1));
        let gone = rows.iter().find(|r| r.path == "gone.txt").unwrap();
        assert!(gone.deleted);
        let a = rows.iter().find(|r| r.path == "a.txt").unwrap();
        assert_eq!((a.added, a.removed), (1, 0));

        rewind_all(&s, &found, &by);
        assert_eq!(s.read("a.txt").as_deref(), Some("one\n"));
        assert_eq!(s.read("gone.txt").as_deref(), Some("bye\n"));
        assert_eq!(s.read(".hidden").as_deref(), Some("h\n"));
        assert!(!s.file("made/deep/new.txt").exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_commands_chmod_and_link_are_found_and_undone() {
        use std::os::unix::fs::PermissionsExt;
        let s = Setup::new("unix");
        s.write("run.sh", "#!/bin/sh\n");
        s.write("a.txt", "a\n");
        s.write("b.txt", "b\n");
        std::os::unix::fs::symlink("a.txt", s.file("was-link")).unwrap();
        std::fs::set_permissions(s.file("run.sh"), std::fs::Permissions::from_mode(0o644)).unwrap();
        let c = s.scanner(&cfg());
        let found = command(&c, "b1", || {
            std::fs::set_permissions(s.file("run.sh"), std::fs::Permissions::from_mode(0o755))
                .unwrap();
            std::os::unix::fs::symlink("b.txt", s.file("new-link")).unwrap();
            // A link pointed elsewhere, and a file made a link.
            std::fs::remove_file(s.file("was-link")).unwrap();
            std::os::unix::fs::symlink("b.txt", s.file("was-link")).unwrap();
        })
        .await;
        assert_eq!(
            paths(&found, &s.project),
            ["new-link", "run.sh", "was-link"]
        );
        let mode = found.iter().find(|c| c.path.ends_with("run.sh")).unwrap();
        assert_eq!(mode.mode, Some(0o644));
        let link = found.iter().find(|c| c.path.ends_with("was-link")).unwrap();
        assert_eq!(link.link.as_deref(), Some(Path::new("a.txt")));

        let cmds = c.commands();
        let by = |id: &str| cmds.contains(id);
        let rows = changes::summaries_with(&found, &s.store(), &s.project, &by);
        assert_eq!(rows.len(), 3, "{rows:?}");
        rewind_all(&s, &found, &by);
        let m = std::fs::metadata(s.file("run.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(m & 0o777, 0o644, "the mode is put back");
        assert!(std::fs::symlink_metadata(s.file("new-link")).is_err());
        assert_eq!(
            std::fs::read_link(s.file("was-link")).unwrap(),
            Path::new("a.txt")
        );
        // The links' targets were never touched.
        assert_eq!(s.read("a.txt").as_deref(), Some("a\n"));
        assert_eq!(s.read("b.txt").as_deref(), Some("b\n"));
    }

    #[tokio::test]
    async fn your_edit_between_two_commands_is_never_blamed_on_one() {
        let s = Setup::new("yours");
        s.write("a.txt", "one\n");
        s.write("b.txt", "b\n");
        let c = s.scanner(&cfg());
        let first = command(&c, "b1", || s.write("one.txt", "1\n")).await;
        assert_eq!(paths(&first, &s.project), ["one.txt"]);
        // By hand, between the commands: a change, a new file and a deletion.
        s.write("a.txt", "mine\n");
        s.write("mine.txt", "mine\n");
        std::fs::remove_file(s.file("b.txt")).unwrap();
        let second = command(&c, "b2", || s.write("two.txt", "2\n")).await;
        assert_eq!(paths(&second, &s.project), ["two.txt"]);

        // A rewind of the second command leaves the edit by hand.
        let cmds = c.commands();
        let by = |id: &str| cmds.contains(id);
        rewind_all(&s, &second, &by);
        assert_eq!(s.read("a.txt").as_deref(), Some("mine\n"));
        assert!(s.file("mine.txt").exists() && !s.file("two.txt").exists());
        assert!(s.file("one.txt").exists());
    }

    #[tokio::test]
    async fn a_file_modified_in_the_same_second_is_found() {
        let s = Setup::new("second");
        s.write("a.txt", "aaaa");
        let when = std::fs::metadata(s.file("a.txt"))
            .unwrap()
            .modified()
            .unwrap();
        let c = s.scanner(&cfg());
        let found = command(&c, "b1", || {
            // Same size, same modification time.
            s.write("a.txt", "bbbb");
            let f = std::fs::OpenOptions::new()
                .write(true)
                .open(s.file("a.txt"))
                .unwrap();
            f.set_modified(when).unwrap();
        })
        .await;
        assert_eq!(paths(&found, &s.project), ["a.txt"]);
        let by = |_: &str| true;
        rewind_all(&s, &found, &by);
        assert_eq!(s.read("a.txt").as_deref(), Some("aaaa"));
    }

    #[tokio::test]
    async fn a_tree_of_20001_files_is_not_tracked_and_says_so_once() {
        let s = Setup::new("many");
        for d in 0..21 {
            let dir = s.file(&format!("d{d}"));
            std::fs::create_dir_all(&dir).unwrap();
            for f in 0..1000 {
                if d * 1000 + f < 20_001 {
                    std::fs::write(dir.join(format!("f{f}")), "").unwrap();
                }
            }
        }
        let c = s.scanner(&cfg());
        assert!(c.before("b1").await.is_none());
        assert_eq!(
            c.take_notices(),
            [
                "Changes made by commands are not tracked in this project: it has more than 20,000 files that are not ignored. Rewind and Review cover edits only."
            ]
        );
        assert!(c.before("b2").await.is_none());
        assert!(c.take_notices().is_empty(), "once a session");

        // Ignored, they do not count (nor does the ignore file make one too many).
        s.write(".lowignore", "d19/\nd20/\n");
        let c = s.scanner(&cfg());
        assert!(c.before("b1").await.is_some());
        assert!(c.take_notices().is_empty());
    }

    #[tokio::test]
    async fn a_slow_walk_turns_tracking_off_with_its_notice() {
        let s = Setup::new("slow");
        s.write("a.txt", "a");
        let c = s.scanner(&RewindConfig {
            max_scan_ms: 0,
            ..RewindConfig::default()
        });
        assert!(c.before("b1").await.is_none());
        assert_eq!(
            c.take_notices(),
            [
                "Changes made by commands are not tracked in this project: looking through its files takes longer than 0 s. Rewind and Review cover edits only."
            ]
        );
        // Off by choice: nothing, and nothing said.
        let c = s.scanner(&RewindConfig {
            commands: false,
            ..cfg()
        });
        assert!(c.before("b1").await.is_none());
        assert!(c.take_notices().is_empty());
    }

    #[tokio::test]
    async fn a_file_too_large_to_keep_is_noted_and_cannot_be_put_back() {
        let s = Setup::new("large");
        let big = vec![b'x'; 3 * 1024 * 1024];
        std::fs::write(s.file("data.bin"), &big).unwrap();
        let c = s.scanner(&cfg());
        let found = command(&c, "b1", || {
            std::fs::write(s.file("data.bin"), b"small").unwrap();
        })
        .await;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].unkept, Some(3 * 1024 * 1024));
        assert!(
            found[0].pre.is_some(),
            "it existed: a rewind never deletes it"
        );
        let by = |_: &str| true;
        let rows = changes::summaries_with(&found, &s.store(), &s.project, &by);
        assert_eq!(rows[0].unkept, Some(3 * 1024 * 1024));
        let (restores, failed) = changes::rewind_plan_with(&found, 0, &s.store(), &by);
        assert!(restores.is_empty());
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].1.to_string(), "too large to keep, 3.0 MB");
        assert_eq!(s.read("data.bin").as_deref(), Some("small"));

        // Made small by the command, it is kept from now on.
        let again = command(&c, "b2", || {
            std::fs::write(s.file("data.bin"), b"smaller").unwrap();
        })
        .await;
        assert_eq!(again[0].unkept, None);
        rewind_all(&s, &again, &by);
        assert_eq!(s.read("data.bin").as_deref(), Some("small"));
    }

    /// One copy per content in the pool, linked into the session's snapshots: a pool file
    /// with one link is unused.
    #[tokio::test]
    async fn the_pool_keeps_one_copy_linked_into_the_snapshots() {
        let s = Setup::new("pool");
        s.write("a.txt", "same\n");
        s.write("b.txt", "same\n");
        let c = s.scanner(&cfg());
        let found = command(&c, "b1", || s.write("a.txt", "other\n")).await;
        let hash = found[0].pre.clone().unwrap();
        let pooled = s.pool().join(&hash);
        let snap = s.store().join(&hash);
        assert_eq!(std::fs::read(&pooled).unwrap(), b"same\n");
        assert_eq!(std::fs::read(&snap).unwrap(), b"same\n");
        let pool: Vec<_> = std::fs::read_dir(s.pool())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(pool.len(), 2, "one per content: {pool:?}");
        assert_links(&pooled, 2);

        // A second session of the project links the same copy.
        let other = s.root.join("state/sessions/project/s2");
        let c2 = Checkpoints::new(&s.project, &other, &cfg());
        drop(c2.before("x").await);
        assert_links(&pooled, 3);
        std::fs::remove_dir_all(&other).unwrap();
        assert_links(&pooled, 2);
    }

    /// `p` has `n` names (on Windows by `fsutil hardlink list`, skipped where it cannot run).
    fn assert_links(p: &Path, n: u64) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(std::fs::metadata(p).unwrap().nlink(), n, "{}", p.display());
        }
        #[cfg(windows)]
        {
            let out = std::process::Command::new("fsutil")
                .args(["hardlink", "list"])
                .arg(p)
                .output()
                .ok()
                .filter(|o| o.status.success());
            match out {
                Some(o) => {
                    let names = String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .filter(|l| !l.trim().is_empty())
                        .count() as u64;
                    assert_eq!(names, n, "{}", p.display());
                }
                None => eprintln!("fsutil cannot run here: the link count is not checked"),
            }
        }
        #[cfg(not(any(unix, windows)))]
        let _ = (p, n);
    }

    /// A resumed session goes on from its manifest: nothing kept is blamed again, and it
    /// still knows its commands.
    #[tokio::test]
    async fn a_resumed_session_goes_on_from_its_manifest() {
        let s = Setup::new("resume");
        s.write("a.txt", "a\n");
        let c = s.scanner(&cfg());
        command(&c, "b1", || s.write("b.txt", "b\n")).await;
        drop(c);
        let c = s.scanner(&cfg());
        assert!(c.commands().is_empty(), "read at the first scan");
        let found = command(&c, "b2", || s.write("c.txt", "c\n")).await;
        assert_eq!(paths(&found, &s.project), ["c.txt"]);
        assert!(c.commands().contains("b1") && c.commands().contains("b2"));
    }

    /// git's HEAD moved by a command after a user message is noted for that message only.
    #[tokio::test]
    async fn a_command_that_moves_head_is_noted() {
        let s = Setup::new("git");
        s.write(".git/HEAD", "ref: refs/heads/main\n");
        s.write(".git/refs/heads/main", "aaaa\n");
        s.write("a.txt", "a\n");
        let c = s.scanner(&cfg());
        c.mark(low_types::ItemId(1));
        let found = command(&c, "b1", || s.write(".git/refs/heads/main", "bbbb\n")).await;
        assert!(found.is_empty(), ".git is never scanned: {found:?}");
        c.mark(low_types::ItemId(2));
        assert!(c.moved_since(low_types::ItemId(1)));
        assert!(!c.moved_since(low_types::ItemId(2)));
        assert!(!c.moved_since(low_types::ItemId(9)), "no such message");
    }

    /// A file another program holds open without sharing is reported as in use, and the
    /// same restore works once it is closed.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_file_held_open_is_reported_and_can_be_retried() {
        use std::os::windows::fs::OpenOptionsExt;
        let s = Setup::new("held");
        s.write("app.db", "before");
        let c = s.scanner(&cfg());
        let found = command(&c, "b1", || s.write("app.db", "after")).await;
        let by = |_: &str| true;
        let (restores, _) = changes::rewind_plan_with(&found, 0, &s.store(), &by);
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(s.file("app.db"))
            .unwrap();
        let err = changes::restore(&restores[0], &[]).unwrap_err();
        assert!(changes::is_in_use(&err), "{err}");
        assert_eq!(err.to_string(), "in use by another program");
        drop(held);
        changes::restore(&restores[0], &[]).unwrap();
        assert_eq!(s.read("app.db").as_deref(), Some("before"));

        // The scan reads a file held open with sharing.
        let shared = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(s.file("app.db"))
            .unwrap();
        let found = command(&c, "b2", || s.write("app.db", "again")).await;
        drop(shared);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].unkept, None);
    }

    /// A sub-agent's command is scanned by its parent's scanner: its changes are in the
    /// parent's Review, by a command, and the parent's rewind undoes them.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sub_agents_command_lands_in_its_parents_list() {
        use super::support::{Scripted, Step, by_task};
        use low_core::config::{Config, Paths, SamplingProfiles};
        use low_core::engine::{EngineConfig, spawn};
        use low_core::permissions::AutoBasis;
        use low_providers::mock::{MockProvider, MockReply};
        use low_types::{Decision, Event, ModelRef, Op, Origin, PermissionMode, ProviderKind};
        use serde_json::json;
        use std::sync::Arc;
        use std::time::Duration;

        let s = Setup::new("subagent");
        s.write("a.txt", "a\n");
        let parent = Arc::new(MockProvider::new([
            MockReply::tool(
                "t1",
                "task",
                json!({"description": "Make", "prompt": "Job one: make it."}),
            ),
            MockReply::text("Made."),
        ]));
        let model = by_task(
            parent.clone(),
            vec![(
                "Job one",
                Scripted::new([
                    Step::Reply(MockReply::tool(
                        "c1",
                        "bash",
                        json!({"command": "printf x > made.txt && printf b >> a.txt"}),
                    )),
                    Step::Reply(MockReply::text("Made it.")),
                ]),
            )],
        );
        let home = s.root.join("home");
        let handle = spawn(EngineConfig {
            profile: Default::default(),
            skills: Vec::new(),
            kind: ProviderKind::Mock,
            provider: model,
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
            cwd: s.project.clone(),
            config: Config::default(),
            paths: Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None),
            headless: false,
            max_steps: 10,
            read_tps: Some(1000.0),
            strict_history: false,
            system_extra: None,
            server: None,
            resume: None,
            pricing: None,
            sandbox_roots: Vec::new(),
        });
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("Make it"));
        let mut to = None;
        tokio::time::timeout(Duration::from_secs(20), async {
            while let Some(e) = rx.recv().await {
                match e {
                    Event::ItemCommitted(i) if i.origin == Origin::User => to = Some(i.id),
                    Event::ApprovalRequested(req) => handle.send(Op::Approval {
                        request: req.id,
                        decision: Decision::AllowOnce,
                    }),
                    Event::TurnFinished { .. } => break,
                    _ => {}
                }
            }
        })
        .await
        .expect("the turn ended");
        let to = to.expect("the user message");
        assert_eq!(s.read("made.txt").as_deref(), Some("x"), "the command ran");

        let (snap, _rx2) = handle.attach().await.unwrap();
        let mut rows = snap.changes;
        rows.sort_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(
            rows.iter()
                .map(|r| (r.path.as_str(), r.commands))
                .collect::<Vec<_>>(),
            [("a.txt", 1), ("made.txt", 1)],
            "{rows:?}"
        );

        handle.send(Op::Rewind {
            to,
            conversation: false,
            files: true,
        });
        tokio::time::timeout(Duration::from_secs(20), async {
            while let Some(e) = rx.recv().await {
                if matches!(e, Event::Changes { .. }) {
                    break;
                }
            }
        })
        .await
        .expect("the rewind answered");
        assert!(!s.file("made.txt").exists());
        assert_eq!(s.read("a.txt").as_deref(), Some("a\n"));
        handle.send(Op::Shutdown);
    }
}
