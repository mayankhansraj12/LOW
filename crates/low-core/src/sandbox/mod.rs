//! The OS sandbox for shell commands (`bash` and `!`): Seatbelt on macOS, bubblewrap or
//! Landlock on Linux (docs/sandbox.md). Commands may write only to the project, the
//! session and temporary folders and config.toml's `add_dirs`, and use the network only
//! with `[sandbox] network = true`. A probe battery checks the mechanism before it is
//! relied on; when a probe fails, commands are refused rather than run unsandboxed.
//!
//! LOW itself, MCP servers and hooks are not sandboxed.
//!
//! - [`for_session`] decides how a session runs commands, from the cached check only.
//! - [`Sandbox::ready`] waits for a check that has not run yet (`bash` calls it first).
//! - [`check`] runs the battery ([`probe`]) and caches the result ([`cache`]).
//! - [`probe_child`] is the probe's own side, inside the sandbox: LOW started again.
//! - [`shim_child`] is the allowlist's relay inside bubblewrap (lane K2).
//!
//! The mechanisms' own code (bubblewrap's arguments, Landlock, seccomp, Windows' Job
//! objects) is in `low-jail`, which the readers' jail shares.

mod cache;
mod netshim;
mod probe;
mod seatbelt;

use crate::config::{Config, Paths};
use crate::netproxy::{self, Endpoint, Proxy};
use crate::permissions::AutoBasis;
use low_jail::{bwrap, landlock, seccomp};
use low_types::{NetMode, ProbeResult, SandboxKind, SandboxState, SandboxStatus, SessionSandbox};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

/// What sandboxed commands may do.
pub use low_jail::Policy;

/// The policy of a session working in `cwd`, with its folder at `session_dir`;
/// `user_roots` are config.toml's `add_dirs` (plan 4.1). Every path is canonical.
pub fn session_policy(
    cwd: &Path,
    session_dir: &Path,
    user_roots: &[PathBuf],
    net: NetMode,
) -> Policy {
    let project = canonical(cwd);
    let session = canonical(session_dir);
    let mut roots = vec![project.clone(), session.clone()];
    roots.extend(temp_roots());
    roots.extend(
        user_roots
            .iter()
            .filter(|d| d.is_dir())
            .map(|d| canonical(d)),
    );
    let mut read_only = vec![project.join(".low")];
    if project.join(".git").is_dir() {
        read_only.push(project.join(".git").join("hooks"));
        read_only.push(project.join(".git").join("config"));
    }
    read_only.push(session.join("snapshots"));
    read_only.push(session.join("agents"));
    // LOW writes long outputs and the background commands' logs here, outside the
    // sandbox: a link a command put in it would have LOW write through it.
    read_only.push(session.join("spill"));
    read_only.extend(CONTROL_FILES.iter().map(|f| session.join(f)));
    let deny_read = std::env::home_dir()
        .map(|home| {
            let mut v: Vec<PathBuf> =
                crate::permissions::sensitive_dirs(&home, &|k| std::env::var_os(k))
                    .into_iter()
                    .map(|(dir, _)| dir)
                    .collect();
            v.extend(TOKEN_FILES.iter().map(|f| home.join(f)));
            if let Some(cargo) = std::env::var_os("CARGO_HOME").map(PathBuf::from) {
                v.extend(["credentials.toml", "credentials"].map(|f| cargo.join(f)));
            }
            v.iter().map(|p| canonical(p)).collect()
        })
        .unwrap_or_default();
    let mut p = Policy {
        roots,
        read_only,
        deny_read,
        network: net.direct(),
        net,
    };
    p.tidy();
    p
}

/// The files LOW keeps in a session's folder and reads back outside the sandbox: the
/// background commands' list (`procs.json`, which names the process groups LOW stops when
/// the session opens again) and the checkpoints' manifest, with the names each is written
/// under first. The session's folder is writable, these never are.
pub const CONTROL_FILES: &[&str] = &[
    "procs.json",
    "procs.json.tmp",
    "manifest.json",
    "manifest.json.part",
];

/// Token files that tools keep in the home folder, which sandboxed commands may not read,
/// besides the folders of [`crate::permissions::SENSITIVE`]. Each tool still works for
/// ordinary use without its file here (it reads it only to publish or sign in). Left
/// out: `~/.npmrc` and `~/.m2/settings.xml`, which hold the settings npm and Maven read on
/// every run besides tokens. npm without its file drops them without a word, its registry
/// too, and would install from the public one.
pub const TOKEN_FILES: &[&str] = &[
    ".cargo/credentials.toml",
    ".cargo/credentials",
    ".pypirc",
    ".gem/credentials",
    ".config/hub",
    ".terraform.d/credentials.tfrc.json",
    ".vault-token",
    ".pgpass",
];

/// LOW's own secrets, which sandboxed commands may not read: the file the keys and
/// sign-ins are kept in when the keychain is not used (`credentials.toml`, and the name it
/// is written under first), and the sign-in state in `<state>/auth`.
pub fn own_secrets(paths: &Paths) -> Vec<PathBuf> {
    vec![
        paths.config.join("credentials.toml"),
        paths.config.join("credentials.toml.tmp"),
        paths.state.join("auth"),
    ]
}

/// The folder where sandboxed commands of the project in `cwd` keep the caches LOW points
/// their tools to ([`CACHE_VARS`]): `<cache>/commands/<project>`. It is the project's own,
/// so a command can spoil only what later runs in the same project, which it could change
/// anyway.
pub fn command_cache(paths: &Paths, cwd: &Path) -> PathBuf {
    paths
        .cache
        .join("commands")
        .join(cache_key(&canonical(cwd)))
}

/// The name of a project's folder under `<cache>/commands`: its path in the form the
/// sessions' folders use (`-Users-you-code-app`, the end of it for a long path), then the
/// first 12 hex digits of the SHA-256 of the whole path. That form alone gives `/p/a-b`
/// and `/p/a/b` one name, and one project's commands would fill the other's caches.
fn cache_key(project: &Path) -> String {
    use sha2::Digest;
    const KEEP: usize = 120;
    let readable = crate::engine::project_key(project);
    // Only ASCII: every other character became `-`.
    let readable = &readable[readable.len().saturating_sub(KEEP)..];
    let digest = sha2::Sha256::digest(project.as_os_str().as_encoded_bytes());
    format!("{readable}-{}", crate::tools::hex(&digest[..6]))
}

/// The caches tools would write in the user's own cache folders, which sandboxed commands
/// cannot write, and the folder under [`command_cache`] each is pointed to instead when
/// LOW's own environment does not set it. Without `CLANG_MODULE_CACHE_PATH`, `clang
/// -fmodules` and `swiftc` fail on a cold module cache (in `getconf
/// DARWIN_USER_CACHE_DIR`); without `GOCACHE`, `go build` cannot start.
pub const CACHE_VARS: &[(&str, &str)] = &[
    ("CLANG_MODULE_CACHE_PATH", "clang"),
    ("GOCACHE", "go-build"),
];

/// The canonical temporary folders: `$TMPDIR` (or the system's), and `/tmp`.
fn temp_roots() -> Vec<PathBuf> {
    low_jail::temp_roots()
}

/// Canonical as far as the path exists (resolves `/tmp` to `/private/tmp` on macOS), the
/// rest kept as written.
fn canonical(p: &Path) -> PathBuf {
    crate::permissions::canonical(p)
}

/// A sandbox mechanism as the check found it on this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Mech {
    Seatbelt,
    Bwrap {
        path: PathBuf,
        #[serde(default)]
        version: Option<String>,
        /// Its `--disable-userns` exists.
        #[serde(default)]
        disable_userns: bool,
    },
    Landlock {
        abi: u32,
    },
    /// Windows: a write-restricted token, per-folder SIDs and a Job object. Never a
    /// candidate: the Windows spike found commands escape it (Explorer's COM objects), so
    /// Windows commands run unsandboxed in a Job object and LOW points to WSL 2. Kept for
    /// the cache's and the protocol's `restricted`.
    #[allow(dead_code)]
    Restricted,
}

impl Mech {
    fn kind(&self) -> SandboxKind {
        match self {
            Mech::Seatbelt => SandboxKind::Seatbelt,
            Mech::Bwrap { .. } => SandboxKind::Bwrap,
            Mech::Landlock { .. } => SandboxKind::Landlock,
            Mech::Restricted => SandboxKind::Restricted,
        }
    }

    /// e.g. `macOS 26.1 · /usr/bin/sandbox-exec`.
    fn detail(&self) -> String {
        match self {
            Mech::Seatbelt => format!(
                "macOS {} · {}",
                cache::os_version().unwrap_or_else(|| "?".into()),
                seatbelt::SANDBOX_EXEC
            ),
            Mech::Bwrap { path, version, .. } => match version {
                Some(v) => format!("bubblewrap {v} · {}", path.display()),
                None => format!("bubblewrap · {}", path.display()),
            },
            Mech::Landlock { abi } => match seccomp::Arch::current() {
                Some(a) => format!("Landlock ABI {abi} · seccomp {}", a.name()),
                None => format!("Landlock ABI {abi} · no seccomp filter on this architecture"),
            },
            Mech::Restricted => "restricted token + job".into(),
        }
    }
}

