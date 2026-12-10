//! What this process knows about updating ([`State`]), and LOW's last step before it
//! exits ([`at_exit`]): put the update that is ready in place, note how it went in
//! `<state>/update-result.json` for the next start ([`take_result`]), and, when a restart
//! was asked, open the new LOW. [`wait_for_restart`] is the new LOW's first step.

use super::stage::{Release, Staged};
use super::tools::{self, Runner};
use low_types::{InstallKind, UpdateResult};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Which program this process is, which decides how an update ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Frontend {
    /// `low-app`: it opens the new `low-app` itself after an update.
    App,
    /// The terminal `low`: its caller starts the new `low` ([`Finished::exe`]).
    Terminal,
    /// `low host --stdio` inside LOW.app: it waits for the app to quit, swaps the app and
    /// opens it again.
    MacHost,
}

/// Say which program this process is: once, at its start.
pub fn set_frontend(f: Frontend) {
    State::global().set_frontend(f);
}

/// How [`at_exit`] runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AtExit {
    /// Wait for this process to exit first (LOW.app's, for its host).
    pub after_pid: Option<u32>,
}

/// What [`at_exit`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finished {
    pub result: UpdateResult,
    /// A restart was asked. LOW.app and `low-app` are already started again; the terminal
    /// `low`'s caller starts `exe`.
    pub relaunch: bool,
    /// The program to start: the new `low` (terminal), `low-app`, the AppImage, or
    /// LOW.app.
    pub exe: PathBuf,
}

/// The name of the note an update leaves for the next start, in the state folder.
pub const RESULT_FILE: &str = "update-result.json";

/// An update that is ready, and where to note how it went.
struct Ready {
    staged: Staged,
    result_file: PathBuf,
}

struct Inner {
    frontend: Option<Frontend>,
    found: Option<Release>,
    ready: Option<Ready>,
    restart: bool,
    exe: Option<PathBuf>,
    runner: Option<Arc<dyn Runner>>,
}

/// What this process knows about updating: the release the last check found, the update
/// that is ready, and whether a restart was asked. One per process ([`State::global`]);
/// tests make their own.
pub struct State {
    inner: Mutex<Inner>,
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    pub const fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                frontend: None,
                found: None,
                ready: None,
                restart: false,
                exe: None,
                runner: None,
            }),
        }
    }

    /// This process's.
    pub fn global() -> &'static State {
        static STATE: State = State::new();
        &STATE
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn frontend(&self) -> Option<Frontend> {
        self.lock().frontend
    }

    pub fn set_frontend(&self, f: Frontend) {
        self.lock().frontend = Some(f);
    }

    /// The program updated instead of this one, when set (tests).
    pub fn exe(&self) -> Option<PathBuf> {
        self.lock().exe.clone()
    }

    /// Update the program at `exe` instead of this one (tests), or this one again.
    pub fn set_exe(&self, exe: Option<PathBuf>) {
        self.lock().exe = exe;
    }

    /// What runs the system's tools: the real ones unless a test gave others.
    pub fn runner(&self) -> Arc<dyn Runner> {
        self.lock().runner.clone().unwrap_or_else(tools::system)
    }

    pub fn set_runner(&self, runner: Option<Arc<dyn Runner>>) {
        self.lock().runner = runner;
    }

    /// The newer release the last check found.
    pub fn found(&self) -> Option<Release> {
        self.lock().found.clone()
    }

    pub fn set_found(&self, release: Option<Release>) {
        self.lock().found = release;
    }

    /// Keep `staged` to put in place at exit, noting how it went in `result_file`. One
    /// that was ready before is deleted.
    pub fn set_ready(&self, staged: Staged, result_file: PathBuf) {
        let old = self.lock().ready.replace(Ready {
            staged,
            result_file,
        });
        if let Some(old) = old {
            old.staged.discard();
        }
    }

    /// The version that is ready.
    pub fn ready(&self) -> Option<String> {
        self.lock().ready.as_ref().map(|r| r.staged.version.clone())
    }

    /// Ask for a restart after the update; `false` when none is ready.
    pub fn ask_restart(&self) -> bool {
        let mut st = self.lock();
        if st.ready.is_some() {
            st.restart = true;
        }
        st.restart
    }

    /// Forget the update that is ready, deleting it, and the restart asked.
    pub fn discard(&self) {
        let ready = {
            let mut st = self.lock();
            st.restart = false;
            st.ready.take()
        };
        if let Some(r) = ready {
            r.staged.discard();
        }
    }

    /// [`at_exit`] for this state.
    pub fn at_exit(&self, a: AtExit) -> Option<Finished> {
        let (ready, restart, frontend, runner) = {
            let mut st = self.lock();
            let ready = st.ready.take()?;
            let restart = std::mem::take(&mut st.restart);
            let runner = st.runner.clone().unwrap_or_else(tools::system);
            (ready, restart, st.frontend, runner)
        };
        if let Some(pid) = a.after_pid
            && !wait_for_exit(pid, Duration::from_secs(30))
        {
            tracing::warn!("process {pid} is still running; updating anyway");
        }
        let staged = &ready.staged;
        let applied = super::apply(staged, runner.as_ref());
        let result = UpdateResult {
            from: staged.from.clone(),
            to: if applied.is_ok() {
                staged.version.clone()
            } else {
                staged.from.clone()
            },
            error: applied.err(),
        };
        write_result(&ready.result_file, &result);
        let exe = program_to_start(staged, frontend);
        // The terminal cannot start an AppImage's `low`: the AppImage opens the app.
        let relaunch = restart
            && !(frontend == Some(Frontend::Terminal) && staged.kind == InstallKind::AppImage);
        if relaunch {
            match frontend {
                Some(Frontend::App) => start_app(&exe, staged.kind == InstallKind::AppImage),
                Some(Frontend::MacHost) => open_bundle(runner.as_ref(), &exe),
                Some(Frontend::Terminal) | None => {}
            }
        }
        Some(Finished {
            result,
            relaunch,
            exe,
        })
    }
}

