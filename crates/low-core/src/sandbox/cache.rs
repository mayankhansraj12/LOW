//! `<cache>/sandbox-probe.json`: what the last checks found, by check key. The key holds
//! everything that could change the answer (plan 4.4): LOW's version, the mechanisms and
//! their programs, the OS build, the probe helper, the profile templates and the network
//! switch. Reading it spawns nothing.

use super::{GateState, Helper, Mech};
use crate::config::Paths;
use low_types::{NetMode, ProbeResult, SandboxState, SandboxStatus};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Entries kept: a few programs (terminal, app) and both network settings.
const KEEP: usize = 8;

/// A cache older than this is checked again in the background.
const STALE_SECS: i64 = 7 * 24 * 3600;

/// One check's answer.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub key: String,
    /// When it was checked, seconds since 1970.
    pub at: i64,
    /// The mechanism checked (the one that passed, or the first that failed).
    #[serde(default)]
    pub mech: Option<Mech>,
    pub status: SandboxStatus,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn local_time() -> String {
    jiff::ZonedDateTime::now()
        .strftime("%Y-%m-%d %H:%M")
        .to_string()
}

impl Entry {
    pub fn new(key: &str) -> Entry {
        Entry {
            key: key.to_string(),
            at: now(),
            mech: None,
            status: SandboxStatus::default(),
        }
    }

    pub fn verify(&mut self, mech: Mech, probes: Vec<ProbeResult>) {
        self.status = SandboxStatus {
            kind: mech.kind(),
            state: SandboxState::Verified,
            detail: Some(mech.detail()),
            checked: Some(local_time()),
            probes,
            ..Default::default()
        };
        self.mech = Some(mech);
    }

    /// `failing` names the probe and what it saw (`network_refused: connected to …`).
    pub fn fail(&mut self, mech: Option<Mech>, probes: Vec<ProbeResult>, failing: &str) {
        let remedy = match &mech {
            Some(Mech::Bwrap { .. }) => super::bwrap::remedy(),
            _ => None,
        };
        self.status = SandboxStatus {
            kind: mech.as_ref().map(Mech::kind).unwrap_or_default(),
            state: SandboxState::Failed,
            reason: Some(format!("The check failed: {failing}.")),
            remedy: Some(remedy.unwrap_or_else(|| {
                "Commands are not run. Turn the sandbox off in Settings › Permissions, or see \
                 low doctor."
                    .into()
            })),
            detail: mech.as_ref().map(Mech::detail),
            checked: Some(local_time()),
            probes,
            ..Default::default()
        };
        self.mech = mech;
    }

    pub fn unavailable(&mut self, why: &str) {
        let remedy = if cfg!(target_os = "linux") {
            "Install bubblewrap (apt install bubblewrap). Until then commands run unsandboxed; \
             auto mode needs --dangerously-auto."
        } else {
            "Commands run unsandboxed; auto mode needs --dangerously-auto."
        };
        self.status = SandboxStatus {
            state: SandboxState::Unavailable,
            reason: Some(why.to_string()),
            remedy: Some(remedy.into()),
            ..Default::default()
        };
    }

    pub fn gate_state(&self) -> GateState {
        match (self.status.state, &self.mech) {
            (SandboxState::Verified, Some(m)) => GateState::Verified(m.clone()),
            (SandboxState::Unavailable, _) => GateState::Unavailable,
            (SandboxState::Failed, _) => GateState::Failed(
                self.status
                    .probes
                    .iter()
                    .find(|p| !p.ok)
                    .map(|p| match p.detail.as_deref().filter(|d| !d.is_empty()) {
                        // What it saw, as the summary says it: "allowlist (The allowlist
                        // needs bubblewrap.)".
                        Some(d) => format!("{} ({d})", p.name),
                        None => p.name.clone(),
                    })
                    .or_else(|| {
                        self.status.reason.as_ref().map(|r| {
                            r.trim_start_matches("The check failed: ")
                                .trim_end_matches('.')
                                .to_string()
                        })
                    })
                    .unwrap_or_else(|| "runs".into()),
            ),
            _ => GateState::Unknown,
        }
    }

