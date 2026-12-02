//! `low app [PATH] [--resume ID] [--dry-run]` (alias `low gui`), and `/app` in the
//! terminal interface: reach the LOW app.
//!
//! In order: an app that runs is asked over its socket (`low_core::ipc`); else the
//! `LOW.app` bundle that holds this `low` is opened and asked once its host listens; else
//! `low-app` next to `low`, then on `PATH`, is started detached with the request as its
//! arguments. `low` itself never draws a window.

use anyhow::{Context, bail};
use low_core::config::Paths;
use low_core::ipc::{self, IpcMsg};
use low_types::SessionId;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// How long an opened `LOW.app` may take before its host listens.
const BUNDLE_WAIT: Duration = Duration::from_secs(30);

/// What to ask of the app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    /// A project folder (canonical).
    pub folder: Option<PathBuf>,
    pub session: Option<SessionId>,
    /// A local model's server this process started and leaves running for the app.
    pub owned_server: Option<String>,
    /// `-m MODEL`: the model a new session in the app starts on. Only a newly started
    /// app hears it; a running app gets the folder or session alone.
    pub model: Option<String>,
}

impl Request {
    pub fn message(&self) -> IpcMsg {
        IpcMsg::open(
            self.folder.clone(),
            self.session.clone(),
            self.owned_server.clone(),
        )
    }

    /// `low-app`'s arguments for the same request.
    pub fn args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(f) = &self.folder {
            args.push(f.display().to_string());
        }
        if let Some(s) = &self.session {
            args.extend(["--resume".to_string(), s.0.clone()]);
        }
        if let Some(m) = &self.owned_server {
            args.extend(["--owned-server".to_string(), m.clone()]);
        }
        if let Some(m) = &self.model {
            args.extend(["--model".to_string(), m.clone()]);
        }
        args
    }

    fn describe(&self) -> String {
        match (&self.session, &self.folder) {
            (Some(s), Some(f)) => format!("open session {} in {}", s.0, f.display()),
            (Some(s), None) => format!("open session {}", s.0),
            (None, Some(f)) => format!("open {}", f.display()),
            (None, None) => "come to the front".into(),
        }
    }
}

/// Which app would take the request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// An app runs and answered.
    Running { app: String, pid: u32 },
    /// The `LOW.app` bundle that holds this `low`.
    Bundle(PathBuf),
    /// A `low-app` program.
    Program(PathBuf),
    /// None was found.
    Nothing,
}

impl Plan {
    pub fn is_nothing(&self) -> bool {
        *self == Plan::Nothing
    }

    /// What `--dry-run` prints.
    pub fn describe(&self, req: &Request) -> String {
        let what = req.describe();
        match self {
            Plan::Running { app, pid } => {
                format!("would ask the running LOW app ({app}, process {pid}) to {what}")
            }
            Plan::Bundle(b) => format!("would open {}, then ask it to {what}", b.display()),
            Plan::Program(p) => {
                let mut line = format!("would start {}", p.display());
                for a in req.args() {
                    line.push(' ');
                    line.push_str(&a);
                }
                line
            }
            Plan::Nothing => format!("found no LOW app to {what}; {}", NOT_FOUND),
        }
    }
}

const NOT_FOUND: &str = "install the app (low-app next to low, or on PATH)";

/// Starts the app's programs (a fake in tests).
pub trait Starter {
    /// Start `program` with `args`, detached from this terminal, and return at once.
    fn spawn(&self, program: &Path, args: &[String], cwd: Option<&Path>) -> std::io::Result<()>;
    /// Open a macOS app bundle.
    fn open_bundle(&self, bundle: &Path) -> std::io::Result<()>;
}

/// The real [`Starter`].
pub struct Detached;

impl Starter for Detached {
    fn spawn(&self, program: &Path, args: &[String], cwd: Option<&Path>) -> std::io::Result<()> {
        use std::process::{Command, Stdio};
        let mut cmd = Command::new(program);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(d) = cwd {
            cmd.current_dir(d);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // Its own process group: Ctrl+C in this terminal does not reach it.
            cmd.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
        }
        cmd.spawn().map(drop)
    }

