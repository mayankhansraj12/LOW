//! Keyboard scripts against the settings area (plan-tui-settings 6): each
//! `tests/fixtures/ui/tui/keys/*.keys` file is one flow, run against a fake host that
//! records effects and answers them. The flows that need a richer host (keys, a project)
//! or look inside the screen are tests here: a key typed and saved, search, popups, chord
//! capture, the mouse and Esc from anywhere.

mod support;

use low_tui::settings::{Reply, Screen, Target};
use low_tui::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use low_view::app::settings::Section;
use low_view::app::terminal::Page;
use support::{FakeHost, fixtures, frame, key, run_script, screen};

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

fn typed(s: &mut Screen, host: &FakeHost, text: &str) {
    for c in text.chars() {
        s.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE), host);
    }
}

fn click(s: &mut Screen, host: &FakeHost, x: u16, y: u16) -> Reply {
    s.on_mouse(
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        },
        host,
    )
}

/// Where `text` is in an 80 × 24 frame: its column and row.
fn find(s: &mut Screen, text: &str) -> (u16, u16) {
    let f = frame(s, 80, 24);
    for (y, line) in f.lines().enumerate() {
        if let Some(i) = line.find(text) {
            let x = unicode_width::UnicodeWidthStr::width(&line[..i]);
            return (x as u16, y as u16);
        }
    }
    panic!("{text} is not on screen\n{f}")
}

#[test]
fn a_key_is_never_drawn_logged_or_kept() {
    let secret = "sk-proj-SECRET-0123456789";
    let host = FakeHost::new().with_keys();
    let mut s = screen(&host, Page::Section(Section::Providers));
    s.on_key(key("enter"), &host);
    // Down to OpenAI, which has no key: Enter is "Add key".
    let mut found = false;
    for _ in 0..12 {
        if frame(&mut s, 120, 40)
            .lines()
            .any(|l| l.contains("▌") && l.contains("OpenAI"))
        {
            found = true;
            break;
        }
        s.on_key(key("down"), &host);
    }
    assert!(found, "{}", frame(&mut s, 120, 40));
    s.on_key(key("enter"), &host);
    typed(&mut s, &host, &secret[..10]);
    s.on_paste(&secret[10..]);
    let f = frame(&mut s, 120, 40);
    assert!(!f.contains("SECRET") && !f.contains("sk-"), "{f}");
    assert!(f.contains(&"•".repeat(secret.len())), "{f}");
    // Esc drops it: nothing went to the host.
    s.on_key(key("esc"), &host);
    assert!(
        host.effect_lines().iter().all(|l| !l.contains("SECRET")),
        "{:#?}",
        host.effect_lines()
    );
    // Typed again and saved: it reaches the host only as an ApiKey, which never prints.
    s.on_key(key("enter"), &host);
    typed(&mut s, &host, secret);
    s.on_key(key("enter"), &host);
    let lines = host.effect_lines();
    assert!(lines.iter().all(|l| !l.contains("SECRET")), "{lines:#?}");
    let f = frame(&mut s, 80, 24);
    assert!(!f.contains("SECRET"), "{f}");
}

#[test]
fn search_finds_jumps_and_switches_in_place() {
    let host = FakeHost::new();
    let mut s = screen(&host, Page::Section(Section::General));
    s.on_key(key("/"), &host);
    typed(&mut s, &host, "cache");
    let f = frame(&mut s, 120, 40);
    assert!(f.contains("Settings › search"), "{f}");
    assert!(f.contains("settings match \"cache\""), "{f}");
    assert!(
        f.contains("· General"),
        "sections without a hit are dimmed\n{f}"
    );
    // Enter goes to the row on its page.
    s.on_key(key("enter"), &host);
    assert_eq!(s.page(), Page::Section(Section::Context));
    let f = frame(&mut s, 120, 40);
    assert!(f.contains("▌  Keep the instructions cached for"), "{f}");
    // `/` picks the words up again; Ctrl+U clears them; nothing matches says so.
    s.on_key(key("/"), &host);
    assert!(frame(&mut s, 80, 24).contains("/ cache"));
    s.on_key(key("ctrl+u"), &host);
    typed(&mut s, &host, "xyzzy");
    let f = frame(&mut s, 80, 24);
    assert!(
        f.contains("No setting matches \"xyzzy\". Try fewer words."),
        "{f}"
    );
    // A toggle switches from the result list without leaving it.
    s.on_key(key("ctrl+u"), &host);
    typed(&mut s, &host, "web search");
    s.on_key(key("enter"), &host);
    assert!(
        host.effect_lines()
            .iter()
            .any(|l| l.contains("tools.web_search") && l.contains("false")),
        "{:#?}",
        host.effect_lines()
    );
    assert!(frame(&mut s, 80, 24).contains("Settings › search"));
    // Esc leaves the search for the page that was open.
    s.on_key(key("esc"), &host);
    assert!(frame(&mut s, 80, 24).contains("Settings › Context"));
}

#[test]
fn a_choice_popup_picks_and_esc_cancels() {
    let host = FakeHost::new();
    let mut s = screen(&host, Page::Section(Section::Context));
    s.open(Target::Row("cache.tail_ttl".into()), &host);
    s.on_key(key("enter"), &host);
    let f = frame(&mut s, 80, 24);
    assert!(f.contains("Enter choose · Esc cancel"), "{f}");
    s.on_key(key("esc"), &host);
    assert!(!frame(&mut s, 80, 24).contains("Esc cancel"));
    s.on_key(key("enter"), &host);
    s.on_key(key("down"), &host);
    s.on_key(key("enter"), &host);
    assert!(
        host.effect_lines()
            .iter()
            .any(|l| l.contains("cache.tail_ttl") && l.contains("1h")),
        "{:#?}",
        host.effect_lines()
    );
}

