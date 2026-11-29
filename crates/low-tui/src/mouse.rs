//! Mouse reporting for the terminal interface (plan 4.1, research R4).
//!
//! crossterm's `EnableMouseCapture` turns on modes 1000, 1002, 1003, 1015 and 1006; 1003
//! (any motion) would wake the loop on every pointer move. LOW writes only what it needs
//! instead: 1000 (button presses and the wheel) and 1006 (SGR coordinates), and 1002 (motion
//! while a button is held) only when drag is wanted. crossterm parses the reports either
//! way (`MouseEventKind::ScrollUp`, ...). Alternate scroll (1007) has no crossterm API and
//! is not touched.
//!
//! [`EnableMouse`] at start, [`DisableMouse`] on exit and in the panic hook:
//! `ratatui::restore()` does not turn reporting off. Lane TUI wires them in, behind
//! `[ui] mouse`, `/mouse` and `LOW_TUI_MOUSE=0`.

use std::fmt;

/// Lines one wheel notch scrolls.
pub const WHEEL_LINES: i32 = 3;

/// Turn mouse reporting on: `CSI ?1000h CSI ?1006h`, with `CSI ?1002h` between them when
/// `drag` (motion with a button held).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EnableMouse {
    pub drag: bool,
}

impl crossterm::Command for EnableMouse {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        f.write_str("\x1b[?1000h")?;
        if self.drag {
            f.write_str("\x1b[?1002h")?;
        }
        f.write_str("\x1b[?1006h")
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        crossterm::Command::execute_winapi(&crossterm::event::EnableMouseCapture)
    }

    #[cfg(windows)]
    fn is_ansi_code_supported(&self) -> bool {
        false
    }
}

/// Turn mouse reporting off again: the `l` forms of everything [`EnableMouse`] may have
/// turned on, in reverse order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisableMouse;

impl crossterm::Command for DisableMouse {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        f.write_str("\x1b[?1006l\x1b[?1002l\x1b[?1000l")
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        crossterm::Command::execute_winapi(&crossterm::event::DisableMouseCapture)
    }

    #[cfg(windows)]
    fn is_ansi_code_supported(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::Command;

    fn ansi(c: impl Command) -> String {
        let mut s = String::new();
        c.write_ansi(&mut s).unwrap();
        s
    }

    #[test]
    fn only_buttons_the_wheel_and_sgr_coordinates() {
        assert_eq!(ansi(EnableMouse::default()), "\x1b[?1000h\x1b[?1006h");
        assert_eq!(
            ansi(EnableMouse { drag: true }),
            "\x1b[?1000h\x1b[?1002h\x1b[?1006h"
        );
        let off = ansi(DisableMouse);
        assert_eq!(off, "\x1b[?1006l\x1b[?1002l\x1b[?1000l");
        // Never any-motion (1003), the urxvt encoding (1015) or alternate scroll (1007).
        for mode in ["1003", "1015", "1007"] {
            assert!(!ansi(EnableMouse { drag: true }).contains(mode));
            assert!(!off.contains(mode));
        }
    }
}