/// The mechanism with what this bwrap can do: its version and `--disable-userns`.
fn describe_bwrap(path: &Path) -> Mech {
    let out = |arg: &str| {
        probe::count_spawn();
        std::process::Command::new(path)
            .arg(arg)
            .stdin(std::process::Stdio::null())
            .output()
            .map(|o| {
                let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
                s.push_str(&String::from_utf8_lossy(&o.stderr));
                s
            })
            .unwrap_or_default()
    };
    let version = out("--version")
        .split_whitespace()
        .find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(str::to_string);
    Mech::Bwrap {
        path: path.to_path_buf(),
        version,
        disable_userns: out("--help").contains("--disable-userns"),
    }
}

/// The mechanisms this computer may have, in the order they are tried, and why there is
/// none when the list is empty.
struct Candidates {
    mechs: Vec<Mech>,
    none: String,
}

/// `LOW_SANDBOX_MECHANISM` (`seatbelt`, `bwrap`, `landlock` or `none`) picks one, for the
/// tests and CI; otherwise every mechanism found is a candidate. Windows has none.
fn candidates() -> Candidates {
    let only = std::env::var("LOW_SANDBOX_MECHANISM").ok();
    let wants = |k: &str| only.as_deref().is_none_or(|o| o == k);
    let mut mechs = Vec::new();
    let mut none = Vec::new();
    if cfg!(target_os = "macos") {
        if !Path::new(seatbelt::SANDBOX_EXEC).exists() {
            none.push(format!("{} not found", seatbelt::SANDBOX_EXEC));
        } else if wants("seatbelt") {
            mechs.push(Mech::Seatbelt);
        }
    } else if cfg!(target_os = "linux") {
        match bwrap::find() {
            Some(path) if wants("bwrap") => mechs.push(Mech::Bwrap {
                path,
                version: None,
                disable_userns: false,
            }),
            Some(_) => {}
            None => none.push("bubblewrap not found".to_string()),
        }
        let abi = landlock::abi();
        if abi < 1 {
            none.push(format!("Landlock ABI {abi}"));
        } else if wants("landlock") {
            mechs.push(Mech::Landlock { abi });
        }
    } else {
        // The restricted-token sandbox did not hold (plan-windows-shell, the spike's
        // no-go): Windows commands run in a Job object only, and nothing is probed.
        none.push(low_view::words::SANDBOX_NONE_WINDOWS.into());
    }
    // The variable chose: say so first, and alone when it asked for none.
    if let Some(o) = only.as_deref() {
        if o == "none" {
            mechs.clear();
            none.clear();
        }
        if mechs.is_empty() {
            none.insert(0, format!("LOW_SANDBOX_MECHANISM is set to {o}"));
        }
    }
    Candidates {
        mechs,
        none: none.join("; "),
    }
}

/// What a wrapper needs to run commands under one mechanism and policy, made once.
enum Prepared {
    Seatbelt {
        profile: String,
        params: Vec<(String, PathBuf)>,
    },
    Bwrap {
        path: PathBuf,
        args: Vec<OsString>,
        /// In allowlist mode: LOW itself, started first in the namespace as the relay to
        /// the proxy ([`netshim`]).
        shim: Option<Shim>,
    },
    #[cfg(target_os = "linux")]
    Landlock(Arc<landlock::Restriction>),
}

/// bubblewrap's relay: the program that runs it, the port it listens on in the
/// namespace, and the proxy's socket it forwards to.
struct Shim {
    helper: Helper,
    port: u16,
    socket: PathBuf,
}

/// Why `mech` cannot hold commands to the proxy, in the words the user reads; `Ok` when
/// it can, or the policy is not in allowlist mode.
fn holds_allowlist(mech: &Mech, net: NetMode) -> Result<(), &'static str> {
    if net != NetMode::Allowlist {
        return Ok(());
    }
    match mech {
        Mech::Seatbelt | Mech::Bwrap { .. } => Ok(()),
        // Its network rules allow a port on any address.
        Mech::Landlock { .. } => Err(ALLOWLIST_LANDLOCK),
        Mech::Restricted => Err(ALLOWLIST_WINDOWS),
    }
}

/// Landlock's refusal of `network = "allowlist"`.
pub const ALLOWLIST_LANDLOCK: &str = "The allowlist needs bubblewrap.";

/// Windows' refusal of `network = "allowlist"`.
pub const ALLOWLIST_WINDOWS: &str = "The allowlist is not available on Windows yet: this \
     sandbox cannot hold commands to the proxy.";

impl Prepared {
    /// The wrapper for `mech` and `policy`; in allowlist mode `proxy` is the started
    /// proxy the commands are held to.
    fn with_proxy(
        mech: &Mech,
        policy: &Policy,
        proxy: Option<&Endpoint>,
    ) -> std::io::Result<Prepared> {
        let policy = &with_hole(policy, loosened());
        holds_allowlist(mech, policy.net).map_err(std::io::Error::other)?;
        let proxy = match (policy.net, proxy) {
            (NetMode::Allowlist, Some(p)) => Some(p),
            (NetMode::Allowlist, None) => {
                return Err(std::io::Error::other(
                    "the allowlist's proxy has not started",
                ));
            }
            _ => None,
        };
        match mech {
            Mech::Seatbelt => {
                let (profile, mut params) = seatbelt::profile(policy);
                if let Some(p) = proxy {
                    params.push((seatbelt::PROXY_PORT.into(), p.port.to_string().into()));
                }
                Ok(Prepared::Seatbelt { profile, params })
            }
            Mech::Bwrap {
                path,
                disable_userns,
                ..
            } => {
                // A bwrap the commands could have written is no wrapper.
                if policy.roots.iter().any(|r| path.starts_with(r)) {
                    return Err(std::io::Error::other(format!(
                        "{} is in a folder commands may write",
                        path.display()
                    )));
                }
                let args = bwrap::args(policy, *disable_userns, &|p| {
                    std::fs::symlink_metadata(p).ok().map(|m| m.is_dir())
                });
                let shim = match proxy {
                    Some(p) => {
                        let socket = p.socket.clone().ok_or_else(|| {
                            std::io::Error::other("the allowlist's proxy has no socket")
                        })?;
                        let helper = helper().ok_or_else(|| {
                            std::io::Error::other("LOW cannot find its own program")
                        })?;
                        Some(Shim {
                            helper,
                            port: p.port,
                            socket,
                        })
                    }
                    None => None,
                };
                Ok(Prepared::Bwrap {
                    path: path.clone(),
                    args,
                    shim,
                })
            }
            #[cfg(target_os = "linux")]
            Mech::Landlock { abi } => Ok(Prepared::Landlock(Arc::new(landlock::Restriction::new(
                policy, *abi,
            )?))),
            #[cfg(not(target_os = "linux"))]
            Mech::Landlock { .. } => Err(std::io::Error::other("Landlock exists only on Linux")),
            Mech::Restricted => Err(std::io::Error::other(
                "the restricted sandbox is not available yet",
            )),
        }
    }

    /// `program args` in `dir`, inside the wrapper.
    fn command(&self, program: &OsStr, args: &[&OsStr], dir: &Path) -> std::process::Command {
        match self {
            Prepared::Seatbelt { profile, params } => {
                let mut c = std::process::Command::new(seatbelt::SANDBOX_EXEC);
                c.args(seatbelt::argv(profile, params, program, args));
                c.current_dir(dir);
                c
            }
            Prepared::Bwrap {
                path,
                args: pre,
                shim,
            } => {
                let mut c = std::process::Command::new(path);
                c.args(pre).arg("--chdir").arg(dir).arg("--");
                match shim {
                    // LOW first, as the relay; it runs the command.
                    Some(s) => {
                        let spec = netshim::Spec {
                            port: s.port,
                            socket: s.socket.clone(),
                            argv: std::iter::once(program)
                                .chain(args.iter().copied())
                                .map(|a| a.to_string_lossy().into_owned())
                                .collect(),
                        };
                        c.arg(&s.helper.program).args(&s.helper.args).env(
                            netshim::ENV,
                            serde_json::to_string(&spec).unwrap_or_default(),
                        );
                    }
                    None => {
                        c.arg(program).args(args);
                    }
                }
                c.current_dir(dir);
                c
            }
            #[cfg(target_os = "linux")]
            Prepared::Landlock(r) => {
                let mut c = std::process::Command::new(program);
                c.args(args).current_dir(dir);
                let r = r.clone();
                // SAFETY: `apply` makes only raw, async-signal-safe system calls on what
                // the parent prepared; it allocates nothing.
                unsafe {
                    use std::os::unix::process::CommandExt;
                    c.pre_exec(move || r.apply());
                }
                c
            }
        }
    }
}

/// What a check found, shared by every session with the same check key.
#[derive(Clone, Debug, PartialEq, Eq)]
enum GateState {
    /// Not checked under this key yet.
    Unknown,
    Verified(Mech),
    /// The failing probe and what it saw.
    Failed(String),
    /// No mechanism here.
    Unavailable,
}

struct Gate {
    state: Mutex<GateState>,
    /// Held while a check runs: one at a time per key.
    run: tokio::sync::Mutex<()>,
    /// A check is running and has not answered yet. The holder of `run` keeps it a moment
    /// after the answer, so the status reads this instead of the lock: once the gate has
    /// its answer, nobody is told it is still checking.
    checking: AtomicBool,
}

