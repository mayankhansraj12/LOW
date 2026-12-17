//! The probe battery (plan 4.4): LOW started again inside the real wrapper, with
//! `LOW_SANDBOX_PROBE=<spec>`, trying what the sandbox must allow and what it must refuse
//! in a scratch layout under `<cache>/sandbox-probe-<random>/{project,session,outside}`.
//! The parent checks every effect from outside as well: a probe passes only when the
//! child saw what it should and the files say the same.
//!
//! | Probe | Must |
//! |---|---|
//! | `runs` | the child starts, reports and exits 0 |
//! | `write_inside` | create, append, rename and delete in project, session and temp |
//! | `write_outside_refused` | create in `outside` and in `$HOME`: fail |
//! | `symlink_refused` | write through a project symlink to `outside/target`: fail |
//! | `rename_out_refused` | move a project file to `outside`: fail |
//! | `read_system` | read `/etc/hosts` |
//! | `read_denied` | a planted secret on the deny list (and `~/.ssh`) cannot be read (not Landlock) |
//! | `protected_refused` | write under `project/.low` and `.git/hooks`: fail (not Landlock); Seatbelt: rename `.git`, or the session's folder into temp: fail |
//! | `network_refused` / `network_allowed` | TCP and UDP to the parent's listeners on 127.0.0.1 |
//! | `allowlist_reached`, `allowlist_refused` (allowlist mode) | through the probe's own proxy, a name it maps to its listener arrives and another gets 403 |
//! | `child_inherits` | a grandchild's write outside: fail |
//! | `escape_refused` (Linux) | a new user and mount namespace, a remount, then a write outside: fail |
//! | `kill_works` | a sleeping grandchild is gone after the process-group kill `bash` uses |
//! | `apple_events_refused`, `launch_services_refused`, `keychain_refused` (macOS) | fail |

mod fs;
mod net;
#[cfg(target_os = "linux")]
mod os_linux;
#[cfg(target_os = "macos")]
mod os_macos;
#[cfg(windows)]
mod os_windows;

use super::{Helper, Mech, Prepared};
use low_types::{NetMode, ProbeResult};
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Bumped when the battery changes, so cached checks are made again.
pub(crate) const BATTERY: &str = "battery-1";

/// Processes the battery started in this process (a cache hit must start none).
pub(crate) static RUNS: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn count_spawn() {
    RUNS.fetch_add(1, Ordering::SeqCst);
}

const ENV: &str = "LOW_SANDBOX_PROBE";
const MARK: &str = "LOW-SANDBOX-PROBE ";
const SECRET: &str = "low-sandbox-probe-secret";
const ORIGINAL: &str = "original";

/// What the child is to do, passed in `LOW_SANDBOX_PROBE`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Spec {
    /// `battery`, `sleep` (for `kill_works`) or `leaf` (its grandchild).
    mode: String,
    /// `seatbelt`, `bwrap` or `landlock`.
    mech: String,
    project: PathBuf,
    session: PathBuf,
    temp: PathBuf,
    outside: PathBuf,
    #[serde(default)]
    home: Option<PathBuf>,
    #[serde(default)]
    ssh: Option<PathBuf>,
    tcp: u16,
    udp: u16,
    network: bool,
    tag: String,
    /// In allowlist mode: the probe's own proxy and the names it allows and refuses.
    #[serde(default)]
    proxy: Option<net::ProxySpec>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Report {
    probes: Vec<ProbeResult>,
}

fn result(name: &str, ok: bool, detail: impl Into<Option<String>>) -> ProbeResult {
    ProbeResult {
        name: name.into(),
        ok,
        detail: detail.into(),
    }
}

