//! The look: the design tokens and a theme's palette, applied to egui (ui-spec.md 3, 10.4).
//!
//! A [`Look`] carries everything a component needs to draw: the palette, the size set of
//! the density, the text scale, reduced motion and low-memory mode. [`apply`] maps it onto
//! egui's `Style` (visuals, spacing, text styles, shadows, scroll bars, the caret) and keeps
//! it in the context, where [`look`] finds it. Components read the look themselves; none
//! takes a colour or a size as a parameter.

use super::fonts;
use egui::epaint::Shadow;
use egui::style::{ScrollAnimation, ScrollStyle, Selection, TextCursorStyle, WidgetVisuals};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Color32, Context, CornerRadius, FontFamily, FontId, Frame, Galley, Id, Margin, Stroke,
    TextFormat, Ui, Vec2, Visuals,
};
use low_core::config::{self, AppConfig};
use low_view::motion::{MotionSetting, Tier};
use low_view::tokens::{self, Density, Layer, Palette, SizeSet, Tokens};
use low_view::{Rgb, Theme};
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

/// Everything a component needs to draw (ui-spec.md 12.3).
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub palette: Palette,
    /// The sizes of [`Self::density`].
    pub size: SizeSet,
    pub density: Density,
    /// The step of Settings › Appearance › Text size, as a factor (the egui zoom factor).
    pub text_scale: f32,
    pub reduce_motion: bool,
    pub low_memory: bool,
    /// How much moves (ui-spec.md 3.8): reduced with reduced motion or in low-memory mode,
    /// balanced while this host has a local model loaded, else full. Set by the builders.
    pub motion: Tier,
    /// This host has a local model loaded: the `auto` tier is balanced.
    pub local_model: bool,
    /// `[app] motion`, what the user chose; `motion` is the tier it gives.
    pub motion_setting: MotionSetting,
    /// The interface font has a weight axis. Without one, weight is not drawn and text
    /// specified at weight 600 rests on its `text_strong` colour (ui-spec.md 3.5).
    pub weights: bool,
}

impl Look {
    /// A theme's look in the default density, text size and motion.
    pub fn new(theme: &Theme) -> Look {
        Look::from_palette(Palette::resolve(theme))
    }

    pub fn from_palette(palette: Palette) -> Look {
        let density = Density::default();
        Look {
            palette,
            size: Tokens::get().sizes(density).clone(),
            density,
            text_scale: Tokens::get().text_scale.default,
            reduce_motion: false,
            low_memory: false,
            motion: Tier::Full,
            local_model: false,
            motion_setting: MotionSetting::Auto,
            weights: fonts::has_weights(),
        }
    }

    /// A theme's look with the `[app]` settings of `config.toml`. `total_ram_mib` decides
    /// low-memory mode when it is `auto` (on at 8 GB or less, ui-spec.md 10.3).
    pub fn configured(theme: &Theme, app: &AppConfig, total_ram_mib: Option<u64>) -> Look {
        let density = match app.density {
            config::Density::Comfortable => Density::Comfortable,
            config::Density::Compact => Density::Compact,
        };
        let low_memory = match app.low_memory {
            config::LowMemory::On => true,
            config::LowMemory::Off => false,
            config::LowMemory::Auto => total_ram_mib.is_some_and(|m| m > 0 && m <= 8 * 1024),
        };
        Look::new(theme)
            .with_density(density)
            .with_text_scale(app.text_scale.factor())
            .with_motion_setting(app.motion)
            .with_reduce_motion(app.reduce_motion)
            .with_low_memory(low_memory)
    }

    pub fn with_density(mut self, density: Density) -> Look {
        self.density = density;
        self.size = Tokens::get().sizes(density).clone();
        self
    }

    pub fn with_text_scale(mut self, text_scale: f32) -> Look {
        self.text_scale = text_scale;
        self
    }

    pub fn with_reduce_motion(mut self, on: bool) -> Look {
        self.reduce_motion = on;
        self.retier()
    }

    pub fn with_low_memory(mut self, on: bool) -> Look {
        self.low_memory = on;
        self.retier()
    }

    /// `[app] motion`: auto, full, balanced or reduced (the system and low-memory mode
    /// still reduce).
    pub fn with_motion_setting(mut self, setting: MotionSetting) -> Look {
        self.motion_setting = setting;
        self.retier()
    }

