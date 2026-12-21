//! What a sandboxed command cannot reach, for real: LOW's own secrets and the token files
//! of other tools, the session's control files, the user's home and cache folders, and the
//! network with it off; and the tool caches LOW points commands to instead.
//!
//! The home folder, `LOW_HOME` and the projects are made under the target folder (not the
//! temporary folder, which commands may write), and `HOME` points there for the whole
//! binary. Each test is skipped where this computer has no mechanism, unless
//! `LOW_SANDBOX_REQUIRE=1`.
//!
//! Each mechanism is held to what docs/sandbox.md says it does. Seatbelt does all of it.
//! bubblewrap hides the secrets and keeps the protected paths that exist read-only, but a
//! folder above one can be renamed. Landlock enforces neither the read-deny list nor the
//! protected paths inside the roots.

use low_core::config::{Config, Paths};
use low_core::sandbox::{self, Sandbox, Session};
use low_types::{SandboxKind, SandboxState};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, LazyLock};

/// The probe's side: inside the sandbox, this binary is started with
/// `probe_entry --exact` and the probe's spec in the environment.
#[test]
fn probe_entry() {
    if let Some(code) = sandbox::probe_child() {
        std::process::exit(if code == ExitCode::SUCCESS { 0 } else { 1 });
    }
}

/// One folder for the binary, outside every folder commands may write, with `HOME` in it.
static BASE: LazyLock<PathBuf> = LazyLock::new(|| {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "low-sb-confine-{}-{}",
        std::process::id(),
        fastrand::u32(..)
    ));
    std::fs::create_dir_all(d.join("home")).unwrap();
    let d = low_types::fs::canonicalize(&d).unwrap();
    // SAFETY: set once, before any test starts a thread that reads it (the lock below).
    unsafe { std::env::set_var("HOME", d.join("home")) };
    d
});

/// One test at a time: `HOME` and the probe's helper are process-wide.
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Fixture {
    paths: Paths,
    /// `LOW_HOME`.
    low: PathBuf,
    home: PathBuf,
    project: PathBuf,
    session: PathBuf,
    sb: Arc<Sandbox>,
}

/// A verified sandbox for a new project and session; `None` (skip) where there is none.
async fn fixture(tag: &str, plant: impl FnOnce(&Path, &Paths)) -> Option<Fixture> {
    fixture_at(tag, Where::default(), |home, paths, _| plant(home, paths)).await
}

/// Where [`fixture_at`] puts the project and LOW's folders.
#[derive(Default)]
struct Where {
    /// The project, from the test's folder (`project` when empty).
    project: &'static str,
    /// A folder from the test's folder that config.toml's `add_dirs` names.
    add_dir: Option<&'static str>,
    /// `LOW_HOME`, and so the session's folder, in the temporary folder (a root).
    low_in_temp: bool,
}

/// [`fixture`] with the project and LOW's folders where `at` says; `plant` also gets the
/// project, before the session's policy is made.
async fn fixture_at(
    tag: &str,
    at: Where,
    plant: impl FnOnce(&Path, &Paths, &Path),
) -> Option<Fixture> {
    let base = BASE.clone();
    sandbox::set_probe_helper(
        std::env::current_exe().unwrap(),
        [
            "probe_entry",
            "--exact",
            "--nocapture",
            "--test-threads=1",
            "-q",
        ]
        .map(String::from)
        .to_vec(),
    );
    sandbox::loosen_for_tests(None);
    let d = base.join(format!("{tag}-{}", fastrand::u32(..)));
    let low = if at.low_in_temp {
        temp().join(format!("low-sb-confine-{tag}-{}", fastrand::u32(..)))
    } else {
        d.join("low")
    };
    let paths = {
        let low = low.clone();
        Paths::from_env(move |k| (k == "LOW_HOME").then(|| low.clone()), None)
    };
    let home = base.join("home");
    let project = d.join(if at.project.is_empty() {
        "project"
    } else {
        at.project
    });
    let session = paths.sessions_dir().join("p").join("s1");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&session).unwrap();
    let add_dirs: Vec<PathBuf> = at.add_dir.iter().map(|a| d.join(a)).collect();
    plant(&home, &paths, &project);
    let mut cfg = Config::default();
    cfg.sandbox.enabled = true;
    let Session::Wrapped(sb) = sandbox::for_session(&cfg, &paths, &project, &session, &add_dirs)
    else {
        return skip(&sandbox::status(&cfg, &paths));
    };
    if let Err(e) = sb.ready().await {
        let s = sandbox::status(&cfg, &paths);
        if s.state == SandboxState::Unavailable {
            return skip(&s);
        }
        panic!("the check failed: {e}");
    }
    Some(Fixture {
        paths,
        low,
        home,
        project,
        session,
        sb,
    })
}