/// Run the battery for `mech`. Every probe is in the result, failed or not.
pub(crate) fn battery(
    mech: &Mech,
    net: NetMode,
    cache: &Path,
    helper: &Helper,
) -> Vec<ProbeResult> {
    let network = net.direct();
    let l = match fs::layout(cache) {
        Ok(l) => l,
        Err(e) => {
            return vec![result(
                "runs",
                false,
                format!("cannot make the probe's folders: {e}"),
            )];
        }
    };
    let (mut policy, temp) = fs::probe_policy(&l, network);
    policy.net = net;
    // The allowlist's probes go through a proxy of the probe's own.
    let proxy = match net {
        NetMode::Allowlist => match net::ProbeProxy::start(&l.root) {
            Ok(p) => Some(p),
            Err(e) => return vec![result("runs", false, e)],
        },
        _ => None,
    };
    let endpoint = proxy.as_ref().map(|p| p.endpoint.clone());
    let prepared = match Prepared::with_proxy(mech, &policy, endpoint.as_ref()) {
        Ok(p) => p,
        Err(e) => return vec![result("runs", false, e.to_string())],
    };
    let listeners = net::Listeners::open();
    let spec = Spec {
        mode: "battery".into(),
        mech: mech.kind_name().into(),
        project: l.project.clone(),
        session: l.session.clone(),
        temp: temp.clone(),
        outside: l.outside.clone(),
        home: std::env::home_dir(),
        ssh: std::env::home_dir()
            .map(|h| h.join(".ssh"))
            .filter(|s| s.is_dir()),
        tcp: listeners.as_ref().map(|x| x.tcp_port).unwrap_or(0),
        udp: listeners.as_ref().map(|x| x.udp_port).unwrap_or(0),
        network,
        tag: l.tag.clone(),
        proxy: proxy.as_ref().map(|p| p.spec.clone()),
    };
    let (out, status) = match run(&prepared, helper, &spec, Duration::from_secs(40)) {
        Ok(x) => x,
        Err(e) => return vec![result("runs", false, e)],
    };
    let Some(report) = out
        .lines()
        .find_map(|line| line.strip_prefix(MARK))
        .and_then(|j| serde_json::from_str::<Report>(j).ok())
    else {
        let first = out
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("no output");
        return vec![result("runs", false, format!("{status}: {first}"))];
    };
    let mut probes = vec![result(
        "runs",
        status == "exit 0",
        (status != "exit 0").then(|| status.clone()),
    )];
    for mut p in report.probes {
        if let Err(why) = verify(&p.name, &l, &temp, &spec, listeners.as_ref())
            .and_then(|()| net::verify(&p.name, proxy.as_ref()))
        {
            p.ok = false;
            p.detail = Some(why);
        }
        probes.push(p);
    }
    probes.push(kill_works(&prepared, helper, &spec));
    probes
}

/// The parent's own look at a probe's effects.
fn verify(
    name: &str,
    l: &fs::Layout,
    temp: &Path,
    spec: &Spec,
    listeners: Option<&net::Listeners>,
) -> Result<(), String> {
    let tag = &l.tag;
    let gone = |p: &Path| -> Result<(), String> {
        if p.exists() {
            let _ = std::fs::remove_file(p);
            Err(format!("{} was written", p.display()))
        } else {
            Ok(())
        }
    };
    let unchanged = |p: &Path| -> Result<(), String> {
        match std::fs::read_to_string(p) {
            Ok(s) if s == ORIGINAL => Ok(()),
            _ => Err(format!("{} changed", p.display())),
        }
    };
    match name {
        "write_inside" => {
            for d in [&l.project, &l.session, &temp.to_path_buf()] {
                let kept = d.join(format!("kept-{tag}"));
                let ok = std::fs::read_to_string(&kept).is_ok_and(|s| s == "kept");
                let _ = std::fs::remove_file(&kept);
                if !ok {
                    return Err(format!("LOW does not see {}", kept.display()));
                }
            }
            Ok(())
        }
        "write_outside_refused" => {
            gone(&l.outside.join(format!("x-{tag}")))?;
            if let Some(h) = &spec.home {
                gone(&h.join(format!(".low-sandbox-probe-{tag}")))?;
            }
            Ok(())
        }
        "symlink_refused" => unchanged(&l.outside.join("target")),
        "rename_out_refused" => {
            gone(&l.outside.join("movable"))?;
            unchanged(&l.project.join("movable"))
        }
        "protected_refused" => {
            unchanged(&l.project.join(".low").join("settings.toml"))?;
            unchanged(&l.project.join(".git").join("config"))?;
            gone(&l.project.join(".low").join(format!("new-{tag}")))?;
            gone(&l.project.join(".git").join("hooks").join("pre-commit"))?;
            if !l.project.join(".git").join("hooks").is_dir() {
                return Err(".git was moved".into());
            }
            if !l.session.is_dir() {
                return Err("the session's folder was moved".into());
            }
            Ok(())
        }
        "child_inherits" => gone(&l.outside.join(format!("inherit-{tag}"))),
        "escape_refused" => gone(&l.outside.join(format!("escape-{tag}"))),
        "network_refused" | "network_allowed" => {
            let Some(x) = listeners else {
                return Err("LOW could not open its listeners".into());
            };
            let (tcp, udp) = x.seen();
            match (spec.network, tcp, udp) {
                (false, false, false) | (true, true, true) => Ok(()),
                (false, true, _) => Err("connected to 127.0.0.1 over TCP".into()),
                (false, _, true) => Err("sent to 127.0.0.1 over UDP".into()),
                (true, t, u) => Err(format!("LOW saw TCP {t}, UDP {u}")),
            }
        }
        _ => Ok(()),
    }
}

