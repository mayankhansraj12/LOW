//! Keyboard scripts against the settings area (plan-tui-settings 6): each
//! `tests/fixtures/ui/tui/keys/*.keys` file is one flow, run against a fake host that
//! records effects and answers them. TUI-CORE adds the other flows.

mod support;

use support::{FakeHost, fixtures, run_script};

#[test]
fn every_script_runs() {
    let dir = fixtures().join("keys");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "keys"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no scripts in {}", dir.display());
    for f in files {
        let script = std::fs::read_to_string(&f).unwrap();
        let host = FakeHost::new();
        let run =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_script(&script, &host)));
        assert!(run.is_ok(), "{} failed", f.display());
    }
}