    pub fn stale(&self) -> bool {
        now() - self.at > STALE_SECS
    }
}

fn file(paths: &Paths) -> PathBuf {
    paths.cache.join("sandbox-probe.json")
}

fn read_all(paths: &Paths) -> Vec<Entry> {
    std::fs::read_to_string(file(paths))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn write_all(paths: &Paths, entries: &[Entry]) {
    let f = file(paths);
    if let Some(dir) = f.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(entries) {
        let tmp = f.with_extension(format!("json.{}", std::process::id()));
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &f);
        }
    }
}

pub(crate) fn load(paths: &Paths, key: &str) -> Option<Entry> {
    read_all(paths).into_iter().find(|e| e.key == key)
}

pub(crate) fn save(paths: &Paths, entry: &Entry) {
    let mut all = read_all(paths);
    all.retain(|e| e.key != entry.key);
    all.insert(0, entry.clone());
    all.truncate(KEEP);
    write_all(paths, &all);
}

pub(crate) fn remove(paths: &Paths, key: &str) {
    let mut all = read_all(paths);
    let before = all.len();
    all.retain(|e| e.key != key);
    if all.len() != before {
        write_all(paths, &all);
    }
}

/// A file's path, modification time and size, as a key part.
fn stamp(p: &Path) -> String {
    match std::fs::metadata(p) {
        Ok(m) => {
            let mtime = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            format!("{}@{mtime}+{}", p.display(), m.len())
        }
        Err(_) => format!("{}@missing", p.display()),
    }
}