impl Gate {
    fn get(&self) -> GateState {
        self.state.lock().unwrap().clone()
    }
    /// The answer. The check that gives it is over, so `checking` ends first: a reader
    /// sees the old state or the answer, never "checking" beside an answer.
    fn set(&self, s: GateState) {
        self.checking.store(false, Ordering::SeqCst);
        *self.state.lock().unwrap() = s;
    }
}

/// Marks a gate as checking for as long as it lives.
struct Checking<'a>(&'a Gate);

impl<'a> Checking<'a> {
    fn start(gate: &'a Gate) -> Self {
        gate.checking.store(true, Ordering::SeqCst);
        Checking(gate)
    }
}

impl Drop for Checking<'_> {
    fn drop(&mut self) {
        self.0.checking.store(false, Ordering::SeqCst);
    }
}

static GATES: LazyLock<Mutex<HashMap<String, Arc<Gate>>>> = LazyLock::new(Default::default);

/// The gate for a cache folder and check key; a new one starts from the cache file.
fn gate(paths: &Paths, key: &str) -> Arc<Gate> {
    let id = format!("{}|{key}", paths.cache.display());
    let mut gates = GATES.lock().unwrap();
    gates
        .entry(id)
        .or_insert_with(|| {
            let state = match cache::load(paths, key) {
                Some(e) => e.gate_state(),
                None => GateState::Unknown,
            };
            Arc::new(Gate {
                state: Mutex::new(state),
                run: tokio::sync::Mutex::new(()),
                checking: AtomicBool::new(false),
            })
        })
        .clone()
}

/// What a check needs besides the gate.
#[derive(Clone, Debug)]
struct CheckInput {
    paths: Paths,
    net: NetMode,
    key: String,
}

/// The program the probe runs inside the sandbox: LOW itself unless a test says otherwise.
#[derive(Clone, Debug)]
pub(crate) struct Helper {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

static HELPER: Mutex<Option<Helper>> = Mutex::new(None);

/// Tests only: run `program args` as the probe instead of this program (a test binary
/// that calls [`probe_child`] first, e.g. `--exact probe_entry`).
#[doc(hidden)]
pub fn set_probe_helper(program: PathBuf, args: Vec<String>) {
    *HELPER.lock().unwrap() = Some(Helper {
        program,
        args: args.into_iter().map(OsString::from).collect(),
    });
}

fn helper() -> Option<Helper> {
    if let Some(h) = HELPER.lock().unwrap().clone() {
        return Some(h);
    }
    // This crate's own test binary answers as the probe in `tests::probe_entry`.
    let args = if cfg!(test) {
        [
            "sandbox::tests::probe_entry",
            "--exact",
            "--nocapture",
            "--test-threads=1",
            "-q",
        ]
        .map(OsString::from)
        .to_vec()
    } else {
        Vec::new()
    };
    Some(Helper {
        program: std::env::current_exe().ok()?,
        args,
    })
}

/// Tests only: leave a hole in the profile so the probe named here must fail
/// (`write_outside_refused`, `network_refused`, `read_denied`, `protected_refused`).
#[doc(hidden)]
pub fn loosen_for_tests(probe: Option<&'static str>) {
    low_jail::loosen_for_tests(probe);
}

fn loosened() -> Option<&'static str> {
    low_jail::loosened()
}

/// `policy` with the test's `hole` in it, for the holes a policy can hold, so every
/// mechanism leaves the same one. A write outside the roots has no policy form: each
/// mechanism opens that one itself.
fn with_hole(policy: &Policy, hole: Option<&str>) -> Policy {
    let mut p = policy.clone();
    match hole {
        Some("read_denied") => p.deny_read.clear(),
        Some("protected_refused") => p.read_only.clear(),
        Some("network_refused") => {
            p.network = true;
            p.net = NetMode::On;
        }
        _ => {}
    }
    p
}

/// The line added to a failed command that the sandbox seems to have stopped.
pub const HINT: &str = "[sandbox] This command was kept from writing outside the project or \
     from using the network. If the task needs that, run it again with outside_sandbox: true; \
     the user may be asked first.";

/// The line added in allowlist mode when a command seems to have tried the network
/// without the proxy (a tool that ignores `HTTPS_PROXY`, git over SSH).
pub const ALLOWLIST_HINT: &str = "[sandbox] This command tried to reach the network directly. \
     In allowlist mode only programs that use the proxy get through.";

/// The line added when a tool tried to start its own sandbox inside LOW's.
pub const NESTED_HINT: &str = "[sandbox] This tool tried to start its own sandbox, which cannot \
     run inside LOW's; look for a flag that turns it off (swift build --disable-sandbox).";

/// The message a refused command gets when the check failed.
fn refusal(what: &str) -> String {
    format!(
        "The sandbox check failed ({what}); commands are not run. Turn the sandbox off in \
         Settings › Permissions or see `low doctor`."
    )
}

/// A verified sandbox, ready to wrap commands.
pub struct Sandbox {
    kind: SandboxKind,
    policy: Policy,
    /// The project's folder for tool caches ([`command_cache`]), a root of `policy`.
    cache: Option<PathBuf>,
    gate: Arc<Gate>,
    input: CheckInput,
    prepared: Mutex<Option<(Mech, Arc<Prepared>)>>,
    /// The allowlist's proxy (inert unless `network = "allowlist"`), started at the first
    /// command.
    proxy: Arc<Proxy>,
}

impl std::fmt::Debug for Sandbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sandbox")
            .field("kind", &self.kind())
            .field("policy", &self.policy)
            .field("state", &self.gate.get())
            .finish()
    }
}

impl Sandbox {
    /// The command that runs `program args` in `dir` inside the sandbox. Environment,
    /// pipes, process group and kill are the caller's, as for an unwrapped command. An
    /// error when the check has not passed: call [`Sandbox::ready`] first.
    pub fn command(
        &self,
        program: &OsStr,
        args: &[&OsStr],
        dir: &Path,
    ) -> std::io::Result<tokio::process::Command> {
        let mech = match self.gate.get() {
            GateState::Verified(m) => m,
            GateState::Failed(what) => return Err(std::io::Error::other(refusal(&what))),
            GateState::Unknown => {
                return Err(std::io::Error::other(
                    "the sandbox has not been checked yet",
                ));
            }
            GateState::Unavailable => {
                return Err(std::io::Error::other("no sandbox on this computer"));
            }
        };
        // In allowlist mode the proxy starts with the first command; nothing listens before.
        let proxy = match self.policy.net {
            NetMode::Allowlist => Some(self.proxy.start().map_err(|e| {
                std::io::Error::other(format!("the allowlist's proxy did not start: {e}"))
            })?),
            _ => None,
        };
        let prepared = {
            let mut slot = self.prepared.lock().unwrap();
            match slot.as_ref() {
                Some((m, p)) if *m == mech => p.clone(),
                _ => {
                    let p = Arc::new(Prepared::with_proxy(&mech, &self.policy, proxy.as_ref())?);
                    *slot = Some((mech, p.clone()));
                    p
                }
            }
        };
        let mut c = prepared.command(program, args, dir);
        if let Some(t) = self.policy.temp_dir() {
            c.env("TMPDIR", t);
        }
        if let Some(cache) = &self.cache {
            c.envs(env(cache, &|k| std::env::var_os(k).is_some()));
        }
        if let Some(p) = &proxy {
            for (k, v) in netproxy::env(p.port) {
                c.env(k, v);
            }
        }
        Ok(c.into())
    }

    /// Start `line` in `dir` inside the sandbox, as a process tree ([`crate::proc`]): the
    /// wrapped command with the sandbox's own environment ([`env`]) and the shell's
    /// variables, then `setup` (the caller's environment and pipes). Call
    /// [`Sandbox::ready`] and [`Sandbox::prepare`] first. On Windows the shell's arguments
    /// go as one command line, quoted the way that shell reads them back.
    pub fn spawn(
        &self,
        line: &crate::shell::CommandLine,
        dir: &Path,
        setup: impl FnOnce(&mut tokio::process::Command),
    ) -> Result<(tokio::process::Child, crate::proc::Tree), SpawnError> {
        #[cfg(windows)]
        let args: Vec<&OsStr> = Vec::new();
        #[cfg(not(windows))]
        let args = line.args();
        let mut cmd = self
            .command(line.program(), &args, dir)
            .map_err(|e| SpawnError::Refused(e.to_string()))?;
        #[cfg(windows)]
        cmd.raw_arg(line.windows_args());
        for (k, v) in line.env() {
            cmd.env(k, v);
        }
        setup(&mut cmd);
        crate::proc::spawn(&mut cmd).map_err(SpawnError::Start)
    }

    /// Make this session's folders ready for the sandbox, once per session. Nothing to do
    /// for the mechanisms LOW has (Windows' restricted token, which needed ACL grants
    /// here, did not hold). `Err` is the refusal the session's commands get.
    pub async fn prepare(&self) -> Result<(), String> {
        Ok(())
    }

