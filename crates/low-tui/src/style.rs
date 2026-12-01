//! Theme -> terminal styles, with automatic 256-colour fallback.

use low_view::{Rgb, Theme};
use ratatui::style::{Color, Modifier, Style};

pub struct Palette {
    pub theme: Theme,
    truecolor: bool,
    /// The theme's derived roles (ui-spec.md 3.3): `quiet`, `text_strong`, …
    derived: low_view::tokens::Derived,
}

/// Truecolor support, from the usual environment hints.
pub fn detect_truecolor() -> bool {
    let ct = std::env::var("COLORTERM")
        .unwrap_or_default()
        .to_ascii_lowercase();
    if ct.contains("truecolor") || ct.contains("24bit") {
        return true;
    }
    let prog = std::env::var("TERM_PROGRAM").unwrap_or_default();
    if matches!(
        prog.as_str(),
        "iTerm.app" | "WezTerm" | "vscode" | "ghostty" | "Hyper" | "Tabby" | "rio"
    ) {
        return true;
    }
    let term = std::env::var("TERM").unwrap_or_default();
    term.contains("kitty") || term.contains("alacritty") || term.contains("direct")
}

impl Palette {
    pub fn new(theme: Theme) -> Self {
        Self {
            derived: low_view::Palette::resolve(&theme).derived(),
            theme,
            truecolor: detect_truecolor(),
        }
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.derived = low_view::Palette::resolve(&theme).derived();
        self.theme = theme;
    }

    /// The theme draws in the terminal's own colours (mono, `NO_COLOR`): emphasis is
    /// dim, normal and bold only.
    pub fn mono(&self) -> bool {
        self.theme.terminal_default
    }

    pub fn set_truecolor(&mut self, truecolor: bool) {
        self.truecolor = truecolor;
    }

    pub fn color(&self, rgb: Rgb) -> Color {
        if self.truecolor {
            Color::Rgb(rgb.0, rgb.1, rgb.2)
        } else {
            Color::Indexed(rgb.to_ansi256())
        }
    }

    fn fg(&self, rgb: Rgb) -> Style {
        if self.theme.terminal_default {
            Style::new()
        } else {
            Style::new().fg(self.color(rgb))
        }
    }

    /// Base style for the whole screen.
    pub fn base(&self) -> Style {
        if self.theme.terminal_default {
            Style::new()
        } else {
            Style::new()
                .fg(self.color(self.theme.colors.text))
                .bg(self.color(self.theme.colors.background))
        }
    }

    pub fn surface(&self) -> Style {
        if self.theme.terminal_default {
            Style::new()
        } else {
            Style::new().bg(self.color(self.theme.colors.surface))
        }
    }

    pub fn text(&self) -> Style {
        self.fg(self.theme.colors.text)
    }
    pub fn muted(&self) -> Style {
        let s = self.fg(self.theme.colors.text_muted);
        if self.theme.terminal_default {
            s.add_modifier(Modifier::DIM)
        } else {
            s
        }
    }
    pub fn accent(&self) -> Style {
        self.fg(self.theme.colors.accent)
    }
    pub fn user(&self) -> Style {
        self.fg(self.theme.colors.user)
    }
    pub fn thinking(&self) -> Style {
        let s = self
            .fg(self.theme.colors.thinking)
            .add_modifier(Modifier::ITALIC);
        if self.theme.terminal_default {
            s.add_modifier(Modifier::DIM)
        } else {
            s
        }
    }
    pub fn tool(&self) -> Style {
        self.fg(self.theme.colors.tool)
    }
    pub fn success(&self) -> Style {
        self.fg(self.theme.colors.success)
    }
    pub fn warning(&self) -> Style {
        let s = self.fg(self.theme.colors.warning);
        if self.theme.terminal_default {
            s.add_modifier(Modifier::BOLD)
        } else {
            s
        }
    }
    pub fn error(&self) -> Style {
        let s = self.fg(self.theme.colors.error);
        if self.theme.terminal_default {
            s.add_modifier(Modifier::BOLD)
        } else {
            s
        }
    }
    pub fn code(&self) -> Style {
        self.fg(self.theme.colors.code)
    }
    /// The chosen row of a list (the command menu's).
    pub fn selected(&self) -> Style {
        if self.theme.terminal_default {
            Style::new().add_modifier(Modifier::REVERSED)
        } else {
            Style::new().bg(self.color(self.theme.colors.selection))
        }
    }
    pub fn border(&self) -> Style {
        self.fg(self.theme.colors.border)
    }
    pub fn diff_add(&self) -> Style {
        self.fg(self.theme.colors.diff_add)
    }
    pub fn diff_del(&self) -> Style {
        let s = self.fg(self.theme.colors.diff_del);
        if self.theme.terminal_default {
            s.add_modifier(Modifier::DIM)
        } else {
            s
        }
    }
    /// Trace text: what the agent did, receding beside the prose (ui-spec.md 5.20).
    pub fn quiet(&self) -> Style {
        let s = self.fg(self.derived.quiet);
        if self.mono() {
            s.add_modifier(Modifier::DIM)
        } else {
            s
        }
    }
    /// The brightest text: the launch's mark once it locks.
    pub fn strong(&self) -> Style {
        let s = self.fg(self.derived.text_strong);
        if self.mono() {
            s.add_modifier(Modifier::BOLD)
        } else {
            s
        }
    }
    /// The faintest text: the launch's dots as they set out.
    pub fn disabled(&self) -> Style {
        let s = self.fg(self.derived.text_disabled);
        if self.mono() {
            s.add_modifier(Modifier::DIM)
        } else {
            s
        }
    }
    /// A quiet failure mark: a failed step's cross, a failed trace row's.
    pub fn error_quiet(&self) -> Style {
        self.fg(self.derived.error_quiet)
    }
    /// A quiet success mark: a finished trace row's check.
    pub fn success_quiet(&self) -> Style {
        self.fg(self.derived.success_quiet)
    }
    /// The rail that joins the steps of one answer.
    pub fn border_subtle(&self) -> Style {
        self.fg(self.derived.border_subtle)
    }
    pub fn meter(&self, used: u32, warn: u32, crit: u32) -> Style {
        let c = &self.theme.colors;
        if crit > 0 && used >= crit {
            self.fg(c.meter_crit)
        } else if warn > 0 && used >= warn {
            self.fg(c.meter_warn)
        } else {
            self.fg(c.meter_ok)
        }
    }
}
