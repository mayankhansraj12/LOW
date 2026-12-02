//! `low app` (and its alias `low gui`) against a temporary `LOW_HOME`: the launch plan
//! with `--dry-run`, and the request a running app receives. The "app" is a listener on
//! the app socket in this test; no window opens and nothing is started.

use low_core::config::Paths;
use low_core::ipc::{self, IpcMsg, IpcReply};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

struct Home {
    root: PathBuf,
    paths: Paths,
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn home(tag: &str) -> Home {
    // Short: a Unix socket path has a length limit.
    let root = std::env::temp_dir().join(format!("low-at-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("project")).unwrap();
    let r = root.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| r.clone()), None);
    Home { root, paths }
}

fn low(home: &Home, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_low"))
        .args(args)
        .env("LOW_HOME", &home.root)
        .env("LOW_KEYCHAIN", "off")
        // No `low-app` on the search path.
        .env("PATH", home.root.join("nothing"))
        .output()
        .unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn project(home: &Home) -> PathBuf {
    low_types::fs::canonicalize(home.root.join("project")).unwrap()
}

#[test]
fn the_dry_run_prints_the_launch_plan_without_an_app_running() {
    let h = home("dry");
    let dir = project(&h);
    let out = low(&h, &["app", "--dry-run", dir.to_str().unwrap()]);
    let text = stdout(&out);
    // `low-app` may sit next to this `low` in the build folder; nothing else is found.
    let beside = Path::new(env!("CARGO_BIN_EXE_low"))
        .with_file_name(format!("low-app{}", std::env::consts::EXE_SUFFIX));
    if beside.is_file() {
        assert!(out.status.success(), "{text}");
        assert!(
            text.starts_with(&format!("low app: would start {}", beside.display())),
            "{text}"
        );
        assert!(text.contains(&dir.display().to_string()), "{text}");
    } else {
        assert_eq!(out.status.code(), Some(1), "{text}");
        assert!(
            text.starts_with("low app: found no LOW app to open"),
            "{text}"
        );
    }
    // A folder that does not exist is refused before anything is planned.
    let out = low(&h, &["app", "--dry-run", "/no/such/folder"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot open"));
}

#[test]
fn a_running_app_is_planned_then_asked_to_open_the_folder() {
    let h = home("run");
    let dir = project(&h);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let heard = Arc::new(Mutex::new(Vec::new()));
    let hd = heard.clone();
    let _app = rt
        .block_on(ipc::listen(&h.paths, move |m| {
            hd.lock().unwrap().push(m);
            IpcReply::ok("test-app")
        }))
        .unwrap();

    let out = low(&h, &["gui", "--dry-run", dir.to_str().unwrap()]);
    assert!(out.status.success());
    assert_eq!(
        stdout(&out).trim(),
        format!(
            "low app: would ask the running LOW app (test-app, process {}) to open {}",
            std::process::id(),
            dir.display()
        )
    );
    // The dry run only said hello.
    assert_eq!(*heard.lock().unwrap(), [IpcMsg::Hello { v: 1 }]);

    let out = low(&h, &["app", dir.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = low(&h, &["app"]);
    assert!(out.status.success());
    assert_eq!(
        heard.lock().unwrap()[1..],
        [
            IpcMsg::Open {
                project: Some(dir),
                session: None,
                owned_server: None,
            },
            IpcMsg::Focus,
        ]
    );
}

#[test]
fn an_app_that_refuses_is_reported() {
    let h = home("no");
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let _app = rt
        .block_on(ipc::listen(&h.paths, |m| match m {
            IpcMsg::Hello { .. } => IpcReply::ok("test-app"),
            _ => IpcReply::refused("test-app", "busy"),
        }))
        .unwrap();
    let out = low(&h, &["app", project(&h).to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("could not open") && err.contains("busy"),
        "{err}"
    );
}