    fn open_bundle(&self, bundle: &Path) -> std::io::Result<()> {
        let status = std::process::Command::new("/usr/bin/open")
            .arg(bundle)
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(std::io::Error::other(format!(
                "`open {}` failed",
                bundle.display()
            )))
        }
    }
}

/// The app that would take a request now.
pub async fn plan(paths: &Paths) -> Plan {
    if let Ok(r) = ipc::send(paths, &IpcMsg::Hello { v: ipc::VERSION }).await
        && r.ok
    {
        return Plan::Running {
            app: r.app,
            pid: r.pid,
        };
    }
    installed_app()
}

/// Whether an app could be started for this `low` (`low setup` offers it).
pub fn app_installed() -> bool {
    !installed_app().is_nothing()
}

/// The app to start for this `low` when none runs.
pub fn installed_app() -> Plan {
    let exe = std::env::current_exe()
        .and_then(low_types::fs::canonicalize)
        .unwrap_or_else(|_| PathBuf::from("low"));
    find_app(&exe, std::env::var_os("PATH").as_deref())
}

/// The app to start when none runs, for the `low` at `exe` and the search path `path`.
pub fn find_app(exe: &Path, path: Option<&OsStr>) -> Plan {
    if cfg!(target_os = "macos")
        && let Some(bundle) = bundle_of(exe)
    {
        return Plan::Bundle(bundle);
    }
    let name = format!("low-app{}", std::env::consts::EXE_SUFFIX);
    if let Some(dir) = exe.parent() {
        let beside = dir.join(&name);
        if beside.is_file() {
            return Plan::Program(beside);
        }
    }
    if let Some(path) = path {
        for dir in std::env::split_paths(path) {
            let p = dir.join(&name);
            if p.is_file() {
                return Plan::Program(p);
            }
        }
    }
    Plan::Nothing
}

/// `X.app` when `exe` is its `Contents/Helpers/low` (or `Contents/MacOS/low`).
fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    let contents = dir.parent()?;
    let bundle = contents.parent()?;
    let named = |p: &Path, n: &str| p.file_name().is_some_and(|f| f == n);
    ((named(dir, "Helpers") || named(dir, "MacOS"))
        && named(contents, "Contents")
        && bundle.extension().is_some_and(|e| e == "app"))
    .then(|| bundle.to_path_buf())
}

/// Hand `req` to the app that runs, if one does: `None` when none answers.
pub async fn reach_running(paths: &Paths, req: &Request) -> Option<anyhow::Result<Plan>> {
    match ipc::send(paths, &req.message()).await {
        Ok(r) if r.ok => Some(Ok(Plan::Running {
            app: r.app,
            pid: r.pid,
        })),
        Ok(r) => Some(Err(anyhow::anyhow!(
            "the LOW app ({}, process {}) could not {}: {}",
            r.app,
            r.pid,
            req.describe(),
            r.error.unwrap_or_default()
        ))),
        Err(_) => None,
    }
}

/// Hand `req` to the app: the running one, or one started for it. Returns what took it.
pub async fn reach(paths: &Paths, req: &Request, starter: &dyn Starter) -> anyhow::Result<Plan> {
    if let Some(r) = reach_running(paths, req).await {
        return r;
    }
    start(paths, req, installed_app(), starter).await
}

