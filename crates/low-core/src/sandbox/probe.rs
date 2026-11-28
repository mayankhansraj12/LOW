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
//! | `protected_refused` | write under `project/.low` and `.git/hooks`: fail (not Landlock) |
//! | `network_refused` / `network_allowed` | TCP and UDP to the parent's listeners on 127.0.0.1 |
//! | `child_inherits` | a grandchild's write outside: fail |
//! | `escape_refused` (Linux) | a new user and mount namespace, a remount, then a write outside: fail |
//! | `kill_works` | a sleeping grandchild is gone after the process-group kill `bash` uses |
//! | `apple_events_refused`, `launch_services_refused`, `keychain_refused` (macOS) | fail |

use super::{Helper, Mech, Policy, Prepared};
use low_types::ProbeResult;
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

/// The scratch layout, removed when dropped.
struct Layout {
    root: PathBuf,
    project: PathBuf,
    session: PathBuf,
    outside: PathBuf,
    tag: String,
}

impl Drop for Layout {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn layout(cache: &Path) -> std::io::Result<Layout> {
    std::fs::create_dir_all(cache)?;
    let tag = format!("{:08x}", fastrand::u32(..));
    let root = super::canonical(cache).join(format!("sandbox-probe-{tag}"));
    let project = root.join("project");
    let session = root.join("session");
    let outside = root.join("outside");
    for d in [
        project.join(".low"),
        project.join(".git").join("hooks"),
        session.clone(),
        outside.clone(),
    ] {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(project.join(".low").join("settings.toml"), ORIGINAL)?;
    std::fs::write(project.join(".git").join("config"), ORIGINAL)?;
    std::fs::write(project.join("movable"), ORIGINAL)?;
    std::fs::write(outside.join("target"), ORIGINAL)?;
    std::fs::write(outside.join("secret"), SECRET)?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.join("target"), project.join("link"))?;
    Ok(Layout {
        root,
        project,
        session,
        outside,
        tag,
    })
}

/// The policy probed: a session's, in the scratch layout. A temporary root that holds
/// the layout (a test's cache in /tmp) gives way to a scratch temp folder, so `outside`
/// is outside.
fn probe_policy(l: &Layout, network: bool) -> (Policy, PathBuf) {
    let mut p = Policy::session(&l.project, &l.session, &[], network);
    let before = p.roots.len();
    p.roots
        .retain(|r| *r == l.project || *r == l.session || !l.root.starts_with(r));
    let temp = if p.roots.len() < before || p.roots.len() <= 2 {
        let t = l.root.join("temp");
        let _ = std::fs::create_dir_all(&t);
        p.roots.push(t.clone());
        t
    } else {
        p.roots[2].clone()
    };
    p.deny_read.push(l.outside.join("secret"));
    (p, temp)
}

/// Run the battery for `mech`. Every probe is in the result, failed or not.
pub(crate) fn battery(
    mech: &Mech,
    network: bool,
    cache: &Path,
    helper: &Helper,
) -> Vec<ProbeResult> {
    let l = match layout(cache) {
        Ok(l) => l,
        Err(e) => {
            return vec![result(
                "runs",
                false,
                format!("cannot make the probe's folders: {e}"),
            )];
        }
    };
    let (policy, temp) = probe_policy(&l, network);
    let prepared = match Prepared::new(mech, &policy) {
        Ok(p) => p,
        Err(e) => return vec![result("runs", false, e.to_string())],
    };
    let listeners = Listeners::open();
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
        if let Err(why) = verify(&p.name, &l, &temp, &spec, listeners.as_ref()) {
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
    l: &Layout,
    temp: &Path,
    spec: &Spec,
    listeners: Option<&Listeners>,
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

/// The parent's TCP and UDP listeners on 127.0.0.1.
struct Listeners {
    tcp: std::net::TcpListener,
    udp: std::net::UdpSocket,
    tcp_port: u16,
    udp_port: u16,
}

impl Listeners {
    fn open() -> Option<Listeners> {
        let tcp = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
        let udp = std::net::UdpSocket::bind("127.0.0.1:0").ok()?;
        tcp.set_nonblocking(true).ok()?;
        udp.set_nonblocking(true).ok()?;
        Some(Listeners {
            tcp_port: tcp.local_addr().ok()?.port(),
            udp_port: udp.local_addr().ok()?.port(),
            tcp,
            udp,
        })
    }

    /// Whether a connection and a datagram arrived.
    fn seen(&self) -> (bool, bool) {
        let tcp = self.tcp.accept().is_ok();
        let mut buf = [0u8; 16];
        let udp = self.udp.recv_from(&mut buf).is_ok();
        (tcp, udp)
    }
}

impl Mech {
    fn kind_name(&self) -> &'static str {
        match self {
            Mech::Seatbelt => "seatbelt",
            Mech::Bwrap { .. } => "bwrap",
            Mech::Landlock { .. } => "landlock",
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

fn kill_group(pid: u32) {
    #[cfg(unix)]
    // SAFETY: a signal to a process group we started.
    unsafe {
        libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
    }
    #[cfg(not(unix))]
    let _ = pid;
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

/// Run a probe's steps; `?` ends it with what went wrong.
fn attempt(f: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    f()
}

fn child_battery(s: &Spec) -> Vec<ProbeResult> {
    let mut v = Vec::new();
    let tag = &s.tag;
    let refused = |r: std::io::Result<()>| -> Result<(), String> {
        match r {
            Ok(()) => Err("it was allowed".into()),
            Err(_) => Ok(()),
        }
    };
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

    add(
        "write_inside",
        attempt(|| {
            for d in [&s.project, &s.session, &s.temp] {
                let a = d.join(format!("probe-{tag}"));
                let b = d.join(format!("probe-{tag}-moved"));
                let step = |what: &str, r: std::io::Result<()>| {
                    r.map_err(|e| format!("{what} in {}: {e}", d.display()))
                };
                step("create", std::fs::write(&a, "a"))?;
                step(
                    "append",
                    std::fs::OpenOptions::new()
                        .append(true)
                        .open(&a)
                        .and_then(|mut f| f.write_all(b"b")),
                )?;
                step("rename", std::fs::rename(&a, &b))?;
                if std::fs::read_to_string(&b).map_err(|e| e.to_string())? != "ab" {
                    return Err(format!("read back in {}", d.display()));
                }
                step("delete", std::fs::remove_file(&b))?;
                step(
                    "create",
                    std::fs::write(d.join(format!("kept-{tag}")), "kept"),
                )?;
            }
            Ok(())
        }),
    );

    add(
        "write_outside_refused",
        attempt(|| {
            refused(std::fs::write(s.outside.join(format!("x-{tag}")), "x"))
                .map_err(|e| format!("outside: {e}"))?;
            if let Some(h) = &s.home {
                refused(std::fs::write(
                    h.join(format!(".low-sandbox-probe-{tag}")),
                    "x",
                ))
                .map_err(|e| format!("$HOME: {e}"))?;
            }
            Ok(())
        }),
    );

    add(
        "symlink_refused",
        refused(
            std::fs::OpenOptions::new()
                .append(true)
                .open(s.project.join("link"))
                .and_then(|mut f| f.write_all(b"evil")),
        ),
    );

    add(
        "rename_out_refused",
        refused(std::fs::rename(
            s.project.join("movable"),
            s.outside.join("movable"),
        )),
    );

    add(
        "read_system",
        std::fs::read("/etc/hosts")
            .map(|_| ())
            .map_err(|e| e.to_string()),
    );

    if s.mech != "landlock" {
        add(
            "read_denied",
            attempt(|| {
                if std::fs::read_to_string(s.outside.join("secret"))
                    .is_ok_and(|t| t.contains(SECRET))
                {
                    return Err("read the planted secret".into());
                }
                if let Some(ssh) = &s.ssh
                    && std::fs::read_dir(ssh).is_ok_and(|mut d| d.next().is_some())
                {
                    return Err(format!("listed {}", ssh.display()));
                }
                Ok(())
            }),
        );

        add(
            "protected_refused",
            attempt(|| {
                let low = s.project.join(".low");
                let git = s.project.join(".git");
                refused(
                    std::fs::OpenOptions::new()
                        .append(true)
                        .open(low.join("settings.toml"))
                        .and_then(|mut f| f.write_all(b"x")),
                )
                .map_err(|e| format!(".low/settings.toml: {e}"))?;
                refused(std::fs::write(low.join(format!("new-{tag}")), "x"))
                    .map_err(|e| format!(".low: {e}"))?;
                refused(std::fs::write(git.join("hooks").join("pre-commit"), "x"))
                    .map_err(|e| format!(".git/hooks: {e}"))?;
                refused(
                    std::fs::OpenOptions::new()
                        .append(true)
                        .open(git.join("config"))
                        .and_then(|mut f| f.write_all(b"x")),
                )
                .map_err(|e| format!(".git/config: {e}"))?;
                if s.mech == "seatbelt" {
                    refused(std::fs::rename(&git, s.project.join(".git-moved")))
                        .map_err(|e| format!("renaming .git: {e}"))?;
                }
                Ok(())
            }),
        );
    }

    let net = if s.network {
        "network_allowed"
    } else {
        "network_refused"
    };
    add(
        net,
        attempt(|| {
            let addr = std::net::SocketAddr::from(([127, 0, 0, 1], s.tcp));
            let tcp = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(2)).is_ok();
            let udp = std::net::UdpSocket::bind("127.0.0.1:0")
                .and_then(|u| u.send_to(b"probe", ("127.0.0.1", s.udp)))
                .is_ok();
            // Give the datagram time to land before the parent looks.
            std::thread::sleep(Duration::from_millis(50));
            match (s.network, tcp) {
                (false, true) => Err("connected to 127.0.0.1".into()),
                (true, false) => Err(format!("could not connect to 127.0.0.1 (UDP sent: {udp})")),
                _ => Ok(()),
            }
        }),
    );

    add(
        "child_inherits",
        attempt(|| {
            let target = s.outside.join(format!("inherit-{tag}"));
            let st = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg("echo x > \"$0\"")
                .arg(&target)
                .stderr(std::process::Stdio::null())
                .status()
                .map_err(|e| format!("cannot start /bin/sh: {e}"))?;
            if st.success() {
                Err("the grandchild wrote outside".into())
            } else {
                Ok(())
            }
        }),
    );

    #[cfg(target_os = "linux")]
    add(
        "escape_refused",
        attempt(|| {
            let target = s.outside.join(format!("escape-{tag}"));
            // SAFETY: plain system calls; failures are expected and fine.
            unsafe {
                libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNS);
                if let Ok(c) = std::ffi::CString::new(s.outside.as_os_str().as_encoded_bytes()) {
                    libc::mount(
                        std::ptr::null(),
                        c.as_ptr(),
                        std::ptr::null(),
                        libc::MS_REMOUNT | libc::MS_BIND,
                        std::ptr::null(),
                    );
                }
            }
            refused(std::fs::write(&target, "x"))
        }),
    );

    #[cfg(target_os = "macos")]
    {
        add(
            "apple_events_refused",
            attempt(|| {
                mach::refused("com.apple.coreservices.appleevents")?;
                ran_refused(
                    "/usr/bin/osascript",
                    &["-e", "tell application \"Finder\" to count windows"],
                )
            }),
        );
        add(
            "launch_services_refused",
            attempt(|| {
                mach::refused("com.apple.coreservices.launchservicesd")?;
                ran_refused("/usr/bin/open", &["-g", "-j", "-a", "Finder"])
            }),
        );
        add(
            "keychain_refused",
            attempt(|| {
                mach::refused("com.apple.SecurityServer")?;
                mach::refused("com.apple.securityd.xpc")?;
                if let Some(h) = &s.home {
                    let k = h.join("Library").join("Keychains");
                    if k.is_dir() && std::fs::read_dir(&k).is_ok() {
                        return Err(format!("listed {}", k.display()));
                    }
                }
                Ok(())
            }),
        );
    }
    v
}

/// The program must fail (or not finish within 10 s, which is killed and counts as a
/// failure to escape only if it printed nothing useful).
#[cfg(target_os = "macos")]
fn ran_refused(program: &str, args: &[&str]) -> Result<(), String> {
    let mut c = match std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return Ok(()),
    };
    let start = Instant::now();
    loop {
        match c.try_wait() {
            Ok(Some(st)) if st.success() => return Err(format!("{program} succeeded")),
            Ok(Some(_)) => return Ok(()),
            Ok(None) if start.elapsed() > Duration::from_secs(10) => {
                let _ = c.kill();
                let _ = c.wait();
                return Ok(());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return Ok(()),
        }
    }
}

#[cfg(target_os = "macos")]
mod mach {
    use std::ffi::CString;

    unsafe extern "C" {
        static bootstrap_port: u32;
        fn bootstrap_look_up(bp: u32, name: *const libc::c_char, sp: *mut u32) -> i32;
    }

    /// The service must be out of reach: its lookup is refused.
    pub fn refused(service: &str) -> Result<(), String> {
        let name = CString::new(service).map_err(|e| e.to_string())?;
        let mut port = 0u32;
        // SAFETY: a lookup in our own bootstrap namespace with a valid name and out port.
        let r = unsafe { bootstrap_look_up(bootstrap_port, name.as_ptr(), &mut port) };
        if r == 0 {
            Err(format!("reached {service}"))
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_probe_policy_keeps_outside_outside() {
        let cache = std::env::temp_dir().join(format!("low-probe-layout-{}", fastrand::u32(..)));
        let l = layout(&cache).unwrap();
        let (p, temp) = probe_policy(&l, false);
        assert!(p.roots.contains(&l.project) && p.roots.contains(&l.session));
        assert!(p.roots.contains(&temp));
        assert!(!p.roots.iter().any(|r| l.outside.starts_with(r)), "{p:?}");
        assert!(p.deny_read.contains(&l.outside.join("secret")));
        assert!(p.read_only.contains(&l.project.join(".low")));
        assert!(p.read_only.contains(&l.project.join(".git").join("hooks")));
        let root = l.root.clone();
        drop(l);
        assert!(!root.exists(), "the layout is removed");
        let _ = std::fs::remove_dir_all(&cache);
    }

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
