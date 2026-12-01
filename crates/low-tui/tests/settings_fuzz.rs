//! A seeded fuzz of the settings area (plan-tui-settings 6): random keys, pastes, clicks,
//! the wheel and sizes down to 1 × 1, against a host with keys and a project. Nothing
//! panics, every frame fills its size, and Esc reaches the chat within six presses.

mod support;

use low_tui::settings::Reply;
use low_tui::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use low_view::app::terminal::NAV;
use support::{FakeHost, frame, key, screen};

/// A small seeded generator, so the fuzz is the same every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[test]
fn fuzz_keys_pastes_and_sizes_never_panic_and_esc_gets_out() {
    const KEYS: &[&str] = &[
        "up",
        "down",
        "left",
        "right",
        "enter",
        "esc",
        "tab",
        "space",
        "backspace",
        "home",
        "end",
        "pgup",
        "pgdn",
        "f5",
        "/",
        "?",
        "[",
        "]",
        "r",
        "s",
        "i",
        "x",
        "t",
        "k",
        "a",
        "1",
        "y",
        "n",
        "ctrl+u",
        "ctrl+w",
    ];
    for seed in 1..=8u64 {
        let host = FakeHost::new().with_keys().in_project();
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let page = NAV[rng.below(NAV.len())];
        let mut s = screen(&host, page);
        for _ in 0..2000 {
            match rng.below(12) {
                0 => s.on_paste("pasted text\nwith a line end"),
                2 => {
                    let kind = match rng.below(3) {
                        0 => MouseEventKind::ScrollUp,
                        1 => MouseEventKind::ScrollDown,
                        _ => MouseEventKind::Down(MouseButton::Left),
                    };
                    let ev = MouseEvent {
                        kind,
                        column: rng.below(120) as u16,
                        row: rng.below(40) as u16,
                        modifiers: KeyModifiers::NONE,
                    };
                    let _ = s.on_mouse(ev, &host);
                }
                1 => {
                    let (w, h) = (1 + rng.below(140) as u16, 1 + rng.below(50) as u16);
                    let f = frame(&mut s, w, h);
                    assert_eq!(f.lines().count(), usize::from(h));
                }
                _ => {
                    let k = KEYS[rng.below(KEYS.len())];
                    // Closing is the embedder's: the screen stays to take more keys.
                    let _ = s.on_key(key(k), &host);
                }
            }
        }
        let mut closed = false;
        for _ in 0..6 {
            if s.on_key(key("esc"), &host) == Reply::Close {
                closed = true;
                break;
            }
        }
        assert!(
            closed,
            "seed {seed}: Esc did not reach the chat\n{}",
            frame(&mut s, 80, 24)
        );
    }
}
