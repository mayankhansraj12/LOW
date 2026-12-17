//! macOS: a Seatbelt (SBPL) profile run with `/usr/bin/sandbox-exec -p <profile> -D …`.
//!
//! The profile is made per session and passed inline, never written to a file: the session
//! folder is writable, so a file there could be rewritten. Every path is a `-D` parameter
//! (canonical), never pasted into the profile text.
//!
//! SBPL is not documented for third parties; every rule here was checked on macOS 27.2
//! (docs/sandbox.md), and the probe battery checks it again on every new OS build. The
//! `mach-lookup` list started from nothing and holds only what the commands of plan 4.9
//! needed, found with `log stream --predicate 'sender == "Sandbox"'`.

use super::Policy;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

pub(crate) const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

/// The fixed part of the profile. Later rules win, so the denials come after the grants
/// they cut into.
pub(crate) const TEMPLATE: &str = r#"(version 1)
(deny default)
(allow process-fork)
(allow process-exec)
(allow signal (target same-sandbox))
(allow process-info* (target same-sandbox))
(allow sysctl-read)
(allow system-info)
(allow ipc-posix-sem)
(allow ipc-posix-shm-read-data (ipc-posix-name "apple.shm.notification_center"))
(allow mach-lookup
  (global-name "com.apple.system.opendirectoryd.libinfo")
  (global-name "com.apple.system.opendirectoryd.membership")
  (global-name "com.apple.bsd.dirhelper")
  (global-name "com.apple.system.notification_center")
  (global-name "com.apple.logd")
  (global-name "com.apple.diagnosticd"))
(allow file-read*)
(allow file-write*
  (literal "/dev/null")
  (literal "/dev/zero")
  (literal "/dev/tty")
  (literal "/dev/dtracehelper")
  (literal "/dev/stdout")
  (literal "/dev/stderr")
  (subpath "/dev/fd"))
(allow file-ioctl (literal "/dev/null") (literal "/dev/dtracehelper"))
"#;

/// Added with `[sandbox] network = true`: sockets, name lookup and certificate checks.
const NETWORK: &str = r#"(allow network*)
(allow system-socket)
(allow mach-lookup
  (global-name "com.apple.SystemConfiguration.configd")
  (global-name "com.apple.SystemConfiguration.DNSConfiguration")
  (global-name "com.apple.dnssd.service")
  (global-name "com.apple.networkd")
  (global-name "com.apple.trustd")
  (global-name "com.apple.trustd.agent")
  (global-name "com.apple.TrustEvaluationAgent"))
"#;

/// Added with `[sandbox] network = "allowlist"`: an outgoing connection only to LOW's
/// proxy on `localhost:<PROXY_PORT>` (a parameter, so the profile text stays the same for
/// every session), and the certificate checks of the TLS a command speaks through it. No
/// name lookup: only the proxy resolves names, and UDP, other ports and other hosts are
/// refused.
const ALLOWLIST: &str = r#"(allow network-outbound
  (remote ip (string-append "localhost:" (param "PROXY_PORT"))))
(allow mach-lookup
  (global-name "com.apple.trustd")
  (global-name "com.apple.trustd.agent")
  (global-name "com.apple.TrustEvaluationAgent"))
"#;

/// The parameter that names the proxy's port in [`ALLOWLIST`].
pub(crate) const PROXY_PORT: &str = "PROXY_PORT";

/// The profile for `policy`, and its parameters (`ROOT_0=/Users/me/project`, …). In
/// allowlist mode the caller adds [`PROXY_PORT`] (`Prepared`).
pub(crate) fn profile(policy: &Policy) -> (String, Vec<(String, PathBuf)>) {
    let mut text = TEMPLATE.to_string();
    let mut params: Vec<(String, PathBuf)> = Vec::new();
    let mut group =
        |text: &mut String, rule: &str, filter: &str, prefix: &str, paths: &[PathBuf]| {
            if paths.is_empty() {
                return;
            }
            text.push_str(rule);
            for (i, p) in paths.iter().enumerate() {
                let name = format!("{prefix}_{i}");
                text.push_str(&format!("\n  ({filter} (param \"{name}\"))"));
                params.push((name, p.clone()));
            }
            text.push_str(")\n");
        };
    group(
        &mut text,
        "(deny file-read*",
        "subpath",
        "DENY_READ",
        &policy.deny_read,
    );
    group(
        &mut text,
        "(allow file-write*",
        "subpath",
        "ROOT",
        &policy.roots,
    );
    // The protected folders, and the folders above them as entries, as far up as a root
    // holds them: none can be renamed away and a forged copy put in its place.
    group(
        &mut text,
        "(deny file-write*",
        "subpath",
        "RO",
        &policy.read_only,
    );
    let above = above(policy);
    group(&mut text, "(deny file-write*", "literal", "RO_DIR", &above);
    // The test hole a policy cannot hold (`super::with_hole` makes the others).
    if super::loosened() == Some("write_outside_refused") {
        text.push_str("(allow file-write*)\n");
    }
    if policy.network {
        text.push_str(NETWORK);
    } else if policy.net == low_types::NetMode::Allowlist {
        text.push_str(ALLOWLIST);
    }
    (text, params)
}

/// The folders above each protected path that a command could rename: every one inside a
/// root, the root itself included, and on up while another root holds it (a session's
/// folder in the temporary folder, a project in an added folder). Renaming one of them and
/// putting a forged copy where it was would replace the protected path, since a rename
/// needs only the right to write the names. Writing inside them is still allowed: an entry
/// denies only the folder itself.
fn above(policy: &Policy) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for ro in &policy.read_only {
        for a in ro.ancestors().skip(1) {
            if !policy.roots.iter().any(|r| a.starts_with(r)) {
                break;
            }
            if !out.iter().any(|o| o == a) {
                out.push(a.to_path_buf());
            }
        }
    }
    out
}