/// FNV-1a: a stable hash of the templates, for the key.
fn fnv(text: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// The macOS version (`26.1`), or the Linux kernel release.
pub(crate) fn os_version() -> Option<String> {
    #[cfg(target_os = "macos")]
    return sysctl("kern.osproductversion");
    #[cfg(target_os = "linux")]
    return std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .ok()
        .map(|s| s.trim().to_string());
    #[allow(unreachable_code)]
    None
}

/// The OS build: `kern.osversion` on macOS, the kernel release on Linux.
fn os_build() -> String {
    #[cfg(target_os = "macos")]
    return sysctl("kern.osversion").unwrap_or_default();
    #[allow(unreachable_code)]
    os_version().unwrap_or_default()
}

#[cfg(target_os = "macos")]
fn sysctl(name: &str) -> Option<String> {
    let cname = std::ffi::CString::new(name).ok()?;
    let mut buf = [0u8; 256];
    let mut len = buf.len();
    // SAFETY: the buffer and its length are ours; sysctlbyname writes at most `len` bytes.
    let r = unsafe {
        libc::sysctlbyname(
            cname.as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if r != 0 {
        return None;
    }
    let s = &buf[..len.min(buf.len())];
    let s = s.split(|b| *b == 0).next().unwrap_or(s);
    Some(String::from_utf8_lossy(s).into_owned())
}

/// The check key (plan 4.4). `loosen` is a test's deliberate hole. The network part reads
/// `network false` and `network true` as before the allowlist, so a cached check holds.
pub(crate) fn key(
    mechs: &[Mech],
    net: NetMode,
    helper: Option<&Helper>,
    loosen: Option<&str>,
) -> String {
    let mut parts = vec![
        format!("low {}", env!("CARGO_PKG_VERSION")),
        format!("os {}", os_build()),
        format!(
            "templates {:016x}",
            fnv(&format!(
                "{}{}{}",
                super::seatbelt::TEMPLATE,
                super::bwrap::TEMPLATE,
                super::probe::BATTERY
            ))
        ),
        match net {
            NetMode::Allowlist => "network allowlist".to_string(),
            m => format!("network {}", m.direct()),
        },
    ];
    for m in mechs {
        parts.push(match m {
            Mech::Seatbelt => format!(
                "seatbelt {}",
                stamp(Path::new(super::seatbelt::SANDBOX_EXEC))
            ),
            Mech::Bwrap { path, .. } => format!("bwrap {}", stamp(path)),
            Mech::Landlock { abi } => format!("landlock {abi}"),
            Mech::Restricted => "restricted".to_string(),
        });
    }
    if let Some(h) = helper {
        parts.push(format!("helper {}", stamp(&h.program)));
    }
    if let Some(l) = loosen {
        parts.push(format!("loosened {l}"));
    }
    parts.join(" | ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(tag: &str) -> Paths {
        let d = std::env::temp_dir().join(format!("low-sbcache-{tag}-{}", fastrand::u32(..)));
        Paths::from_env(|k| (k == "LOW_HOME").then(|| d.clone()), None)
    }

    #[test]
    fn entries_round_trip_by_key_and_are_capped() {
        let p = paths("round");
        let mut e = Entry::new("a");
        e.verify(Mech::Landlock { abi: 4 }, Vec::new());
        save(&p, &e);
        assert_eq!(
            load(&p, "a").unwrap().gate_state(),
            GateState::Verified(Mech::Landlock { abi: 4 })
        );
        assert!(load(&p, "b").is_none());
        for i in 0..20 {
            save(&p, &Entry::new(&format!("k{i}")));
        }
        assert_eq!(read_all(&p).len(), KEEP);
        assert!(load(&p, "a").is_none(), "the oldest went");
        save(&p, &e);
        remove(&p, "a");
        assert!(load(&p, "a").is_none());
        assert!(!Entry::new("x").stale());
    }

    #[test]
    fn a_failed_entry_names_its_probe() {
        let mut e = Entry::new("k");
        e.fail(
            Some(Mech::Seatbelt),
            vec![
                ProbeResult {
                    name: "runs".into(),
                    ok: true,
                    detail: None,
                },
                ProbeResult {
                    name: "read_denied".into(),
                    ok: false,
                    detail: Some("read it".into()),
                },
            ],
            "read_denied: read it",
        );
        assert_eq!(
            e.gate_state(),
            GateState::Failed("read_denied (read it)".into())
        );
        assert_eq!(
            e.status.reason.as_deref(),
            Some("The check failed: read_denied: read it.")
        );
    }

    #[test]
    fn the_key_changes_with_what_could_change_the_answer() {
        let dir = std::env::temp_dir().join(format!("low-sbkey-{}", fastrand::u32(..)));
        std::fs::create_dir_all(&dir).unwrap();
        let bwrap = dir.join("bwrap");
        std::fs::write(&bwrap, "v1").unwrap();
        let m = [Mech::Bwrap {
            path: bwrap.clone(),
            version: None,
            disable_userns: false,
        }];
        let k = key(&m, NetMode::Off, None, None);
        assert_eq!(k, key(&m, NetMode::Off, None, None));
        assert!(k.contains("network false"), "as before the allowlist: {k}");
        assert_ne!(k, key(&m, NetMode::On, None, None), "network");
        assert_ne!(
            key(&m, NetMode::On, None, None),
            key(&m, NetMode::Allowlist, None, None),
            "the allowlist"
        );
        assert_ne!(
            k,
            key(&m, NetMode::Off, None, Some("network_refused")),
            "a loosened profile"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&bwrap, "v2 longer").unwrap();
        assert_ne!(
            k,
            key(&m, NetMode::Off, None, None),
            "bwrap's mtime and size"
        );
        let h = Helper {
            program: bwrap.clone(),
            args: Vec::new(),
        };
        assert!(key(&m, NetMode::Off, Some(&h), None).contains("helper"));
        assert!(k.contains(&format!("low {}", env!("CARGO_PKG_VERSION"))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