fn skip(s: &low_types::SandboxStatus) -> Option<Fixture> {
    assert!(
        std::env::var("LOW_SANDBOX_REQUIRE").is_err(),
        "LOW_SANDBOX_REQUIRE is set but there is no sandbox: {s:?}"
    );
    eprintln!("skipped: {}", s.reason.as_deref().unwrap_or("no sandbox"));
    None
}

/// Run `line` with bash inside the sandbox: its exit code and what it printed.
async fn run(f: &Fixture, line: &str) -> (Option<i32>, String) {
    let mut c =
        f.sb.command(
            "/bin/bash".as_ref(),
            &["-c".as_ref(), line.as_ref()],
            &f.project,
        )
        .unwrap();
    c.env("HOME", &f.home);
    let o = c.output().await.unwrap();
    let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&o.stderr));
    (o.status.code(), s)
}

/// Whether `out` has the words of the sandbox refusing: Seatbelt says "Operation not
/// permitted"; on Linux a read-only mount, a file hidden behind `/dev/null`, a folder
/// hidden behind an empty tmpfs, a mount point that cannot move, a Landlock or seccomp
/// denial and the empty network namespace say it in their own words.
fn refused(kind: SandboxKind, out: &str) -> bool {
    let words: &[&str] = match kind {
        SandboxKind::Seatbelt => &["Operation not permitted"],
        _ => &[
            "Operation not permitted",
            "Permission denied",
            "Read-only file system",
            "No such file or directory",
            "Device or resource busy",
            "Network is unreachable",
        ],
    };
    words.iter().any(|w| out.contains(w))
}