    /// Whether this host has a local model loaded, which makes the `auto` tier balanced.
    pub fn with_local_model(mut self, on: bool) -> Look {
        self.local_model = on;
        self.retier()
    }

    /// The tier of `[app] motion` (decision D4: `auto`) for the switches above.
    fn retier(mut self) -> Look {
        self.motion = Tier::choose(
            self.motion_setting,
            self.reduce_motion,
            self.low_memory,
            self.local_model,
        );
        self
    }

    pub fn tokens(&self) -> &'static Tokens {
        Tokens::get()
    }

    /// Every colour role as egui colours; layers are translucent, to be drawn over a fill.
    pub fn colors(&self) -> Colors32 {
        Colors32::of(&self.palette)
    }

    /// Whether anything changes over time: off in the reduced tier (reduced motion,
    /// low-memory mode).
    pub fn transitions(&self) -> bool {
        self.motion.transitions()
    }

    /// A duration of `[motion]` in seconds, or 0 when transitions are off.
    pub fn duration(&self, ms: u32) -> f32 {
        if self.transitions() {
            ms as f32 / 1000.0
        } else {
            0.0
        }
    }

    /// Whether what works moves: the working indicator and the running marks. Reduced
    /// motion, asked for (`reduce_motion`, or `motion = "reduced"`), keeps them still;
    /// low-memory mode only slows them (ui-spec.md 5.9, 10.3).
    pub fn spinner_turns(&self) -> bool {
        !self.reduce_motion && self.motion_setting != MotionSetting::Reduced
    }

    /// Steps a second of the turning spinner (ui-spec.md 3.8).
    pub fn spinner_fps(&self, reading: bool) -> u32 {
        let t = Tokens::get();
        if reading {
            t.motion.spinner_fps_reading
        } else if self.low_memory {
            t.low_memory.spinner_fps
        } else {
            t.motion.spinner_fps
        }
    }

    /// Whether floating surfaces cast their shadow: not in the high-contrast profile and not
    /// in low-memory mode, where the outline is `border_strong` instead (ui-spec.md 3.7).
    pub fn shadows(&self) -> bool {
        !self.palette.high_contrast && !(self.low_memory && !Tokens::get().low_memory.shadows)
    }

    /// The shadow of a floating surface, or none.
    pub fn shadow(&self, level: Elevation) -> Shadow {
        if !self.shadows() {
            return Shadow::NONE;
        }
        let e = &Tokens::get().elevation;
        let s = match level {
            Elevation::Raised => e.raised,
            Elevation::Overlay => e.overlay,
            Elevation::Modal => e.modal,
        };
        Shadow {
            offset: [s.offset[0] as i8, s.offset[1] as i8],
            blur: s.blur as u8,
            spread: s.spread as u8,
            color: layer(Layer {
                alpha: self.palette.shadow.alpha * s.strength,
                ..self.palette.shadow
            }),
        }
    }

    /// The outline of a floating surface: `border`, or `border_strong` without a shadow.
    pub fn floating_stroke(&self) -> Stroke {
        let c = if self.shadows() {
            self.palette.base.border
        } else {
            self.palette.border_strong
        };
        Stroke::new(Tokens::get().stroke.hairline, color(c))
    }

    /// A floating surface: `overlay` fill, its outline and shadow, radius and padding.
    pub fn floating_frame(&self, level: Elevation, radius: f32, padding: Margin) -> Frame {
        Frame::new()
            .fill(color(self.palette.overlay))
            .stroke(self.floating_stroke())
            .corner_radius(corner(radius))
            .shadow(self.shadow(level))
            .inner_margin(padding)
    }

    /// The font of a step of the type scale.
    pub fn font(&self, ty: Type) -> FontId {
        let t = ty.token();
        let family = if t.mono {
            FontFamily::Monospace
        } else {
            FontFamily::Proportional
        };
        FontId::new(t.size, family)
    }

    /// The line height of a step; `body` takes the density's (ui-spec.md 3.5). `None` for
    /// `term`, which uses the font's own row height.
    pub fn line_height(&self, ty: Type) -> Option<f32> {
        match ty {
            Type::Body | Type::BodyStrong => Some(self.size.body_line),
            Type::Term => None,
            _ => Some(ty.token().line),
        }
    }

    /// The line height of a step, `term`'s being its size.
    pub fn line(&self, ty: Type) -> f32 {
        self.line_height(ty).unwrap_or(ty.token().size)
    }

    /// A text format for a step in a colour, with the weight set when the font has an axis.
    pub fn format(&self, ty: Type, color: Color32) -> TextFormat {
        let mut f = TextFormat {
            font_id: self.font(ty),
            line_height: self.line_height(ty),
            color,
            valign: egui::Align::Center,
            ..Default::default()
        };
        if self.weights && !ty.token().mono {
            f.coords.push(b"wght", f32::from(ty.token().weight));
        }
        if ty.token().tabular && !fonts::has_tabular_figures() {
            f.font_id.family = FontFamily::Monospace;
            f.coords.clear();
        }
        f
    }

    /// The ink ramp (ui-spec.md 3.3): `text` at falling opacities, for the category
    /// segments of a stacked meter, largest share first. Index past the end repeats the last.
    pub fn ink_ramp(&self, i: usize) -> Color32 {
        let ramp = &self.tokens().chart.ink_ramp;
        let alpha = ramp.get(i).or(ramp.last()).copied().unwrap_or(1.0);
        let text = self.palette.base.text;
        layer(tokens::Layer { color: text, alpha })
    }

    /// Lay out one run of text in a step and colour.
    pub fn layout(
        &self,
        ctx: &Context,
        text: impl Into<String>,
        ty: Type,
        color: Color32,
        fit: Fit,
    ) -> Arc<Galley> {
        layout_format(ctx, text.into(), self.format(ty, color), fit)
    }

    /// A text format for numbers that change in place (tokens, percentages, sizes, times):
    /// tabular figures. egui's faces have no `tnum`, so they are set in the monospace family
    /// at the step's size (ui-spec.md 3.5).
    pub fn numbers_format(&self, ty: Type, color: Color32) -> TextFormat {
        let mut f = self.format(ty, color);
        if !fonts::has_tabular_figures() {
            f.font_id.family = FontFamily::Monospace;
            f.coords.clear();
        }
        f
    }

    /// Lay out numbers that change in place, in tabular figures.
    pub fn layout_numbers(
        &self,
        ctx: &Context,
        text: impl Into<String>,
        ty: Type,
        color: Color32,
        fit: Fit,
    ) -> Arc<Galley> {
        layout_format(ctx, text.into(), self.numbers_format(ty, color), fit)
    }

    /// The width of one line of text in a step.
    pub fn text_width(&self, ctx: &Context, text: &str, ty: Type) -> f32 {
        self.layout(ctx, text, ty, Color32::PLACEHOLDER, Fit::Extend)
            .size()
            .x
    }

    /// The width of numbers in tabular figures.
    pub fn numbers_width(&self, ctx: &Context, text: &str, ty: Type) -> f32 {
        self.layout_numbers(ctx, text, ty, Color32::PLACEHOLDER, Fit::Extend)
            .size()
            .x
    }

    /// A path cut in the middle so the file name stays: `src/…/lexer.rs` (ui-spec.md 5.1).
    pub fn elide_path(&self, ctx: &Context, path: &str, ty: Type, max_width: f32) -> String {
        elide_middle(path, max_width, |s| self.text_width(ctx, s, ty))
    }
}