/// Put the update that is ready in place, as this process's last step: after its
/// windows and sessions are closed (and, with `after_pid`, after that process exited).
/// `None` when no update is ready. A failed update leaves the old version, and either way
/// `<state>/update-result.json` says how it went.
pub fn at_exit(a: AtExit) -> Option<Finished> {
    State::global().at_exit(a)
}

/// The program a restart starts.
fn program_to_start(staged: &Staged, frontend: Option<Frontend>) -> PathBuf {
    let ext = std::env::consts::EXE_SUFFIX;
    match staged.kind {
        InstallKind::MacApp | InstallKind::AppImage => staged.place.clone(),
        InstallKind::Archive | InstallKind::WindowsInstaller => {
            let app = staged.place.join(format!("low-app{ext}"));
            if frontend == Some(Frontend::App) && app.is_file() {
                app
            } else {
                staged.place.join(format!("low{ext}"))
            }
        }
        _ => staged.exe.clone(),
    }
}

/// The environment the relaunched LOW keeps (tests and the by-hand update check).
const KEPT_ENV: [&str; 5] = [
    "LOW_HOME",
    "LOW_API_BASE",
    "LOW_RELEASES_BASE",
    "LOW_UPDATE_AS",
    "LOW_KEYCHAIN",
];

/// Start `low-app` (or the AppImage) on its own, telling it to wait for this process.
fn start_app(exe: &Path, appimage: bool) {
    let mut cmd = std::process::Command::new(exe);
    cmd.env("LOW_RESTARTED_FROM", std::process::id().to_string())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if appimage {
        for k in ["APPIMAGE", "APPDIR", "ARGV0", "OWD"] {
            cmd.env_remove(k);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    if let Err(e) = cmd.spawn() {
        tracing::warn!("cannot start {}: {e}", exe.display());
    }
}

/// `open -n <bundle>`, passing on the test environment that is set.
fn open_bundle(runner: &dyn Runner, bundle: &Path) {
    let mut a = tools::args(["-n"]);
    for k in KEPT_ENV {
        if let Some(v) = std::env::var_os(k).filter(|v| !v.is_empty()) {
            a.push("--env".into());
            let mut kv = std::ffi::OsString::from(format!("{k}="));
            kv.push(v);
            a.push(kv);
        }
    }
    a.push(bundle.as_os_str().to_owned());
    match runner.run(Path::new(tools::OPEN), &a) {
        Ok(o) if o.status.success() => {}
        Ok(o) => tracing::warn!("cannot open {}: {}", bundle.display(), tools::said(&o)),
        Err(e) => tracing::warn!("cannot open {}: {e}", bundle.display()),
    }
}

fn write_result(file: &Path, result: &UpdateResult) {
    let write = || -> std::io::Result<()> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = file.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(result)?)?;
        std::fs::rename(&tmp, file)
    };
    if let Err(e) = write() {
        tracing::warn!("cannot write {}: {e}", file.display());
    }
}