/// Start the app `found` names for `req`.
pub async fn start(
    paths: &Paths,
    req: &Request,
    found: Plan,
    starter: &dyn Starter,
) -> anyhow::Result<Plan> {
    match &found {
        Plan::Running { .. } => {}
        Plan::Bundle(bundle) => {
            starter
                .open_bundle(bundle)
                .with_context(|| format!("cannot open {}", bundle.display()))?;
            let msg = req.message();
            let since = Instant::now();
            loop {
                match ipc::send(paths, &msg).await {
                    Ok(r) if r.ok => break,
                    Ok(r) => bail!("{}: {}", bundle.display(), r.error.unwrap_or_default()),
                    Err(_) if since.elapsed() < BUNDLE_WAIT => {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                    Err(e) => bail!("{} did not answer: {e}", bundle.display()),
                }
            }
        }
        Plan::Program(program) => starter
            .spawn(program, &req.args(), req.folder.as_deref())
            .with_context(|| format!("cannot start {}", program.display()))?,
        Plan::Nothing => bail!("found no LOW app; {NOT_FOUND}"),
    }
    Ok(found)
}

/// `low app`: the request from the command line, then the app.
pub fn run(
    rt: &tokio::runtime::Runtime,
    cli: &crate::cli::Cli,
    paths: &Paths,
    path: Option<&Path>,
    dry_run: bool,
) -> anyhow::Result<ExitCode> {
    let resume = crate::sessions_cmd::resume_target(cli, paths)?;
    let session = resume.as_ref().and_then(|r| r.info.as_ref());
    let folder = match path {
        Some(p) => Some(
            low_types::fs::canonicalize(p)
                .with_context(|| format!("cannot open {}", p.display()))?,
        ),
        None => session.and_then(|s| low_types::fs::canonicalize(&s.cwd).ok()),
    };
    let req = Request {
        folder,
        session: session.map(|s| s.id.clone()),
        owned_server: None,
        model: cli.model.clone(),
    };
    if dry_run {
        let plan = rt.block_on(plan(paths));
        println!("low app: {}", plan.describe(&req));
        return Ok(if plan.is_nothing() {
            ExitCode::from(1)
        } else {
            ExitCode::SUCCESS
        });
    }
    rt.block_on(reach(paths, &req, &Detached))?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn a_started_app_gets_the_model_asked_for() {
        let req = Request {
            folder: Some(PathBuf::from("/work/parsekit")),
            model: Some("local/granite-4.2-3b".into()),
            ..Default::default()
        };
        assert_eq!(
            req.args(),
            ["/work/parsekit", "--model", "local/granite-4.2-3b"]
        );
    }

    /// A program started: what, with which arguments, in which folder.
    type Spawned = (PathBuf, Vec<String>, Option<PathBuf>);

    #[derive(Default)]
    struct Fake {
        spawned: Mutex<Vec<Spawned>>,
        opened: Mutex<Vec<PathBuf>>,
    }

    impl Starter for Fake {
        fn spawn(&self, p: &Path, args: &[String], cwd: Option<&Path>) -> std::io::Result<()> {
            self.spawned.lock().unwrap().push((
                p.to_path_buf(),
                args.to_vec(),
                cwd.map(Path::to_path_buf),
            ));
            Ok(())
        }
        fn open_bundle(&self, bundle: &Path) -> std::io::Result<()> {
            self.opened.lock().unwrap().push(bundle.to_path_buf());
            Ok(())
        }
    }

    fn temp(tag: &str) -> (PathBuf, Paths) {
        let home = std::env::temp_dir().join(format!("low-ac-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let h = home.clone();
        (
            home,
            Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None),
        )
    }

    #[test]
    fn the_app_is_found_in_the_bundle_beside_low_then_on_the_path() {
        let (home, _) = temp("find");
        let name = format!("low-app{}", std::env::consts::EXE_SUFFIX);
        let bin = home.join("bin");
        let other = home.join("other");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let low = bin.join("low");
        let path = std::env::join_paths([&other]).unwrap();
        assert_eq!(find_app(&low, Some(&path)), Plan::Nothing);
        std::fs::write(other.join(&name), "").unwrap();
        assert_eq!(
            find_app(&low, Some(&path)),
            Plan::Program(other.join(&name))
        );
        std::fs::write(bin.join(&name), "").unwrap();
        assert_eq!(find_app(&low, Some(&path)), Plan::Program(bin.join(&name)));
        let helper = Path::new("/Applications/LOW.app/Contents/Helpers/low");
        assert_eq!(
            bundle_of(helper),
            Some(PathBuf::from("/Applications/LOW.app"))
        );
        assert_eq!(bundle_of(&low), None);
        if cfg!(target_os = "macos") {
            assert_eq!(
                find_app(helper, None),
                Plan::Bundle("/Applications/LOW.app".into())
            );
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn the_plan_says_what_would_happen() {
        let req = Request {
            folder: Some("/work/app".into()),
            session: Some(SessionId("s1".into())),
            owned_server: Some("tiny".into()),
            model: None,
        };
        assert_eq!(
            req.args(),
            ["/work/app", "--resume", "s1", "--owned-server", "tiny"]
        );
        assert_eq!(
            Plan::Program("/opt/low/low-app".into()).describe(&req),
            "would start /opt/low/low-app /work/app --resume s1 --owned-server tiny"
        );
        let running = Plan::Running {
            app: "low-app".into(),
            pid: 7,
        };
        assert_eq!(
            running.describe(&Request::default()),
            "would ask the running LOW app (low-app, process 7) to come to the front"
        );
        assert!(Plan::Nothing.describe(&req).contains("found no LOW app"));
    }

    /// `/app`: the hand-off goes to the running app, with the server it adopts; with none
    /// running, `low-app` starts with the same request as its arguments.
    #[tokio::test]
    async fn a_hand_off_reaches_the_running_app_or_starts_one() {
        let (home, paths) = temp("reach");
        let req = Request {
            folder: Some(home.clone()),
            session: Some(SessionId("s1".into())),
            owned_server: Some("tiny".into()),
            model: None,
        };
        let fake = Fake::default();
        let program = home.join("low-app");
        let got = start(&paths, &req, Plan::Program(program.clone()), &fake)
            .await
            .unwrap();
        assert_eq!(got, Plan::Program(program.clone()));
        assert_eq!(
            *fake.spawned.lock().unwrap(),
            [(program, req.args(), Some(home.clone()))]
        );
        assert!(
            start(&paths, &req, Plan::Nothing, &fake).await.is_err(),
            "nothing to start"
        );

        let heard = std::sync::Arc::new(Mutex::new(Vec::new()));
        let h = heard.clone();
        let _l = ipc::listen(&paths, move |m| {
            h.lock().unwrap().push(m);
            ipc::IpcReply::ok("low-app")
        })
        .await
        .unwrap();
        let got = reach(&paths, &req, &fake).await.unwrap();
        assert!(matches!(got, Plan::Running { .. }), "{got:?}");
        assert_eq!(*heard.lock().unwrap(), [req.message()]);
        assert_eq!(
            fake.spawned.lock().unwrap().len(),
            1,
            "nothing else started"
        );
        assert!(
            matches!(plan(&paths).await, Plan::Running { pid, .. } if pid == std::process::id())
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn an_opened_bundle_is_asked_once_it_listens() {
        let (home, paths) = temp("bundle");
        let req = Request {
            folder: Some(home.clone()),
            ..Default::default()
        };
        let heard = std::sync::Arc::new(Mutex::new(Vec::new()));
        type Slot = std::sync::Arc<Mutex<Option<ipc::Listener>>>;
        struct Opens {
            paths: Paths,
            heard: std::sync::Arc<Mutex<Vec<IpcMsg>>>,
            listener: Slot,
        }
        impl Starter for Opens {
            fn spawn(&self, _: &Path, _: &[String], _: Option<&Path>) -> std::io::Result<()> {
                unreachable!()
            }
            fn open_bundle(&self, _: &Path) -> std::io::Result<()> {
                // The app's host starts listening a moment later.
                let (paths, heard) = (self.paths.clone(), self.heard.clone());
                let slot = self.listener.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    let l = ipc::listen(&paths, move |m| {
                        heard.lock().unwrap().push(m);
                        ipc::IpcReply::ok("LOW.app")
                    })
                    .await
                    .unwrap();
                    *slot.lock().unwrap() = Some(l);
                });
                Ok(())
            }
        }
        let opens = Opens {
            paths: paths.clone(),
            heard: heard.clone(),
            listener: Default::default(),
        };
        let got = start(&paths, &req, Plan::Bundle("/x/LOW.app".into()), &opens)
            .await
            .unwrap();
        assert_eq!(got, Plan::Bundle("/x/LOW.app".into()));
        assert_eq!(*heard.lock().unwrap(), [req.message()]);
        let _ = std::fs::remove_dir_all(&home);
    }
}