/// `sandbox-exec`'s arguments: `-p <profile> -D K=V … -- program args`.
pub(crate) fn argv(
    profile: &str,
    params: &[(String, PathBuf)],
    program: &OsStr,
    args: &[&OsStr],
) -> Vec<OsString> {
    let mut v: Vec<OsString> = vec!["-p".into(), profile.into()];
    for (k, p) in params {
        v.push("-D".into());
        let mut kv = OsString::from(format!("{k}="));
        kv.push(p.as_os_str());
        v.push(kv);
    }
    v.push("--".into());
    v.push(program.to_os_string());
    v.extend(args.iter().map(|a| a.to_os_string()));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> Policy {
        Policy {
            roots: vec!["/Users/me/p".into(), "/private/tmp".into()],
            read_only: vec![
                "/Users/me/p/.low".into(),
                "/Users/me/p/.git/hooks".into(),
                "/Users/me/p/.git/config".into(),
            ],
            deny_read: vec!["/Users/me/.ssh".into()],
            network: false,
            net: low_types::NetMode::Off,
        }
    }

    #[test]
    fn paths_are_parameters_never_profile_text() {
        let (text, params) = profile(&policy());
        assert!(!text.contains("/Users/me"), "{text}");
        assert!(text.starts_with("(version 1)\n(deny default)"));
        assert!(text.contains("(subpath (param \"ROOT_0\"))"));
        assert!(text.contains("(literal (param \"RO_DIR_0\"))"));
        assert!(!text.contains("network*"));
        let get = |k: &str| params.iter().find(|(n, _)| n == k).map(|(_, p)| p.clone());
        assert_eq!(get("ROOT_0"), Some("/Users/me/p".into()));
        assert_eq!(get("RO_1"), Some("/Users/me/p/.git/hooks".into()));
        assert_eq!(
            get("RO_DIR_0"),
            Some("/Users/me/p".into()),
            "the root itself"
        );
        assert_eq!(get("RO_DIR_1"), Some("/Users/me/p/.git".into()));
        assert_eq!(get("RO_DIR_2"), None, "nothing above the root");
        assert_eq!(get("DENY_READ_0"), Some("/Users/me/.ssh".into()));
        // The read denials come after the grant of every read, the protected folders
        // after the grant of the roots.
        let at = |s: &str| text.find(s).unwrap();
        assert!(at("(allow file-read*)") < at("(deny file-read*"));
        assert!(at("(param \"ROOT_0\")") < at("(param \"RO_0\")"));
        for absent in [
            "appleevent-send",
            "pseudo-tty",
            "com.apple.SecurityServer",
            "launchservicesd",
        ] {
            assert!(!text.contains(absent), "{absent}");
        }
    }

    /// A root inside another root: the folders up to the outer one can be renamed too.
    #[test]
    fn the_folders_above_a_protected_path_stay_while_a_root_holds_them() {
        let p = Policy {
            roots: vec![
                "/private/tmp/w/team/p".into(),
                "/private/tmp/low/sessions/p/s1".into(),
                "/private/tmp".into(),
                "/Users/me/other".into(),
            ],
            read_only: vec![
                "/private/tmp/w/team/p/.git/hooks".into(),
                "/private/tmp/low/sessions/p/s1/procs.json".into(),
            ],
            deny_read: vec![],
            network: false,
            net: low_types::NetMode::Off,
        };
        let got = above(&p);
        let want: Vec<PathBuf> = [
            "/private/tmp/w/team/p/.git",
            "/private/tmp/w/team/p",
            "/private/tmp/w/team",
            "/private/tmp/w",
            "/private/tmp",
            "/private/tmp/low/sessions/p/s1",
            "/private/tmp/low/sessions/p",
            "/private/tmp/low/sessions",
            "/private/tmp/low",
        ]
        .map(PathBuf::from)
        .to_vec();
        assert_eq!(got, want);
    }

    #[test]
    fn the_network_is_added_only_when_on() {
        let mut p = policy();
        p.network = true;
        let (text, _) = profile(&p);
        assert!(text.contains("(allow network*)") && text.contains("(allow system-socket)"));
    }

    #[test]
    fn the_allowlist_reaches_only_the_proxys_port() {
        let mut p = policy();
        p.net = low_types::NetMode::Allowlist;
        let (text, _) = profile(&p);
        assert!(text.contains("(remote ip (string-append \"localhost:\" (param \"PROXY_PORT\")))"));
        assert!(text.contains("com.apple.trustd"));
        for absent in [
            "(allow network*)",
            "system-socket",
            "dnssd",
            "DNSConfiguration",
        ] {
            assert!(!text.contains(absent), "{absent}");
        }
        // The network on wins over the allowlist's rule.
        p.network = true;
        p.net = low_types::NetMode::On;
        assert!(!profile(&p).0.contains("PROXY_PORT"));
    }

    #[test]
    fn argv_ends_with_the_command() {
        let (text, params) = profile(&policy());
        let v = argv(
            &text,
            &params,
            OsStr::new("/bin/bash"),
            &[OsStr::new("-c"), OsStr::new("ls")],
        );
        assert_eq!(v[0], "-p");
        assert_eq!(v[2], "-D");
        assert_eq!(v[3], "DENY_READ_0=/Users/me/.ssh");
        let n = v.len();
        assert_eq!(&v[n - 4..], ["--", "/bin/bash", "-c", "ls"]);
    }
}
