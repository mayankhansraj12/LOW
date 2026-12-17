//! Design tokens: the visual constants of the desktop apps, read from
//! `docs/design/tokens.toml` (ui-spec.md, section 3), and the [`Palette`] derived from a
//! [`Theme`].
//!
//! The file is embedded and parsed once, on the first [`Tokens::get`]. [`Palette::resolve`]
//! turns any theme, built-in or custom, into everything the apps paint with: the 20 base
//! roles, the opaque derived roles and the translucent layers, following the `[derive.*]`
//! tables of the file. The macOS app gets the same values from `Tokens.generated.swift`
//! (written by `examples/design_tokens.rs`) and from the host.
//!
//! In this crate's own tests every table is parsed with `deny_unknown_fields`, so a key
//! added to the file without a field here fails the tests; other builds ignore such keys.

use crate::theme::{Colors, Rgb, Theme};
use low_types::SessionStatus;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// `docs/design/tokens.toml`, as built into the program.
pub const SOURCE: &str = include_str!("../../../docs/design/tokens.toml");

/// The side of the grid icon paths are drawn on.
pub const ICON_GRID: f32 = 16.0;
/// The side of the grid status and to-do glyphs are drawn on.
pub const GLYPH_GRID: f32 = 12.0;

/// One plain token, with what kind of value it is (for the generators).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TokenValue {
    /// A length in points, a fraction or a scale.
    Number(f32),
    /// A count, a duration in milliseconds, a rate or a number of bytes.
    Count(u64),
    Flag(bool),
    /// A width and a height in points.
    Pair([f32; 2]),
}

impl From<f32> for TokenValue {
    fn from(v: f32) -> Self {
        Self::Number(v)
    }
}

impl From<u32> for TokenValue {
    fn from(v: u32) -> Self {
        Self::Count(v.into())
    }
}

impl From<usize> for TokenValue {
    fn from(v: usize) -> Self {
        Self::Count(v as u64)
    }
}

impl From<bool> for TokenValue {
    fn from(v: bool) -> Self {
        Self::Flag(v)
    }
}

impl From<[f32; 2]> for TokenValue {
    fn from(v: [f32; 2]) -> Self {
        Self::Pair(v)
    }
}

/// A table of plain tokens: one public field per key, and `entries()` listing them in the
/// file's order. Fields after `nested` are sub-tables, left out of `entries()`.
macro_rules! table {
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            $( $(#[$fmeta:meta])* $field:ident : $ty:ty ),* $(,)?
        }
        $( nested { $( $(#[$nmeta:meta])* $nfield:ident : $nty:ty ),* $(,)? } )?
    ) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Deserialize)]
        #[cfg_attr(test, serde(deny_unknown_fields))]
        pub struct $name {
            $( $(#[$fmeta])* pub $field: $ty, )*
            $( $( $(#[$nmeta])* pub $nfield: $nty, )* )?
        }

        impl $name {
            /// Every plain token of the table by key, in the order of the token file.
            pub fn entries(&self) -> Vec<(&'static str, TokenValue)> {
                vec![$( (stringify!($field), TokenValue::from(self.$field)) ),*]
            }
        }
    };
}

/// Everything in `tokens.toml`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Tokens {
    pub version: u32,
    /// The built-in themes by name: base roles, flags and the expected derived roles.
    pub themes: BTreeMap<String, ThemeTokens>,
    pub derive: Derive,
    /// The base role that colours each syntax class.
    pub syntax: Syntax,
    /// The colours of a chart's series (ui-spec.md, 6.13).
    pub chart: ChartTokens,
    /// Colour role and glyph of each session state (ui-spec.md, 5.9).
    pub status: StatusTokens,
    pub font: Fonts,
    #[serde(rename = "type")]
    pub type_scale: TypeScale,
    pub text_scale: TextScale,
    pub space: Space,
    pub radius: Radius,
    pub stroke: Strokes,
    pub size: Sizes,
    pub layout: Layout,
    /// How much of long content is shown before the user asks for more (ui-spec.md, 7.7).
    pub limits: Limits,
    pub elevation: Elevation,
    pub motion: Motion,
    /// What low-memory mode changes (ui-spec.md, 10.3).
    pub low_memory: LowMemory,
    /// The icon set, on a 16 x 16 grid.
    pub icons: BTreeMap<String, IconPaths>,
    /// Status and to-do glyphs, on a 12 x 12 grid.
    pub glyphs: BTreeMap<String, IconPaths>,
}

impl Tokens {
    /// The tokens built into the program.
    pub fn get() -> &'static Tokens {
        static TOKENS: OnceLock<Tokens> = OnceLock::new();
        TOKENS.get_or_init(|| Tokens::parse(SOURCE).expect("docs/design/tokens.toml is valid"))
    }

    /// Parse the text of a token file.
    pub fn parse(text: &str) -> Result<Tokens, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }

    /// The control and row sizes of a density.
    pub fn sizes(&self, density: Density) -> &SizeSet {
        match density {
            Density::Comfortable => &self.size.comfortable,
            Density::Compact => &self.size.compact,
        }
    }

    /// An icon (16 x 16) by name, e.g. `search`.
    pub fn icon(&self, name: &str) -> Option<&IconPaths> {
        self.icons.get(name)
    }

    /// A status or to-do glyph (12 x 12) by name, e.g. `ring_dot`.
    pub fn glyph(&self, name: &str) -> Option<&IconPaths> {
        self.glyphs.get(name)
    }
}

/// Settings › Appearance › Density. Compact swaps the size table and nothing else.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    #[default]
    Comfortable,
    Compact,
}

// ---------------------------------------------------------------------------------------
// Colour

/// `[themes.<name>]`: a built-in theme.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct ThemeTokens {
    pub dark: bool,
    pub high_contrast: bool,
    /// The derivation profile, `dark`, `light` or `high_contrast`; it follows the flags.
    pub profile: String,
    pub colors: Colors,
    /// What [`Palette::resolve`] must produce for this theme (test vectors).
    pub derived: Derived,
}

/// The opaque derived roles (ui-spec.md, 3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Derived {
    pub sidebar: Rgb,
    pub overlay: Rgb,
    pub user_bubble: Rgb,
    pub border_subtle: Rgb,
    pub border_strong: Rgb,
    pub text_strong: Rgb,
    pub text_disabled: Rgb,
    pub accent_hover: Rgb,
    pub accent_pressed: Rgb,
    pub on_accent: Rgb,
    pub on_error: Rgb,
    /// Trace and reasoning text: recedes, and still reads at 4.5 : 1 on `background`.
    pub quiet: Rgb,
    /// The glyphs of failures the agent handled, and of other quiet marks.
    pub error_quiet: Rgb,
    pub warning_quiet: Rgb,
    pub success_quiet: Rgb,
    /// Line counts at rest (`+18 −4`).
    pub diff_add_quiet: Rgb,
    pub diff_del_quiet: Rgb,
    /// The primary button's fill and its text: paper on ink, ink on paper.
    pub primary: Rgb,
    pub on_primary: Rgb,
    /// The fill of raised surfaces: the composer, cards, the step being opened.
    pub raised: Rgb,
    /// The fill of a soft secondary button (no outline; high contrast keeps one).
    pub control: Rgb,
    /// Marks that are data and not live: single-series chart bars, progress that is done.
    pub ink: Rgb,
}

/// `[derive]`: how the extended roles come from the base roles.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Derive {
    pub dark: Profile,
    pub light: Profile,
    pub high_contrast: Profile,
    pub on: OnRule,
}

impl Derive {
    /// The profile a theme uses: `high_contrast` when its flag is set, else `dark` or
    /// `light` by its `dark` flag.
    pub fn profile(&self, theme: &Theme) -> &Profile {
        if theme.high_contrast {
            &self.high_contrast
        } else if theme.dark {
            &self.dark
        } else {
            &self.light
        }
    }
}

/// `[derive.<profile>]`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Profile {
    pub mix: MixRules,
    pub layer: LayerRules,
}

/// `role = [a, b, t]`: `mix(a, b, t)`, where `a` and `b` are base roles or `#rrggbb`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Mix(pub String, pub String, pub f64);

/// `role = [colour, alpha]`: a base role or `#rrggbb` drawn at that opacity.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct LayerRule(pub String, pub f64);

