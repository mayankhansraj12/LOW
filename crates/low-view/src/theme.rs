//! Themes shared by the TUI and the GUI.
//!
//! A theme is a set of semantic colours. Built-ins: `low-dark`, `low-light`,
//! `high-contrast`, `mono` (used when `NO_COLOR` is set); their values are those of
//! `docs/design/tokens.toml`. Custom themes are TOML files in `<config>/themes/<name>.toml`;
//! missing keys fall back to the theme named by `base` (`low-dark` by default). The desktop
//! apps derive their extra colours from a theme with [`crate::Palette::resolve`].

use crate::tokens::Tokens;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

/// The 20 base colour roles: the keys of `[colors]` in a theme file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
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

impl Colors {
    /// The role names, in the order of the token file.
    pub const ROLES: [&'static str; 20] = [
        "background",
        "surface",
        "border",
        "text",
        "text_muted",
        "accent",
        "user",
        "assistant",
        "thinking",
        "tool",
        "success",
        "warning",
        "error",
        "selection",
        "code",
        "diff_add",
        "diff_del",
        "meter_ok",
        "meter_warn",
        "meter_crit",
    ];

    /// Every role with its colour, in the order of [`Colors::ROLES`].
    pub fn entries(&self) -> [(&'static str, Rgb); 20] {
        [
            ("background", self.background),
            ("surface", self.surface),
            ("border", self.border),
            ("text", self.text),
            ("text_muted", self.text_muted),
            ("accent", self.accent),
            ("user", self.user),
            ("assistant", self.assistant),
            ("thinking", self.thinking),
            ("tool", self.tool),
            ("success", self.success),
            ("warning", self.warning),
            ("error", self.error),
            ("selection", self.selection),
            ("code", self.code),
            ("diff_add", self.diff_add),
            ("diff_del", self.diff_del),
            ("meter_ok", self.meter_ok),
            ("meter_warn", self.meter_warn),
            ("meter_crit", self.meter_crit),
        ]
    }

    /// A role by name.
    pub fn get(&self, role: &str) -> Option<Rgb> {
        self.entries()
            .into_iter()
            .find_map(|(name, rgb)| (name == role).then_some(rgb))
    }
}

/// The `[app]` table of a theme file: opaque derived roles set by hand instead of derived
/// from the base roles (ui-spec.md, 3.3). Layers cannot be set.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct AppColors {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_bubble: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_subtle: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border_strong: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_strong: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_disabled: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent_hover: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent_pressed: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_accent: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_error: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_quiet: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning_quiet: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub success_quiet: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_add_quiet: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_del_quiet: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_primary: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raised: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<Rgb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink: Option<Rgb>,
}

impl AppColors {
    /// The keys `[app]` accepts, in the order of the token file.
    pub const ROLES: [&'static str; 22] = [
        "sidebar",
        "overlay",
        "user_bubble",
        "border_subtle",
        "border_strong",
        "text_strong",
        "text_disabled",
        "accent_hover",
        "accent_pressed",
        "on_accent",
        "on_error",
        "quiet",
        "error_quiet",
        "warning_quiet",
        "success_quiet",
        "diff_add_quiet",
        "diff_del_quiet",
        "primary",
        "on_primary",
        "raised",
        "control",
        "ink",
    ];

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub name: String,
    pub dark: bool,
    /// Derive the app's extra colours with the `high_contrast` profile (ui-spec.md, 3.3).
    #[serde(default)]
    pub high_contrast: bool,
    /// Use the terminal's own default foreground/background (mono, NO_COLOR).
    #[serde(default)]
    pub terminal_default: bool,
    pub colors: Colors,
    /// Derived roles the theme file sets itself (its `[app]` table).
    #[serde(default, skip_serializing_if = "AppColors::is_empty")]
    pub app: AppColors,
}

pub const BUILTIN: &[&str] = &["low-dark", "low-light", "high-contrast", "mono"];

/// A built-in theme by name (or its short alias), with the values of `tokens.toml`.
pub fn builtin(name: &str) -> Option<Theme> {
    let name = match name {
        "low-dark" | "dark" => "low-dark",
        "low-light" | "light" => "low-light",
        "high-contrast" | "contrast" => "high-contrast",
        "mono" | "none" => "mono",
        _ => return None,
    };
    let t = Tokens::get().themes.get(name)?;
    Some(Theme {
        name: name.to_string(),
        dark: t.dark,
        high_contrast: t.high_contrast,
        // The terminal program draws `mono` with the terminal's own colours.
        terminal_default: name == "mono",
        colors: t.colors.clone(),
        app: AppColors::default(),
    })
}

fn known(name: &str) -> Theme {
    builtin(name).expect("tokens.toml has every built-in theme")
}

pub fn low_dark() -> Theme {
    known("low-dark")
}

pub fn low_light() -> Theme {
    known("low-light")
}

pub fn high_contrast() -> Theme {
    known("high-contrast")
}

