//! Themes shared by the TUI and the GUI.
//!
//! A theme is a set of semantic colours. Built-ins: `low-dark`, `low-light`,
//! `high-contrast`, `mono` (used when `NO_COLOR` is set). Custom themes are TOML files in
//! `<config>/themes/<name>.toml`; missing keys fall back to `low-dark`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn parse(s: &str) -> Option<Rgb> {
        let h = s.trim().trim_start_matches('#');
        if h.len() != 6 {
            return None;
        }
        let v = u32::from_str_radix(h, 16).ok()?;
        Some(Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }

    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }

    /// Nearest xterm-256 colour index (for terminals without truecolor).
    pub fn to_ansi256(self) -> u8 {
        let Rgb(r, g, b) = self;
        if r == g && g == b {
            if r < 8 {
                return 16;
            }
            if r > 248 {
                return 231;
            }
            return 232 + ((r as u16 - 8) * 24 / 247) as u8;
        }
        let q = |c: u8| -> u8 {
            if c < 48 {
                0
            } else if c < 115 {
                1
            } else {
                ((c as u16 - 35) / 40) as u8
            }
        };
        16 + 36 * q(r) + 6 * q(g) + q(b)
    }
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.hex())
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Rgb::parse(&s)
            .ok_or_else(|| serde::de::Error::custom(format!("bad colour `{s}` (use #rrggbb)")))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Colors {
    pub background: Rgb,
    pub surface: Rgb,
    pub border: Rgb,
    pub text: Rgb,
    pub text_muted: Rgb,
    pub accent: Rgb,
    pub user: Rgb,
    pub assistant: Rgb,
    pub thinking: Rgb,
    pub tool: Rgb,
    pub success: Rgb,
    pub warning: Rgb,
    pub error: Rgb,
    pub selection: Rgb,
    pub code: Rgb,
    pub diff_add: Rgb,
    pub diff_del: Rgb,
    pub meter_ok: Rgb,
    pub meter_warn: Rgb,
    pub meter_crit: Rgb,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub name: String,
    pub dark: bool,
    /// Use the terminal's own default foreground/background (mono, NO_COLOR).
    #[serde(default)]
    pub terminal_default: bool,
    pub colors: Colors,
}

fn c(s: &str) -> Rgb {
    Rgb::parse(s).expect("valid built-in colour")
}

pub fn low_dark() -> Theme {
    Theme {
        name: "low-dark".into(),
        dark: true,
        terminal_default: false,
        colors: Colors {
            background: c("#15171b"),
            surface: c("#1d2026"),
            border: c("#30353f"),
            text: c("#d8dbe2"),
            text_muted: c("#8a92a0"),
            accent: c("#5fbfa6"),
            user: c("#8fb8ff"),
            assistant: c("#d8dbe2"),
            thinking: c("#7d8597"),
            tool: c("#c9a86a"),
            success: c("#6fcf8f"),
            warning: c("#e6b450"),
            error: c("#ef6b73"),
            selection: c("#2b3a4a"),
            code: c("#b8c4d6"),
            diff_add: c("#6fcf8f"),
            diff_del: c("#ef6b73"),
            meter_ok: c("#5fbfa6"),
            meter_warn: c("#e6b450"),
            meter_crit: c("#ef6b73"),
        },
    }
}

pub fn low_light() -> Theme {
    Theme {
        name: "low-light".into(),
        dark: false,
        terminal_default: false,
        colors: Colors {
            background: c("#fafaf7"),
            surface: c("#f0f0ea"),
            border: c("#d4d4cc"),
            text: c("#24262b"),
            text_muted: c("#6b7280"),
            accent: c("#16806b"),
            user: c("#2563c9"),
            assistant: c("#24262b"),
            thinking: c("#7a808c"),
            tool: c("#8a5a00"),
            success: c("#1d8a4a"),
            warning: c("#a86a00"),
            error: c("#c2353f"),
            selection: c("#d9e8ff"),
            code: c("#3d4452"),
            diff_add: c("#1d8a4a"),
            diff_del: c("#c2353f"),
            meter_ok: c("#16806b"),
            meter_warn: c("#a86a00"),
            meter_crit: c("#c2353f"),
        },
    }
}

pub fn high_contrast() -> Theme {
    Theme {
        name: "high-contrast".into(),
        dark: true,
        terminal_default: false,
        colors: Colors {
            background: c("#000000"),
            surface: c("#101010"),
            border: c("#ffffff"),
            text: c("#ffffff"),
            text_muted: c("#c8c8c8"),
            accent: c("#00e5ff"),
            user: c("#ffff00"),
            assistant: c("#ffffff"),
            thinking: c("#bdbdbd"),
            tool: c("#ffb000"),
            success: c("#00ff6a"),
            warning: c("#ffd000"),
            error: c("#ff4040"),
            selection: c("#303060"),
            code: c("#e0e0ff"),
            diff_add: c("#00ff6a"),
            diff_del: c("#ff4040"),
            meter_ok: c("#00e5ff"),
            meter_warn: c("#ffd000"),
            meter_crit: c("#ff4040"),
        },
    }
}