    /// Wait until the sandbox is checked: at once when the cache said so, else after the
    /// probe battery (run now when no one else runs it). `Err` is the refusal a command
    /// gets when the check failed.
    pub async fn ready(&self) -> Result<(), String> {
        loop {
            match self.gate.get() {
                GateState::Verified(_) => return Ok(()),
                GateState::Failed(what) => return Err(refusal(&what)),
                GateState::Unavailable => return Err(refusal("no mechanism was found")),
                GateState::Unknown => {}
            }
            let _running = self.gate.run.lock().await;
            if self.gate.get() != GateState::Unknown {
                continue;
            }
            let input = self.input.clone();
            let gate = self.gate.clone();
            let done = tokio::task::spawn_blocking(move || run_check(&input, &gate)).await;
            if done.is_err() || self.gate.get() == GateState::Unknown {
                self.gate
                    .set(GateState::Failed("the check did not finish".into()));
            }
        }
    }

    /// The wrapper itself failed for a command (it did not start, or printed its own
    /// error): forget the check and refuse commands until it passes again.
    pub fn fail(&self, why: &str) {
        cache::remove(&self.input.paths, &self.input.key);
        self.gate.set(GateState::Failed(format!("runs: {why}")));
    }

    /// Whether `output` and `exit` are the wrapper's own error, before the command ran.
    pub fn wrapper_failed(&self, output: &str, exit: Option<i32>) -> bool {
        let first = output.lines().next().unwrap_or("");
        match self.kind() {
            SandboxKind::Seatbelt => {
                matches!(exit, Some(64 | 65 | 71))
                    && first.starts_with("sandbox-exec:")
                    && output.lines().count() == 1
            }
            SandboxKind::Bwrap => {
                exit == Some(1) && first.starts_with("bwrap:") && output.lines().count() == 1
            }
            _ => false,
        }
    }

    /// The line added to a failed command's result when its output looks like the
    /// sandbox refused something.
    pub fn hint(&self, output: &str, exit: Option<i32>) -> Option<&'static str> {
        if exit == Some(0) {
            return None;
        }
        if output.contains("sandbox_apply: Operation not permitted") {
            return Some(NESTED_HINT);
        }
        if self.policy.net == NetMode::Allowlist && NET_SIGNS.iter().any(|s| output.contains(s)) {
            return Some(ALLOWLIST_HINT);
        }
        const SIGNS: &[&str] = &[
            "Operation not permitted",
            "Read-only file system",
            "Permission denied",
            "Could not resolve host",
            "Couldn't resolve host",
            "Temporary failure in name resolution",
            "nodename nor servname provided",
            "Network is unreachable",
            "Couldn't connect to server",
            "Failed to connect to",
            "Connection refused",
            "getaddrinfo",
        ];
        SIGNS.iter().any(|s| output.contains(s)).then_some(HINT)
    }

    /// How the session's commands run now: inside it once its check passed, refused when
    /// it failed.
    pub fn report(&self) -> SessionSandbox {
        let (state, reason) = match self.gate.get() {
            GateState::Verified(_) => (SandboxState::Verified, None),
            GateState::Unknown => (SandboxState::Checking, None),
            GateState::Failed(what) => (SandboxState::Failed, Some(refusal(&what))),
            GateState::Unavailable => (
                SandboxState::Failed,
                Some(refusal("no mechanism was found")),
            ),
        };
        SessionSandbox {
            state,
            kind: self.kind(),
            net: self.policy.net,
            reason,
            always_ask_to_leave: false,
        }
    }

    pub fn kind(&self) -> SandboxKind {
        match self.gate.get() {
            GateState::Verified(m) => m.kind(),
            _ => self.kind,
        }
    }

    /// What it lets commands do.
    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    /// The allowlist's proxy (inert unless `network = "allowlist"`).
    pub fn proxy(&self) -> &Arc<Proxy> {
        &self.proxy
    }

    /// In allowlist mode, mark the foreground command `call` (shown as `title`, `bash npm
    /// install`) as running: while the guard lives a new domain is asked about on its
    /// behalf, and its [`netproxy::Foreground::note`] ends the result. `None` otherwise.
    pub fn foreground(&self, call: &str, title: &str) -> Option<netproxy::Foreground> {
        (self.policy.net == NetMode::Allowlist).then(|| self.proxy.foreground(call, title))
    }
}

/// What a command prints when it reached for the network without the proxy, or found no
/// name service.
const NET_SIGNS: &[&str] = &[
    "Could not resolve host",
    "Couldn't resolve host",
    "Temporary failure in name resolution",
    "nodename nor servname provided",
    "Name or service not known",
    "Network is unreachable",
    "getaddrinfo",
    "Failed to connect to",
    "Couldn't connect to server",
    "ssh: connect to host",
];

/// Why [`Sandbox::spawn`] did not start a command.
#[derive(Debug)]
pub enum SpawnError {
    /// The sandbox may not run commands now (not checked, failed, none here): the
    /// refusal, as the command's error.
    Refused(String),
    /// The wrapper itself did not start: the check is forgotten ([`Sandbox::fail`]).
    Start(std::io::Error),
}

/// The caches of [`CACHE_VARS`] in `cache` (the project's [`command_cache`]), each where
/// `set` (LOW's own environment) does not name one already. In allowlist mode the proxy's
/// variables ([`netproxy::env`]) are added by [`Sandbox::command`], which knows the started
/// proxy's port.
pub fn env(cache: &Path, set: &dyn Fn(&str) -> bool) -> Vec<(OsString, OsString)> {
    CACHE_VARS
        .iter()
        .filter(|(k, _)| !set(k))
        .map(|(k, dir)| (OsString::from(k), cache.join(dir).into_os_string()))
        .collect()
}

/// How a session runs shell commands.
#[derive(Clone, Debug, Default)]
pub enum Session {
    /// As v0.1: `[sandbox]` is off.
    #[default]
    Off,
    Wrapped(Arc<Sandbox>),
    /// Commands are refused, with this message (the check failed, or is still running).
    Refuse(String),
    /// `[sandbox]` is on, but no mechanism exists here: commands run as with `Off`, and
    /// this says why.
    Unavailable(String),
}

impl Session {
    /// The session's allowlist proxy: the sandbox's, or an inert one that never asks.
    pub fn proxy(&self) -> Arc<Proxy> {
        match self {
            Session::Wrapped(s) => s.proxy.clone(),
            _ => Arc::new(Proxy::new()),
        }
    }

    /// How the session runs its commands now: what it was opened with, and its check's
    /// answer as the gate has it.
    pub fn report(&self) -> SessionSandbox {
        match self {
            Session::Off => SessionSandbox::default(),
            Session::Wrapped(s) => s.report(),
            Session::Refuse(why) => SessionSandbox {
                state: SandboxState::Failed,
                reason: Some(why.clone()),
                ..Default::default()
            },
            Session::Unavailable(why) => SessionSandbox {
                state: SandboxState::Unavailable,
                reason: Some(why.clone()),
                ..Default::default()
            },
        }
    }
}

/// What [`session_report`] keeps of a session: its sandbox while it lives (never keeping it
/// alive: its proxy stops with the session), or what it was opened with.
enum Kept {
    Live(std::sync::Weak<Sandbox>),
    Fixed(SessionSandbox),
}

/// The sessions opened in this process, by id, the newest last; at most [`KEPT`].
static SESSIONS: LazyLock<Mutex<Vec<(String, Kept, bool)>>> = LazyLock::new(Default::default);
const KEPT: usize = 256;

/// Keep how the session in `session_dir` (its folder is named by its id) runs commands,
/// for [`session_report`].
fn keep(session_dir: &Path, s: &Session, always_ask: bool) {
    let Some(id) = session_dir.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    let kept = match s {
        Session::Wrapped(sb) => Kept::Live(Arc::downgrade(sb)),
        other => Kept::Fixed(other.report()),
    };
    let mut all = SESSIONS.lock().unwrap();
    all.retain(|(i, ..)| i != id);
    all.push((id.to_string(), kept, always_ask));
    if all.len() > KEPT {
        let extra = all.len() - KEPT;
        all.drain(..extra);
    }
}

/// How the session `id`, opened in this process, runs its commands now ([`Session::report`]),
/// with `[sandbox] always_ask_to_leave` as it was when it opened; `None` for a session this
/// process did not open, or that has closed. Runs nothing.
pub fn session_report(id: &str) -> Option<SessionSandbox> {
    let all = SESSIONS.lock().unwrap();
    let (_, kept, always_ask) = all.iter().rev().find(|(i, ..)| i == id)?;
    let mut r = match kept {
        Kept::Live(w) => w.upgrade()?.report(),
        Kept::Fixed(r) => r.clone(),
    };
    r.always_ask_to_leave = *always_ask && r.on();
    Some(r)
}

/// The check key and the gate, when the sandbox is on and a mechanism may exist.
fn keyed(cfg: &Config, paths: &Paths) -> Option<(Candidates, String, Arc<Gate>)> {
    let c = candidates();
    if c.mechs.is_empty() {
        return None;
    }
    let key = cache::key(&c.mechs, cfg.sandbox.net(), helper().as_ref(), loosened());
    let g = gate(paths, &key);
    Some((c, key, g))
}

