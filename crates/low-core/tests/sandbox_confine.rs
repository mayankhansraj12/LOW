//! What a sandboxed command cannot reach, for real: LOW's own secrets and the token files
//! of other tools, the session's control files, the user's home and cache folders, and the
//! network with it off; and the tool caches LOW points commands to instead.
//!
//! The home folder, `LOW_HOME` and the projects are made under the target folder (not the
//! temporary folder, which commands may write), and `HOME` points there for the whole
//! binary. Each test is skipped where this computer has no mechanism, unless
//! `LOW_SANDBOX_REQUIRE=1`.

use low_core::config::{Config, Paths};
use low_core::sandbox::{self, Sandbox, Session};
use low_types::SandboxState;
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
    home: PathBuf,
    project: PathBuf,
    session: PathBuf,
    sb: Arc<Sandbox>,
}

/// A verified sandbox for a new project and session; `None` (skip) where there is none.
async fn fixture(tag: &str, plant: impl FnOnce(&Path, &Paths)) -> Option<Fixture> {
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
    let low = d.join("low");
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| low.clone()), None);
    let home = base.join("home");
    let project = d.join("project");
    let session = paths.sessions_dir().join("p").join("s1");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&session).unwrap();
    plant(&home, &paths);
    let mut cfg = Config::default();
    cfg.sandbox.enabled = true;
    let Session::Wrapped(sb) = sandbox::for_session(&cfg, &paths, &project, &session, &[]) else {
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
        assert!(out.contains("Operation not permitted"), "{out}");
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
    assert!(f.session.starts_with(f.paths.sessions_dir()));
    write(&f.session.join("procs.json"), "{\"next\":1,\"running\":[]}");
    // The session's folder itself stays writable.
    let (_, out) = run(
        &f,
        &format!(
            "mkdir -p '{0}' && echo kept > '{0}/x.txt' && echo wrote",
            f.session.join("spill").display()
        ),
    )
    .await;
    assert!(out.contains("wrote"), "{out}");
    for name in sandbox::CONTROL_FILES {
        let p = f.session.join(name);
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
        assert!(out.contains("Operation not permitted"), "{name}: {out}");
    }
}