#[test]
fn a_confirmation_takes_y_and_anything_else_cancels() {
    let host = FakeHost::new();
    let mut s = screen(&host, Page::Section(Section::General));
    s.open(Target::Row("attachments.storage#clean".into()), &host);
    s.on_key(key("enter"), &host);
    let f = frame(&mut s, 80, 24);
    assert!(f.contains("y Remove"), "{f}");
    assert!(f.contains("any other key cancels"), "{f}");
    // Enter is "any other key".
    s.on_key(key("enter"), &host);
    assert!(!frame(&mut s, 80, 24).contains("any other key cancels"));
    assert!(host.effect_lines().iter().all(|l| !l.contains("CleanUp")));
    s.on_key(key("enter"), &host);
    s.on_key(key("y"), &host);
    assert!(
        host.effect_lines().iter().any(|l| l.contains("CleanUp")),
        "{:#?}",
        host.effect_lines()
    );
}

#[test]
fn a_shortcut_is_captured_from_the_next_chord() {
    let host = FakeHost::new();
    let mut s = screen(&host, Page::Section(Section::Keybindings));
    s.on_key(key("enter"), &host);
    // To the first shortcut row.
    for _ in 0..6 {
        let f = frame(&mut s, 80, 24);
        if f.lines().any(|l| l.contains("▌") && l.contains("Ctrl")) {
            break;
        }
        s.on_key(key("down"), &host);
    }
    s.on_key(key("enter"), &host);
    assert!(frame(&mut s, 80, 24).contains("Press keys"));
    // Esc leaves it as it was.
    s.on_key(key("esc"), &host);
    assert!(!frame(&mut s, 80, 24).contains("Press keys"));
    s.on_key(key("enter"), &host);
    s.on_key(key("f9"), &host);
    let f = frame(&mut s, 80, 24);
    assert!(!f.contains("Press keys"), "{f}");
    assert!(f.contains("F9"), "{f}");
}

#[test]
fn a_path_field_completes_with_tab() {
    let dir = std::env::temp_dir().join(format!("low-tui-path-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("llama.cpp/bin")).unwrap();
    std::fs::write(dir.join("llama.cpp/bin/llama-server"), "").unwrap();
    let host = FakeHost::new();
    let mut s = screen(&host, Page::Section(Section::LocalModels));
    s.set_cwd(Some(dir.clone()));
    s.open(Target::Row("local.server_binary".into()), &host);
    s.on_key(key("enter"), &host);
    s.on_key(key("ctrl+u"), &host);
    typed(&mut s, &host, "llama.c");
    s.on_key(key("tab"), &host);
    typed(&mut s, &host, "b");
    s.on_key(key("tab"), &host);
    let f = frame(&mut s, 120, 40);
    assert!(f.contains("llama.cpp/bin/"), "{f}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_mouse_opens_selects_and_presses() {
    let host = FakeHost::new();
    let mut s = screen(&host, Page::Section(Section::General));
    // A click on a section opens it.
    let (x, y) = find(&mut s, "Context");
    click(&mut s, &host, x, y);
    assert_eq!(s.page(), Page::Section(Section::Context));
    // A click on a row selects it; a second click does what Enter does.
    let (x, y) = find(&mut s, "Warn at");
    click(&mut s, &host, x, y);
    assert!(frame(&mut s, 80, 24).contains("▌  Warn at"));
    click(&mut s, &host, x, y);
    assert!(frame(&mut s, 80, 24).contains("[ 70▏ ] %"));
    // A click outside the field cancels it.
    click(&mut s, &host, 2, 2);
    assert!(!frame(&mut s, 80, 24).contains("▏ ]"));
    // A click on a hint presses its key.
    let (x, y) = find(&mut s, "? keys");
    click(&mut s, &host, x, y);
    assert!(frame(&mut s, 80, 24).contains("Keys in Settings"));
}

#[test]
fn esc_goes_back_one_level_and_q_closes() {
    let host = FakeHost::new();
    let mut s = screen(&host, Page::Section(Section::Context));
    s.on_key(key("enter"), &host);
    s.on_key(key("down"), &host);
    s.on_key(key("enter"), &host);
    // The field, then the rows, then the sections, then the chat.
    assert_eq!(s.on_key(key("esc"), &host), Reply::Stay);
    assert_eq!(s.on_key(key("esc"), &host), Reply::Stay);
    assert_eq!(s.on_key(key("esc"), &host), Reply::Close);
    assert_eq!(s.on_key(key("q"), &host), Reply::Close);
    assert_eq!(s.on_key(key("ctrl+c"), &host), Reply::Close);
}

#[test]
fn a_text_box_scrolls_and_any_other_key_closes_it() {
    let host = FakeHost::new();
    let mut s = screen(&host, Page::Section(Section::Context));
    s.on_key(key("?"), &host);
    let f = frame(&mut s, 80, 24);
    assert!(f.contains("Keys in Settings"), "{f}");
    s.on_key(key("down"), &host);
    assert!(frame(&mut s, 80, 24).contains("Keys in Settings"));
    s.on_key(key("x"), &host);
    assert!(!frame(&mut s, 80, 24).contains("Keys in Settings"));
}