/// Lay out one run of text in a format, fitted to its width.
pub fn layout_format(ctx: &Context, text: String, format: TextFormat, fit: Fit) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text, format);
    job.wrap = match fit {
        Fit::Extend => TextWrapping::no_max_width(),
        Fit::Wrap(w) => TextWrapping::wrap_at_width(w.max(0.0)),
        Fit::Truncate(w) => TextWrapping {
            max_width: w.max(0.0),
            max_rows: 1,
            break_anywhere: true,
            ..Default::default()
        },
        Fit::Lines(w, rows) => TextWrapping {
            max_width: w.max(0.0),
            max_rows: rows.max(1),
            ..Default::default()
        },
    };
    ctx.fonts_mut(|f| f.layout_job(job))
}

/// Cut `path` in the middle to fit `max_width` by `measure`: as much of its start as fits,
/// an ellipsis, and its last component. When not even that fits, the name is cut at its
/// end.
pub fn elide_middle(path: &str, max_width: f32, measure: impl Fn(&str) -> f32) -> String {
    if measure(path) <= max_width {
        return path.to_string();
    }
    let name_at = path.rfind('/').unwrap_or(0);
    let tail = &path[name_at..];
    let mut best = format!("…{tail}");
    if measure(&best) > max_width {
        // Not even the name fits: cut it at the end.
        let chars: Vec<char> = path[name_at..].trim_start_matches('/').chars().collect();
        for n in (0..chars.len()).rev() {
            let s: String = chars[..n].iter().collect::<String>() + "…";
            if measure(&s) <= max_width {
                return s;
            }
        }
        return "…".to_string();
    }
    let head: Vec<char> = path[..name_at].chars().collect();
    for n in 1..=head.len() {
        let s = format!("{}…{tail}", head[..n].iter().collect::<String>());
        if measure(&s) > max_width {
            break;
        }
        best = s;
    }
    best
}