/// `[derive.<profile>.mix]`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct MixRules {
    pub sidebar: Mix,
    pub overlay: Mix,
    pub user_bubble: Mix,
    pub border_subtle: Mix,
    pub border_strong: Mix,
    pub text_strong: Mix,
    pub text_disabled: Mix,
    pub accent_hover: Mix,
    pub accent_pressed: Mix,
    pub quiet: Mix,
    pub error_quiet: Mix,
    pub warning_quiet: Mix,
    pub success_quiet: Mix,
    pub diff_add_quiet: Mix,
    pub diff_del_quiet: Mix,
    pub primary: Mix,
    pub on_primary: Mix,
    pub raised: Mix,
    pub control: Mix,
    pub ink: Mix,
}

/// `[derive.<profile>.layer]`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct LayerRules {
    pub hover: LayerRule,
    pub pressed: LayerRule,
    pub selected: LayerRule,
    pub accent_soft: LayerRule,
    pub success_soft: LayerRule,
    pub warning_soft: LayerRule,
    pub error_soft: LayerRule,
    pub diff_add_bg: LayerRule,
    pub diff_del_bg: LayerRule,
    /// The changed words of a removed and an added line that pair (ui-spec.md, 5.23).
    pub diff_add_word: LayerRule,
    pub diff_del_word: LayerRule,
    /// A saved review comment's fill.
    pub note_bg: LayerRule,
    pub scrim: LayerRule,
    pub shadow: LayerRule,
    /// The 1 pt top edge of raised surfaces.
    pub highlight: LayerRule,
    /// The composer's focus ring and the lit dot.
    pub glow: LayerRule,
}

/// `[derive.on]`: text and icons on a fill of `accent` or `error`. With
/// `d = mix(source, #000000, dark_mix)`, the colour is `d` when it contrasts with the
/// source at least as well as white does, else white.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct OnRule {
    pub on_accent: String,
    pub on_error: String,
    pub dark_mix: f64,
}

/// A colour drawn at an opacity over whatever is below it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub color: Rgb,
    /// Opacity, 0 to 1.
    #[serde(serialize_with = "serialize_alpha")]
    pub alpha: f32,
}

impl Layer {
    /// The opaque colour this layer gives over `below`, rounded to whole channel values
    /// (how a screen shows it, and how ui-spec.md 3.4 computes its ratios).
    pub fn over(self, below: Rgb) -> Rgb {
        below.mix(self.color, decimal(self.alpha))
    }
}

/// An opacity as the decimal the token file writes (0.12), not the nearest f32 widened
/// (0.11999999731779099).
fn decimal(alpha: f32) -> f64 {
    (f64::from(alpha) * 1e6).round() / 1e6
}

fn serialize_alpha<S: serde::Serializer>(alpha: &f32, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_f64(decimal(*alpha))
}

const BLACK: Rgb = Rgb(0, 0, 0);
const WHITE: Rgb = Rgb(255, 255, 255);

impl Rgb {
    /// `a + (b - a) * t` per sRGB channel, rounded half up (ui-spec.md, 3.3).
    pub fn mix(self, to: Rgb, t: f64) -> Rgb {
        let ch = |a: u8, b: u8| {
            let (a, b) = (f64::from(a), f64::from(b));
            (a + (b - a) * t + 0.5).floor().clamp(0.0, 255.0) as u8
        };
        Rgb(ch(self.0, to.0), ch(self.1, to.1), ch(self.2, to.2))
    }

    /// WCAG 2 relative luminance, 0 for black to 1 for white.
    pub fn luminance(self) -> f64 {
        let lin = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(self.0) + 0.7152 * lin(self.1) + 0.0722 * lin(self.2)
    }
}

/// The WCAG 2 contrast ratio of two colours, from 1 (none) to 21 (black on white).
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (la, lb) = (a.luminance(), b.luminance());
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Every colour of a theme as the apps use it. Serialised for the macOS app
/// (`Hello.theme`), which decodes it with the generated `Palette`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Palette {
    /// The 20 base roles.
    pub base: Colors,
    pub sidebar: Rgb,
    pub overlay: Rgb,
    pub user_bubble: Rgb,
    pub border_subtle: Rgb,
    pub border_strong: Rgb,
    pub text_strong: Rgb,
    pub text_disabled: Rgb,
    pub accent_hover: Rgb,
    pub accent_pressed: Rgb,
    pub on_accent: Rgb,
    pub on_error: Rgb,
    pub quiet: Rgb,
    pub error_quiet: Rgb,
    pub warning_quiet: Rgb,
    pub success_quiet: Rgb,
    pub diff_add_quiet: Rgb,
    pub diff_del_quiet: Rgb,
    pub primary: Rgb,
    pub on_primary: Rgb,
    pub raised: Rgb,
    pub control: Rgb,
    pub ink: Rgb,
    pub hover: Layer,
    pub pressed: Layer,
    pub selected: Layer,
    pub accent_soft: Layer,
    pub success_soft: Layer,
    pub warning_soft: Layer,
    pub error_soft: Layer,
    pub diff_add_bg: Layer,
    pub diff_del_bg: Layer,
    pub diff_add_word: Layer,
    pub diff_del_word: Layer,
    pub note_bg: Layer,
    pub scrim: Layer,
    pub shadow: Layer,
    pub highlight: Layer,
    pub glow: Layer,
    pub high_contrast: bool,
    pub dark: bool,
}

impl Palette {
    /// Every colour `t` of the way from this palette to `to` (0 is this one, 1 is `to`):
    /// the frames of a theme cross-fade (plan-frontier 1.7 #19). Flags are `to`'s.
    pub fn mix(&self, to: &Palette, t: f64) -> Palette {
        let t = t.clamp(0.0, 1.0);
        let layer = |a: Layer, b: Layer| Layer {
            color: a.color.mix(b.color, t),
            alpha: a.alpha + (b.alpha - a.alpha) * t as f32,
        };
        let (a, b) = (&self.base, &to.base);
        Palette {
            base: crate::theme::Colors {
                background: a.background.mix(b.background, t),
                surface: a.surface.mix(b.surface, t),
                border: a.border.mix(b.border, t),
                text: a.text.mix(b.text, t),
                text_muted: a.text_muted.mix(b.text_muted, t),
                accent: a.accent.mix(b.accent, t),
                user: a.user.mix(b.user, t),
                assistant: a.assistant.mix(b.assistant, t),
                thinking: a.thinking.mix(b.thinking, t),
                tool: a.tool.mix(b.tool, t),
                success: a.success.mix(b.success, t),
                warning: a.warning.mix(b.warning, t),
                error: a.error.mix(b.error, t),
                selection: a.selection.mix(b.selection, t),
                code: a.code.mix(b.code, t),
                diff_add: a.diff_add.mix(b.diff_add, t),
                diff_del: a.diff_del.mix(b.diff_del, t),
                meter_ok: a.meter_ok.mix(b.meter_ok, t),
                meter_warn: a.meter_warn.mix(b.meter_warn, t),
                meter_crit: a.meter_crit.mix(b.meter_crit, t),
            },
            sidebar: self.sidebar.mix(to.sidebar, t),
            overlay: self.overlay.mix(to.overlay, t),
            user_bubble: self.user_bubble.mix(to.user_bubble, t),
            border_subtle: self.border_subtle.mix(to.border_subtle, t),
            border_strong: self.border_strong.mix(to.border_strong, t),
            text_strong: self.text_strong.mix(to.text_strong, t),
            text_disabled: self.text_disabled.mix(to.text_disabled, t),
            accent_hover: self.accent_hover.mix(to.accent_hover, t),
            accent_pressed: self.accent_pressed.mix(to.accent_pressed, t),
            on_accent: self.on_accent.mix(to.on_accent, t),
            on_error: self.on_error.mix(to.on_error, t),
            quiet: self.quiet.mix(to.quiet, t),
            error_quiet: self.error_quiet.mix(to.error_quiet, t),
            warning_quiet: self.warning_quiet.mix(to.warning_quiet, t),
            success_quiet: self.success_quiet.mix(to.success_quiet, t),
            diff_add_quiet: self.diff_add_quiet.mix(to.diff_add_quiet, t),
            diff_del_quiet: self.diff_del_quiet.mix(to.diff_del_quiet, t),
            primary: self.primary.mix(to.primary, t),
            on_primary: self.on_primary.mix(to.on_primary, t),
            raised: self.raised.mix(to.raised, t),
            control: self.control.mix(to.control, t),
            ink: self.ink.mix(to.ink, t),
            hover: layer(self.hover, to.hover),
            pressed: layer(self.pressed, to.pressed),
            selected: layer(self.selected, to.selected),
            accent_soft: layer(self.accent_soft, to.accent_soft),
            success_soft: layer(self.success_soft, to.success_soft),
            warning_soft: layer(self.warning_soft, to.warning_soft),
            error_soft: layer(self.error_soft, to.error_soft),
            diff_add_bg: layer(self.diff_add_bg, to.diff_add_bg),
            diff_del_bg: layer(self.diff_del_bg, to.diff_del_bg),
            diff_add_word: layer(self.diff_add_word, to.diff_add_word),
            diff_del_word: layer(self.diff_del_word, to.diff_del_word),
            note_bg: layer(self.note_bg, to.note_bg),
            scrim: layer(self.scrim, to.scrim),
            shadow: layer(self.shadow, to.shadow),
            highlight: layer(self.highlight, to.highlight),
            glow: layer(self.glow, to.glow),
            high_contrast: to.high_contrast,
            dark: to.dark,
        }
    }

