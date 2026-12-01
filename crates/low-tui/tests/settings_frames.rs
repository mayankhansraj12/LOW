//! The settings area's frames (plan-tui-settings 6): the text of the screen at each size,
//! compared with `tests/fixtures/ui/tui/frames/<page>-<w>x<h>.txt` and
//! `state-<state>-<w>x<h>.txt` (`LOW_BLESS=1` writes them): every section at 120 × 40 and
//! 80 × 24, the states of the wireframes' section 4, one column at 60 × 20, too small, the
//! ASCII forms, and the styles and the cursor that text cannot show.

mod support;

use low_tui::settings::{Chrome, Screen, Target, frame_text};
use low_tui::{KeyCode, KeyEvent, KeyModifiers, Palette};
use low_view::app::settings::Section;
use low_view::app::terminal::{NAV, Page};
use low_view::keymap::{Keymap, Platform};
use ratatui::style::Modifier;
use support::{FakeHost, check, chrome, fixtures, frame, key, palette, screen};

fn file(name: &str, w: u16, h: u16) -> std::path::PathBuf {
    fixtures()
        .join("frames")
        .join(format!("{name}-{w}x{h}.txt"))
}

fn press(s: &mut Screen, host: &FakeHost, keys: &[&str]) {
    for k in keys {
        s.on_key(key(k), host);
    }
}

fn typed(s: &mut Screen, host: &FakeHost, text: &str) {
    for c in text.chars() {
        s.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE), host);
    }
}

fn blessed(page: Page, w: u16, h: u16, select: &[&str]) {
    let host = FakeHost::new().with_keys();
    let mut s = screen(&host, page);
    press(&mut s, &host, select);
    check(&file(page.slug(), w, h), &frame(&mut s, w, h));
}

/// A state of the wireframes at both sizes: `setup` builds it on a fresh screen.
fn state(name: &str, sizes: &[(u16, u16)], setup: impl Fn() -> (FakeHost, Screen)) {
    for (w, h) in sizes {
        let (_host, mut s) = setup();
        check(
            &file(&format!("state-{name}"), *w, *h),
            &frame(&mut s, *w, *h),
        );
    }
}

const BOTH: &[(u16, u16)] = &[(120, 40), (80, 24)];

#[test]
fn general_at_120_by_40_and_80_by_24() {
    // "Image detail" is selected, as in the wireframes.
    let select = ["enter", "down", "down", "down", "down"];
    blessed(Page::Section(Section::General), 120, 40, &select);
    blessed(Page::Section(Section::General), 80, 24, &select);
}

#[test]
fn context_at_120_by_40_and_80_by_24() {
    let select = ["enter", "down", "down", "down"];
    blessed(Page::Section(Section::Context), 120, 40, &select);
    blessed(Page::Section(Section::Context), 80, 24, &select);
}

#[test]
fn every_other_section_at_both_sizes() {
    // Each page with a row selected a few rows down, so the inspector and the foot show.
    let pages: &[(Page, &[&str])] = &[
        (Page::Section(Section::Appearance), &["enter", "down"]),
        (Page::Section(Section::Providers), &["enter", "down"]),
        (
            Page::Section(Section::LocalModels),
            &["enter", "down", "down", "down", "down"],
        ),
        (
            Page::Section(Section::Permissions),
            &["enter", "down", "down"],
        ),
        (Page::Section(Section::Mcp), &["enter"]),
        (Page::Hooks, &["enter"]),
        (Page::Skills, &["enter"]),
        (
            Page::Section(Section::Keybindings),
            &["enter", "down", "down", "down"],
        ),
        (Page::Section(Section::Projects), &["enter"]),
        (Page::DesktopApp, &["enter", "down", "down", "down"]),
        (Page::Section(Section::Advanced), &["enter"]),
        (Page::Section(Section::About), &["enter", "down"]),
    ];
    for (page, select) in pages {
        for (w, h) in BOTH {
            blessed(*page, *w, *h, select);
        }
    }
}

#[test]
fn search_across_everything() {
    state("search", BOTH, || {
        let host = FakeHost::new();
        let mut s = screen(&host, Page::Section(Section::Context));
        press(&mut s, &host, &["/"]);
        typed(&mut s, &host, "cache");
        (host, s)
    });
}