/// How a run of text fits the width it has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// As wide as it is.
    Extend,
    /// Wrapped at this width.
    Wrap(f32),
    /// One line, ended with an ellipsis at this width (ui-spec.md 5.1).
    Truncate(f32),
    /// Wrapped at this width to at most this many lines, the last ended with an ellipsis
    /// (a menu item's two-line description, ui-spec.md 5.5).
    Lines(f32, usize),
}

/// The three raised levels (ui-spec.md 3.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Elevation {
    /// The composer, cards, the step being opened: a hairline highlight and a light shadow.
    Raised,
    /// Menus, popovers, the completion popup, tooltips, toasts, the "Jump to latest" pill.
    Overlay,
    /// The command palette and dialogs, over the scrim.
    Modal,
}

/// The steps of the type scale (`[type]`, ui-spec.md 3.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    /// The onboarding title (`display`).
    Display,
    Title,
    Heading,
    Subheading,
    Body,
    BodyStrong,
    Ui,
    UiMedium,
    UiStrong,
    Small,
    SmallStrong,
    Micro,
    Code,
    CodeSmall,
    /// Stat tiles and the Context total, with tabular figures (`metric`).
    Metric,
    Term,
}

impl Type {
    pub const ALL: [Type; 16] = [
        Type::Display,
        Type::Title,
        Type::Heading,
        Type::Subheading,
        Type::Body,
        Type::BodyStrong,
        Type::Ui,
        Type::UiMedium,
        Type::UiStrong,
        Type::Small,
        Type::SmallStrong,
        Type::Micro,
        Type::Code,
        Type::CodeSmall,
        Type::Metric,
        Type::Term,
    ];

    /// The key in `[type]`.
    pub fn name(self) -> &'static str {
        match self {
            Type::Display => "display",
            Type::Title => "title",
            Type::Heading => "heading",
            Type::Subheading => "subheading",
            Type::Body => "body",
            Type::BodyStrong => "body_strong",
            Type::Ui => "ui",
            Type::UiMedium => "ui_medium",
            Type::UiStrong => "ui_strong",
            Type::Small => "small",
            Type::SmallStrong => "small_strong",
            Type::Micro => "micro",
            Type::Code => "code",
            Type::CodeSmall => "code_small",
            Type::Metric => "metric",
            Type::Term => "term",
        }
    }

    /// Size, line height, weight and family from the token file.
    pub fn token(self) -> tokens::TextStyle {
        let t = &Tokens::get().type_scale;
        match self {
            Type::Display => t.display,
            Type::Title => t.title,
            Type::Heading => t.heading,
            Type::Subheading => t.subheading,
            Type::Body => t.body,
            Type::BodyStrong => t.body_strong,
            Type::Ui => t.ui,
            Type::UiMedium => t.ui_medium,
            Type::UiStrong => t.ui_strong,
            Type::Small => t.small,
            Type::SmallStrong => t.small_strong,
            Type::Micro => t.micro,
            Type::Code => t.code,
            Type::CodeSmall => t.code_small,
            Type::Metric => t.metric,
            Type::Term => t.term,
        }
    }

    /// The egui text style [`apply`] registers for this step.
    pub fn style(self) -> egui::TextStyle {
        egui::TextStyle::Name(self.name().into())
    }
}