    /// The names of the layers, in the order of the token file.
    pub const LAYERS: [&'static str; 16] = [
        "hover",
        "pressed",
        "selected",
        "accent_soft",
        "success_soft",
        "warning_soft",
        "error_soft",
        "diff_add_bg",
        "diff_del_bg",
        "diff_add_word",
        "diff_del_word",
        "note_bg",
        "scrim",
        "shadow",
        "highlight",
        "glow",
    ];

    /// Base roles, derived roles and layers of a theme. Derived roles the theme sets in
    /// its `[app]` table replace the derived ones.
    pub fn resolve(theme: &Theme) -> Palette {
        let d = &Tokens::get().derive;
        let base = &theme.colors;
        let colour = |name: &str| -> Rgb {
            Rgb::parse(name)
                .filter(|_| name.starts_with('#'))
                .or_else(|| base.get(name))
                .unwrap_or_else(|| panic!("tokens.toml: `{name}` is not a base role"))
        };
        let mix = |m: &Mix| colour(&m.0).mix(colour(&m.1), m.2);
        let layer = |l: &LayerRule| Layer {
            color: colour(&l.0),
            alpha: l.1 as f32,
        };
        let on = |source: &str| {
            let s = colour(source);
            let dark = s.mix(BLACK, d.on.dark_mix);
            if contrast(s, dark) >= contrast(s, WHITE) {
                dark
            } else {
                WHITE
            }
        };
        let p = d.profile(theme);
        let (m, l) = (&p.mix, &p.layer);
        let app = &theme.app;
        let pick = |set: Option<Rgb>, derived: Rgb| set.unwrap_or(derived);
        Palette {
            base: base.clone(),
            sidebar: pick(app.sidebar, mix(&m.sidebar)),
            overlay: pick(app.overlay, mix(&m.overlay)),
            user_bubble: pick(app.user_bubble, mix(&m.user_bubble)),
            border_subtle: pick(app.border_subtle, mix(&m.border_subtle)),
            border_strong: pick(app.border_strong, mix(&m.border_strong)),
            text_strong: pick(app.text_strong, mix(&m.text_strong)),
            text_disabled: pick(app.text_disabled, mix(&m.text_disabled)),
            accent_hover: pick(app.accent_hover, mix(&m.accent_hover)),
            accent_pressed: pick(app.accent_pressed, mix(&m.accent_pressed)),
            on_accent: pick(app.on_accent, on(&d.on.on_accent)),
            on_error: pick(app.on_error, on(&d.on.on_error)),
            quiet: pick(app.quiet, mix(&m.quiet)),
            error_quiet: pick(app.error_quiet, mix(&m.error_quiet)),
            warning_quiet: pick(app.warning_quiet, mix(&m.warning_quiet)),
            success_quiet: pick(app.success_quiet, mix(&m.success_quiet)),
            diff_add_quiet: pick(app.diff_add_quiet, mix(&m.diff_add_quiet)),
            diff_del_quiet: pick(app.diff_del_quiet, mix(&m.diff_del_quiet)),
            primary: pick(app.primary, mix(&m.primary)),
            on_primary: pick(app.on_primary, mix(&m.on_primary)),
            raised: pick(app.raised, mix(&m.raised)),
            control: pick(app.control, mix(&m.control)),
            ink: pick(app.ink, mix(&m.ink)),
            hover: layer(&l.hover),
            pressed: layer(&l.pressed),
            selected: layer(&l.selected),
            accent_soft: layer(&l.accent_soft),
            success_soft: layer(&l.success_soft),
            warning_soft: layer(&l.warning_soft),
            error_soft: layer(&l.error_soft),
            diff_add_bg: layer(&l.diff_add_bg),
            diff_del_bg: layer(&l.diff_del_bg),
            diff_add_word: layer(&l.diff_add_word),
            diff_del_word: layer(&l.diff_del_word),
            note_bg: layer(&l.note_bg),
            scrim: layer(&l.scrim),
            shadow: layer(&l.shadow),
            highlight: layer(&l.highlight),
            glow: layer(&l.glow),
            high_contrast: theme.high_contrast,
            dark: theme.dark,
        }
    }

    /// The opaque derived roles.
    pub fn derived(&self) -> Derived {
        Derived {
            sidebar: self.sidebar,
            overlay: self.overlay,
            user_bubble: self.user_bubble,
            border_subtle: self.border_subtle,
            border_strong: self.border_strong,
            text_strong: self.text_strong,
            text_disabled: self.text_disabled,
            accent_hover: self.accent_hover,
            accent_pressed: self.accent_pressed,
            on_accent: self.on_accent,
            on_error: self.on_error,
            quiet: self.quiet,
            error_quiet: self.error_quiet,
            warning_quiet: self.warning_quiet,
            success_quiet: self.success_quiet,
            diff_add_quiet: self.diff_add_quiet,
            diff_del_quiet: self.diff_del_quiet,
            primary: self.primary,
            on_primary: self.on_primary,
            raised: self.raised,
            control: self.control,
            ink: self.ink,
        }
    }

    /// A colour by role name: a base role or an opaque derived role, as `[syntax]` and
    /// `[status]` name them.
    pub fn color(&self, role: &str) -> Option<Rgb> {
        let d = self.derived();
        let derived = match role {
            "sidebar" => d.sidebar,
            "overlay" => d.overlay,
            "user_bubble" => d.user_bubble,
            "border_subtle" => d.border_subtle,
            "border_strong" => d.border_strong,
            "text_strong" => d.text_strong,
            "text_disabled" => d.text_disabled,
            "accent_hover" => d.accent_hover,
            "accent_pressed" => d.accent_pressed,
            "on_accent" => d.on_accent,
            "on_error" => d.on_error,
            "quiet" => d.quiet,
            "error_quiet" => d.error_quiet,
            "warning_quiet" => d.warning_quiet,
            "success_quiet" => d.success_quiet,
            "diff_add_quiet" => d.diff_add_quiet,
            "diff_del_quiet" => d.diff_del_quiet,
            "primary" => d.primary,
            "on_primary" => d.on_primary,
            "raised" => d.raised,
            "control" => d.control,
            "ink" => d.ink,
            _ => return self.base.get(role),
        };
        Some(derived)
    }

    /// A layer by name.
    pub fn layer(&self, name: &str) -> Option<Layer> {
        Some(match name {
            "hover" => self.hover,
            "pressed" => self.pressed,
            "selected" => self.selected,
            "accent_soft" => self.accent_soft,
            "success_soft" => self.success_soft,
            "warning_soft" => self.warning_soft,
            "error_soft" => self.error_soft,
            "diff_add_bg" => self.diff_add_bg,
            "diff_del_bg" => self.diff_del_bg,
            "diff_add_word" => self.diff_add_word,
            "diff_del_word" => self.diff_del_word,
            "note_bg" => self.note_bg,
            "scrim" => self.scrim,
            "shadow" => self.shadow,
            "highlight" => self.highlight,
            "glow" => self.glow,
            _ => return None,
        })
    }
}