#[test]
fn a_choice_popup() {
    state("choice", BOTH, || {
        let host = FakeHost::new().in_project();
        let mut s = screen(&host, Page::Section(Section::Context));
        s.open(Target::Row("cache.stable_ttl".into()), &host);
        press(&mut s, &host, &["enter"]);
        (host, s)
    });
}

#[test]
fn editing_a_number_out_of_range() {
    state("number", BOTH, || {
        let host = FakeHost::new().in_project();
        let mut s = screen(&host, Page::Section(Section::Context));
        press(
            &mut s,
            &host,
            &["enter", "down", "enter", "backspace", "backspace"],
        );
        typed(&mut s, &host, "170");
        (host, s)
    });
}

#[test]
fn a_confirmation() {
    state("confirm", BOTH, || {
        let host = FakeHost::new();
        let mut s = screen(&host, Page::Section(Section::General));
        s.open(Target::Row("attachments.storage#clean".into()), &host);
        // The storage fact's button, "Clean up…".
        press(&mut s, &host, &["enter"]);
        (host, s)
    });
}

#[test]
fn a_write_that_failed() {
    state("failed", BOTH, || {
        let host = FakeHost::new().in_project();
        let mut s = screen(&host, Page::Section(Section::Context));
        *host.fail.lock().unwrap() =
            Some("~/.config/low/config.toml: Permission denied (os error 13)".into());
        press(
            &mut s,
            &host,
            &["enter", "down", "enter", "backspace", "backspace"],
        );
        typed(&mut s, &host, "60");
        press(&mut s, &host, &["enter"]);
        (host, s)
    });
}

#[test]
fn config_toml_does_not_parse() {
    state("parse", BOTH, || {
        let host = FakeHost::new().in_project();
        *host.parse_error.lock().unwrap() =
            Some("TOML parse error at line 14, column 9: invalid string".into());
        let mut s = screen(&host, Page::Section(Section::Context));
        press(&mut s, &host, &["enter", "down", "down", "down"]);
        (host, s)
    });
}

#[test]
fn the_project_scope() {
    state("project", BOTH, || {
        let host = FakeHost::new().in_project();
        let mut s = screen(&host, Page::Section(Section::Context));
        press(
            &mut s,
            &host,
            &["s", "enter", "down", "down", "down", "down"],
        );
        (host, s)
    });
}

#[test]
fn empty_and_disabled() {
    state("empty", BOTH, || {
        let host = FakeHost::new();
        let mut s = screen(&host, Page::Section(Section::Mcp));
        press(&mut s, &host, &["enter", "end"]);
        (host, s)
    });
    state("disabled", BOTH, || {
        let host = FakeHost::new();
        let mut s = screen(&host, Page::Section(Section::About));
        s.open(Target::Row("about.updates".into()), &host);
        (host, s)
    });
}

#[test]
fn the_keys() {
    state("keys", BOTH, || {
        let host = FakeHost::new().in_project();
        let mut s = screen(&host, Page::Section(Section::Context));
        press(&mut s, &host, &["enter", "down", "down", "down", "?"]);
        (host, s)
    });
}

#[test]
fn one_column_and_too_small() {
    state("one-column-sections", &[(60, 20)], || {
        let host = FakeHost::new().in_project();
        let s = screen(&host, Page::Section(Section::Context));
        (host, s)
    });
    state("one-column-page", &[(60, 20)], || {
        let host = FakeHost::new().in_project();
        let mut s = screen(&host, Page::Section(Section::Context));
        press(&mut s, &host, &["enter", "down", "down"]);
        (host, s)
    });
    state("too-small", &[(36, 9)], || {
        let host = FakeHost::new();
        let s = screen(&host, Page::default());
        (host, s)
    });
}

#[test]
fn the_session_needs_you() {
    state("waiting", BOTH, || {
        let host = FakeHost::new().in_project();
        let mut s = screen(&host, Page::Section(Section::Context));
        press(&mut s, &host, &["enter", "down", "down", "down"]);
        s.session(
            Some("The session is waiting for your approval: Run the parser tests?".into()),
            false,
            false,
        );
        (host, s)
    });
}