/// A palette as egui colours. The layers (`hover` to `shadow`) are translucent: they are
/// drawn over whatever is below (ui-spec.md 3.3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors32 {
    pub background: Color32,
    pub surface: Color32,
    pub border: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub user: Color32,
    pub assistant: Color32,
    pub thinking: Color32,
    pub tool: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub error: Color32,
    pub selection: Color32,
    pub code: Color32,
    pub diff_add: Color32,
    pub diff_del: Color32,
    pub meter_ok: Color32,
    pub meter_warn: Color32,
    pub meter_crit: Color32,
    pub sidebar: Color32,
    pub overlay: Color32,
    pub user_bubble: Color32,
    pub border_subtle: Color32,
    pub border_strong: Color32,
    pub text_strong: Color32,
    pub text_disabled: Color32,
    pub accent_hover: Color32,
    pub accent_pressed: Color32,
    pub on_accent: Color32,
    pub on_error: Color32,
    pub quiet: Color32,
    pub error_quiet: Color32,
    pub warning_quiet: Color32,
    pub success_quiet: Color32,
    pub diff_add_quiet: Color32,
    pub diff_del_quiet: Color32,
    pub primary: Color32,
    pub on_primary: Color32,
    pub raised: Color32,
    /// The soft secondary button's fill (ui-spec.md 3.3).
    pub control: Color32,
    /// Marks that are data and not live: chart bars, the plan strip's done segments.
    pub ink: Color32,
    pub hover: Color32,
    pub pressed: Color32,
    pub selected: Color32,
    pub accent_soft: Color32,
    pub success_soft: Color32,
    pub warning_soft: Color32,
    pub error_soft: Color32,
    pub diff_add_bg: Color32,
    pub diff_del_bg: Color32,
    pub scrim: Color32,
    pub shadow: Color32,
    pub highlight: Color32,
    pub glow: Color32,
}

impl Colors32 {
    pub fn of(p: &Palette) -> Colors32 {
        let b = &p.base;
        Colors32 {
            background: color(b.background),
            surface: color(b.surface),
            border: color(b.border),
            text: color(b.text),
            text_muted: color(b.text_muted),
            accent: color(b.accent),
            user: color(b.user),
            assistant: color(b.assistant),
            thinking: color(b.thinking),
            tool: color(b.tool),
            success: color(b.success),
            warning: color(b.warning),
            error: color(b.error),
            selection: color(b.selection),
            code: color(b.code),
            diff_add: color(b.diff_add),
            diff_del: color(b.diff_del),
            meter_ok: color(b.meter_ok),
            meter_warn: color(b.meter_warn),
            meter_crit: color(b.meter_crit),
            sidebar: color(p.sidebar),
            overlay: color(p.overlay),
            user_bubble: color(p.user_bubble),
            border_subtle: color(p.border_subtle),
            border_strong: color(p.border_strong),
            text_strong: color(p.text_strong),
            text_disabled: color(p.text_disabled),
            accent_hover: color(p.accent_hover),
            accent_pressed: color(p.accent_pressed),
            on_accent: color(p.on_accent),
            on_error: color(p.on_error),
            quiet: color(p.quiet),
            error_quiet: color(p.error_quiet),
            warning_quiet: color(p.warning_quiet),
            success_quiet: color(p.success_quiet),
            diff_add_quiet: color(p.diff_add_quiet),
            diff_del_quiet: color(p.diff_del_quiet),
            primary: color(p.primary),
            on_primary: color(p.on_primary),
            raised: color(p.raised),
            control: color(p.control),
            ink: color(p.ink),
            hover: layer(p.hover),
            pressed: layer(p.pressed),
            selected: layer(p.selected),
            accent_soft: layer(p.accent_soft),
            success_soft: layer(p.success_soft),
            warning_soft: layer(p.warning_soft),
            error_soft: layer(p.error_soft),
            diff_add_bg: layer(p.diff_add_bg),
            diff_del_bg: layer(p.diff_del_bg),
            scrim: layer(p.scrim),
            shadow: layer(p.shadow),
            highlight: layer(p.highlight),
            glow: layer(p.glow),
        }
    }
}

/// An opaque palette colour.
pub fn color(rgb: Rgb) -> Color32 {
    Color32::from_rgb(rgb.0, rgb.1, rgb.2)
}

/// A layer as a translucent colour.
pub fn layer(l: Layer) -> Color32 {
    let a = (l.alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(l.color.0, l.color.1, l.color.2, a)
}

/// A layer composited over an opaque colour.
pub fn over(l: Layer, below: Rgb) -> Color32 {
    color(l.over(below))
}

/// A radius token as an egui corner radius (radii above 255, the pill, saturate; epaint
/// keeps a corner within half the shape).
pub fn corner(radius: f32) -> CornerRadius {
    CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8)
}

fn margin(v: f32) -> Margin {
    Margin::same(v.round().clamp(0.0, 127.0) as i8)
}

