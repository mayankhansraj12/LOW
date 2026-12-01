//! The settings area's frames (plan-tui-settings 6): the text of the screen at each size,
//! compared with `tests/fixtures/ui/tui/frames/<page>-<w>x<h>.txt` (`LOW_BLESS=1` writes
//! them). TUI-CORE adds every page and every state of the wireframes, 60 × 20 and 40 × 10,
//! and the style checks.

mod support;

use low_view::app::settings::Section;
use low_view::app::terminal::Page;
use support::{FakeHost, check, fixtures, frame, key, screen};

fn blessed(page: Page, w: u16, h: u16, select: &[&str]) {
    let host = FakeHost::new();
    let mut s = screen(&host, page);
    for k in select {
        s.on_key(key(k), &host);
    }
    let text = frame(&mut s, w, h);
    let file = fixtures()
        .join("frames")
        .join(format!("{}-{w}x{h}.txt", page.slug()));
    check(&file, &text);
}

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
fn a_screen_too_small_says_so() {
    let host = FakeHost::new();
    let mut s = screen(&host, Page::default());
    let text = frame(&mut s, 39, 9);
    assert!(text.contains("Make the terminal larger"), "{text}");
}

#[test]
fn every_frame_fills_its_size() {
    let host = FakeHost::new();
    for page in low_view::app::terminal::NAV {
        let mut s = screen(&host, *page);
        for (w, h) in [(120, 40), (80, 24), (60, 20), (40, 10)] {
            let text = frame(&mut s, w, h);
            assert_eq!(text.lines().count(), usize::from(h), "{page:?} at {w}x{h}");
        }
    }
}