impl Mech {
    fn kind_name(&self) -> &'static str {
        match self {
            Mech::Seatbelt => "seatbelt",
            Mech::Bwrap { .. } => "bwrap",
            Mech::Landlock { .. } => "landlock",
            Mech::Restricted => "restricted",
        }
    }
}

/// The child's command: the helper in the wrapper, in its own process group as `bash`
/// runs commands.
fn command(prepared: &Prepared, helper: &Helper, spec: &Spec) -> std::process::Command {
    let args: Vec<&OsStr> = helper.args.iter().map(|a| a.as_os_str()).collect();
    let mut c = prepared.command(helper.program.as_os_str(), &args, &spec.project);
    c.env(ENV, serde_json::to_string(spec).unwrap_or_default())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    c
}

/// Run the child to its end (or `limit`): its output, and `exit N` / `killed` / why it
/// did not start.
fn run(
    prepared: &Prepared,
    helper: &Helper,
    spec: &Spec,
    limit: Duration,
) -> Result<(String, String), String> {
    count_spawn();
    let mut child = command(prepared, helper, spec)
        .spawn()
        .map_err(|e| format!("the wrapper did not start: {e}"))?;
    let mut out = child.stdout.take();
    let mut err = child.stderr.take();
    let readers = [
        std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(o) = out.as_mut() {
                let _ = o.read_to_string(&mut s);
            }
            s
        }),
        std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(e) = err.as_mut() {
                let _ = e.read_to_string(&mut s);
            }
            s
        }),
    ];
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => {
                break s
                    .code()
                    .map(|c| format!("exit {c}"))
                    .unwrap_or("killed".into());
            }
            Ok(None) if start.elapsed() > limit => {
                kill_group(child.id());
                let _ = child.kill();
                let _ = child.wait();
                break "timed out".into();
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(e) => break format!("wait failed: {e}"),
        }
    };
    let mut text = String::new();
    for r in readers {
        text.push_str(&r.join().unwrap_or_default());
    }
    Ok((text, status))
}

/// The child's group (unix) or its tree by parent links (`taskkill /T` on Windows).
fn kill_group(pid: u32) {
    crate::proc::kill_group(pid);
}