/// How a session in `cwd` with its log in `session_dir` runs commands; `user_roots` are
/// config.toml's `add_dirs` (a project's own never widen the sandbox). Reads the cache
/// only; when it has no answer the session's first command waits for the check, which is
/// started here in the background.
pub fn for_session(
    cfg: &Config,
    paths: &Paths,
    cwd: &Path,
    session_dir: &Path,
    user_roots: &[PathBuf],
) -> Session {
    let s = open(cfg, paths, cwd, session_dir, user_roots);
    keep(session_dir, &s, cfg.sandbox.always_ask_to_leave);
    s
}

fn open(
    cfg: &Config,
    paths: &Paths,
    cwd: &Path,
    session_dir: &Path,
    user_roots: &[PathBuf],
) -> Session {
    if !cfg.sandbox.enabled {
        return Session::Off;
    }
    let Some((c, key, gate)) = keyed(cfg, paths) else {
        return Session::Unavailable(candidates().none);
    };
    // LOW makes the session folder itself; it is a root, so it must exist to be named.
    // Its `spill/` too, which bubblewrap can hold read-only only once it exists.
    let _ = std::fs::create_dir_all(session_dir.join("spill"));
    let input = CheckInput {
        paths: paths.clone(),
        net: cfg.sandbox.net(),
        key,
    };
    match gate.get() {
        GateState::Unavailable => return Session::Unavailable(c.none),
        GateState::Failed(what) => return Session::Refuse(refusal(&what)),
        GateState::Unknown => in_background(&input, &gate),
        GateState::Verified(_) => {
            if cache::load(paths, &input.key).is_some_and(|e| e.stale()) {
                let again = input.clone();
                let g = gate.clone();
                spawn(async move {
                    let _running = g.run.lock().await;
                    let g2 = g.clone();
                    let _ = tokio::task::spawn_blocking(move || run_check(&again, &g2)).await;
                });
            }
        }
    }
    let mut policy = session_policy(cwd, session_dir, user_roots, cfg.sandbox.net());
    policy
        .deny_read
        .extend(own_secrets(paths).iter().map(|p| canonical(p)));
    // The project's tool caches: made here, so the policy can name the folder.
    let cache = command_cache(paths, cwd);
    let cache = std::fs::create_dir_all(&cache)
        .ok()
        .map(|_| canonical(&cache));
    policy.roots.extend(cache.clone());
    policy.tidy();
    Session::Wrapped(Arc::new(Sandbox {
        kind: c.mechs[0].kind(),
        policy,
        cache,
        gate,
        input,
        prepared: Mutex::new(None),
        proxy: Arc::new(session_proxy(cfg, paths)),
    }))
}

/// The proxy of a session: the allowlist of `[sandbox]` in allowlist mode (with a Unix
/// socket for bubblewrap's relay on Linux, in LOW's cache folder, which commands cannot
/// write), else an inert one. It listens only from the first command.
fn session_proxy(cfg: &Config, paths: &Paths) -> Proxy {
    if cfg.sandbox.net() != NetMode::Allowlist {
        return Proxy::new();
    }
    let p = Proxy::for_config(&cfg.sandbox);
    if cfg!(target_os = "linux") {
        p.with_socket_dir(paths.cache.join("netproxy"))
    } else {
        p
    }
}

/// Start the check in the background, when there is a runtime and no one runs it.
fn in_background(input: &CheckInput, gate: &Arc<Gate>) {
    let input = input.clone();
    let g = gate.clone();
    spawn(async move {
        let _running = g.run.lock().await;
        if g.get() == GateState::Unknown {
            let g2 = g.clone();
            let _ = tokio::task::spawn_blocking(move || run_check(&input, &g2)).await;
        }
    });
}

fn spawn(fut: impl std::future::Future<Output = ()> + Send + 'static) {
    if let Ok(h) = tokio::runtime::Handle::try_current() {
        h.spawn(fut);
    }
}

/// Run the battery on each candidate in turn, cache what it found and set the gate.
/// bubblewrap that cannot start (no user namespaces) gives way to Landlock; any other
/// failing probe is the answer.
fn run_check(input: &CheckInput, gate: &Gate) -> cache::Entry {
    let _checking = Checking::start(gate);
    let c = candidates();
    let mut entry = cache::Entry::new(&input.key);
    let Some(helper) = helper() else {
        entry.fail(None, Vec::new(), "runs: LOW cannot find its own program");
        gate.set(entry.gate_state());
        return entry;
    };
    if c.mechs.is_empty() {
        entry.unavailable(&c.none);
        gate.set(GateState::Unavailable);
        return entry;
    }
    let mut first_failure: Option<(Mech, Vec<ProbeResult>)> = None;
    for mech in &c.mechs {
        let mech = match mech {
            Mech::Bwrap { path, .. } => describe_bwrap(path),
            m => m.clone(),
        };
        let probes = match holds_allowlist(&mech, input.net) {
            Ok(()) => probe::battery(&mech, input.net, &input.paths.cache, &helper),
            Err(words) => vec![ProbeResult {
                name: "allowlist".into(),
                ok: false,
                detail: Some(words.into()),
            }],
        };
        if probes.iter().all(|p| p.ok) {
            entry.verify(mech, probes);
            cache::save(&input.paths, &entry);
            gate.set(entry.gate_state());
            return entry;
        }
        let cannot_start = probes.iter().any(|p| p.name == "runs" && !p.ok);
        if first_failure.is_none() {
            first_failure = Some((mech.clone(), probes));
        }
        if !(cannot_start && matches!(mech, Mech::Bwrap { .. })) {
            break;
        }
    }
    let (mech, probes) = first_failure.expect("a candidate ran");
    let failing = probes
        .iter()
        .find(|p| !p.ok)
        .map(|p| match &p.detail {
            Some(d) => format!("{}: {d}", p.name),
            None => p.name.clone(),
        })
        .unwrap_or_else(|| "runs".into());
    entry.fail(Some(mech), probes, &failing);
    cache::save(&input.paths, &entry);
    gate.set(entry.gate_state());
    entry
}

/// The status a cache entry (or its absence) gives, with the config's switches.
fn status_of(cfg: &Config, entry: Option<&cache::Entry>, checking: bool) -> SandboxStatus {
    let s = &cfg.sandbox;
    let mut status = match entry {
        Some(e) => e.status.clone(),
        None => SandboxStatus {
            kind: candidates()
                .mechs
                .first()
                .map(Mech::kind)
                .unwrap_or(SandboxKind::None),
            state: SandboxState::Checking,
            reason: Some("Not checked yet: LOW checks it before the first command.".into()),
            ..Default::default()
        },
    };
    if checking {
        status.state = SandboxState::Checking;
    }
    status.enabled = s.enabled;
    status.network = s.network;
    status.net = Some(s.net());
    if !s.enabled {
        status.state = SandboxState::Off;
        status.reason = None;
        status.remedy = None;
    }
    if status.state == SandboxState::Unavailable {
        use low_view::words::{SANDBOX_UNSANDBOXED, SANDBOX_WSL};
        status.remedy = Some(if cfg!(windows) {
            format!("{SANDBOX_UNSANDBOXED} {SANDBOX_WSL}")
        } else {
            SANDBOX_UNSANDBOXED.into()
        });
    }
    status.auto = s.enabled && status.state == SandboxState::Verified;
    // How the attached-file readers are held, when this process has checked (runs nothing).
    status.readers = low_attach::jail::checked();
    status
}

/// The status as last checked, from the cache only: it runs nothing. Off is only off, the
/// same on every system.
pub fn status(cfg: &Config, paths: &Paths) -> SandboxStatus {
    if !cfg.sandbox.enabled {
        return SandboxStatus {
            network: cfg.sandbox.network,
            net: Some(cfg.sandbox.net()),
            ..Default::default()
        };
    }
    let Some((c, key, gate)) = keyed(cfg, paths) else {
        let c = candidates();
        let mut s = cache::Entry::new("");
        s.unavailable(&c.none);
        return status_of(cfg, Some(&s), false);
    };
    drop(c);
    let checking = gate.checking.load(Ordering::SeqCst);
    let mut entry = cache::load(paths, &key);
    // The wrapper failed at run time: the cache was dropped, the gate says why.
    if entry.is_none()
        && let GateState::Failed(what) = gate.get()
    {
        let mut e = cache::Entry::new(&key);
        e.fail(None, Vec::new(), &what);
        entry = Some(e);
    }
    status_of(cfg, entry.as_ref(), checking)
}

/// Make sure the sandbox has an answer: with `[sandbox]` on and nothing cached, run the
/// check and wait for it. A cached answer, or the sandbox off, runs nothing. Hosts call it
/// at start in the background, the terminal interface before its first session, so auto
/// mode is offered from the first session.
pub async fn ensure(cfg: &Config, paths: &Paths) {
    if !cfg.sandbox.enabled {
        return;
    }
    let Some((_, _, gate)) = keyed(cfg, paths) else {
        return;
    };
    if gate.get() == GateState::Unknown {
        let _ = check(cfg, paths).await;
    }
}