/// How the update before this start went, read from `<state>/update-result.json` once:
/// the file is deleted, and a note older than a day is dropped.
pub fn take_result(state_dir: &Path) -> Option<UpdateResult> {
    let file = state_dir.join(RESULT_FILE);
    let age = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .unwrap_or_default();
    let text = std::fs::read(&file).ok();
    let _ = std::fs::remove_file(&file);
    if age > Duration::from_secs(24 * 3600) {
        return None;
    }
    serde_json::from_slice(&text?).ok()
}

/// Whether process `pid` is running.
pub(crate) fn alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let Ok(p) = libc::pid_t::try_from(pid) else {
            return false;
        };
        // SAFETY: signal 0 only checks that the process exists.
        let r = unsafe { libc::kill(p, 0) };
        r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System};
        let pid = Pid::from_u32(pid);
        let Ok(mut sys) = System::new_with_specifics(RefreshKind::nothing()) else {
            return false;
        };
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing(),
        );
        sys.process(pid).is_some()
    }
}

/// Wait up to `limit` for process `pid` to exit; whether it did.
pub(crate) fn wait_for_exit(pid: u32, limit: Duration) -> bool {
    let end = Instant::now() + limit;
    while alive(pid) {
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// The first step of a LOW that an update started again (`LOW_RESTARTED_FROM=<pid>`):
/// wait up to 10 s for the old one to exit, forget the variable, and remove what earlier
/// updates left beside the installation (`*.exe.old`, `.LOW-update-*` of processes that
/// are gone). Call it before other threads start.
pub fn wait_for_restart() {
    if let Some(pid) = std::env::var("LOW_RESTARTED_FROM")
        .ok()
        .and_then(|p| p.trim().parse::<u32>().ok())
    {
        wait_for_exit(pid, Duration::from_secs(10));
    }
    if std::env::var_os("LOW_RESTARTED_FROM").is_some() {
        // SAFETY: called at the start of the program, before other threads exist.
        unsafe { std::env::remove_var("LOW_RESTARTED_FROM") };
    }
    if let Some(exe) = super::install::this_exe() {
        tidy(&exe);
    }
}

/// Remove what updates left beside the installation of `exe`.
pub fn tidy(exe: &Path) {
    let mut dirs: Vec<PathBuf> = exe.parent().map(Path::to_path_buf).into_iter().collect();
    if let Some(bundle) = super::install::bundle_of(exe)
        && let Some(dir) = bundle.parent()
    {
        dirs.push(dir.to_path_buf());
    }
    if let Some(image) = std::env::var_os("APPIMAGE").filter(|v| !v.is_empty())
        && let Some(dir) = Path::new(&image).parent()
    {
        dirs.push(dir.to_path_buf());
    }
    for dir in dirs {
        tidy_folder(&dir);
    }
}

/// Remove `*.exe.old` (Windows) and the `.LOW-update-<pid>-…` files and folders of
/// processes that are gone from `dir`.
pub(crate) fn tidy_folder(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let me = std::process::id();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let path = e.path();
        if cfg!(windows) && (name == "low.exe.old" || name == "low-app.exe.old") {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        let Some(rest) = name.strip_prefix(".LOW-update-") else {
            continue;
        };
        let rest = rest.strip_prefix("probe-").unwrap_or(rest);
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        let Ok(pid) = digits.parse::<u32>() else {
            continue;
        };
        if pid == me || alive(pid) {
            continue;
        }
        let is_dir = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir());
        let _ = if is_dir {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
    }
}