// ---------------------------------------------------------------------------------------
// In the context

fn look_id() -> Id {
    Id::unique("low-look")
}

fn visuals_id() -> Id {
    Id::unique("low-look-visuals")
}

/// The look [`apply`] stored, or the built-in dark or light theme's (by egui's dark mode)
/// when none was applied, as in a window that only shows a session.
pub fn look(ui: &Ui) -> Arc<Look> {
    look_of(ui.ctx())
}

/// [`look`] from a context.
pub fn look_of(ctx: &Context) -> Arc<Look> {
    if let Some(l) = ctx.data(|d| d.get_temp::<Arc<Look>>(look_id())) {
        return l;
    }
    static DARK: OnceLock<Arc<Look>> = OnceLock::new();
    static LIGHT: OnceLock<Arc<Look>> = OnceLock::new();
    if ctx.global_style().visuals.dark_mode {
        DARK.get_or_init(|| Arc::new(Look::new(&low_view::theme::low_dark())))
            .clone()
    } else {
        LIGHT
            .get_or_init(|| Arc::new(Look::new(&low_view::theme::low_light())))
            .clone()
    }
}

/// Use a look: on start and whenever it changes. Installs the fonts the first time, sets
/// egui's style for both of its themes and the zoom factor of the text scale.
pub fn apply(ctx: &Context, look: Look) {
    fonts::install(ctx);
    let style = style(&look);
    let visuals = style.visuals.clone();
    ctx.all_styles_mut(|s| *s = style.clone());
    if ctx.zoom_factor() != look.text_scale {
        ctx.set_zoom_factor(look.text_scale);
    }
    ctx.data_mut(|d| {
        d.insert_temp(look_id(), Arc::new(look));
        d.insert_temp(visuals_id(), Arc::new(visuals));
    });
}

/// Put the look's visuals back if something replaced them (the session view of the A1
/// shell sets its own when it first draws). Call once a frame, after drawing; it asks for a
/// frame only when it had to change something.
pub fn ensure(ctx: &Context) {
    let Some(want) = ctx.data(|d| d.get_temp::<Arc<Visuals>>(visuals_id())) else {
        return;
    };
    if ctx.global_style().visuals != *want {
        ctx.all_styles_mut(|s| s.visuals = (*want).clone());
        ctx.request_repaint();
    }
}

/// Whether focus rings show: focus that arrived by keyboard (or a screen reader) shows a
/// ring on buttons, rows and other non-text controls; focus after a pointer press does
/// not (ui-spec.md 5.1). Decided once a frame from that frame's input.
pub fn focus_visible(ctx: &Context) -> bool {
    let id = Id::unique("low-focus-visible");
    let pass = ctx.cumulative_pass_nr();
    let (seen, mut on) = ctx
        .data(|d| d.get_temp::<(u64, bool)>(id))
        .unwrap_or((u64::MAX, false));
    if seen == pass {
        return on;
    }
    ctx.input(|i| {
        for e in &i.raw.events {
            match e {
                egui::Event::Key { pressed: true, .. } => on = true,
                egui::Event::AccessKitActionRequest(r)
                    if r.action == egui::accesskit::Action::Focus =>
                {
                    on = true
                }
                egui::Event::PointerButton { pressed: true, .. } => on = false,
                _ => {}
            }
        }
    });
    ctx.data_mut(|d| d.insert_temp(id, (pass, on)));
    on
}

// ---------------------------------------------------------------------------------------
// The egui style

fn text_styles(look: &Look) -> BTreeMap<egui::TextStyle, FontId> {
    let mut m: BTreeMap<egui::TextStyle, FontId> = Type::ALL
        .iter()
        .map(|t| (t.style(), look.font(*t)))
        .collect();
    m.insert(egui::TextStyle::Small, look.font(Type::Small));
    m.insert(egui::TextStyle::Body, look.font(Type::Body));
    m.insert(egui::TextStyle::Button, look.font(Type::UiMedium));
    m.insert(egui::TextStyle::Heading, look.font(Type::Heading));
    m.insert(egui::TextStyle::Monospace, look.font(Type::Code));
    m
}

fn widget(fill: Color32, outline: Color32, text: Color32, radius: CornerRadius) -> WidgetVisuals {
    WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::new(Tokens::get().stroke.hairline, outline),
        corner_radius: radius,
        fg_stroke: Stroke::new(1.0, text),
        expansion: 0.0,
    }
}