/// No colours at all: the terminal's defaults with bold/dim for structure.
pub fn mono() -> Theme {
    known("mono")
}

/// Partial theme file: any colour may be omitted.
#[derive(Deserialize)]
struct ThemeFile {
    #[serde(default)]
    dark: Option<bool>,
    #[serde(default)]
    high_contrast: Option<bool>,
    #[serde(default)]
    base: Option<String>,
    #[serde(default)]
    colors: toml::Table,
    #[serde(default)]
    app: toml::Table,
}

/// A theme from the text of a theme file. Errors name the key that is wrong.
pub fn parse(name: &str, text: &str) -> Result<Theme, String> {
    let file: ThemeFile = toml::from_str(text).map_err(|e| e.to_string())?;
    let unknown = |table: &toml::Table, keys: &[&str], what: &str| -> Result<(), String> {
        match table.keys().find(|k| !keys.contains(&k.as_str())) {
            Some(k) => Err(format!(
                "unknown key `{k}` in [{what}] (known: {})",
                keys.join(", ")
            )),
            None => Ok(()),
        }
    };
    unknown(&file.colors, &Colors::ROLES, "colors")?;
    unknown(&file.app, &AppColors::ROLES, "app")?;

    let mut theme = builtin(file.base.as_deref().unwrap_or("low-dark")).unwrap_or_else(low_dark);
    theme.name = name.to_string();
    if let Some(d) = file.dark {
        theme.dark = d;
    }
    if let Some(h) = file.high_contrast {
        theme.high_contrast = h;
    }
    let mut colors = toml::Table::try_from(&theme.colors).map_err(|e| e.to_string())?;
    colors.extend(file.colors);
    theme.colors = colors
        .try_into()
        .map_err(|e: toml::de::Error| format!("[colors]: {e}"))?;
    let mut app = toml::Table::try_from(&theme.app).map_err(|e| e.to_string())?;
    app.extend(file.app);
    theme.app = app
        .try_into()
        .map_err(|e: toml::de::Error| format!("[app]: {e}"))?;
    Ok(theme)
}

/// Load a theme by name: built-in, or `<themes_dir>/<name>.toml`, a plain file name only
/// (as [`find`]). `NO_COLOR` forces mono.
pub fn load(themes_dir: &Path, name: &str) -> Result<Theme, String> {
    if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
        return Ok(mono());
    }
    find(themes_dir, name)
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

/// A name a custom theme file can have: no folders, nothing hidden.
fn theme_file_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\'])
}

/// The themes Settings offers: the built-in ones first, then the custom ones by name. A
/// file named like a built-in theme (or its alias) is never loaded, so it is not listed.
pub fn names(themes_dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = BUILTIN.iter().map(|s| s.to_string()).collect();
    let mut custom: Vec<String> = available(themes_dir)
        .into_iter()
        .filter(|n| builtin(n).is_none() && theme_file_name(n))
        .collect();
    custom.sort();
    custom.dedup();
    names.extend(custom);
    names
}

