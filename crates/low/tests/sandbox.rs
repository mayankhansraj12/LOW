//! The OS sandbox with `low` itself as the probe's helper (plan 4.4): `low doctor` runs the
//! battery and prints the kind, state and remedy. Skipped where this computer has no
//! mechanism, unless `LOW_SANDBOX_REQUIRE=1` (CI).

use std::path::PathBuf;
use std::process::Command;

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn home(tag: &str, config: &str) -> Home {
    let root = std::env::temp_dir().join(format!("low-sb-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("config")).unwrap();
    std::fs::write(root.join("config/config.toml"), config).unwrap();
    Home(root)
}

fn low(h: &Home, args: &[&str]) -> (String, i32) {
    let out = Command::new(env!("CARGO_BIN_EXE_low"))
        .args(args)
        .env("LOW_HOME", &h.0)
        .env("LOW_KEYCHAIN", "off")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("OPENAI_API_KEY")
        .env_remove("OPENROUTER_API_KEY")
        .current_dir(&h.0)
        .output()
        .unwrap();
    let mut s = String::from_utf8_lossy(&out.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&out.stderr));
    (s, out.status.code().unwrap_or(-1))
}

fn sandbox_lines(out: &str) -> Vec<&str> {
    out.lines()
        .skip_while(|l| !l.starts_with("sandbox: "))
        .take_while(|l| !l.starts_with("mcp:"))
        .collect()
}

#[test]
fn doctor_runs_the_battery_with_low_as_the_probe() {
    for (config, network, off) in [
        ("[sandbox]\nenabled = true\n", "network off", false),
        (
            "[sandbox]\nenabled = true\nnetwork = true\n",
            "network on",
            false,
        ),
        ("", "network off", true),
    ] {
        let h = home("doctor", config);
        let (out, code) = low(&h, &["doctor"]);
        assert_eq!(code, 0, "{out}");
        let lines = sandbox_lines(&out);
        println!("{}", lines.join("\n"));
        let first = *lines.first().expect("a sandbox line");
        if first.starts_with("sandbox: none (") {
            assert!(
                std::env::var("LOW_SANDBOX_REQUIRE").is_err(),
                "a sandbox is required here: {out}"
            );
            assert!(
                lines.iter().any(|l| l.contains("unsandboxed")),
                "the remedy: {out}"
            );
            return;
        }
        let kind = if cfg!(target_os = "macos") {
            "seatbelt"
        } else if first.starts_with("sandbox: landlock") {
            "landlock"
        } else {
            "bwrap"
        };
        assert!(first.starts_with(&format!("sandbox: {kind}")), "{first}");
        assert!(first.contains("· verified ("), "{out}");
        assert!(first.contains(network), "{first}");
        assert_eq!(first.contains("off in config.toml"), off, "{first}");
        assert!(!lines.iter().any(|l| l.contains("failed:")), "{out}");
        assert!(
            h.0.join("cache/sandbox-probe.json").exists(),
            "the check is cached"
        );
        // The scratch layout is gone.
        let left = std::fs::read_dir(h.0.join("cache"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("sandbox-probe-")
            })
            .count();
        assert_eq!(left, 0);
    }
}

#[test]
fn a_bad_probe_spec_exits_at_once() {
    let h = home("spec", "");
    let out = Command::new(env!("CARGO_BIN_EXE_low"))
        .arg("doctor")
        .env("LOW_HOME", &h.0)
        .env("LOW_SANDBOX_PROBE", "not json")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty(), "nothing else ran");
}