fn visuals(look: &Look) -> Visuals {
    let t = Tokens::get();
    let p = &look.palette;
    let c = look.colors();
    let mut v = if p.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.dark_mode = p.dark;
    v.override_text_color = None;
    v.weak_text_color = Some(c.text_muted);
    v.hyperlink_color = c.accent;
    v.faint_bg_color = c.surface;
    v.extreme_bg_color = c.surface;
    v.text_edit_bg_color = Some(c.surface);
    v.code_bg_color = c.surface;
    v.warn_fg_color = c.warning;
    v.error_fg_color = c.error;
    v.window_corner_radius = corner(t.radius.xl);
    v.window_shadow = look.shadow(Elevation::Modal);
    v.window_fill = c.overlay;
    v.window_stroke = look.floating_stroke();
    v.window_highlight_topmost = false;
    v.menu_corner_radius = corner(t.radius.lg);
    v.panel_fill = c.background;
    v.popup_shadow = look.shadow(Elevation::Overlay);
    v.text_cursor = TextCursorStyle {
        stroke: Stroke::new(t.stroke.caret, c.accent),
        preview: false,
        blink: false,
        ..v.text_cursor
    };
    v.selection = Selection {
        bg_fill: c.selection,
        stroke: Stroke::new(1.0, c.text_strong),
    };
    v.interact_cursor = None;
    v.image_loading_spinners = false;
    v.button_frame = true;
    v.collapsing_header_frame = false;
    v.indent_has_left_vline = false;
    v.striped = false;
    let r = corner(t.radius.sm);
    let surface = p.base.surface;
    v.widgets.noninteractive = widget(c.surface, c.border_subtle, c.text, r);
    v.widgets.inactive = widget(c.surface, c.border, c.text, r);
    v.widgets.hovered = widget(over(p.hover, surface), c.border_strong, c.text, r);
    v.widgets.active = widget(over(p.pressed, surface), c.border_strong, c.text_strong, r);
    v.widgets.open = widget(over(p.selected, surface), c.border_strong, c.text, r);
    v
}

