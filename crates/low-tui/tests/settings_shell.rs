//! The settings plan-windows-shell added, in the terminal: the bell, the network's three
//! states and the allowlist's sets and domains, a command's limits and the shell, and
//! rewind of commands. Each row is on its page, says when it applies, and writes its key.

mod support;

use low_tui::settings::Target;
use low_view::app::settings::{ALLOW_SETS, Os, Section};
use low_view::app::terminal::Page;
use low_view::words;
use support::{FakeHost, frame, key, screen};

#[test]
fn the_allowlists_sets_are_the_engines() {
    let engine = low_core::netproxy::sets::ALL;
    assert_eq!(
        ALLOW_SETS.iter().map(|s| s.name).collect::<Vec<_>>(),
        engine.iter().map(|s| s.name).collect::<Vec<_>>()
    );
    for (mine, theirs) in ALLOW_SETS.iter().zip(engine) {
        assert_eq!(mine.domains, theirs.domains, "{}", mine.name);
        assert_eq!(mine.note, theirs.warning, "{}", mine.name);
    }
}

#[test]
fn the_bell_is_on_general_and_applies_now() {
    let host = FakeHost::new();
    let mut s = screen(&host, Page::Section(Section::General));
    let f = frame(&mut s, 120, 40);
    assert!(f.contains(words::BELL_ROW), "{f}");
    assert!(f.contains("When not in front"), "{f}");
    s.open(Target::Row("ui.bell".into()), &host);
    s.on_key(key("enter"), &host);
    // Always, then Notification.
    s.on_key(key("down"), &host);
    s.on_key(key("down"), &host);
    s.on_key(key("enter"), &host);
    assert!(
        host.effect_lines()
            .iter()
            .any(|l| l.contains("ui.bell") && l.contains("notify")),
        "{:#?}",
        host.effect_lines()
    );
}

#[test]
fn a_set_is_a_switch_and_the_network_has_three_states() {
    let host = FakeHost::new();
    let mut s = screen(&host, Page::Section(Section::Permissions));
    let f = frame(&mut s, 120, 60);
    assert!(f.contains("Network for sandboxed commands"), "{f}");
    assert!(f.contains("Sites commands may reach"), "{f}");
    assert!(f.contains("Other domains"), "{f}");
    // The row's line, then Rust, then npm.
    s.open(Target::Row("sandbox.allow_sets".into()), &host);
    s.on_key(key("down"), &host);
    s.on_key(key("down"), &host);
    s.on_key(key("enter"), &host);
    assert!(
        host.effect_lines()
            .iter()
            .any(|l| l.contains("sandbox.allow_sets") && l.contains("npm")),
        "{:#?}",
        host.effect_lines()
    );

    s.open(Target::Row("sandbox.network".into()), &host);
    s.on_key(key("enter"), &host);
    let f = frame(&mut s, 120, 60);
    for choice in ["Off", "On", "Allowlist"] {
        assert!(f.contains(choice), "{choice}\n{f}");
    }
    s.on_key(key("down"), &host);
    s.on_key(key("down"), &host);
    s.on_key(key("enter"), &host);
    // Windows offers the allowlist greyed out: no sandbox there holds commands to the
    // proxy, so choosing it changes nothing. Elsewhere it is set.
    let set = host
        .effect_lines()
        .iter()
        .any(|l| l.contains("sandbox.network") && l.contains("allowlist"));
    assert_eq!(
        set,
        Os::current() != Os::Windows,
        "{:#?}",
        host.effect_lines()
    );
}

#[test]
fn the_limits_and_rewind_are_on_advanced_and_the_shell_only_on_windows() {
    let host = FakeHost::new();
    let mut s = screen(&host, Page::Section(Section::Advanced));
    let f = frame(&mut s, 120, 80);
    assert!(f.contains(words::COMMAND_TIME_LIMIT), "{f}");
    assert!(f.contains(words::COMMAND_LONGEST), "{f}");
    assert!(f.contains("120 s") && f.contains("600 s"), "{f}");
    assert!(f.contains("Rewind covers commands"), "{f}");
    assert!(!f.contains("Shell on Windows"), "{f}");
    let mut w = screen(&host, Page::Section(Section::Advanced));
    w.set_os(Os::Windows);
    w.open(Target::Page(Page::Section(Section::Advanced)), &host);
    w.open(Target::Row("shell.windows".into()), &host);
    let f = frame(&mut w, 120, 40);
    assert!(
        f.contains("Shell on Windows") && f.contains("Where the shell is"),
        "{f}"
    );

    s.open(Target::Row("shell.timeout_secs".into()), &host);
    s.on_key(key("enter"), &host);
    for k in [
        "backspace",
        "backspace",
        "backspace",
        "3",
        "0",
        "0",
        "enter",
    ] {
        s.on_key(key(k), &host);
    }
    assert!(
        host.effect_lines()
            .iter()
            .any(|l| l.contains("shell.timeout_secs") && l.contains("300")),
        "{:#?}",
        host.effect_lines()
    );
    s.open(Target::Row("rewind.commands".into()), &host);
    s.on_key(key("enter"), &host);
    assert!(
        host.effect_lines()
            .iter()
            .any(|l| l.contains("rewind.commands") && l.contains("false")),
        "{:#?}",
        host.effect_lines()
    );
}