/// `[syntax]`: the base role of each class of highlighted code.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Syntax {
    /// Everything that is not one of the classes below.
    pub plain: String,
    pub keyword: String,
    pub string: String,
    pub number: String,
    pub r#type: String,
    pub func: String,
    /// Drawn in italic.
    pub comment: String,
    pub punct: String,
}

impl Syntax {
    /// Every class with its role, in the order of the token file.
    pub fn entries(&self) -> [(&'static str, &str); 8] {
        [
            ("plain", &self.plain),
            ("keyword", &self.keyword),
            ("string", &self.string),
            ("number", &self.number),
            ("type", &self.r#type),
            ("func", &self.func),
            ("comment", &self.comment),
            ("punct", &self.punct),
        ]
    }
}

/// `[chart]`: the roles that colour a custom theme's chart series, in order, and the
/// series that gathers the rest; and each built-in theme's own validated colours.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct ChartTokens {
    pub series: Vec<String>,
    pub other: String,
    /// The opacities of `text` for the category segments of a stacked meter, largest
    /// share first (ui-spec.md, 3.3).
    pub ink_ramp: Vec<f32>,
    /// `[chart.themes.<name>]`, by theme name.
    #[serde(default)]
    pub themes: std::collections::BTreeMap<String, ChartColors>,
}

/// A built-in theme's chart colours, `#rrggbb`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct ChartColors {
    pub series: Vec<String>,
    pub other: String,
}

impl ChartTokens {
    /// The colours of a chart's series in order, and of the rest, for the theme `theme`
    /// whose palette is `p`: a built-in theme's own, else the roles read from `p` (a role
    /// the palette does not have reads as `text_muted`).
    pub fn colors(&self, theme: &str, p: &Palette) -> (Vec<Rgb>, Rgb) {
        let role = |r: &str| p.color(r).unwrap_or(p.base.text_muted);
        if let Some(c) = self.themes.get(theme) {
            let hex = |h: &str| Rgb::parse(h).unwrap_or(p.base.text_muted);
            return (c.series.iter().map(|h| hex(h)).collect(), hex(&c.other));
        }
        (
            self.series.iter().map(|r| role(r)).collect(),
            role(&self.other),
        )
    }

    /// The ink ramp of the palette `p`: `text` at each opacity of `ink_ramp`, as layers
    /// drawn over the surface. A stack with more categories than steps repeats the last.
    pub fn ink_ramp(&self, p: &Palette) -> Vec<Layer> {
        self.ink_ramp
            .iter()
            .map(|&alpha| Layer {
                color: p.base.text,
                alpha,
            })
            .collect()
    }
}

/// How one session state is drawn.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct StatusStyle {
    /// A colour role: base or derived.
    pub color: String,
    /// A glyph name; `None` draws nothing (the column stays empty).
    #[serde(deserialize_with = "none_is_absent")]
    pub glyph: Option<String>,
}

fn none_is_absent<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    let s = String::deserialize(d)?;
    Ok((s != "none").then_some(s))
}

/// `[status]`: the nine session states of ui-spec.md 5.9.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct StatusTokens {
    pub idle: StatusStyle,
    pub starting: StatusStyle,
    pub running: StatusStyle,
    pub needs_approval: StatusStyle,
    pub asked: StatusStyle,
    pub failed: StatusStyle,
    pub finished: StatusStyle,
    /// Waiting for a local model another session holds (not reported yet: 11.4, D2).
    pub queued: StatusStyle,
    /// The engine process is down (host state).
    pub disconnected: StatusStyle,
}