/// No colours at all: the terminal's defaults with bold/dim for structure.
pub fn mono() -> Theme {
    let g = |s: &str| c(s);
    Theme {
        name: "mono".into(),
        dark: true,
        terminal_default: true,
        colors: Colors {
            background: g("#000000"),
            surface: g("#111111"),
            border: g("#808080"),
            text: g("#ffffff"),
            text_muted: g("#a0a0a0"),
            accent: g("#ffffff"),
            user: g("#ffffff"),
            assistant: g("#ffffff"),
            thinking: g("#a0a0a0"),
            tool: g("#ffffff"),
            success: g("#ffffff"),
            warning: g("#ffffff"),
            error: g("#ffffff"),
            selection: g("#404040"),
            code: g("#ffffff"),
            diff_add: g("#ffffff"),
            diff_del: g("#a0a0a0"),
            meter_ok: g("#ffffff"),
            meter_warn: g("#ffffff"),
            meter_crit: g("#ffffff"),
        },
    }
}

pub const BUILTIN: &[&str] = &["low-dark", "low-light", "high-contrast", "mono"];

pub fn builtin(name: &str) -> Option<Theme> {
    match name {
        "low-dark" | "dark" => Some(low_dark()),
        "low-light" | "light" => Some(low_light()),
        "high-contrast" | "contrast" => Some(high_contrast()),
        "mono" | "none" => Some(mono()),
        _ => None,
    }
}

/// Partial theme file: any colour may be omitted.
#[derive(Deserialize)]
struct ThemeFile {
    #[serde(default)]
    dark: Option<bool>,
    #[serde(default)]
    base: Option<String>,
    #[serde(default)]
    colors: toml::Table,
}

/// Load a theme by name: built-in, or `<themes_dir>/<name>.toml`. `NO_COLOR` forces mono.
pub fn load(themes_dir: &Path, name: &str) -> Result<Theme, String> {
    if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
        return Ok(mono());
    }
    if let Some(t) = builtin(name) {
        return Ok(t);
    }
    let path = themes_dir.join(format!("{name}.toml"));
    let text = std::fs::read_to_string(&path).map_err(|_| {
        format!(
            "unknown theme `{name}` (built-in: {}; custom themes go in {})",
            BUILTIN.join(", "),
            themes_dir.display()
        )
    })?;
    let file: ThemeFile = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut theme = builtin(file.base.as_deref().unwrap_or("low-dark")).unwrap_or_else(low_dark);
    theme.name = name.to_string();
    if let Some(d) = file.dark {
        theme.dark = d;
    }
    let mut base = toml::Table::try_from(&theme.colors).map_err(|e| e.to_string())?;
    for (k, v) in file.colors {
        base.insert(k, v);
    }
    theme.colors = base
        .try_into()
        .map_err(|e: toml::de::Error| format!("{}: {e}", path.display()))?;
    Ok(theme)
}

/// Names of built-in and custom themes.
pub fn available(themes_dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = BUILTIN.iter().map(|s| s.to_string()).collect();
    if let Ok(rd) = std::fs::read_dir(themes_dir) {
        for e in rd.flatten() {
            if let Some(n) = e.path().file_stem().and_then(|s| s.to_str())
                && e.path().extension().is_some_and(|x| x == "toml")
            {
                names.push(n.to_string());
            }
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_parse_and_downgrade() {
        assert_eq!(Rgb::parse("#5fbfa6"), Some(Rgb(0x5f, 0xbf, 0xa6)));
        assert_eq!(Rgb::parse("nope"), None);
        assert_eq!(Rgb(0, 0, 0).to_ansi256(), 16);
        assert_eq!(Rgb(255, 0, 0).to_ansi256(), 196);
    }

    #[test]
    fn custom_theme_overrides_a_base() {
        let dir = std::env::temp_dir().join(format!("low-themes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("sunset.toml"),
            "base = \"low-light\"\n[colors]\naccent = \"#ff6600\"\n",
        )
        .unwrap();
        let t = load(&dir, "sunset").unwrap();
        assert_eq!(t.colors.accent, Rgb(0xff, 0x66, 0x00));
        assert_eq!(t.colors.background, low_light().colors.background);
        assert!(load(&dir, "missing").is_err());
        assert!(available(&dir).contains(&"sunset".to_string()));
    }
}