/// A built-in theme or `<themes_dir>/<name>.toml`, chosen by name. Unlike [`load`],
/// `NO_COLOR` does not turn it into `mono`: the app asked for this one.
pub fn find(themes_dir: &Path, name: &str) -> Result<Theme, String> {
    if let Some(t) = builtin(name) {
        return Ok(t);
    }
    let unknown = || {
        format!(
            "unknown theme `{name}` (built-in: {}; custom themes go in {})",
            BUILTIN.join(", "),
            themes_dir.display()
        )
    };
    if !theme_file_name(name) {
        return Err(unknown());
    }
    let path = themes_dir.join(format!("{name}.toml"));
    let text = std::fs::read_to_string(&path).map_err(|_| unknown())?;
    parse(name, &text).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_theme_name_never_leaves_the_themes_folder() {
        let root = std::env::temp_dir().join(format!("low-theme-escape-{}", std::process::id()));
        let themes = root.join("themes");
        std::fs::create_dir_all(&themes).unwrap();
        std::fs::write(root.join("outside.toml"), "name = \"outside\"\n").unwrap();
        for name in ["../outside", "..\\outside", ".hidden", "a/b"] {
            assert!(super::find(&themes, name).is_err(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    use super::*;
    use crate::tokens::Palette;

    #[test]
    fn colours_parse_and_downgrade() {
        assert_eq!(Rgb::parse("#5fbfa6"), Some(Rgb(0x5f, 0xbf, 0xa6)));
        assert_eq!(Rgb::parse("nope"), None);
        assert_eq!(Rgb(0, 0, 0).to_ansi256(), 16);
        assert_eq!(Rgb(255, 0, 0).to_ansi256(), 196);
    }

    #[test]
    fn built_in_themes_are_the_token_files() {
        let tokens = Tokens::get();
        let mut names: Vec<&str> = tokens.themes.keys().map(String::as_str).collect();
        names.sort_unstable();
        let mut builtins = BUILTIN.to_vec();
        builtins.sort_unstable();
        assert_eq!(names, builtins);
        for name in BUILTIN {
            let theme = builtin(name).unwrap();
            let t = &tokens.themes[*name];
            assert_eq!(theme.name, *name);
            assert_eq!(theme.colors, t.colors, "{name}");
            assert_eq!((theme.dark, theme.high_contrast), (t.dark, t.high_contrast));
            assert_eq!(theme.terminal_default, *name == "mono");
            assert!(theme.app.is_empty());
        }
        assert_eq!(builtin("dark"), Some(low_dark()));
        assert_eq!(builtin("contrast"), Some(high_contrast()));
        assert_eq!(builtin("none"), Some(mono()));
        assert_eq!(
            builtin("light").unwrap().colors.accent,
            Rgb(0x33, 0x40, 0xc2)
        );
    }

    /// Ink, paper and one light (ui-spec.md 3.2): the brand's ink lifted into the dark
    /// surfaces, paper with ink text in the light theme, the lit ink as `accent`, and a
    /// neutral `tool`.
    #[test]
    fn built_ins_carry_the_brand_palette() {
        let (d, l, h) = (
            low_dark().colors,
            low_light().colors,
            high_contrast().colors,
        );
        let rgb = |s| Rgb::parse(s).unwrap();
        for (got, want) in [
            (d.background, "#121218"),
            (d.surface, "#1a1a24"),
            (d.text, "#e4e4ec"),
            (d.text_muted, "#9c9cb0"),
            (d.accent, "#8f9dff"),
            (d.meter_ok, "#8f9dff"),
            (d.tool, "#a8a8bc"),
            (d.error, "#e58f95"),
            (l.background, "#ffffff"),
            (l.text, "#15151f"),
            (l.assistant, "#15151f"),
            (l.text_muted, "#5c5c70"),
            (l.accent, "#3340c2"),
            (l.user, "#3340c2"),
            (l.tool, "#55556a"),
            (h.error, "#ff9090"),
            (h.text_muted, "#d2d2d2"),
        ] {
            assert_eq!(got, rgb(want));
        }
        // The light theme's text is the brand's ink.
        assert_eq!(l.text, crate::brand::MARK.ink_rgb());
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

        std::fs::write(dir.join("typo.toml"), "[app]\nsidebarr = \"#000000\"\n").unwrap();
        let err = load(&dir, "typo").unwrap_err();
        assert!(
            err.contains("typo.toml") && err.contains("`sidebarr`"),
            "{err}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_theme_of_base_colours_only_resolves() {
        let t = parse(
            "dusk",
            "base = \"low-dark\"\ndark = true\n[colors]\nbackground = \"#1b1d2a\"\n\
             accent = \"#e0af68\"\nuser = \"#7aa2f7\"\n",
        )
        .unwrap();
        assert!(t.app.is_empty() && !t.high_contrast);
        let p = Palette::resolve(&t);
        assert_eq!(p.base, t.colors);
        // Derived from the file's colours, not copied from the base theme.
        assert_eq!(p.sidebar, Rgb(0x1b, 0x1d, 0x2a).mix(Rgb(0, 0, 0), 0.22));
        assert_eq!(p.accent_soft.color, Rgb(0xe0, 0xaf, 0x68));
        assert_ne!(p.sidebar, Palette::resolve(&low_dark()).sidebar);
    }

    #[test]
    fn app_overrides_apply_and_unknown_keys_are_named() {
        let t = parse(
            "dusk",
            "base = \"low-dark\"\n[colors]\naccent = \"#e0af68\"\n[app]\nsidebar = \"#14151c\"\n",
        )
        .unwrap();
        assert_eq!(t.app.sidebar, Some(Rgb(0x14, 0x15, 0x1c)));
        let p = Palette::resolve(&t);
        assert_eq!(p.sidebar, Rgb(0x14, 0x15, 0x1c));
        assert_eq!(p.overlay, Palette::resolve(&low_dark()).overlay);

        let err = parse("x", "[app]\nhover = \"#ffffff\"\n").unwrap_err();
        assert!(err.contains("`hover`") && err.contains("[app]"), "{err}");
        let err = parse("x", "[colors]\nbackgrond = \"#ffffff\"\n").unwrap_err();
        assert!(
            err.contains("`backgrond`") && err.contains("[colors]"),
            "{err}"
        );
        let err = parse("x", "[app]\nsidebar = \"red\"\n").unwrap_err();
        assert!(err.contains("bad colour `red`"), "{err}");
    }

    #[test]
    fn high_contrast_is_inherited_or_set() {
        let t = parse("hc", "base = \"high-contrast\"\n").unwrap();
        assert!(t.high_contrast && t.dark);
        let t = parse("soft", "base = \"high-contrast\"\nhigh_contrast = false\n").unwrap();
        assert!(!t.high_contrast);
        let t = parse("bold", "high_contrast = true\n").unwrap();
        assert!(t.high_contrast);
        assert!(Palette::resolve(&t).high_contrast);
    }
}