impl StatusTokens {
    /// Every state by name, in the order of the token file.
    pub fn entries(&self) -> [(&'static str, &StatusStyle); 9] {
        [
            ("idle", &self.idle),
            ("starting", &self.starting),
            ("running", &self.running),
            ("needs_approval", &self.needs_approval),
            ("asked", &self.asked),
            ("failed", &self.failed),
            ("finished", &self.finished),
            ("queued", &self.queued),
            ("disconnected", &self.disconnected),
        ]
    }

    /// The style of a state the engine reports.
    pub fn of(&self, status: SessionStatus) -> &StatusStyle {
        match status {
            SessionStatus::Idle => &self.idle,
            SessionStatus::Starting => &self.starting,
            SessionStatus::Running => &self.running,
            SessionStatus::NeedsApproval => &self.needs_approval,
            SessionStatus::Asked => &self.asked,
            SessionStatus::Failed => &self.failed,
            SessionStatus::Finished => &self.finished,
            SessionStatus::Queued => &self.queued,
        }
    }
}

// ---------------------------------------------------------------------------------------
// Typography

/// `[font]`: families per platform and the weights in use.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Fonts {
    pub macos: FontPair,
    /// Faces in order of preference: the bundled subset when present, else egui's own.
    pub egui: FontLists,
    /// CSS font stacks for the mockups.
    pub mockup: FontPair,
    pub weight: Weights,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct FontPair {
    pub ui: String,
    pub mono: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct FontLists {
    pub ui: Vec<String>,
    pub mono: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Weights {
    pub regular: u16,
    pub medium: u16,
    pub semibold: u16,
}

/// One step of the type scale.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct TextStyle {
    pub size: f32,
    /// Line height; 0 means the font's own row height (`term`).
    pub line: f32,
    pub weight: u16,
    /// Set in the monospace family.
    #[serde(default)]
    pub mono: bool,
    /// Set with tabular figures (`metric`).
    #[serde(default)]
    pub tabular: bool,
}

/// `[type]` (ui-spec.md, 3.5). In compact density `body` and `body_strong` take the line
/// height of [`SizeSet::body_line`].
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct TypeScale {
    /// The onboarding title.
    pub display: TextStyle,
    pub title: TextStyle,
    pub heading: TextStyle,
    pub subheading: TextStyle,
    pub body: TextStyle,
    pub body_strong: TextStyle,
    pub ui: TextStyle,
    pub ui_medium: TextStyle,
    pub ui_strong: TextStyle,
    pub small: TextStyle,
    pub small_strong: TextStyle,
    pub micro: TextStyle,
    pub code: TextStyle,
    pub code_small: TextStyle,
    pub note: TextStyle,
    /// Stat tiles and the Context total, with tabular figures.
    pub metric: TextStyle,
    pub term: TextStyle,
}

impl TypeScale {
    /// Every style by name, in the order of the token file.
    pub fn entries(&self) -> [(&'static str, TextStyle); 17] {
        [
            ("display", self.display),
            ("title", self.title),
            ("heading", self.heading),
            ("subheading", self.subheading),
            ("body", self.body),
            ("body_strong", self.body_strong),
            ("ui", self.ui),
            ("ui_medium", self.ui_medium),
            ("ui_strong", self.ui_strong),
            ("small", self.small),
            ("small_strong", self.small_strong),
            ("micro", self.micro),
            ("code", self.code),
            ("code_small", self.code_small),
            ("note", self.note),
            ("metric", self.metric),
            ("term", self.term),
        ]
    }
}

/// `[text_scale]`: the steps of Settings › Appearance › Text size.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct TextScale {
    pub steps: Vec<f32>,
    pub default: f32,
}

// ---------------------------------------------------------------------------------------
// Space, shape and size

table! {
    /// `[space]`: the only gaps and paddings allowed (ui-spec.md, 3.6).
    pub struct Space {
        sp0: f32,
        sp2: f32,
        sp4: f32,
        sp6: f32,
        sp8: f32,
        sp12: f32,
        sp16: f32,
        sp20: f32,
        sp24: f32,
        sp32: f32,
        sp40: f32,
        sp48: f32,
        sp64: f32,
    }
}

table! {
    /// `[radius]`.
    pub struct Radius {
        xs: f32,
        sm: f32,
        md: f32,
        lg: f32,
        xl: f32,
        pill: f32,
    }
}

table! {
    /// `[stroke]`: line widths.
    pub struct Strokes {
        hairline: f32,
        focus: f32,
        /// Gap between an element's edge and its focus ring.
        focus_offset: f32,
        icon: f32,
        caret: f32,
    }
}

table! {
    /// `[size.comfortable]` or `[size.compact]`: heights and paddings of one density.
    pub struct SizeSet {
        control: f32,
        control_lg: f32,
        input: f32,
        row: f32,
        session_row: f32,
        project_row: f32,
        header: f32,
        tab_bar: f32,
        status_line: f32,
        tool_row: f32,
        palette_row: f32,
        body_line: f32,
        block_gap: f32,
        /// Above a user message.
        turn_gap: f32,
        /// Between consecutive steps of one run.
        step_gap: f32,
        composer_pad: f32,
        card_pad: f32,
        /// The Review tab's bands: summary, index row, file header, hunk header, send bar.
        review_summary: f32,
        review_index_row: f32,
        review_file: f32,
        review_hunk: f32,
        review_send: f32,
        /// A row of a settings group.
        settings_row: f32,
        /// An attached file's tile in the tray, the well its picture or icon sits in, and
        /// a sent file's card (ui-spec.md, 5.26).
        file_tile: f32,
        file_well: f32,
        file_card: f32,
        /// A sub-agent's row in the Agents tab (two lines; one in compact density).
        agent_row: f32,
    }
}

table! {
    /// `[size.fixed]`: the same in both densities.
    pub struct FixedSizes {
        icon: f32,
        icon_sm: f32,
        icon_lg: f32,
        /// The smallest pointer target, in both directions.
        hit_min: f32,
        chip: f32,
        badge: f32,
        status_glyph: f32,
        scrollbar: f32,
        resize_grip: f32,
        progress: f32,
        meter_bar_w: f32,
        meter_bar_h: f32,
        /// The memory-fit bar's height (its thin form is `progress` high).
        fit_bar: f32,
        /// The load sequence: its stage bar's height, the gap between stages, and the gap
        /// between its words and the bar.
        load_stage: f32,
        load_stage_gap: f32,
        load_label_gap: f32,
        /// A stat tile's height: label, metric and a two-line note.
        stat_tile: f32,
        /// A stacked meter's or bar's height.
        stacked_bar: f32,
        /// An attached file's tile: its text plus 84, within these.
        file_tile_min: f32,
        file_tile_max: f32,
        /// A sent file's card's width.
        file_card_w: f32,
        /// Two to four sent images: each this square.
        gallery_tile: f32,
        /// One sent image: within this box, no side under `gallery_min`.
        gallery_one_w: f32,
        gallery_one_h: f32,
        gallery_min: f32,
    }
}

/// `[size]`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Sizes {
    pub comfortable: SizeSet,
    pub compact: SizeSet,
    pub fixed: FixedSizes,
}

table! {
    /// `[layout]`: pane widths, columns, surfaces and the widths where layouts change
    /// (ui-spec.md, 4.4 and 4.5). Pairs are width and height.
    pub struct Layout {
        window_default: [f32; 2],
        window_min_egui: [f32; 2],
        window_min_macos: [f32; 2],
        header_macos: f32,
        sidebar_default: f32,
        sidebar_min: f32,
        sidebar_max: f32,
        inspector_default: f32,
        inspector_min: f32,
        inspector_max: f32,
        chat_min: f32,
        column: f32,
        column_wide: f32,
        column_pad: f32,
        column_pad_min: f32,
        /// The user bubble's widest, as a fraction of the column.
        bubble_max_frac: f32,
        composer_max_lines: usize,
        /// The composer's tallest, as a fraction of the chat area.
        composer_max_frac: f32,
        breakpoint_wide: f32,
        breakpoint_narrow: f32,
        breakpoint_compact: f32,
        settings_nav: f32,
        settings_column: f32,
        page_column: f32,
        onboarding_column: f32,
        palette_w: f32,
        palette_top: f32,
        palette_max_h: f32,
        dialog_w: f32,
        popover_w: f32,
        toast_w: f32,
        toast_max: usize,
        menu_min_w: f32,
        menu_max_w: f32,
        tooltip_max_w: f32,
        completion_max_w: f32,
        completion_rows: usize,
        popover_max_w: f32,
        switcher_w: f32,
        new_session_w: f32,
        /// What a drawer leaves of the window: it is at most the window less this.
        drawer_margin: f32,
        settings_window_macos: [f32; 2],
        theme_card: [f32; 2],
        column_pad_narrow_below: f32,
        inspector_icon_tabs_below: f32,
        diff_one_number_below: f32,
        /// The Review tab's widths (ui-spec.md, 6.1.5): from these, "Keep all" and the
        /// file header's buttons show; below `review_trim_below` shared indentation is
        /// trimmed.
        review_keep_all_from: f32,
        review_file_actions_from: f32,
        review_trim_below: f32,
        /// Review mode's file rail: its width, range, and the area it needs to show.
        review_rail: f32,
        review_rail_min: f32,
        review_rail_max: f32,
        review_rail_from: f32,
        /// Review mode's diff pane is split from this width.
        review_split_from: f32,
        /// The review track's widest, below 420 and from 420.
        review_track_w: f32,
        review_track_w_wide: f32,
        /// A pane let go within this of its default width glides to it.
        grip_snap: f32,
        approval_wrap_below: f32,
        onboarding_stack_below: f32,
        /// The model manager's Library cards are at least this wide.
        model_card_min: f32,
        /// The model detail panel's width.
        model_detail_w: f32,
        /// The composer's model picker and the mode picker.
        picker_w: f32,
        /// Below this, onboarding's Suggested row puts its button on its own line.
        suggested_wrap_below: f32,
        /// A level of the Agents tab's tree.
        agents_indent: f32,
        /// The sub-agent sheet's widest (ui-spec.md, 6.18): it is at most the window less
        /// 64, and the window less 32 below 640 wide.
        agent_sheet_w: f32,
        /// The sub-agent sheet's tallest, at most the window less 64.
        agent_sheet_h: f32,
    }
}

table! {
    /// `[limits]`: counts of lines, cells, rows and bytes (ui-spec.md, 7.7).
    pub struct Limits {
        transcript_window: usize,
        /// Earlier cells fetched at a time (ui-spec.md 5.19).
        transcript_page: usize,
        /// A page while the reader is at the top sentinel: the host's most.
        transcript_page_max: usize,
        /// A page is fetched while the view is this many cells from the first one held.
        transcript_runway: usize,
        /// macOS: the cells a shown session holds by itself while it follows its end and no
        /// turn runs, fetched a page at a time in the background.
        transcript_preload_max: usize,
        /// egui: the rows used last whose layouts are kept (ui-spec.md 10.2).
        layout_cache_rows: usize,
        kept_sessions: usize,
        user_message_lines: usize,
        user_message_head: usize,
        code_block_lines: usize,
        code_block_head: usize,
        highlight_max_lines: usize,
        tool_output_lines: usize,
        tool_live_lines: usize,
        tool_failed_lines: usize,
        tool_output_bytes: usize,
        diff_lines: usize,
        diff_head: usize,
        diff_max_bytes: usize,
        approval_diff_lines: usize,
        approval_text_lines: usize,
        reasoning_live_lines: usize,
        sessions_per_project: usize,
        sessions_more: usize,
        /// Points from the end within which the transcript follows new content.
        follow_threshold: f32,
        /// How far the end may be below the view before "Jump to latest" shows: the larger
        /// of this and `pill_view_frac` of the view's height (ui-spec.md, 7.6).
        pill_distance: f32,
        pill_view_frac: f32,
        /// Trace rows a live step shows; a finished step folds to one line (5.20).
        trace_live_rows: usize,
        /// The most characters of a step's title.
        step_title_chars: usize,
        /// Provider retries the transcript keeps quiet about (the status line shows them).
        silent_retries: usize,
        mentions_per_drop: usize,
        composer_history: usize,
        palette_sessions: usize,
        palette_actions: usize,
        palette_commands: usize,
        palette_projects: usize,
        palette_settings: usize,
        switcher_sessions: usize,
        toast_lines: usize,
        /// Index rows before "Show all n files".
        review_index_files: usize,
        /// Files from which review mode's rail groups them by folder.
        review_rail_group_from: usize,
        /// Hunks from which the review track is one bar.
        review_track_segments: usize,
        /// Rows from which a hunk has a foot with its actions.
        review_foot_rows: usize,
        /// Lines of a new file shown before "Show all n lines" (the first half of it).
        review_new_file_lines: usize,
        /// Visual rows of one wrapped diff line; the last ends in "…".
        wrap_max_rows: usize,
        /// The longest run of paired removed and added lines that gets word marks.
        word_marks_max_lines: usize,
        /// Attached files (ui-spec.md, 5.26): a message's most; tray rows before it
        /// scrolls; sent images before "+n"; cards before "Show n more files"; choice rows
        /// before "n more files need a choice".
        files_per_message: usize,
        tray_rows: usize,
        gallery_tiles: usize,
        file_cards: usize,
        choice_rows: usize,
        /// A thumbnail's long side, and how many thumbnail textures the egui app keeps.
        thumb_px: usize,
        thumb_textures: usize,
        /// The preview's one texture's long side, and the lines of text it shows first.
        preview_px: usize,
        preview_lines: usize,
        /// A paste longer than these becomes a "Pasted text" file.
        paste_file_lines: usize,
        paste_file_chars: usize,
        /// A tile says "Reading…" only when reading takes longer than this.
        stage_quiet_ms: usize,
        /// The Agents tab: a sub-agent's steps before "Show n earlier steps", its task's
        /// and its report's lines before "Show all".
        agent_steps_shown: usize,
        agent_task_lines: usize,
        agent_report_lines: usize,
    }
}

// ---------------------------------------------------------------------------------------
// Elevation and motion

/// One shadow (ui-spec.md, 3.7), drawn in the palette's `shadow` layer.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Shadow {
    pub offset: [f32; 2],
    pub blur: f32,
    pub spread: f32,
    /// A fraction of the `shadow` layer's opacity; 1 when the file leaves it out.
    #[serde(default = "one")]
    pub strength: f32,
}