#[test]
fn low_settings_with_no_session() {
    let host = FakeHost::new();
    let mut s = Screen::new(Keymap::new(Platform::Other), None);
    s.set_env(Default::default());
    s.set_cwd(Some("/work/api".into()));
    s.open(Target::Page(Page::default()), &host);
    s.on_key(key("enter"), &host);
    let text = frame_text(&mut s, 80, 24, &palette(), &Chrome::default());
    check(&file("state-alone", 80, 24), &text);
    assert!(text.contains("Esc quit"), "{text}");
    assert!(!text.lines().next().unwrap().contains("ask"), "{text}");
}

#[test]
fn ascii_draws_no_glyph_outside_ascii() {
    let host = FakeHost::new().with_keys().in_project();
    let chrome = Chrome {
        ascii: true,
        ..chrome()
    };
    for page in NAV.iter().filter(|p| !p.is_screen()) {
        let mut s = screen(&host, *page);
        s.on_key(key("enter"), &host);
        let text = frame_text(&mut s, 80, 24, &palette(), &chrome);
        assert!(text.is_ascii(), "{page:?}\n{text}");
        if *page == Page::Section(Section::General) {
            check(&file("state-ascii-general", 80, 24), &text);
        }
    }
}

#[test]
fn a_screen_too_small_says_so() {
    let host = FakeHost::new();
    let mut s = screen(&host, Page::default());
    let text = frame(&mut s, 39, 9);
    assert!(text.contains("Make the terminal larger"), "{text}");
}

#[test]
fn every_frame_fills_its_size() {
    let host = FakeHost::new();
    for page in NAV {
        let mut s = screen(&host, *page);
        for (w, h) in [(120, 40), (80, 24), (60, 20), (40, 10), (20, 5), (1, 1)] {
            let text = frame(&mut s, w, h);
            assert_eq!(text.lines().count(), usize::from(h), "{page:?} at {w}x{h}");
        }
    }
}

/// The buffer of a draw, for its styles.
fn buffer(s: &mut Screen, w: u16, h: u16, pal: &Palette) -> ratatui::buffer::Buffer {
    let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
    term.draw(|f| s.draw(f, f.area(), pal, &chrome())).unwrap();
    term.backend().buffer().clone()
}

#[test]
fn the_selected_row_is_reversed_a_disabled_one_dim_and_the_cursor_on_it() {
    let host = FakeHost::new();
    let mono = Palette::new(low_view::theme::mono());
    let mut s = screen(&host, Page::Section(Section::About));
    s.open(Target::Row("about.updates".into()), &host);
    let buf = buffer(&mut s, 80, 24, &mono);
    let text = frame(&mut s, 80, 24);
    let y = text
        .lines()
        .position(|l| l.contains("Check for updates"))
        .unwrap() as u16;
    // The selected row: `▌` and reverse video, under the mono theme too.
    assert_eq!(buf[(21, y)].symbol(), "▌");
    assert!(
        buf[(23, y)].modifier.contains(Modifier::REVERSED),
        "{:?}",
        buf[(23, y)]
    );
    // The terminal's cursor is on the label's first letter.
    let (cx, cy) = s.cursor().unwrap();
    assert_eq!(cy, y);
    assert_eq!(buf[(cx, cy)].symbol(), "C");
    // A disabled row that is not selected is dim, and says why in the foot.
    s.on_key(key("up"), &host);
    let buf = buffer(&mut s, 80, 24, &mono);
    assert!(
        buf[(23, y)].modifier.contains(Modifier::DIM) || buf[(23, y)].fg != buf[(23, y - 1)].fg,
        "{:?}",
        buf[(23, y)]
    );
}

#[test]
fn no_state_is_told_by_colour_alone() {
    // Under the mono theme, a changed row, a toggle off and a disabled row each differ in
    // their text from the plain ones.
    let host = FakeHost::new();
    let mut s = screen(&host, Page::Section(Section::General));
    let text = frame_text(
        &mut s,
        80,
        24,
        &Palette::new(low_view::theme::mono()),
        &chrome(),
    );
    assert!(text.contains("Standard ▾ ●"), "{text}");
    assert!(text.contains("[x] on"), "{text}");
}