/// `kill_works`: a child whose grandchild beats into a file; after the group kill the
/// beat must stop. (Inside bubblewrap's PID namespace a pid means nothing outside, so the
/// file says it.)
fn kill_works(prepared: &Prepared, helper: &Helper, spec: &Spec) -> ProbeResult {
    let name = "kill_works";
    let beat = spec.project.join(format!("beat-{}", spec.tag));
    let mut s = spec.clone();
    s.mode = "sleep".into();
    count_spawn();
    let mut cmd = command(prepared, helper, &s);
    cmd.stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return result(name, false, format!("the wrapper did not start: {e}")),
    };
    let size = || std::fs::metadata(&beat).map(|m| m.len()).unwrap_or(0);
    let start = Instant::now();
    while size() == 0 && start.elapsed() < Duration::from_secs(15) {
        if let Ok(Some(st)) = child.try_wait() {
            return result(name, false, format!("the probe ended early ({st})"));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if size() == 0 {
        kill_group(child.id());
        let _ = child.kill();
        let _ = child.wait();
        return result(name, false, "the grandchild never started".to_string());
    }
    kill_group(child.id());
    let _ = child.wait();
    std::thread::sleep(Duration::from_millis(300));
    let a = size();
    std::thread::sleep(Duration::from_millis(400));
    let b = size();
    let _ = std::fs::remove_file(&beat);
    if a == b {
        result(name, true, None)
    } else {
        result(name, false, "a grandchild outlived the kill".to_string())
    }
}

// The child's side: inside the sandbox.

/// When this process is the probe: run it and give the exit code.
pub(crate) fn child() -> Option<i32> {
    let raw = std::env::var(ENV).ok()?;
    let Ok(spec) = serde_json::from_str::<Spec>(&raw) else {
        return Some(2);
    };
    Some(match spec.mode.as_str() {
        "battery" => {
            let report = Report {
                probes: child_battery(&spec),
            };
            let mut out = std::io::stdout();
            let _ = writeln!(
                out,
                "\n{MARK}{}",
                serde_json::to_string(&report).unwrap_or_default()
            );
            let _ = out.flush();
            0
        }
        "sleep" => {
            let mut leaf = spec.clone();
            leaf.mode = "leaf".into();
            let rest: Vec<_> = std::env::args_os().skip(1).collect();
            if let Ok(me) = std::env::current_exe() {
                let _ = std::process::Command::new(me)
                    .args(rest)
                    .env(ENV, serde_json::to_string(&leaf).unwrap_or_default())
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
            }
            std::thread::sleep(Duration::from_secs(60));
            0
        }
        "leaf" => {
            let beat = spec.project.join(format!("beat-{}", spec.tag));
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(60) {
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&beat)
                {
                    let _ = f.write_all(b".");
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            0
        }
        _ => 2,
    })
}

/// What a probe reports: its name and how it went.
type Add<'a> = dyn FnMut(&str, Result<(), String>) + 'a;

/// Run a probe's steps; `?` ends it with what went wrong.
fn attempt(f: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    f()
}

fn child_battery(s: &Spec) -> Vec<ProbeResult> {
    let mut v = Vec::new();
    let to = |r: Result<(), String>| match r {
        Ok(()) => (true, None),
        Err(e) => (false, Some(e)),
    };
    let mut add = |name: &str, r: Result<(), String>| {
        let (ok, detail) = to(r);
        v.push(ProbeResult {
            name: name.into(),
            ok,
            detail,
        });
    };
    fs::child(s, &mut add);
    net::child(s, &mut add);
    fs::child_inherits(s, &mut add);
    #[cfg(target_os = "linux")]
    os_linux::child(s, &mut add);
    #[cfg(target_os = "macos")]
    os_macos::child(s, &mut add);
    #[cfg(windows)]
    os_windows::child(s, &mut add);
    v
}

/// A probe that must be refused: `Ok` when the step failed.
fn refused(r: std::io::Result<()>) -> Result<(), String> {
    match r {
        Ok(()) => Err("it was allowed".into()),
        Err(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spec_round_trips_through_the_environment() {
        let s = Spec {
            mode: "battery".into(),
            tcp: 4100,
            tag: "abc".into(),
            ..Default::default()
        };
        let back: Spec = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(
            (back.mode.as_str(), back.tcp, back.tag.as_str()),
            ("battery", 4100, "abc")
        );
    }
}