fn one() -> f32 {
    1.0
}

/// `[elevation]`: three raised levels (ui-spec.md, 3.7).
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Elevation {
    /// The composer, cards, the step being opened.
    pub raised: Shadow,
    /// Menus, popovers, the completion popup, tooltips, toasts, the "Jump to latest" pill.
    pub overlay: Shadow,
    /// The command palette and dialogs, over the scrim.
    pub modal: Shadow,
}

/// `[motion.easing]`: cubic Bézier control points `x1, y1, x2, y2`.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Easing {
    /// Appearing, revealing.
    pub enter: [f32; 4],
    /// Moving between two resting places.
    pub in_out: [f32; 4],
    /// Leaving; always `fast_ms`.
    pub exit: [f32; 4],
}

/// `[motion.spring]`: each spring's response in seconds and damping ratio, the two numbers
/// SwiftUI's `.spring(response:dampingFraction:)` takes ([`crate::motion::Spring`]).
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Springs {
    /// Toggles, the segmented thumb, the pill, a press.
    pub snappy: [f32; 2],
    /// Panes, the follow glide, progress values.
    pub smooth: [f32; 2],
    /// The launch's dock, sheets.
    pub gentle: [f32; 2],
}

table! {
    /// `[motion]`: durations in milliseconds, rates per second, distances in points and
    /// scales (ui-spec.md, 3.8).
    pub struct Motion {
        micro_ms: u32,
        fast_ms: u32,
        base_ms: u32,
        slow_ms: u32,
        page_ms: u32,
        settle_ms: u32,
        intro_ms: u32,
        intro_max_ms: u32,
        stream_fps: u32,
        stream_reveal_ms: u32,
        ambient_fps: u32,
        ambient_fps_balanced: u32,
        ambient_duty_pct: u32,
        ambient_floor_fps: u32,
        ambient_fps_unfocused: u32,
        spinner_fps: u32,
        spinner_fps_reading: u32,
        status_fps_background: u32,
        shimmer_ms: u32,
        working_ms: u32,
        working_trail_ms: u32,
        pulse_ms: u32,
        tooltip_delay_ms: u32,
        toast_ms: u32,
        copied_ms: u32,
        completion_debounce_ms: u32,
        /// The model detail panel asks for a fit plan this long after the last move.
        plan_debounce_ms: u32,
        /// A load's or download's words change at most this often.
        load_events_ms: u32,
        /// The pointer rests on a pane grip this long before it lights.
        grip_dwell_ms: u32,
        follow_max_speed: f32,
        jump_views: u32,
        fade_through_ms: u32,
        rise: f32,
        pill_rise: f32,
        toast_slide: f32,
        veil: f32,
        press_scale: f32,
        pop_scale: f32,
        pill_scale: f32,
        palette_scale: f32,
    }
    nested {
        easing: Easing,
        spring: Springs,
    }
}

table! {
    /// `[low_memory]`: the values that replace the usual ones in low-memory mode.
    pub struct LowMemory {
        transcript_window: usize,
        transcript_page: usize,
        transcript_runway: usize,
        transcript_preload_max: usize,
        layout_cache_rows: usize,
        kept_sessions: usize,
        stream_fps: u32,
        spinner_fps: u32,
        shadows: bool,
        /// Off: the reduced motion tier.
        transitions: bool,
        /// macOS's system materials.
        materials: bool,
        /// The launch's particles; without them, a fade of the still mark.
        launch: bool,
        launch_fade_ms: u32,
        highlight: bool,
        skeletons: bool,
        sleep_after_min: u32,
        /// Pictures of attached files; without them, the file's icon.
        thumbnails: bool,
    }
}

// ---------------------------------------------------------------------------------------
// Icons and glyphs

/// A point on an icon's grid.
pub type Point = [f32; 2];

/// One drawing command after the first point of a sub-path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    Line(Point),
    /// Control points, then the end point.
    Cubic(Point, Point, Point),
}

/// A run of segments from one `M` to the next.
#[derive(Clone, Debug, PartialEq)]
pub struct SubPath {
    pub start: Point,
    pub segments: Vec<Segment>,
    /// Ended by `Z`: the last point joins the first.
    pub closed: bool,
}

impl SubPath {
    /// Every point the sub-path names, control points included. The curve lies inside
    /// their hull.
    pub fn points(&self) -> impl Iterator<Item = Point> + '_ {
        std::iter::once(self.start).chain(self.segments.iter().flat_map(|s| match *s {
            Segment::Line(p) => vec![p],
            Segment::Cubic(a, b, p) => vec![a, b, p],
        }))
    }
}

/// An icon or glyph: path data as written in the token file, and parsed.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(try_from = "RawIcon")]
pub struct IconPaths {
    /// The SF Symbol the macOS app shows instead; `None` for `logo`, `thought` and every
    /// glyph, which are always drawn from their paths.
    pub sf: Option<String>,
    /// Path data stroked in the current colour, `stroke.icon` wide, with no fill.
    pub stroke: Option<String>,
    /// Path data filled with the current colour. Every fill is convex.
    pub fill: Option<String>,
    /// `stroke`, parsed.
    pub stroke_paths: Vec<SubPath>,
    /// `fill`, parsed.
    pub fill_paths: Vec<SubPath>,
}

#[derive(Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
struct RawIcon {
    #[serde(default)]
    sf: Option<String>,
    #[serde(default)]
    stroke: Option<String>,
    #[serde(default)]
    fill: Option<String>,
}

impl TryFrom<RawIcon> for IconPaths {
    type Error = String;

    fn try_from(raw: RawIcon) -> Result<Self, String> {
        let parse = |d: &Option<String>, what: &str| match d {
            Some(d) => parse_path(d).map_err(|e| format!("{what}: {e}")),
            None => Ok(Vec::new()),
        };
        if raw.stroke.is_none() && raw.fill.is_none() {
            return Err("an icon needs `stroke` or `fill`".into());
        }
        Ok(IconPaths {
            stroke_paths: parse(&raw.stroke, "stroke")?,
            fill_paths: parse(&raw.fill, "fill")?,
            sf: raw.sf.filter(|s| !s.is_empty()),
            stroke: raw.stroke,
            fill: raw.fill,
        })
    }
}