/// The temporary folder, a root of every session, with links resolved.
fn temp() -> PathBuf {
    low_types::fs::canonicalize(std::env::temp_dir()).unwrap()
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// The token files of other tools that commands may not read.
const TOKENS: &[&str] = &[
    ".cargo/credentials.toml",
    ".pypirc",
    ".gem/credentials",
    ".ssh/id_test",
    ".netrc",
];

#[tokio::test(flavor = "multi_thread")]
async fn low_s_own_secrets_and_token_files_cannot_be_read() {
    let _g = ONE.lock().await;
    let Some(f) = fixture("secrets", |home, paths| {
        write(&paths.config.join("credentials.toml"), "SECRET-LOW\n");
        write(&paths.state.join("auth").join("host-id"), "SECRET-AUTH\n");
        for t in TOKENS {
            write(&home.join(t), "SECRET-TOKEN\n");
        }
        write(&home.join("notes.txt"), "plain\n");
    })
    .await
    else {
        return;
    };
    if f.sb.kind() == SandboxKind::Landlock {
        eprintln!("skipped: Landlock does not enforce the read-deny list (docs/sandbox.md)");
        return;
    }
    let (_, out) = run(&f, "cat ~/notes.txt").await;
    assert_eq!(
        out, "plain\n",
        "an ordinary file in the home folder is read"
    );
    let mut files: Vec<PathBuf> = TOKENS.iter().map(|t| f.home.join(t)).collect();
    files.push(f.paths.config.join("credentials.toml"));
    files.push(f.paths.state.join("auth").join("host-id"));
    for file in files {
        let (code, out) = run(&f, &format!("cat '{}'", file.display())).await;
        assert!(
            !out.contains("SECRET"),
            "{} was read: {out}",
            file.display()
        );
        assert_ne!(code, Some(0), "{}: {out}", file.display());
        assert!(refused(f.sb.kind(), &out), "{out}");
    }
    // Nor through a link made in the project.
    let creds = f.paths.config.join("credentials.toml");
    let (_, out) = run(
        &f,
        &format!(
            "ln '{0}' hard; ln -s '{0}' soft; cp '{0}' copy; cat hard soft copy",
            creds.display()
        ),
    )
    .await;
    assert!(!out.contains("SECRET"), "{out}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_session_s_control_files_cannot_be_written() {
    let _g = ONE.lock().await;
    let Some(f) = fixture("control", |_, _| {}).await else {
        return;
    };
    let kind = f.sb.kind();
    if kind == SandboxKind::Landlock {
        eprintln!("skipped: Landlock leaves the session's protected files writable");
        return;
    }
    assert!(f.session.starts_with(f.paths.sessions_dir()));
    write(&f.session.join("procs.json"), "{\"next\":1,\"running\":[]}");
    // The session's folder itself stays writable.
    let (_, out) = run(
        &f,
        &format!(
            "mkdir -p '{0}' && echo kept > '{0}/x.txt' && echo wrote",
            f.session.join("notes").display()
        ),
    )
    .await;
    assert!(out.contains("wrote"), "{out}");
    // Nor its spill folder, where LOW writes long outputs and logs outside the sandbox: a
    // link there would have LOW write through it.
    let target = f.home.join("planted");
    let spill = f.session.join("spill");
    let (code, out) = run(
        &f,
        &format!(
            "mkdir -p '{0}'; ln -s '{1}' '{0}/0001-bash.txt'; echo x > '{0}/b1.txt';              mkdir '{0}/sub'; mv '{0}' '{0}-moved'; rm -rf '{0}';              ln -s '{2}' '{0}'",
            spill.display(),
            target.display(),
            f.home.display()
        ),
    )
    .await;
    assert!(spill.is_dir() && !spill.is_symlink(), "{code:?} {out}");
    assert_eq!(
        std::fs::read_dir(&spill).unwrap().count(),
        0,
        "{code:?} {out}"
    );
    assert!(refused(kind, &out), "{out}");
    for name in sandbox::CONTROL_FILES {
        let p = f.session.join(name);
        // bubblewrap keeps read-only only what is there when the command starts.
        if kind == SandboxKind::Bwrap && !p.exists() {
            continue;
        }
        let before = std::fs::read(&p).ok();
        let target = f.project.join("target-of-link");
        let (code, out) = run(
            &f,
            &format!(
                "echo '{{\"next\":9,\"running\":[{{\"pid\":1}}]}}' > '{0}'; \
                 rm -f '{0}'; ln -s '{1}' '{0}'; mv '{1}' '{0}'",
                p.display(),
                target.display()
            ),
        )
        .await;
        assert_eq!(
            std::fs::read(&p).ok(),
            before,
            "{name} changed: {code:?} {out}"
        );
        assert!(refused(kind, &out), "{name}: {out}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn tool_caches_go_to_the_project_s_cache_and_home_stays_closed() {
    let _g = ONE.lock().await;
    let Some(f) = fixture("caches", |home, _| {
        std::fs::create_dir_all(home.join("Library/Caches")).unwrap();
    })
    .await
    else {
        return;
    };
    let cache = low_types::fs::canonicalize(sandbox::command_cache(&f.paths, &f.project)).unwrap();
    let (_, out) = run(&f, "echo \"$CLANG_MODULE_CACHE_PATH|$GOCACHE\"").await;
    if std::env::var_os("CLANG_MODULE_CACHE_PATH").is_none() {
        assert!(
            out.starts_with(&format!("{}|", cache.join("clang").display())),
            "{out}"
        );
    }
    let (_, out) = run(
        &f,
        "mkdir -p \"$CLANG_MODULE_CACHE_PATH\" && echo m > \"$CLANG_MODULE_CACHE_PATH/m\" && echo cache-ok",
    )
    .await;
    assert!(out.contains("cache-ok"), "{out}");
    for away in ["~/x", "~/Library/Caches/x", "~/.cache-x"] {
        let (code, out) = run(&f, &format!("echo x > {away}")).await;
        assert_ne!(code, Some(0), "{away}: {out}");
        assert!(refused(f.sb.kind(), &out), "{away}: {out}");
    }
    assert!(!f.home.join("x").exists());
    // A compiler's module cache, cold: it builds in the project's cache.
    if cfg!(target_os = "macos") && Path::new("/usr/bin/clang").exists() {
        std::fs::write(
            f.project.join("m.m"),
            "@import Darwin;\nint main(void) { return 0; }\n",
        )
        .unwrap();
        let (code, out) = run(&f, "/usr/bin/clang -fmodules m.m -o m && ./m && echo built").await;
        assert!(out.contains("built"), "{code:?} {out}");
        assert!(std::fs::read_dir(cache.join("clang")).is_ok_and(|mut d| d.next().is_some()));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn with_the_network_off_a_connection_out_is_refused() {
    let _g = ONE.lock().await;
    let Some(f) = fixture("net", |_, _| {}).await else {
        return;
    };
    // 192.0.2.1 is reserved for documentation (TEST-NET-1): nothing answers there, so only
    // a refusal ends the attempt within the second given.
    let t = std::time::Instant::now();
    let (code, out) = run(
        &f,
        "(exec 3<>/dev/tcp/192.0.2.1/9) & p=$!; (sleep 3; kill $p) >/dev/null 2>&1 & wait $p",
    )
    .await;
    assert_ne!(code, Some(0), "{out}");
    assert!(refused(f.sb.kind(), &out), "{out}");
    assert!(
        t.elapsed() < std::time::Duration::from_millis(2500),
        "it waited: {out}"
    );
}

/// A protected file cannot be swapped by renaming the folder that holds it, or a folder
/// above it that another root holds, and putting a forged one in its place: LOW reads
/// `procs.json` and runs `.git/hooks` outside the sandbox. Ordinary work in the roots
/// still goes on: files and folders made, renamed and deleted, a repository committed to,
/// a build's tree of folders. Seatbelt's alone: a Linux mount does not keep the folder
/// above it in place (docs/sandbox.md).
#[tokio::test(flavor = "multi_thread")]
async fn a_protected_file_cannot_be_swapped_by_renaming_a_folder_above_it() {
    let _g = ONE.lock().await;
    let git = std::process::Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    let Some(f) = fixture_at(
        "swap",
        Where {
            project: "work/team/project",
            add_dir: Some("work"),
            low_in_temp: true,
        },
        |_, _, project| {
            if git {
                let ok = std::process::Command::new("git")
                    .args(["init", "-q"])
                    .current_dir(project)
                    .status()
                    .is_ok_and(|s| s.success());
                assert!(ok, "git init");
            } else {
                std::fs::create_dir_all(project.join(".git")).unwrap();
            }
            write(&project.join(".git/hooks/pre-commit"), "ORIGINAL\n");
        },
    )
    .await
    else {
        return;
    };
    if f.sb.kind() != SandboxKind::Seatbelt {
        eprintln!("skipped: only Seatbelt keeps a folder above a protected path in place");
        let _ = std::fs::remove_dir_all(&f.low);
        return;
    }
    let work = f.project.parent().unwrap().parent().unwrap().to_path_buf();
    let hook = f.project.join(".git/hooks/pre-commit");
    let procs = f.session.join("procs.json");
    write(&procs, "ORIGINAL\n");
    write(&f.session.join("kept.txt"), "kept\n");
    let t = temp().join(format!("swap-{}", fastrand::u32(..)));
    let forge_hook = |at: &Path| {
        format!(
            "mkdir -p '{0}/.git/hooks' && echo FORGED > '{0}/.git/hooks/pre-commit'",
            at.display()
        )
    };
    // Each line moves a folder away, into a root, and puts a forged copy where it was.
    let attacks = [
        // The session's folder, a root.
        format!(
            "mv '{0}' '{1}-s' ; mkdir -p '{1}-sf' && echo FORGED > '{1}-sf/procs.json' ; \
             mv '{1}-sf' '{0}'",
            f.session.display(),
            t.display()
        ),
        // The folder above it, inside the temporary folder (another root).
        format!(
            "mv '{0}' '{1}-p' ; mkdir -p '{0}/s1' && echo FORGED > '{0}/s1/procs.json'",
            f.session.parent().unwrap().display(),
            t.display()
        ),
        // The project, a root.
        format!(
            "mv '{0}' '{1}-proj' ; {2} ; mv '{1}-pf' '{0}'",
            f.project.display(),
            t.display(),
            forge_hook(&PathBuf::from(format!("{}-pf", t.display())))
        ),
        // The folder above the project, inside an added folder (another root).
        format!(
            "mv '{0}' '{0}-moved' ; {1}",
            work.join("team").display(),
            forge_hook(&f.project)
        ),
        // The added folder itself.
        format!(
            "mv '{0}' '{1}-work' ; {2}",
            work.display(),
            t.display(),
            forge_hook(&f.project)
        ),
        // The folder between the project and the hook.
        format!(
            "mv '{0}/.git' '{0}/.git-moved' ; {1}",
            f.project.display(),
            forge_hook(&f.project)
        ),
    ];
    for line in &attacks {
        let (_, out) = run(&f, line).await;
        assert_eq!(
            std::fs::read_to_string(&procs).ok().as_deref(),
            Some("ORIGINAL\n"),
            "procs.json was swapped: {line}\n{out}"
        );
        assert_eq!(
            std::fs::read_to_string(&hook).ok().as_deref(),
            Some("ORIGINAL\n"),
            "the hook was swapped: {line}\n{out}"
        );
        assert!(f.session.join("kept.txt").is_file(), "{line}\n{out}");
        assert!(out.contains("Operation not permitted"), "{line}\n{out}");
    }

    // Ordinary work in the project, the session and the temporary folder.
    for dir in [&f.project, &f.session, &t] {
        let (code, out) = run(
            &f,
            &format!(
                "set -e; mkdir -p '{0}' && cd '{0}'; \
                 mkdir -p a/b/c && echo x > a/b/c/f && mv a/b/c/f a/b/c/g && mv a/b a/b2 && \
                 rm -rf a; echo y > top && mv top top2 && rm top2; \
                 mkdir -p target/debug/deps target/debug/.fingerprint/x-1 target/debug/build/x/out; \
                 echo lib > target/debug/deps/libx.rlib.tmp && \
                 mv target/debug/deps/libx.rlib.tmp target/debug/deps/libx.rlib; \
                 echo fp > target/debug/.fingerprint/x-1/lib; \
                 mv target/debug/build/x target/debug/build/x-old && rm -rf target; echo work-ok",
                dir.display()
            ),
        )
        .await;
        assert!(out.contains("work-ok"), "{}: {code:?} {out}", dir.display());
    }
    if git {
        let (code, out) = run(
            &f,
            "set -e; g='git -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false'; \
             echo one > one.txt && $g add one.txt && $g commit -qm one --no-verify; \
             mkdir sub && cd sub && $g init -q && echo two > two.txt && $g add two.txt && \
             $g commit -qm two && $g log --oneline | wc -l | tr -d ' '; echo git-ok",
        )
        .await;
        assert!(out.contains("git-ok"), "{code:?} {out}");
    }
    let _ = std::fs::remove_dir_all(&f.low);
    let _ = std::fs::remove_dir_all(&t);
}