fn style(look: &Look) -> egui::Style {
    let t = Tokens::get();
    let sp = &t.space;
    let mut s = egui::Style {
        text_styles: text_styles(look),
        visuals: visuals(look),
        ..Default::default()
    };
    s.spacing.item_spacing = Vec2::new(sp.sp8, sp.sp4);
    s.spacing.button_padding = Vec2::new(sp.sp12, sp.sp4);
    s.spacing.menu_margin = margin(sp.sp4);
    s.spacing.window_margin = margin(sp.sp20);
    s.spacing.interact_size = Vec2::new(t.size.fixed.hit_min, look.size.control);
    s.spacing.icon_width = t.size.fixed.icon;
    s.spacing.icon_spacing = sp.sp8;
    s.spacing.indent = sp.sp20;
    s.spacing.tooltip_width = t.layout.tooltip_max_w;
    s.spacing.menu_width = t.layout.menu_max_w;
    s.spacing.scroll = ScrollStyle {
        floating: true,
        bar_width: t.size.fixed.scrollbar,
        floating_width: t.size.fixed.scrollbar,
        floating_allocated_width: 0.0,
        bar_inner_margin: 0.0,
        bar_outer_margin: 0.0,
        foreground_color: false,
        dormant_background_opacity: 0.0,
        active_background_opacity: 0.0,
        interact_background_opacity: 0.0,
        dormant_handle_opacity: 0.0,
        active_handle_opacity: 1.0,
        interact_handle_opacity: 1.0,
        ..ScrollStyle::floating()
    };
    s.animation_time = look.duration(t.motion.base_ms);
    if !look.transitions() {
        s.scroll_animation = ScrollAnimation::none();
    }
    s.interaction.tooltip_delay = t.motion.tooltip_delay_ms as f32 / 1000.0;
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_view::theme;

    #[test]
    fn densities_swap_the_size_table_and_nothing_else() {
        let comfy = Look::new(&theme::low_dark());
        let compact = comfy.clone().with_density(Density::Compact);
        assert_eq!(comfy.size.control, 28.0);
        assert_eq!(compact.size.control, 24.0);
        assert_eq!(compact.palette, comfy.palette);
        assert_eq!(comfy.line_height(Type::Body), Some(22.0));
        assert_eq!(compact.line_height(Type::Body), Some(20.0));
        assert_eq!(compact.line_height(Type::Ui), Some(18.0));
        assert_eq!(compact.font(Type::Ui), comfy.font(Type::Ui));
    }

    #[test]
    fn the_app_settings_choose_density_scale_and_modes() {
        let mut app = AppConfig {
            density: config::Density::Compact,
            reduce_motion: true,
            ..Default::default()
        };
        app.text_scale = config::TextScale::new(125).unwrap();
        let l = Look::configured(&theme::low_light(), &app, Some(16 * 1024));
        assert_eq!(l.density, Density::Compact);
        assert_eq!(l.text_scale, 1.25);
        assert!(l.reduce_motion && !l.low_memory);
        assert!(!l.transitions() && !l.spinner_turns());
        assert_eq!(l.motion, Tier::Reduced);
        let small = Look::configured(&theme::low_light(), &AppConfig::default(), Some(8 * 1024));
        assert!(small.low_memory, "auto turns low-memory mode on at 8 GB");
        assert_eq!(small.motion, Tier::Reduced);
        let full = Look::new(&theme::low_dark());
        assert_eq!(full.motion, Tier::Full);
        assert_eq!(full.clone().with_local_model(true).motion, Tier::Balanced);
        assert!(full.with_local_model(true).transitions());
        assert!(!small.shadows() && small.spinner_turns());
        let reduced = Look::new(&theme::low_dark()).with_motion_setting(MotionSetting::Reduced);
        assert!(
            !reduced.spinner_turns(),
            "motion = \"reduced\" keeps them still"
        );
        assert_eq!(small.spinner_fps(false), 4);
        assert_eq!(Look::new(&theme::low_dark()).spinner_fps(false), 8);
        assert_eq!(Look::new(&theme::low_dark()).spinner_fps(true), 4);
    }

    #[test]
    fn floating_surfaces_lose_their_shadow_in_high_contrast() {
        let dark = Look::new(&theme::low_dark());
        assert_eq!(dark.shadow(Elevation::Overlay).blur, 12);
        assert_eq!(dark.shadow(Elevation::Modal).offset, [0, 8]);
        assert_eq!(
            dark.floating_stroke().color,
            color(dark.palette.base.border)
        );
        let hc = Look::new(&theme::high_contrast());
        assert_eq!(hc.shadow(Elevation::Overlay), Shadow::NONE);
        assert_eq!(hc.floating_stroke().color, color(hc.palette.border_strong));
    }

    #[test]
    fn the_style_carries_the_tokens() {
        let l = Look::new(&theme::low_dark());
        let s = style(&l);
        assert!(!s.visuals.text_cursor.blink);
        assert_eq!(s.visuals.text_cursor.stroke.width, 2.0);
        assert_eq!(s.visuals.panel_fill, color(l.palette.base.background));
        assert_eq!(s.visuals.window_fill, color(l.palette.overlay));
        assert_eq!(s.animation_time, 0.2);
        assert_eq!(s.spacing.scroll.bar_width, 8.0);
        assert_eq!(s.text_styles[&Type::Micro.style()].size, 11.0);
        assert_eq!(
            s.text_styles[&Type::CodeSmall.style()].family,
            FontFamily::Monospace
        );
        let still = style(&l.clone().with_reduce_motion(true));
        assert_eq!(still.animation_time, 0.0);
    }

    #[test]
    fn paths_are_cut_in_the_middle() {
        let w = |s: &str| s.chars().count() as f32;
        assert_eq!(elide_middle("src/lexer.rs", 20.0, w), "src/lexer.rs");
        assert_eq!(
            elide_middle("src/very/long/path/lexer.rs", 14.0, w),
            "src/…/lexer.rs"
        );
        assert_eq!(
            elide_middle("src/very/long/path/lexer.rs", 9.0, w),
            "lexer.r…"
        );
        assert_eq!(elide_middle("lexer.rs", 4.0, w), "lex…");
    }

    #[test]
    fn layers_are_translucent_and_composite_like_the_palette() {
        let l = Look::new(&theme::low_dark());
        let c = l.colors();
        assert_eq!(c.hover.a(), 15);
        assert_eq!(c.scrim.a(), 128);
        assert_eq!(
            over(l.palette.selected, l.palette.sidebar),
            color(l.palette.selected.over(l.palette.sidebar))
        );
        assert_eq!(corner(999.0), CornerRadius::same(255));
    }
}