/// Parse icon path data: absolute `M x y`, `L x y`, `C x1 y1 x2 y2 x y` and `Z`, nothing
/// else (ui-spec.md, 3.9). Each sub-path starts with `M`; after `Z` only `M` may follow.
pub fn parse_path(d: &str) -> Result<Vec<SubPath>, String> {
    let mut words = PathWords { rest: d };
    let mut subs: Vec<SubPath> = Vec::new();
    while let Some(word) = words.next_word()? {
        let cmd = match word {
            PathWord::Command(c) => c,
            PathWord::Number(n) => return Err(format!("{n} is not after a command")),
        };
        if cmd == 'M' {
            subs.push(SubPath {
                start: words.point()?,
                segments: Vec::new(),
                closed: false,
            });
            continue;
        }
        let sub = match subs.last_mut() {
            Some(s) if !s.closed => s,
            Some(_) => return Err(format!("`{cmd}` after `Z`: start a new sub-path with `M`")),
            None => return Err(format!("`{cmd}` before the first `M`")),
        };
        match cmd {
            'L' => sub.segments.push(Segment::Line(words.point()?)),
            'C' => {
                let (a, b, p) = (words.point()?, words.point()?, words.point()?);
                sub.segments.push(Segment::Cubic(a, b, p));
            }
            'Z' => sub.closed = true,
            other => return Err(format!("`{other}` is not allowed (use M, L, C and Z)")),
        }
    }
    if subs.is_empty() {
        return Err("empty path".into());
    }
    Ok(subs)
}

enum PathWord {
    Command(char),
    Number(f32),
}

struct PathWords<'a> {
    rest: &'a str,
}