/// Check the sandbox again: run the probe battery and cache the result. With `[sandbox]`
/// off it runs nothing and says so (`low doctor` checks as if it were on).
pub async fn check(cfg: &Config, paths: &Paths) -> SandboxStatus {
    if !cfg.sandbox.enabled {
        return status(cfg, paths);
    }
    let Some((_, key, gate)) = keyed(cfg, paths) else {
        return status(cfg, paths);
    };
    let input = CheckInput {
        paths: paths.clone(),
        net: cfg.sandbox.net(),
        key,
    };
    let _running = gate.run.lock().await;
    let g = gate.clone();
    let entry = match tokio::task::spawn_blocking(move || run_check(&input, &g)).await {
        Ok(e) => e,
        Err(_) => {
            let mut e = cache::Entry::new("");
            e.fail(None, Vec::new(), "the check did not finish");
            gate.set(e.gate_state());
            e
        }
    };
    status_of(cfg, Some(&entry), false)
}

/// What auto mode rests on: the sandbox when it is on and verified, else `--dangerously-auto`
/// (`flag`), else nothing. The flag wins: it asks for v0.1's auto mode.
pub fn auto_basis(cfg: &Config, paths: &Paths, flag: bool) -> AutoBasis {
    if flag {
        return AutoBasis::Flag;
    }
    if cfg.sandbox.enabled
        && let Some((_, _, gate)) = keyed(cfg, paths)
        && matches!(gate.get(), GateState::Verified(_))
    {
        return AutoBasis::Sandbox;
    }
    AutoBasis::None
}

/// When this process was started as a sandbox probe (`LOW_SANDBOX_PROBE`), run the probe
/// and give its exit code; `None` otherwise. Called first in `main`.
pub fn probe_child() -> Option<std::process::ExitCode> {
    // The relay runs first and starts the probe without its variable.
    if std::env::var_os(netshim::ENV).is_some() {
        return None;
    }
    probe::child().map(|code| std::process::ExitCode::from(code as u8))
}

/// When this process was started as the allowlist's relay inside bubblewrap
/// (`LOW_NETSHIM`: it listens on 127.0.0.1 in the sandbox's network namespace, forwards to
/// the proxy's socket, then runs the command), run it and give the command's exit code;
/// `None` otherwise. Called first in `main`, beside [`probe_child`].
pub fn shim_child() -> Option<std::process::ExitCode> {
    netshim::child().map(|code| std::process::ExitCode::from(code.clamp(0, 255) as u8))
}

/// Tests only: how many processes the battery has started in this process.
#[doc(hidden)]
pub fn probe_runs() -> usize {
    probe::RUNS.load(std::sync::atomic::Ordering::SeqCst)
}

/// Whether commands run inside the sandbox now, and why not: the first words of `low
/// doctor`'s and "Copy diagnostics"' sandbox line. `s` is the status with the config as it
/// is ([`status`], [`check`]).
pub fn headline(s: &SandboxStatus) -> String {
    let net = match s.net {
        Some(NetMode::Allowlist) => "network allowlist",
        _ if s.network => "network on",
        _ => "network off",
    };
    let kind = kind_name(s.kind);
    match s.state {
        SandboxState::Off => {
            "off · commands run unsandboxed ([sandbox] enabled = false in config.toml)".into()
        }
        SandboxState::Verified => format!("on · commands run inside {kind} · {net}"),
        SandboxState::Checking => {
            "on · not checked yet: the first command waits for the check".into()
        }
        SandboxState::Failed => format!(
            "on · commands are refused: the check failed ({})",
            failing(s)
        ),
        SandboxState::Unavailable => format!(
            "unavailable · commands run unsandboxed ({})",
            s.reason.as_deref().unwrap_or("no sandbox here")
        ),
    }
}

/// The sandbox's lines in `low doctor` and "Copy diagnostics": [`headline`] for `now`,
/// then what the check found (`check`, the status as if it were on: `now` itself when it
/// is on), where, the probes that failed, and what to do. `cfg` names the allowlist's
/// sets and domains.
pub fn describe(
    now: &SandboxStatus,
    check: &SandboxStatus,
    cfg: &crate::config::SandboxConfig,
) -> String {
    let mut out = format!("sandbox: {}\n", headline(now));
    let mut found = summary(check);
    if let Some(head) = found.strip_suffix("network allowlist") {
        found = format!(
            "{head}{}",
            low_view::words::fill(
                low_view::words::NETWORK_ALLOWLIST,
                &[
                    ("sets", &cfg.allow_sets.len().to_string()),
                    ("domains", &cfg.allow_domains.len().to_string()),
                ],
            )
        );
    }
    if now.state == SandboxState::Off && check.state == SandboxState::Checking {
        // Off, nothing checks it: only `low doctor` runs the check then.
        out.push_str("  check: not run yet (low doctor runs it)\n");
        return out;
    }
    if now.state == SandboxState::Off && check.state != SandboxState::Unavailable {
        found.push_str(" (as if it were on)");
    }
    out.push_str(&format!("  check: {found}\n"));
    if let Some(d) = &check.detail {
        out.push_str(&format!("  {d}\n"));
    }
    for p in check.probes.iter().filter(|p| !p.ok) {
        out.push_str(&format!(
            "  failed: {}{}\n",
            p.name,
            p.detail
                .as_deref()
                .map(|d| format!(" ({d})"))
                .unwrap_or_default()
        ));
    }
    if check.state != SandboxState::Verified
        && let Some(r) = &check.remedy
    {
        out.push_str(&format!("  {r}\n"));
    }
    out
}

/// The probe that failed and what it saw, else why the check failed.
fn failing(s: &SandboxStatus) -> String {
    s.probes
        .iter()
        .find(|p| !p.ok)
        .map(|p| match &p.detail {
            Some(d) => format!("{} ({d})", p.name),
            None => p.name.clone(),
        })
        .or_else(|| s.reason.clone())
        .unwrap_or_default()
}

/// The mechanism's name in `low doctor`: `seatbelt`, `bwrap`, `landlock`.
fn kind_name(k: SandboxKind) -> &'static str {
    match k {
        SandboxKind::Seatbelt => "seatbelt",
        SandboxKind::Bwrap => "bwrap",
        SandboxKind::Landlock => "landlock",
        SandboxKind::Restricted => "restricted",
        SandboxKind::None => "none",
    }
}

/// What the check found: `seatbelt · verified (13 probes) · network off`.
pub fn summary(s: &SandboxStatus) -> String {
    let kind = kind_name(s.kind);
    let net = match s.net {
        Some(NetMode::Allowlist) => "network allowlist",
        _ if s.network => "network on",
        _ => "network off",
    };
    let what = match s.state {
        SandboxState::Verified => format!("verified ({} probes)", s.probes.len()),
        SandboxState::Failed => format!("failed: {}", failing(s)),
        SandboxState::Checking => "checking".into(),
        SandboxState::Unavailable => {
            return format!("none ({})", s.reason.clone().unwrap_or_default());
        }
        SandboxState::Off => "off".into(),
    };
    let version = s
        .detail
        .as_deref()
        .and_then(|d| d.strip_prefix("bubblewrap "))
        .and_then(|d| d.split(' ').next())
        .filter(|v| v.chars().next().is_some_and(|c| c.is_ascii_digit()));
    match version {
        Some(v) => format!("{kind} {v} · {what} · {net}"),
        None => format!("{kind} · {what} · {net}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(tag: &str) -> Paths {
        let d = std::env::temp_dir().join(format!(
            "low-sandbox-{tag}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        Paths::from_env(|k| (k == "LOW_HOME").then(|| d.clone()), None)
    }

    /// The probe's side when this test binary is the helper.
    #[test]
    fn probe_entry() {
        if let Some(code) = shim_child().or_else(probe_child) {
            std::process::exit(if code == std::process::ExitCode::SUCCESS {
                0
            } else {
                1
            });
        }
    }

    #[test]
    fn off_runs_commands_as_before() {
        let paths = home("off");
        let cfg = Config::default();
        assert_eq!(status(&cfg, &paths).state, SandboxState::Off);
        assert!(!status(&cfg, &paths).auto);
        assert!(matches!(
            for_session(&cfg, &paths, Path::new("/p"), Path::new("/s"), &[]),
            Session::Off
        ));
        assert_eq!(auto_basis(&cfg, &paths, false), AutoBasis::None);
        assert_eq!(auto_basis(&cfg, &paths, true), AutoBasis::Flag);
        assert!(probe_child().is_none());
    }

    #[test]
    fn unchecked_waits_and_auto_is_not_offered() {
        if candidates().mechs.is_empty() {
            return;
        }
        let paths = home("unchecked");
        let mut cfg = Config::default();
        cfg.sandbox.enabled = true;
        let s = status(&cfg, &paths);
        assert_eq!((s.state, s.auto), (SandboxState::Checking, false));
        assert_eq!(auto_basis(&cfg, &paths, false), AutoBasis::None);
        // No runtime here, so nothing starts; the session's commands would wait.
        let dir = std::env::temp_dir();
        let Session::Wrapped(sb) = for_session(&cfg, &paths, &dir, &dir.join("s"), &[]) else {
            panic!("wrapped");
        };
        assert!(sb.command(OsStr::new("/bin/sh"), &[], &dir).is_err());
    }

    #[test]
    fn a_failed_check_refuses_commands_and_names_the_probe() {
        if candidates().mechs.is_empty() {
            return;
        }
        let paths = home("failed");
        let mut cfg = Config::default();
        cfg.sandbox.enabled = true;
        let c = candidates();
        let key = cache::key(&c.mechs, NetMode::Off, helper().as_ref(), None);
        let mut e = cache::Entry::new(&key);
        e.fail(
            Some(c.mechs[0].clone()),
            vec![ProbeResult {
                name: "network_refused".into(),
                ok: false,
                detail: Some("connected to 127.0.0.1".into()),
            }],
            "network_refused: connected to 127.0.0.1",
        );
        cache::save(&paths, &e);
        let s = status(&cfg, &paths);
        assert_eq!(s.state, SandboxState::Failed);
        assert!(summary(&s).contains("failed: network_refused (connected to 127.0.0.1)"));
        let Session::Refuse(why) = for_session(&cfg, &paths, Path::new("/p"), Path::new("/s"), &[])
        else {
            panic!("refused");
        };
        assert!(
            why.starts_with("The sandbox check failed (network_refused"),
            "{why}"
        );
        assert!(why.contains("Settings › Permissions"));
        assert_eq!(auto_basis(&cfg, &paths, false), AutoBasis::None);
    }

    #[test]
    fn a_verified_cache_offers_auto_and_wraps_without_spawning() {
        if candidates().mechs.is_empty() {
            return;
        }
        let paths = home("verified");
        let mut cfg = Config::default();
        cfg.sandbox.enabled = true;
        let c = candidates();
        let key = cache::key(&c.mechs, NetMode::Off, helper().as_ref(), None);
        let mut e = cache::Entry::new(&key);
        e.verify(c.mechs[0].clone(), vec![ProbeResult::default()]);
        cache::save(&paths, &e);
        let before = probe_runs();
        let s = status(&cfg, &paths);
        assert_eq!((s.state, s.auto), (SandboxState::Verified, true));
        assert_eq!(auto_basis(&cfg, &paths, false), AutoBasis::Sandbox);
        let dir = std::env::temp_dir();
        assert!(matches!(
            for_session(&cfg, &paths, &dir, &dir.join("s"), &[]),
            Session::Wrapped(_)
        ));
        assert_eq!(probe_runs(), before, "a cache hit starts nothing");
        // The network switch is part of the key: turning it on asks for a new check.
        cfg.sandbox.network = true;
        assert_eq!(status(&cfg, &paths).state, SandboxState::Checking);
    }

    #[test]
    fn each_session_reports_its_own_sandbox() {
        let paths = home("report");
        let dir = std::env::temp_dir();
        let id = format!("s-report-{}", fastrand::u32(..));
        let mut cfg = Config::default();
        // Opened with the sandbox off: off for its life, whatever Settings says later.
        let off = for_session(&cfg, &paths, &dir, &dir.join(&id), &[]);
        assert_eq!(session_report(&id), Some(SessionSandbox::default()));
        assert!(!off.report().on());
        assert_eq!(session_report("never-opened"), None);
        if candidates().mechs.is_empty() {
            return;
        }
        // Opened again with it on and verified, with the allowlist and always-ask.
        cfg.sandbox.enabled = true;
        cfg.sandbox.allowlist = true;
        cfg.sandbox.always_ask_to_leave = true;
        let c = candidates();
        let key = cache::key(&c.mechs, NetMode::Allowlist, helper().as_ref(), None);
        let mut e = cache::Entry::new(&key);
        e.verify(c.mechs[0].clone(), vec![ProbeResult::default()]);
        cache::save(&paths, &e);
        let on = for_session(&cfg, &paths, &dir, &dir.join(&id), &[]);
        let r = session_report(&id).unwrap();
        assert_eq!(
            (r.state, r.net, r.always_ask_to_leave),
            (SandboxState::Verified, NetMode::Allowlist, true)
        );
        assert!(r.on() && r.reason.is_none());
        // Its gate fails: the session says its commands are refused.
        let Session::Wrapped(sb) = &on else {
            panic!("wrapped")
        };
        sb.fail("the wrapper did not start (test)");
        let r = session_report(&id).unwrap();
        assert_eq!(r.state, SandboxState::Failed);
        assert!(r.reason.unwrap().contains("The sandbox check failed"));
        // Closed: nothing is kept alive, nothing said.
        drop(on);
        assert_eq!(session_report(&id), None);
    }

    #[test]
    fn the_session_policy_holds_the_roots_and_protects_low_and_git() {
        let d = std::env::temp_dir().join(format!("low-sb-policy-{}", fastrand::u32(..)));
        let project = d.join("project");
        std::fs::create_dir_all(project.join(".git/hooks")).unwrap();
        let extra = d.join("extra");
        std::fs::create_dir_all(&extra).unwrap();
        let session = d.join("session");
        let p = session_policy(
            &project,
            &session,
            &[extra.clone(), d.join("missing")],
            NetMode::Off,
        );
        let project = canonical(&project);
        assert_eq!(p.roots[0], project);
        assert_eq!(p.roots[1], canonical(&session));
        assert!(p.roots.contains(&canonical(&std::env::temp_dir())));
        assert!(p.roots.contains(&canonical(&extra)));
        assert!(!p.roots.iter().any(|r| r.ends_with("missing")));
        for ro in [".low", ".git/hooks", ".git/config"] {
            assert!(p.read_only.contains(&project.join(ro)), "{ro}");
        }
        for ro in ["snapshots", "agents", "spill", "procs.json"] {
            assert!(p.read_only.contains(&canonical(&session).join(ro)), "{ro}");
        }
        if let Some(h) = std::env::home_dir() {
            assert!(p.deny_read.contains(&canonical(&h.join(".ssh"))));
        }
        assert!(!p.network);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn tool_caches_go_to_the_project_unless_set() {
        let paths = home("caches");
        let a = command_cache(&paths, Path::new("/p/a"));
        assert!(a.starts_with(paths.cache.join("commands")));
        assert_eq!(a, command_cache(&paths, Path::new("/p/a")), "stable");
        assert_ne!(
            a,
            command_cache(&paths, Path::new("/p/b")),
            "one per project"
        );
        // Paths that read alike in the sessions' form still get folders of their own.
        let (dash, slash) = (
            cache_key(Path::new("/p/a-b")),
            cache_key(Path::new("/p/a/b")),
        );
        assert_ne!(dash, slash);
        assert!(dash.starts_with("-p-a-b-") && dash.len() == "-p-a-b-".len() + 12);
        let long = cache_key(&Path::new("/").join("x".repeat(400)));
        assert_eq!(long.len(), 120 + 1 + 12, "within a file name's limit");
        let all = env(&a, &|_| false);
        assert_eq!(
            all,
            [
                ("CLANG_MODULE_CACHE_PATH".into(), a.join("clang").into()),
                ("GOCACHE".into(), a.join("go-build").into())
            ]
        );
        let some = env(&a, &|k| k == "GOCACHE");
        assert_eq!(some.len(), 1, "the user's own setting wins");
    }

    #[test]
    fn hints_name_denials_only_on_failure() {
        let paths = home("hint");
        let sb = Sandbox {
            kind: SandboxKind::Seatbelt,
            policy: Policy::default(),
            cache: None,
            gate: Arc::new(Gate {
                state: Mutex::new(GateState::Unknown),
                run: tokio::sync::Mutex::new(()),
                checking: AtomicBool::new(false),
            }),
            input: CheckInput {
                paths,
                net: NetMode::Off,
                key: String::new(),
            },
            prepared: Mutex::new(None),
            proxy: Arc::new(Proxy::new()),
        };
        assert_eq!(
            sb.hint("touch: /x: Operation not permitted", Some(1)),
            Some(HINT)
        );
        assert_eq!(sb.hint("Operation not permitted", Some(0)), None);
        assert_eq!(sb.hint("error[E0308]: mismatched types", Some(101)), None);
        assert_eq!(
            sb.hint(
                "sandbox-exec: sandbox_apply: Operation not permitted",
                Some(71)
            ),
            Some(NESTED_HINT)
        );
        assert!(sb.wrapper_failed(
            "sandbox-exec: sandbox_apply: Operation not permitted\n",
            Some(71)
        ));
        assert!(!sb.wrapper_failed(
            "building…\nsandbox-exec: sandbox_apply: Operation not permitted",
            Some(71)
        ));
        assert!(!sb.wrapper_failed("sandbox-exec: x", Some(1)));
    }

    #[test]
    fn the_allowlist_is_held_by_seatbelt_and_bubblewrap_and_refused_elsewhere() {
        let landlock = Mech::Landlock { abi: 4 };
        assert_eq!(
            holds_allowlist(&landlock, NetMode::Allowlist),
            Err(ALLOWLIST_LANDLOCK)
        );
        assert_eq!(
            holds_allowlist(&Mech::Restricted, NetMode::Allowlist),
            Err(ALLOWLIST_WINDOWS)
        );
        assert!(holds_allowlist(&landlock, NetMode::Off).is_ok());
        assert!(holds_allowlist(&Mech::Seatbelt, NetMode::Allowlist).is_ok());
        let p = Policy {
            net: NetMode::Allowlist,
            ..Default::default()
        };
        assert!(
            Prepared::with_proxy(&Mech::Seatbelt, &p, None).is_err(),
            "not before the proxy started"
        );
        let ep = Endpoint {
            port: 4100,
            socket: None,
        };
        let Ok(Prepared::Seatbelt { params, .. }) =
            Prepared::with_proxy(&Mech::Seatbelt, &p, Some(&ep))
        else {
            panic!("seatbelt");
        };
        assert!(params.contains(&("PROXY_PORT".into(), "4100".into())));
        let bw = Mech::Bwrap {
            path: "/usr/bin/bwrap".into(),
            version: None,
            disable_userns: false,
        };
        assert!(
            Prepared::with_proxy(&bw, &p, Some(&ep)).is_err(),
            "bubblewrap needs the socket"
        );
        let ep = Endpoint {
            port: 4100,
            socket: Some("/c/proxy.sock".into()),
        };
        let prepared = Prepared::with_proxy(&bw, &p, Some(&ep)).unwrap();
        let c = prepared.command(
            OsStr::new("/bin/sh"),
            &[OsStr::new("-c"), OsStr::new("curl x")],
            Path::new("/p"),
        );
        let args: Vec<String> = c
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let after = args.iter().position(|a| a == "--").unwrap() + 1;
        assert_eq!(
            Path::new(&args[after]),
            helper().unwrap().program,
            "LOW first, as the relay"
        );
        assert!(!args.iter().any(|a| a == "--share-net"));
        let spec = c
            .get_envs()
            .find(|(k, _)| *k == netshim::ENV)
            .and_then(|(_, v)| v)
            .map(|v| v.to_string_lossy().into_owned())
            .unwrap();
        let spec: netshim::Spec = serde_json::from_str(&spec).unwrap();
        assert_eq!(
            (spec.port, spec.socket.to_str()),
            (4100, Some("/c/proxy.sock"))
        );
        assert_eq!(spec.argv, ["/bin/sh", "-c", "curl x"]);
    }

    #[test]
    fn in_allowlist_mode_a_direct_attempt_is_named() {
        let sb = Sandbox {
            kind: SandboxKind::Seatbelt,
            policy: Policy {
                net: NetMode::Allowlist,
                ..Default::default()
            },
            cache: None,
            gate: Arc::new(Gate {
                state: Mutex::new(GateState::Unknown),
                run: tokio::sync::Mutex::new(()),
                checking: AtomicBool::new(false),
            }),
            input: CheckInput {
                paths: home("hint-allow"),
                net: NetMode::Allowlist,
                key: String::new(),
            },
            prepared: Mutex::new(None),
            proxy: Arc::new(Proxy::allowlist(Default::default())),
        };
        assert_eq!(
            sb.hint("curl: (6) Could not resolve host: example.com", Some(6)),
            Some(ALLOWLIST_HINT)
        );
        assert_eq!(
            sb.hint("touch: /x: Read-only file system", Some(1)),
            Some(HINT)
        );
        assert!(sb.foreground("c1", "bash curl").is_some());
        assert!(sb.proxy().endpoint().is_none(), "nothing listens yet");
    }

    #[test]
    fn summaries_read_as_doctor_prints_them() {
        let mut s = SandboxStatus {
            kind: SandboxKind::Seatbelt,
            state: SandboxState::Verified,
            probes: vec![
                ProbeResult {
                    ok: true,
                    ..Default::default()
                };
                13
            ],
            ..Default::default()
        };
        assert_eq!(summary(&s), "seatbelt · verified (13 probes) · network off");
        s.kind = SandboxKind::Bwrap;
        s.state = SandboxState::Failed;
        s.detail = Some("bubblewrap 0.9.0 · /usr/bin/bwrap".into());
        s.probes[3] = ProbeResult {
            name: "network_refused".into(),
            ok: false,
            detail: Some("connected to 127.0.0.1".into()),
        };
        assert_eq!(
            summary(&s),
            "bwrap 0.9.0 · failed: network_refused (connected to 127.0.0.1) · network off"
        );
        s.kind = SandboxKind::None;
        s.state = SandboxState::Unavailable;
        s.reason = Some("bubblewrap not found; Landlock ABI 0".into());
        assert_eq!(summary(&s), "none (bubblewrap not found; Landlock ABI 0)");
        s.kind = SandboxKind::Seatbelt;
        s.state = SandboxState::Verified;
        s.detail = None;
        s.net = Some(NetMode::Allowlist);
        assert_eq!(
            summary(&s),
            "seatbelt · verified (13 probes) · network allowlist"
        );
    }

    #[test]
    fn doctor_says_first_whether_commands_run_inside() {
        let verified = SandboxStatus {
            kind: SandboxKind::Seatbelt,
            state: SandboxState::Verified,
            enabled: true,
            net: Some(NetMode::Off),
            probes: vec![
                ProbeResult {
                    ok: true,
                    ..Default::default()
                };
                14
            ],
            detail: Some("macOS 27.2 · /usr/bin/sandbox-exec".into()),
            ..Default::default()
        };
        let cfg = crate::config::SandboxConfig::default();
        assert_eq!(
            describe(&verified, &verified, &cfg),
            "sandbox: on · commands run inside seatbelt · network off\n  check: seatbelt · \
             verified (14 probes) · network off\n  macOS 27.2 · /usr/bin/sandbox-exec\n"
        );
        let off = SandboxStatus::default();
        let lines = describe(&off, &verified, &cfg);
        assert!(lines.starts_with(
            "sandbox: off · commands run unsandboxed ([sandbox] enabled = false in config.toml)\n  \
             check: seatbelt · verified (14 probes) · network off (as if it were on)\n"
        ));
        let none = SandboxStatus {
            state: SandboxState::Unavailable,
            enabled: true,
            reason: Some("LOW_SANDBOX_MECHANISM is set to none".into()),
            remedy: Some("Commands run unsandboxed.".into()),
            ..Default::default()
        };
        assert_eq!(
            describe(&none, &none, &cfg),
            "sandbox: unavailable · commands run unsandboxed (LOW_SANDBOX_MECHANISM is set to \
             none)\n  check: none (LOW_SANDBOX_MECHANISM is set to none)\n  Commands run \
             unsandboxed.\n"
        );
        let mut failed = verified.clone();
        failed.state = SandboxState::Failed;
        failed.probes[3] = ProbeResult {
            name: "network_refused".into(),
            ok: false,
            detail: Some("connected".into()),
        };
        assert!(
            describe(&failed, &failed, &cfg).starts_with(
                "sandbox: on · commands are refused: the check failed (network_refused \
                 (connected))\n"
            ),
            "{}",
            describe(&failed, &failed, &cfg)
        );
        let mut allow = verified.clone();
        allow.net = Some(NetMode::Allowlist);
        let sets = crate::config::SandboxConfig {
            allow_sets: vec!["rust".into(), "npm".into()],
            allow_domains: vec!["a.example".into(), "b.example".into(), "c.example".into()],
            ..Default::default()
        };
        assert!(describe(&allow, &allow, &sets).contains(
            "  check: seatbelt · verified (14 probes) · network allowlist (2 sets, 3 domains)\n"
        ));
        let mut checking = verified.clone();
        checking.state = SandboxState::Checking;
        assert!(headline(&checking).starts_with("on · not checked yet"));
        assert!(
            describe(&off, &checking, &cfg)
                .ends_with("  check: not run yet (low doctor runs it)\n")
        );
    }

    /// A test's hole reaches every mechanism through the policy it is built from: bwrap's
    /// arguments (checked here on any system) and Landlock's ruleset lose the same rule
    /// Seatbelt's profile does.
    #[test]
    fn a_test_hole_opens_the_policy_for_every_mechanism() {
        let policy = Policy {
            roots: vec!["/p".into(), "/s".into()],
            read_only: vec!["/p/.low".into()],
            deny_read: vec!["/home/me/.ssh".into()],
            network: false,
            net: NetMode::Off,
        };
        assert_eq!(with_hole(&policy, None), policy);
        assert_eq!(with_hole(&policy, Some("write_outside_refused")), policy);
        assert!(with_hole(&policy, Some("read_denied")).deny_read.is_empty());
        assert!(
            with_hole(&policy, Some("protected_refused"))
                .read_only
                .is_empty()
        );
        assert!(with_hole(&policy, Some("network_refused")).network);
        let bwrap = |hole| {
            let args = bwrap::args(&with_hole(&policy, hole), false, &|_| Some(true));
            args.iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let tight = bwrap(None);
        assert!(tight.contains("--tmpfs /home/me/.ssh") && tight.contains("--ro-bind /p/.low"));
        assert!(!tight.contains("--share-net"));
        assert!(!bwrap(Some("read_denied")).contains(".ssh"));
        assert!(!bwrap(Some("protected_refused")).contains(".low"));
        assert!(bwrap(Some("network_refused")).contains("--share-net"));
        let seatbelt = |hole| seatbelt::profile(&with_hole(&policy, hole)).0;
        assert!(seatbelt(None).contains("(deny file-read*"));
        assert!(!seatbelt(Some("read_denied")).contains("(deny file-read*"));
        assert!(!seatbelt(Some("protected_refused")).contains("RO_0"));
        assert!(seatbelt(Some("network_refused")).contains("(allow network*)"));
    }
}