impl PathWords<'_> {
    fn next_word(&mut self) -> Result<Option<PathWord>, String> {
        self.rest = self
            .rest
            .trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        let Some(c) = self.rest.chars().next() else {
            return Ok(None);
        };
        if c.is_ascii_alphabetic() {
            self.rest = &self.rest[1..];
            return Ok(Some(PathWord::Command(c)));
        }
        let end = self
            .rest
            .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
            .unwrap_or(self.rest.len());
        let (num, rest) = self.rest.split_at(end);
        if num.is_empty() {
            return Err(format!("`{c}` does not belong in path data"));
        }
        self.rest = rest;
        match num.parse::<f32>() {
            Ok(n) if n.is_finite() => Ok(Some(PathWord::Number(n))),
            _ => Err(format!("`{num}` is not a number")),
        }
    }

    fn number(&mut self) -> Result<f32, String> {
        match self.next_word()? {
            Some(PathWord::Number(n)) => Ok(n),
            Some(PathWord::Command(c)) => Err(format!("`{c}` where a number belongs")),
            None => Err("the path ends where a number belongs".into()),
        }
    }

    fn point(&mut self) -> Result<Point, String> {
        Ok([self.number()?, self.number()?])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{self, BUILTIN};

    #[test]
    fn a_palette_mixes_towards_another() {
        let dark = Palette::resolve(&theme::low_dark());
        let light = Palette::resolve(&theme::low_light());
        assert_eq!(
            dark.mix(&light, 0.0),
            Palette {
                dark: false,
                ..dark.clone()
            }
        );
        assert_eq!(dark.mix(&light, 1.0), light);
        let half = dark.mix(&light, 0.5);
        assert_eq!(
            half.base.background,
            dark.base.background.mix(light.base.background, 0.5)
        );
        assert!(!half.dark, "flags are the target's");
    }

    fn rgb(s: &str) -> Rgb {
        Rgb::parse(s).unwrap()
    }

    #[test]
    fn every_key_of_the_file_is_read() {
        // In tests every table denies unknown keys, so this fails on a key added to
        // tokens.toml that has no field here, and names it.
        let t = Tokens::parse(SOURCE).unwrap_or_else(|e| panic!("tokens.toml: {e}"));
        assert_eq!(t.version, 1);
        assert_eq!(&t, Tokens::get());
        for table in [
            "[radius]",
            "[icons.plus]",
            "[status]",
            "[derive.on]",
            "[motion.spring]",
            "[chart]",
        ] {
            assert!(SOURCE.contains(table), "{table}");
            let added = SOURCE.replacen(table, &format!("{table}\nzz_new = 1"), 1);
            let err = Tokens::parse(&added).unwrap_err();
            assert!(err.contains("zz_new"), "{table}: {err}");
        }
    }

    #[test]
    fn themes_name_the_profile_their_flags_choose() {
        for (name, t) in &Tokens::get().themes {
            let want = match (t.high_contrast, t.dark) {
                (true, _) => "high_contrast",
                (false, true) => "dark",
                (false, false) => "light",
            };
            assert_eq!(t.profile, want, "{name}");
        }
    }

    #[test]
    fn palettes_equal_the_derived_tables() {
        for name in BUILTIN {
            let p = Palette::resolve(&theme::builtin(name).unwrap());
            assert_eq!(p.derived(), Tokens::get().themes[*name].derived, "{name}");
        }
    }

    /// The layer table of ui-spec.md 3.3: colour, then alpha per profile.
    #[test]
    fn palettes_carry_the_layers_of_their_profile() {
        let table: [(&str, &str, [f32; 3]); 16] = [
            ("hover", "text", [0.06, 0.05, 0.12]),
            ("pressed", "text", [0.10, 0.09, 0.20]),
            ("selected", "text", [0.09, 0.07, 0.16]),
            ("accent_soft", "accent", [0.16, 0.12, 0.24]),
            ("success_soft", "success", [0.16, 0.12, 0.24]),
            ("warning_soft", "warning", [0.10, 0.07, 0.24]),
            ("error_soft", "error", [0.10, 0.07, 0.24]),
            // Light themes draw added lines in a fixed green (below): `diff_add` at 0.08
            // was grey on white.
            ("diff_add_bg", "diff_add", [0.10, 0.16, 0.24]),
            ("diff_del_bg", "diff_del", [0.10, 0.09, 0.24]),
            ("diff_add_word", "diff_add", [0.26, 0.22, 0.45]),
            ("diff_del_word", "diff_del", [0.26, 0.20, 0.45]),
            ("note_bg", "accent", [0.10, 0.07, 0.24]),
            ("scrim", "#000000", [0.50, 0.30, 0.60]),
            ("shadow", "#000000", [0.45, 0.18, 0.00]),
            ("highlight", "#ffffff", [0.05, 0.60, 0.00]),
            ("glow", "accent", [0.24, 0.24, 0.40]),
        ];
        assert_eq!(table.map(|r| r.0), Palette::LAYERS);
        for name in BUILTIN {
            let theme = theme::builtin(name).unwrap();
            let p = Palette::resolve(&theme);
            let column = match Tokens::get().themes[*name].profile.as_str() {
                "dark" => 0,
                "light" => 1,
                _ => 2,
            };
            for (layer, colour, alpha) in table {
                let colour = if layer == "diff_add_bg" && column == 1 {
                    "#2fb86e"
                } else {
                    colour
                };
                let want = Layer {
                    color: theme.colors.get(colour).unwrap_or_else(|| rgb(colour)),
                    alpha: alpha[column],
                };
                assert_eq!(p.layer(layer), Some(want), "{name} {layer}");
            }
            assert_eq!((p.dark, p.high_contrast), (theme.dark, theme.high_contrast));
            assert_eq!(p.base, theme.colors);
        }
    }

    #[test]
    fn mixing_rounds_half_up_and_layers_composite() {
        assert_eq!(
            Rgb(0, 0, 0).mix(Rgb(255, 255, 255), 0.5),
            Rgb(128, 128, 128)
        );
        assert_eq!(Rgb(10, 20, 30).mix(Rgb(0, 0, 0), 0.0), Rgb(10, 20, 30));
        assert_eq!(Rgb(10, 20, 30).mix(Rgb(0, 0, 0), 1.0), Rgb(0, 0, 0));
        // 25 * 0.06 is exactly 1.5: the written alpha, not its f32, decides the rounding.
        let l = Layer {
            color: Rgb(25, 0, 0),
            alpha: 0.06,
        };
        assert_eq!(l.over(Rgb(0, 0, 0)), Rgb(2, 0, 0));
        assert_eq!(contrast(Rgb(0, 0, 0), Rgb(255, 255, 255)), 21.0);
        assert_eq!(contrast(rgb("#777777"), rgb("#777777")), 1.0);
        let r = contrast(rgb("#d8dbe2"), rgb("#15171b"));
        assert_eq!(format!("{r:.1}"), "12.9");
    }

    #[test]
    fn on_colours_contrast_with_their_fill() {
        let dark = Palette::resolve(&theme::low_dark());
        assert_eq!(dark.on_accent, rgb("#8f9dff").mix(Rgb(0, 0, 0), 0.86));
        let light = Palette::resolve(&theme::low_light());
        assert_eq!((light.on_accent, light.on_error), (WHITE, WHITE));
    }

    #[test]
    fn palettes_round_trip_through_json() {
        let p = Palette::resolve(&theme::high_contrast());
        let json = serde_json::to_value(&p).unwrap();
        assert_eq!(json["base"]["text_muted"], "#d2d2d2");
        assert_eq!(json["user_bubble"], "#22242d");
        assert_eq!(json["hover"]["color"], "#ffffff");
        assert_eq!(json["hover"]["alpha"], 0.12);
        assert_eq!(json["high_contrast"], true);
        let back: Palette = serde_json::from_value(json).unwrap();
        assert_eq!(back, p);
    }

    #[test]
    fn roles_named_by_status_and_syntax_exist() {
        let t = Tokens::get();
        let p = Palette::resolve(&theme::low_dark());
        for (state, style) in t.status.entries() {
            assert!(p.color(&style.color).is_some(), "{state}: {}", style.color);
            if let Some(g) = &style.glyph {
                assert!(t.glyph(g).is_some(), "{state}: no glyph `{g}`");
            }
        }
        assert_eq!(t.status.idle.glyph, None);
        assert_eq!(t.status.of(SessionStatus::NeedsApproval).color, "warning");
        for (class, role) in t.syntax.entries() {
            assert!(
                p.base.get(role).is_some(),
                "{class}: {role} is not a base role"
            );
        }
        for (role, rgb) in p.base.entries() {
            assert_eq!(p.color(role), Some(rgb));
        }
        assert_eq!(p.color("on_error"), Some(p.on_error));
        assert_eq!(p.color("quiet"), Some(p.quiet));
        assert_eq!(p.color("hover"), None);
        for role in t.chart.series.iter().chain([&t.chart.other]) {
            assert!(p.color(role).is_some(), "[chart]: {role}");
        }
    }

    /// The parts of the dataviz check that need no colour science: every built-in theme has
    /// five distinct series and an `other` apart from them, and on a dark surface each
    /// series and `other` stand out at 3:1 or more (the light theme's relief is the table
    /// and the tooltip; tokens.toml has the CVD figures).
    #[test]
    fn every_built_in_theme_has_its_own_chart_colours() {
        let t = Tokens::get();
        assert_eq!(t.chart.series.len(), 5);
        for name in theme::BUILTIN {
            let c = t
                .chart
                .themes
                .get(*name)
                .unwrap_or_else(|| panic!("{name}"));
            assert_eq!(c.series.len(), t.chart.series.len(), "{name}");
            let p = Palette::resolve(&theme::builtin(name).unwrap());
            let (series, other) = t.chart.colors(name, &p);
            for (hex, rgb) in c.series.iter().zip(&series) {
                assert_eq!(Rgb::parse(hex), Some(*rgb), "{name}: {hex}");
            }
            let mut all = series.clone();
            all.push(other);
            all.sort_by_key(|c| (c.0, c.1, c.2));
            all.dedup();
            assert_eq!(all.len(), 6, "{name}: the colours are not distinct");
            if *name == "low-dark" || *name == "high-contrast" {
                for c in &series {
                    let r = contrast(*c, p.base.surface);
                    assert!(r >= 3.0, "{name}: {} at {r:.2}:1", c.hex());
                }
            }
        }
        // A custom theme reads the roles.
        let p = Palette::resolve(&theme::low_dark());
        let (series, other) = t.chart.colors("my-theme", &p);
        assert_eq!(series[0], p.base.accent);
        assert_eq!(Some(other), p.color("border_strong"));
    }

    #[test]
    fn density_picks_the_size_table() {
        let t = Tokens::get();
        assert_eq!(t.sizes(Density::Comfortable).control, 28.0);
        assert_eq!(t.sizes(Density::Compact).control, 24.0);
        assert_eq!(t.sizes(Density::default()), &t.size.comfortable);
        let (c, k) = (t.size.comfortable.entries(), t.size.compact.entries());
        assert_eq!(c.len(), k.len());
        assert!(c.iter().zip(&k).all(|(a, b)| a.0 == b.0));
    }

    fn cubic(p0: Point, p1: Point, p2: Point, p3: Point, t: f32) -> Point {
        let u = 1.0 - t;
        let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        let at = |i: usize| w[0] * p0[i] + w[1] * p1[i] + w[2] * p2[i] + w[3] * p3[i];
        [at(0), at(1)]
    }

    fn flatten(sub: &SubPath) -> Vec<Point> {
        let mut pts = vec![sub.start];
        for s in &sub.segments {
            let from = *pts.last().unwrap();
            match *s {
                Segment::Line(p) => pts.push(p),
                Segment::Cubic(a, b, p) => {
                    pts.extend((1..=16).map(|i| cubic(from, a, b, p, i as f32 / 16.0)))
                }
            }
        }
        pts
    }

    /// The outline turns one way only, and once around.
    fn is_convex(pts: &[Point]) -> bool {
        let mut pts: Vec<Point> = pts.to_vec();
        pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4);
        if pts.len() > 1 && pts.first() == pts.last() {
            pts.pop();
        }
        let n = pts.len();
        let (mut sign, mut turning) = (0.0f32, 0.0f32);
        for i in 0..n {
            let (a, b, c) = (pts[i], pts[(i + 1) % n], pts[(i + 2) % n]);
            let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
            let cross = u[0] * v[1] - u[1] * v[0];
            let dot = u[0] * v[0] + u[1] * v[1];
            if cross.abs() > 1e-3 {
                if sign == 0.0 {
                    sign = cross.signum();
                } else if cross.signum() != sign {
                    return false;
                }
            }
            turning += cross.atan2(dot);
        }
        (turning.abs() - std::f32::consts::TAU).abs() < 0.05
    }

    #[test]
    fn icons_and_glyphs_parse_inside_their_grids() {
        let t = Tokens::get();
        let half = t.stroke.icon / 2.0;
        let sets = [
            ("icon", &t.icons, ICON_GRID),
            ("glyph", &t.glyphs, GLYPH_GRID),
        ];
        for (kind, set, grid) in sets {
            for (name, icon) in set {
                assert!(
                    icon.stroke.is_some() || icon.fill.is_some(),
                    "{kind} {name}"
                );
                let strokes = icon.stroke_paths.iter().map(|s| (s, half));
                let fills = icon.fill_paths.iter().map(|s| (s, 0.0));
                for (sub, margin) in strokes.chain(fills) {
                    for [x, y] in sub.points() {
                        let inside = |v: f32| (margin..=grid - margin).contains(&v);
                        assert!(inside(x) && inside(y), "{kind} {name}: ({x}, {y})");
                    }
                }
                for sub in &icon.fill_paths {
                    assert!(
                        is_convex(&flatten(sub)),
                        "{kind} {name}: a fill is not convex"
                    );
                }
            }
        }
    }

    #[test]
    fn every_icon_has_a_symbol_but_the_mark_and_thought() {
        let t = Tokens::get();
        assert_eq!(t.icons.len(), 63);
        for (name, icon) in &t.icons {
            let drawn = matches!(name.as_str(), "logo" | "thought");
            assert_eq!(icon.sf.is_none(), drawn, "{name}: sf {:?}", icon.sf);
        }
        assert!(t.glyphs.values().all(|g| g.sf.is_none()));
        assert_eq!(
            t.icon("search").unwrap().sf.as_deref(),
            Some("magnifyingglass")
        );
        assert!(t.glyph("spinner").is_some() && t.glyph("search").is_none());
    }

    #[test]
    fn paths_use_only_m_l_c_and_z() {
        let ok = parse_path("M1 2 L3 4 Z M5 6 C1 2 3 4 5.5 6.25").unwrap();
        assert_eq!(ok.len(), 2);
        assert!(ok[0].closed && !ok[1].closed);
        assert_eq!(ok[0].segments, vec![Segment::Line([3.0, 4.0])]);
        assert_eq!(
            ok[1].segments,
            vec![Segment::Cubic([1.0, 2.0], [3.0, 4.0], [5.5, 6.25])]
        );
        for bad in [
            "",
            "M0 0 H5",
            "m0 0 l1 1",
            "L1 1",
            "M0 0 Z L1 1",
            "M0 0 L1",
            "M0 0 1 1",
            "M0 0 A1 1 0 0 1 2 2",
            "M0 0 L1 #",
        ] {
            assert!(parse_path(bad).is_err(), "{bad:?} parsed");
        }
    }
}
