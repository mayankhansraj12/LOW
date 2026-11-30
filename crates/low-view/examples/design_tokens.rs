//! Writes the design tokens of `docs/design/tokens.toml` and the brand of
//! `docs/design/brand/mark.toml` for the macOS app, the mockups and the tests
//! (ui-spec.md, 3.1 and 3.9):
//!
//! ```text
//! cargo run -p low-view --example design_tokens -- swift   # prints Tokens.generated.swift
//! cargo run -p low-view --example design_tokens -- css     # prints mockups/tokens.css
//! cargo run -p low-view --example design_tokens -- brand   # writes the brand's files in place
//! cargo run -p low-view --example design_tokens -- motion  # writes the motion vectors
//! cargo run -p low-view --example design_tokens -- contrast  # prints ui-spec.md 3.4's tables
//! cargo run -p low-view --example design_tokens -- write   # writes every file in place
//! ```
//!
//! The brand's files are `[icons.logo]` in `tokens.toml`, `Brand.generated.swift` and
//! `tests/fixtures/ui/logo-dots.json`. `tests/design_tokens.rs` fails when a checked-in file
//! differs from this output.

use low_view::brand::{self, DotMap, MARK, Mark};
use low_view::theme::{self, AppColors, BUILTIN, Colors};
use low_view::tokens::{IconPaths, Palette, TokenValue, Tokens};
use low_view::{Layer, Rgb};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Where the generated files go, from the repository's root.
pub const SWIFT_PATH: &str = "apps/macos/Sources/LowUI/Design/Tokens.generated.swift";
pub const CSS_PATH: &str = "docs/design/mockups/tokens.css";
pub const TOKENS_PATH: &str = "docs/design/tokens.toml";
pub const BRAND_SWIFT_PATH: &str = "apps/macos/Sources/LowUI/Design/Brand.generated.swift";
pub const DOTS_PATH: &str = "tests/fixtures/ui/logo-dots.json";
pub const MOTION_PATH: &str = "tests/fixtures/ui/motion-vectors.json";
pub const INTRO_PATH: &str = "tests/fixtures/ui/intro-vectors.json";

/// The command that writes every file.
pub const COMMAND: &str = "cargo run -p low-view --example design_tokens -- write";
/// The command that writes the motion vectors.
pub const MOTION_COMMAND: &str = "cargo run -p low-view --example design_tokens -- motion";
/// The command that writes the brand's files.
pub const BRAND_COMMAND: &str = "cargo run -p low-view --example design_tokens -- brand";

fn main() {
    let tokens = Tokens::get();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    match std::env::args().nth(1).as_deref() {
        Some("swift") => print!("{}", swift(tokens)),
        Some("css") => print!("{}", css(tokens)),
        Some("brand") => write_all(&root, &brand_files(&root, &MARK)),
        Some("contrast") => print!("{}", contrast_tables()),
        Some("motion") => write_all(&root, &motion_files()),
        Some("write") => {
            let mut files = brand_files(&root, &MARK);
            files.push((SWIFT_PATH, swift(tokens)));
            files.push((CSS_PATH, css(tokens)));
            files.extend(motion_files());
            write_all(&root, &files);
        }
        _ => {
            eprintln!("usage: design_tokens swift|css|brand|motion|contrast|write");
            std::process::exit(2);
        }
    }
}

fn write_all(root: &Path, files: &[(&str, String)]) {
    for (path, text) in files {
        let path = root.join(path);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).expect("create the folder");
        }
        std::fs::write(&path, text).expect("write the file");
        eprintln!("wrote {}", path.display());
    }
}

/// The brand's three files: `tokens.toml` with its `[icons.logo]` block written from the
/// mark, `Brand.generated.swift` and `logo-dots.json`.
pub fn brand_files(root: &Path, mark: &Mark) -> Vec<(&'static str, String)> {
    let tokens = std::fs::read_to_string(root.join(TOKENS_PATH)).expect("read tokens.toml");
    vec![
        (TOKENS_PATH, with_logo(&tokens, mark)),
        (BRAND_SWIFT_PATH, brand_swift(mark)),
        (DOTS_PATH, logo_dots(mark)),
    ]
}

/// `text_muted`, `low-dark` -> `textMuted`, `lowDark`.
fn camel(key: &str) -> String {
    let mut out = String::new();
    for (i, part) in key.split(['_', '-']).enumerate() {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            if i == 0 {
                out.push(first);
            } else {
                out.extend(first.to_uppercase());
            }
            out.extend(chars);
        }
    }
    out
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn optional(s: &Option<String>) -> String {
    s.as_deref().map(quoted).unwrap_or_else(|| "nil".into())
}

fn swift_rgb(c: Rgb) -> String {
    format!("Rgb(0x{:02x}, 0x{:02x}, 0x{:02x})", c.0, c.1, c.2)
}

/// An opacity as the token file writes it.
fn alpha(l: Layer) -> String {
    format!("{}", (f64::from(l.alpha) * 1e6).round() / 1e6)
}

fn swift_layer(l: Layer) -> String {
    format!("Layer(color: {}, alpha: {})", swift_rgb(l.color), alpha(l))
}

/// The Swift type and literal of a plain token.
fn swift_value(v: TokenValue) -> (&'static str, String) {
    match v {
        TokenValue::Number(n) => ("CGFloat", n.to_string()),
        TokenValue::Count(n) => ("Int", n.to_string()),
        TokenValue::Flag(b) => ("Bool", b.to_string()),
        TokenValue::Pair([w, h]) => ("CGSize", format!("CGSize(width: {w}, height: {h})")),
    }
}

/// `public enum Name { public static let key: Type = value ... }`, indented four spaces.
fn swift_table(out: &mut String, doc: &str, name: &str, entries: &[(&str, TokenValue)]) {
    let _ = writeln!(out, "    /// {doc}");
    let _ = writeln!(out, "    public enum {name} {{");
    for (key, value) in entries {
        let (ty, lit) = swift_value(*value);
        let key = if *key == "default" {
            "`default`".to_string()
        } else {
            camel(key)
        };
        let _ = writeln!(out, "        public static let {key}: {ty} = {lit}");
    }
    let _ = writeln!(out, "    }}\n");
}

/// A struct of `public let` fields with a public memberwise initialiser.
fn swift_struct(out: &mut String, doc: &str, decl: &str, fields: &[(String, &str)]) {
    let _ = writeln!(out, "/// {doc}");
    let _ = writeln!(out, "public struct {decl} {{");
    for (name, ty) in fields {
        let _ = writeln!(out, "    public let {name}: {ty}");
    }
    let params: Vec<String> = fields.iter().map(|(n, t)| format!("{n}: {t}")).collect();
    let _ = writeln!(out, "\n    public init({}) {{", params.join(", "));
    for (n, _) in fields {
        let _ = writeln!(out, "        self.{n} = {n}");
    }
    let _ = writeln!(out, "    }}\n}}\n");
}

/// `Name(key: value, ...)` for plain tokens.
fn swift_call(name: &str, entries: &[(&str, TokenValue)]) -> String {
    let args: Vec<String> = entries
        .iter()
        .map(|(k, v)| format!("{}: {}", camel(k), swift_value(*v).1))
        .collect();
    format!("{name}({})", args.join(", "))
}

fn swift_icons(
    out: &mut String,
    doc: &str,
    name: &str,
    set: &std::collections::BTreeMap<String, IconPaths>,
) {
    let _ = writeln!(out, "    /// {doc}");
    let _ = writeln!(out, "    public static let {name}: [String: IconPaths] = [");
    for (key, icon) in set {
        let _ = writeln!(
            out,
            "        {}: IconPaths(sf: {}, stroke: {}, fill: {}),",
            quoted(key),
            optional(&icon.sf),
            optional(&icon.stroke),
            optional(&icon.fill)
        );
    }
    let _ = writeln!(out, "    ]\n");
}

/// The names of the opaque derived roles, as `Palette` has them.
const DERIVED: [&str; 22] = AppColors::ROLES;

fn derived_values(p: &Palette) -> [Rgb; 22] {
    let d = p.derived();
    [
        d.sidebar,
        d.overlay,
        d.user_bubble,
        d.border_subtle,
        d.border_strong,
        d.text_strong,
        d.text_disabled,
        d.accent_hover,
        d.accent_pressed,
        d.on_accent,
        d.on_error,
        d.quiet,
        d.error_quiet,
        d.warning_quiet,
        d.success_quiet,
        d.diff_add_quiet,
        d.diff_del_quiet,
        d.primary,
        d.on_primary,
        d.raised,
        d.control,
        d.ink,
    ]
}

fn layers(p: &Palette) -> Vec<(&'static str, Layer)> {
    Palette::LAYERS
        .iter()
        .map(|name| (*name, p.layer(name).expect("every layer")))
        .collect()
}

fn coding_keys(out: &mut String, keys: &[&str]) {
    let _ = writeln!(out, "    enum CodingKeys: String, CodingKey {{");
    for key in keys {
        let name = camel(key);
        if name == *key {
            let _ = writeln!(out, "        case {name}");
        } else {
            let _ = writeln!(out, "        case {name} = {}", quoted(key));
        }
    }
    let _ = writeln!(out, "    }}");
}

fn memberwise(out: &mut String, fields: &[(String, &str)]) {
    let params: Vec<String> = fields.iter().map(|(n, t)| format!("{n}: {t}")).collect();
    let _ = writeln!(
        out,
        "    public init(\n        {}\n    ) {{",
        params.join(", ")
    );
    for (n, _) in fields {
        let _ = writeln!(out, "        self.{n} = {n}");
    }
    let _ = writeln!(out, "    }}");
}

/// `Tokens.generated.swift`.
pub fn swift(t: &Tokens) -> String {
    let mut o = String::new();
    o.push_str(
        "// swift-format-ignore-file\n\
         //\n\
         // Generated from docs/design/tokens.toml by\n",
    );
    let _ = writeln!(o, "//     {COMMAND}");
    o.push_str(
        "// Do not edit by hand. A Rust test fails when this file differs from the generator.\n\
         \n\
         import CoreGraphics\n\
         \n\
         /// The design tokens of ui-spec.md section 3: lengths in points, durations in\n\
         /// milliseconds, rates per second.\n\
         public enum Tokens {\n\
         \x20   /// The format version of the token file.\n",
    );
    let _ = writeln!(o, "    public static let version = {}\n", t.version);

    swift_table(
        &mut o,
        "`[space]`: the only gaps and paddings allowed.",
        "Space",
        &t.space.entries(),
    );
    swift_table(&mut o, "`[radius]`.", "Radius", &t.radius.entries());
    swift_table(
        &mut o,
        "`[stroke]`: line widths.",
        "Stroke",
        &t.stroke.entries(),
    );

    o.push_str("    /// `[size]`: heights and paddings by density, and sizes that never change.\n");
    o.push_str("    public enum Size {\n");
    let _ = writeln!(
        o,
        "        public static let comfortable = {}",
        swift_call("SizeSet", &t.size.comfortable.entries())
    );
    let _ = writeln!(
        o,
        "        public static let compact = {}",
        swift_call("SizeSet", &t.size.compact.entries())
    );
    let _ = writeln!(
        o,
        "        public static let fixed = {}",
        swift_call("Tokens.FixedSizes", &t.size.fixed.entries())
    );
    o.push_str(
        "\n        /// The size table of a density.\n\
         \x20       public static func set(_ density: Density) -> SizeSet {\n\
         \x20           density == .compact ? compact : comfortable\n\
         \x20       }\n\
         \x20   }\n\n",
    );

    swift_table(
        &mut o,
        "`[layout]`: pane widths, columns, surfaces and the widths where layouts change.",
        "Layout",
        &t.layout.entries(),
    );
    swift_table(
        &mut o,
        "`[limits]`: how much of long content is shown before the user asks for more.",
        "Limits",
        &t.limits.entries(),
    );

    o.push_str(
        "    /// `[motion]`: durations, rates, distances and scales.\n    public enum Motion {\n",
    );
    for (key, value) in t.motion.entries() {
        let (ty, lit) = swift_value(value);
        let _ = writeln!(o, "        public static let {}: {ty} = {lit}", camel(key));
    }
    let bezier = |v: [f32; 4]| v.map(|x| x.to_string()).join(", ");
    let pair = |v: [f32; 2]| v.map(|x| x.to_string()).join(", ");
    let sp = &t.motion.spring;
    let _ = writeln!(
        o,
        "\n        /// `[motion.easing]`: cubic Bézier control points x1, y1, x2, y2.\n\
         \x20       public enum Easing {{\n\
         \x20           public static let enter: [Double] = [{}]\n\
         \x20           public static let inOut: [Double] = [{}]\n\
         \x20           public static let exit: [Double] = [{}]\n\
         \x20       }}\n\n\
         \x20       /// `[motion.spring]`: response in seconds and damping fraction, as\n\
         \x20       /// `.spring(response:dampingFraction:)` takes them.\n\
         \x20       public enum Spring {{\n\
         \x20           public static let snappy: [Double] = [{}]\n\
         \x20           public static let smooth: [Double] = [{}]\n\
         \x20           public static let gentle: [Double] = [{}]\n\
         \x20       }}\n\
         \x20   }}\n",
        bezier(t.motion.easing.enter),
        bezier(t.motion.easing.in_out),
        bezier(t.motion.easing.exit),
        pair(sp.snappy),
        pair(sp.smooth),
        pair(sp.gentle)
    );

    o.push_str(
        "    /// `[elevation]`: the three shadows, drawn in the palette's `shadow` layer at\n\
         \x20   /// `strength` of its opacity.\n",
    );
    o.push_str("    public enum Elevation {\n");
    for (name, s) in elevations(t) {
        let _ = writeln!(
            o,
            "        public static let {name} = Shadow(x: {}, y: {}, blur: {}, spread: {}, strength: {})",
            s.offset[0], s.offset[1], s.blur, s.spread, s.strength
        );
    }
    o.push_str("    }\n\n");

    swift_table(
        &mut o,
        "`[low_memory]`: what low-memory mode changes.",
        "LowMemory",
        &t.low_memory.entries(),
    );

    o.push_str("    /// `[text_scale]`: the steps of the text size setting.\n");
    o.push_str("    public enum TextScale {\n");
    let steps: Vec<String> = t.text_scale.steps.iter().map(|s| s.to_string()).collect();
    let _ = writeln!(
        o,
        "        public static let steps: [CGFloat] = [{}]",
        steps.join(", ")
    );
    let _ = writeln!(
        o,
        "        public static let `default`: CGFloat = {}\n    }}\n",
        t.text_scale.default
    );

    o.push_str("    /// `[type]`: the type scale. A `line` of 0 is the font's own row height.\n");
    o.push_str("    public enum TypeScale {\n");
    for (name, s) in t.type_scale.entries() {
        let _ = writeln!(
            o,
            "        public static let {} = TextStyle(\n            size: {}, line: {}, weight: {}, mono: {}, tabular: {})",
            camel(name),
            s.size,
            s.line,
            s.weight,
            s.mono,
            s.tabular
        );
    }
    o.push_str("    }\n\n");

    o.push_str("    /// `[font.macos]` and `[font.weight]`.\n    public enum Fonts {\n");
    let _ = writeln!(
        o,
        "        public static let ui = {}",
        quoted(&t.font.macos.ui)
    );
    let _ = writeln!(
        o,
        "        public static let mono = {}",
        quoted(&t.font.macos.mono)
    );
    let w = t.font.weight;
    let _ = writeln!(
        o,
        "        public static let regular = {}\n        public static let medium = {}\n        \
         public static let semibold = {}\n    }}\n",
        w.regular, w.medium, w.semibold
    );

    o.push_str("    /// `[syntax]`: the base role of each class of highlighted code.\n");
    o.push_str("    public static let syntax: [String: String] = [\n");
    for (class, role) in t.syntax.entries() {
        let _ = writeln!(o, "        {}: {},", quoted(class), quoted(role));
    }
    o.push_str("    ]\n\n");

    let series: Vec<String> = t.chart.series.iter().map(|r| quoted(r)).collect();
    let _ = writeln!(
        o,
        "    /// `[chart]`: the roles of a custom theme's chart series, in order, and of the\n\
         \x20   /// rest.\n\
         \x20   public static let chartSeries: [String] = [{}]\n\
         \x20   public static let chartOther = {}\n",
        series.join(", "),
        quoted(&t.chart.other)
    );
    let ramp: Vec<String> = t.chart.ink_ramp.iter().map(|a| a.to_string()).collect();
    let _ = writeln!(
        o,
        "    /// `[chart] ink_ramp`: the opacities of `text` for a stacked meter's categories.\n\
         \x20   public static let inkRamp: [Double] = [{}]\n",
        ramp.join(", ")
    );
    o.push_str(
        "    /// `[chart.themes]`: each built-in theme's own series colours, in order, and the\n\
         \x20   /// rest's, `#rrggbb`.\n\
         \x20   public static let chartThemes: [String: (series: [String], other: String)] = [\n",
    );
    for (name, c) in &t.chart.themes {
        let series: Vec<String> = c.series.iter().map(|h| quoted(h)).collect();
        let _ = writeln!(
            o,
            "        {}: (\n            series: [{}], other: {}\n        ),",
            quoted(name),
            series.join(", "),
            quoted(&c.other)
        );
    }
    o.push_str("    ]\n\n");

    o.push_str("    /// `[status]`: colour role and glyph of each session state.\n");
    o.push_str("    public static let status: [String: StatusStyle] = [\n");
    for (state, s) in t.status.entries() {
        let _ = writeln!(
            o,
            "        {}: StatusStyle(color: {}, glyph: {}),",
            quoted(state),
            quoted(&s.color),
            optional(&s.glyph)
        );
    }
    o.push_str("    ]\n\n");

    swift_icons(
        &mut o,
        "`[icons]`: the icon set, on a 16 x 16 grid.",
        "icons",
        &t.icons,
    );
    swift_icons(
        &mut o,
        "`[glyphs]`: status and to-do glyphs, on a 12 x 12 grid.",
        "glyphs",
        &t.glyphs,
    );

    o.push_str(
        "    /// One shadow: offset, blur and spread in points, and the share of the `shadow`\n\
         \x20   /// layer's opacity it is drawn at.\n\
         \x20   public struct Shadow: Hashable, Sendable {\n\
         \x20       public let x: CGFloat\n\
         \x20       public let y: CGFloat\n\
         \x20       public let blur: CGFloat\n\
         \x20       public let spread: CGFloat\n\
         \x20       public let strength: Double\n\
         \x20   }\n\n\
         \x20   /// One step of the type scale. `weight` is 400, 500 or 600.\n\
         \x20   public struct TextStyle: Hashable, Sendable {\n\
         \x20       public let size: CGFloat\n\
         \x20       public let line: CGFloat\n\
         \x20       public let weight: Int\n\
         \x20       public let mono: Bool\n\
         \x20       public let tabular: Bool\n\
         \x20   }\n\n\
         \x20   /// How a session state is drawn: a colour role and a glyph, or none.\n\
         \x20   public struct StatusStyle: Hashable, Sendable {\n\
         \x20       public let color: String\n\
         \x20       public let glyph: String?\n\
         \x20   }\n\n",
    );
    let fixed: Vec<(String, &str)> = t
        .size
        .fixed
        .entries()
        .iter()
        .map(|(k, _)| (camel(k), "CGFloat"))
        .collect();
    let mut fixed_struct = String::new();
    swift_struct(
        &mut fixed_struct,
        "`[size.fixed]`: the same in both densities.",
        "FixedSizes: Hashable, Sendable",
        &fixed,
    );
    for line in fixed_struct.lines() {
        if line.is_empty() {
            o.push('\n');
        } else {
            let _ = writeln!(o, "    {line}");
        }
    }
    o.push_str("}\n\n");

    o.push_str(
        "/// Settings › Appearance › Density. Compact swaps the size table and nothing else.\n\
         public enum Density: String, Codable, Hashable, Sendable, CaseIterable {\n\
         \x20   case comfortable\n\
         \x20   case compact\n\
         }\n\n",
    );
    let sizes: Vec<(String, &str)> = t
        .size
        .comfortable
        .entries()
        .iter()
        .map(|(k, _)| (camel(k), "CGFloat"))
        .collect();
    swift_struct(
        &mut o,
        "The heights and paddings of one density.",
        "SizeSet: Hashable, Sendable",
        &sizes,
    );

    o.push_str(
        "/// An icon or glyph: the SF Symbol shown in its place, or nil to draw the paths. Path\n\
         /// data uses only absolute M, L, C and Z; `stroke` is drawn 1.5 wide, `fill` filled.\n\
         public struct IconPaths: Hashable, Sendable {\n\
         \x20   public let sf: String?\n\
         \x20   public let stroke: String?\n\
         \x20   public let fill: String?\n\
         }\n\n",
    );

    o.push_str(
        "/// A colour as 8-bit sRGB channels, coded as `#rrggbb`.\n\
         public struct Rgb: Codable, Hashable, Sendable {\n\
         \x20   public var r: UInt8\n\
         \x20   public var g: UInt8\n\
         \x20   public var b: UInt8\n\n\
         \x20   public init(_ r: UInt8, _ g: UInt8, _ b: UInt8) {\n\
         \x20       self.r = r\n\
         \x20       self.g = g\n\
         \x20       self.b = b\n\
         \x20   }\n\n\
         \x20   /// `#rrggbb`, or nil.\n\
         \x20   public init?(hex: String) {\n\
         \x20       guard hex.count == 7, hex.first == \"#\", let v = UInt32(hex.dropFirst(), radix: 16)\n\
         \x20       else { return nil }\n\
         \x20       self.init(UInt8(truncatingIfNeeded: v >> 16), UInt8(truncatingIfNeeded: v >> 8), UInt8(truncatingIfNeeded: v))\n\
         \x20   }\n\n\
         \x20   /// `#rrggbb`.\n\
         \x20   public var hex: String {\n\
         \x20       let digits = Array(\"0123456789abcdef\")\n\
         \x20       return \"#\" + String([r, g, b].flatMap { [digits[Int($0 >> 4)], digits[Int($0 & 0xf)]] })\n\
         \x20   }\n\n\
         \x20   public init(from decoder: any Decoder) throws {\n\
         \x20       let c = try decoder.singleValueContainer()\n\
         \x20       let s = try c.decode(String.self)\n\
         \x20       guard let rgb = Rgb(hex: s) else {\n\
         \x20           throw DecodingError.dataCorruptedError(in: c, debugDescription: \"bad colour \\(s) (use #rrggbb)\")\n\
         \x20       }\n\
         \x20       self = rgb\n\
         \x20   }\n\n\
         \x20   public func encode(to encoder: any Encoder) throws {\n\
         \x20       var c = encoder.singleValueContainer()\n\
         \x20       try c.encode(hex)\n\
         \x20   }\n\
         }\n\n",
    );

    o.push_str(
        "/// The 20 base colour roles of a theme.\n\
         public struct Colors: Codable, Hashable, Sendable {\n",
    );
    let base: Vec<(String, &str)> = Colors::ROLES.iter().map(|r| (camel(r), "Rgb")).collect();
    for (name, ty) in &base {
        let _ = writeln!(o, "    public var {name}: {ty}");
    }
    o.push('\n');
    memberwise(&mut o, &base);
    o.push('\n');
    coding_keys(&mut o, &Colors::ROLES);
    o.push_str("}\n\n");

    o.push_str(
        "/// A colour drawn at an opacity over whatever is below it.\n\
         public struct Layer: Codable, Hashable, Sendable {\n\
         \x20   public var color: Rgb\n\
         \x20   public var alpha: Double\n\n\
         \x20   public init(color: Rgb, alpha: Double) {\n\
         \x20       self.color = color\n\
         \x20       self.alpha = alpha\n\
         \x20   }\n\
         }\n\n",
    );

    // Palette: the same fields as low_view::Palette, in camel case.
    let mut fields: Vec<(String, &str)> = vec![("base".into(), "Colors")];
    fields.extend(DERIVED.iter().map(|r| (camel(r), "Rgb")));
    fields.extend(Palette::LAYERS.iter().map(|l| (camel(l), "Layer")));
    fields.push(("highContrast".into(), "Bool"));
    fields.push(("dark".into(), "Bool"));
    let mut keys: Vec<&str> = vec!["base"];
    keys.extend(DERIVED);
    keys.extend(Palette::LAYERS);
    keys.extend(["high_contrast", "dark"]);
    o.push_str(
        "/// Every colour of a theme as the apps use it: the base roles, the opaque derived roles\n\
         /// and the layers (ui-spec.md, 3.2 and 3.3). The host sends it resolved, as JSON with the\n\
         /// token file's names; `builtin` holds the built-in themes.\n\
         public struct Palette: Codable, Hashable, Sendable {\n",
    );
    for (name, ty) in &fields {
        let _ = writeln!(o, "    public var {name}: {ty}");
    }
    o.push('\n');
    memberwise(&mut o, &fields);
    o.push('\n');
    coding_keys(&mut o, &keys);

    o.push_str(
        "\n    /// A colour by its role name in the token file (`text_muted`, `on_accent`), as\n\
         \x20   /// `Tokens.status` and `Tokens.syntax` name them.\n\
         \x20   public func color(_ role: String) -> Rgb? {\n\
         \x20       switch role {\n",
    );
    for role in Colors::ROLES {
        let _ = writeln!(
            o,
            "        case {}: return base.{}",
            quoted(role),
            camel(role)
        );
    }
    for role in DERIVED {
        let _ = writeln!(o, "        case {}: return {}", quoted(role), camel(role));
    }
    o.push_str("        default: return nil\n        }\n    }\n\n");
    o.push_str("    /// A layer by name (`hover`, `accent_soft`).\n");
    o.push_str("    public func layer(_ name: String) -> Layer? {\n        switch name {\n");
    for name in Palette::LAYERS {
        let _ = writeln!(o, "        case {}: return {}", quoted(name), camel(name));
    }
    o.push_str("        default: return nil\n        }\n    }\n\n");

    let names: Vec<String> = BUILTIN.iter().map(|n| quoted(n)).collect();
    let _ = writeln!(
        o,
        "    /// The built-in themes, in the order Settings shows them.\n    \
         public static let builtinNames = [{}]\n",
        names.join(", ")
    );
    o.push_str("    /// The built-in themes, resolved.\n");
    o.push_str("    public static let builtin: [String: Palette] = [\n");
    for name in BUILTIN {
        let _ = writeln!(
            o,
            "        {}: {},",
            quoted(name),
            camel(&format!("builtin-{name}"))
        );
    }
    o.push_str("    ]\n");
    for name in BUILTIN {
        let p = Palette::resolve(&theme::builtin(name).expect("a built-in theme"));
        let _ = writeln!(
            o,
            "\n    private static let {} = Palette(",
            camel(&format!("builtin-{name}"))
        );
        let base: Vec<String> = p
            .base
            .entries()
            .iter()
            .map(|(role, c)| format!("{}: {}", camel(role), swift_rgb(*c)))
            .collect();
        let _ = writeln!(o, "        base: Colors(");
        for chunk in base.chunks(2) {
            let _ = writeln!(o, "            {},", chunk.join(", "));
        }
        trim_comma(&mut o);
        o.push_str("        ),\n");
        for (role, c) in DERIVED.iter().zip(derived_values(&p)) {
            let _ = writeln!(o, "        {}: {},", camel(role), swift_rgb(c));
        }
        for (name, l) in layers(&p) {
            let _ = writeln!(o, "        {}: {},", camel(name), swift_layer(l));
        }
        let _ = writeln!(
            o,
            "        highContrast: {},\n        dark: {}\n    )",
            p.high_contrast, p.dark
        );
    }
    o.push_str("}\n");
    o
}

/// The three levels of `[elevation]`, by name.
fn elevations(t: &Tokens) -> [(&'static str, low_view::tokens::Shadow); 3] {
    let e = &t.elevation;
    [
        ("raised", e.raised),
        ("overlay", e.overlay),
        ("modal", e.modal),
    ]
}

/// Drop the comma ending the last line written.
fn trim_comma(o: &mut String) {
    if o.ends_with(",\n") {
        o.truncate(o.len() - 2);
        o.push('\n');
    }
}

/// The backdrop behind the mockup's window, per theme. Not a design token: the mockups'
/// page scaffolding needs it and `tokens.toml` does not hold it.
const MOCKUP_PAGE: [(&str, &str); 4] = [
    ("low-dark", "#08090b"),
    ("low-light", "#dcdcd6"),
    ("high-contrast", "#1a1a1a"),
    ("mono", "#1a1a1a"),
];

/// The `[layout]` widths the mockups use: CSS name, then key.
const MOCKUP_WIDTHS: [(&str, &str); 11] = [
    ("sidebar", "sidebar_default"),
    ("inspector", "inspector_default"),
    ("column", "column"),
    ("column-pad", "column_pad"),
    ("palette-w", "palette_w"),
    ("dialog-w", "dialog_w"),
    ("toast-w", "toast_w"),
    ("settings-nav", "settings_nav"),
    ("settings-column", "settings_column"),
    ("page-column", "page_column"),
    ("onboarding-column", "onboarding_column"),
];

fn css_name(key: &str) -> String {
    key.replace('_', "-")
}

fn px(v: TokenValue) -> String {
    match v {
        TokenValue::Number(n) => format!("{n}px"),
        TokenValue::Count(n) => format!("{n}px"),
        other => panic!("{other:?} is not a length"),
    }
}

/// `mockups/tokens.css`: one block of colours per theme (the fragment `#light`,
/// `#high-contrast` or `#mono` picks one), then the lengths.
pub fn css(t: &Tokens) -> String {
    let mut o = String::from(
        "/* Generated from docs/design/tokens.toml. Do not edit by hand.\n   \
         Themes: no fragment or #dark = low-dark, #light = low-light, #high-contrast, #mono. */\n",
    );
    for name in BUILTIN {
        let theme = theme::builtin(name).expect("a built-in theme");
        let p = Palette::resolve(&theme);
        let selector = match *name {
            "low-dark" => ":root".to_string(),
            other => format!("html:has(#{}:target)", other.trim_start_matches("low-")),
        };
        let page = MOCKUP_PAGE
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, c)| *c)
            .expect("a page colour for every theme");
        let _ = writeln!(o, "\n{selector} {{");
        let _ = writeln!(
            o,
            "  color-scheme: {};",
            if p.dark { "dark" } else { "light" }
        );
        let _ = writeln!(o, "  --page: {page};");
        for (role, c) in p.base.entries() {
            let _ = writeln!(o, "  --{}: {};", css_name(role), c.hex());
        }
        for (role, c) in DERIVED.iter().zip(derived_values(&p)) {
            let _ = writeln!(o, "  --{}: {};", css_name(role), c.hex());
        }
        for (name, l) in layers(&p) {
            let Rgb(r, g, b) = l.color;
            let _ = writeln!(
                o,
                "  --{}: rgba({r}, {g}, {b}, {});",
                css_name(name),
                alpha(l)
            );
        }
        for (name, s) in elevations(t) {
            if s.strength != 1.0 {
                let l = Layer {
                    alpha: p.shadow.alpha * s.strength,
                    ..p.shadow
                };
                let Rgb(r, g, b) = l.color;
                let _ = writeln!(
                    o,
                    "  --shadow-{name}-colour: rgba({r}, {g}, {b}, {});",
                    alpha(l)
                );
            }
        }
        o.push_str("}\n");
    }
    o.push_str("\n:root {\n");
    let _ = writeln!(o, "  --font-ui: {};", t.font.mockup.ui);
    let _ = writeln!(o, "  --font-mono: {};", t.font.mockup.mono);
    for (key, v) in t.space.entries() {
        let _ = writeln!(o, "  --{key}: {};", px(v));
    }
    for (key, v) in t.radius.entries() {
        let _ = writeln!(o, "  --r-{key}: {};", px(v));
    }
    for (key, v) in t.size.comfortable.entries() {
        let _ = writeln!(o, "  --h-{}: {};", css_name(key), px(v));
    }
    let layout = t.layout.entries();
    for (css, key) in MOCKUP_WIDTHS {
        let v = layout
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| *v)
            .expect("a layout key");
        let _ = writeln!(o, "  --w-{css}: {};", px(v));
    }
    for (name, s) in elevations(t) {
        let colour = if s.strength == 1.0 {
            "var(--shadow)".to_string()
        } else {
            format!("var(--shadow-{name}-colour)")
        };
        let _ = writeln!(
            o,
            "  --shadow-{name}: {}px {}px {}px {}px {colour};",
            s.offset[0], s.offset[1], s.blur, s.spread
        );
    }
    o.push_str("}\n");
    o
}

// ---------------------------------------------------------------------------------------
// The brand

/// The `[icons.logo]` block of `tokens.toml`, generated from the mark's 16 grid.
pub fn logo_block(mark: &Mark) -> String {
    format!(
        "[icons.logo]\n\
         sf = \"\"\n\
         # Generated from docs/design/brand/mark.toml ([grid16]) by\n\
         #     {BRAND_COMMAND}\n\
         # The hinted mark as convex pieces that overlap where they meet (low_view::brand).\n\
         fill = \"{}\"\n",
        brand::logo_fill_path(mark)
    )
}

/// `tokens.toml` with its `[icons.logo]` block, up to the next blank line, replaced by
/// [`logo_block`].
pub fn with_logo(tokens: &str, mark: &Mark) -> String {
    let start = tokens
        .find("[icons.logo]\n")
        .expect("tokens.toml has [icons.logo]");
    let end = start + tokens[start..].find("\n\n").expect("a blank line after it") + 1;
    format!("{}{}{}", &tokens[..start], logo_block(mark), &tokens[end..])
}

fn swift_num(v: f32) -> String {
    let s = format!("{v}");
    if s.contains('.') { s } else { format!("{s}.0") }
}

fn swift_rect(x0: f32, y0: f32, x1: f32, y1: f32) -> String {
    format!(
        "CGRect(x: {}, y: {}, width: {}, height: {})",
        swift_num(round4(x0)),
        swift_num(round4(y0)),
        swift_num(round4(x1 - x0)),
        swift_num(round4(y1 - y0))
    )
}

/// A difference of two four-decimal values, without the float's noise.
fn round4(v: f32) -> f32 {
    (v * 10_000.0).round() / 10_000.0
}

fn swift_map(o: &mut String, name: &str, doc: &str, map: &DotMap) {
    let _ = writeln!(o, "    /// {doc}");
    let _ = writeln!(o, "    public static let {name}: [String] = [");
    for line in &map.lines {
        let _ = writeln!(o, "        {},", quoted(line));
    }
    o.push_str("    ]\n");
}

/// `Brand.generated.swift`: the mark's geometry, two shapes that draw it and the wordmark,
/// and the dot maps.
pub fn brand_swift(m: &Mark) -> String {
    let mut o = String::new();
    o.push_str(
        "// swift-format-ignore-file\n\
         //\n\
         // Generated from docs/design/brand/mark.toml by\n",
    );
    let _ = writeln!(o, "//     {BRAND_COMMAND}");
    o.push_str(
        "// Do not edit by hand. A Rust test fails when this file differs from the generator.\n\
         \n\
         import SwiftUI\n\
         \n\
         /// LOW's mark and wordmark (ui-spec 3.9), in the mark's unit: 1 is the mark's width and y\n\
         /// grows down. `BrandMark` and `BrandWordmark` draw them; fill both with `Brand.fill`.\n\
         public enum Brand {\n",
    );
    let ink = m.ink_rgb();
    let _ = writeln!(o, "    /// The brand's ink.");
    let _ = writeln!(o, "    public static let ink = {}", swift_rgb(ink));
    let _ = writeln!(o, "    /// The mark's height over its width.");
    let _ = writeln!(
        o,
        "    public static let aspect: CGFloat = {}",
        swift_num(m.mark.height / m.mark.width)
    );
    for (name, doc, b) in [
        ("upper", "The upper bar, a full pill.", m.upper),
        ("lower", "The lower bar.", m.lower),
    ] {
        let _ = writeln!(o, "    /// {doc}");
        let _ = writeln!(
            o,
            "    public static let {name} = {}",
            swift_rect(b.x0, b.y0, b.x1, b.y1)
        );
        let _ = writeln!(
            o,
            "    public static let {name}Radius: CGFloat = {}",
            swift_num(b.radius)
        );
    }
    let h = m.hole;
    let _ = writeln!(o, "    /// The light: the hole through the lower bar.");
    let _ = writeln!(
        o,
        "    public static let hole = CGPoint(x: {}, y: {})",
        swift_num(h.cx),
        swift_num(h.cy)
    );
    let _ = writeln!(
        o,
        "    public static let holeRadius: CGFloat = {}",
        swift_num(h.r)
    );
    let w = &m.wordmark;
    let [bx0, by0, bx1, by1] = w.bounds;
    let _ = writeln!(
        o,
        "    /// The wordmark's box, in the mark's unit and origin."
    );
    let _ = writeln!(
        o,
        "    public static let wordmarkBox = {}",
        swift_rect(bx0, by0, bx1, by1)
    );
    let _ = writeln!(o, "    /// The wordmark's baseline.");
    let _ = writeln!(
        o,
        "    public static let baseline: CGFloat = {}",
        swift_num(w.baseline)
    );
    let l = w.l;
    let _ = writeln!(o, "    /// The l: a rectangle.");
    let _ = writeln!(
        o,
        "    public static let wordmarkL = {}",
        swift_rect(l.x0, l.y0, l.x1, l.y1)
    );
    for (name, e) in [("wordmarkOOuter", w.o.outer), ("wordmarkOInner", w.o.inner)] {
        let _ = writeln!(
            o,
            "    public static let {name} = {}",
            swift_rect(e.cx - e.rx, e.cy - e.ry, e.cx + e.rx, e.cy + e.ry)
        );
    }
    let pts: Vec<String> =
        w.w.points
            .iter()
            .map(|[x, y]| format!("CGPoint(x: {}, y: {})", swift_num(*x), swift_num(*y)))
            .collect();
    let _ = writeln!(o, "    /// The w: one polygon.");
    let _ = writeln!(o, "    public static let wordmarkW: [CGPoint] = [");
    for chunk in pts.chunks(2) {
        let _ = writeln!(o, "        {},", chunk.join(", "));
    }
    o.push_str("    ]\n");
    o.push_str(
        "    /// Even-odd, so the hole and the o's counter are cut out.\n\
         \x20   public static let fill = FillStyle(eoFill: true, antialiased: true)\n",
    );
    swift_map(
        &mut o,
        "dots1x",
        "The terminal's dot map, `#` lit: one dot is two columns by one row.",
        &DotMap::one(),
    );
    swift_map(
        &mut o,
        "dots2x",
        "The apps' dot map, `#` lit, for the launch animation and the new-session state.",
        &DotMap::two(),
    );
    o.push_str(
        "\n\
         \x20   /// `unit` in the mark's unit, scaled by `scale` from `origin`.\n\
         \x20   static func place(_ unit: CGRect, _ origin: CGPoint, _ scale: CGFloat) -> CGRect {\n\
         \x20       CGRect(\n\
         \x20           x: origin.x + unit.minX * scale, y: origin.y + unit.minY * scale,\n\
         \x20           width: unit.width * scale, height: unit.height * scale)\n\
         \x20   }\n\
         }\n\
         \n\
         /// The mark, as large as fits the rect it is given, centred. Fill it with `Brand.fill`.\n\
         public struct BrandMark: Shape {\n\
         \x20   public init() {}\n\
         \n\
         \x20   public func path(in rect: CGRect) -> Path {\n\
         \x20       let s = min(rect.width, rect.height / Brand.aspect)\n\
         \x20       let origin = CGPoint(x: rect.midX - s / 2, y: rect.midY - s * Brand.aspect / 2)\n\
         \x20       var p = Path()\n\
         \x20       for (bar, radius) in [(Brand.upper, Brand.upperRadius), (Brand.lower, Brand.lowerRadius)] {\n\
         \x20           p.addRoundedRect(\n\
         \x20               in: Brand.place(bar, origin, s), cornerSize: CGSize(width: radius * s, height: radius * s))\n\
         \x20       }\n\
         \x20       let r = Brand.holeRadius\n\
         \x20       let hole = CGRect(x: Brand.hole.x - r, y: Brand.hole.y - r, width: 2 * r, height: 2 * r)\n\
         \x20       p.addEllipse(in: Brand.place(hole, origin, s))\n\
         \x20       return p\n\
         \x20   }\n\
         }\n\
         \n\
         /// The wordmark \"low\", as large as fits the rect it is given, centred. Fill it with\n\
         /// `Brand.fill`.\n\
         public struct BrandWordmark: Shape {\n\
         \x20   public init() {}\n\
         \n\
         \x20   public func path(in rect: CGRect) -> Path {\n\
         \x20       let box = Brand.wordmarkBox\n\
         \x20       let s = min(rect.width / box.width, rect.height / box.height)\n\
         \x20       let origin = CGPoint(\n\
         \x20           x: rect.midX - s * (box.midX), y: rect.midY - s * (box.midY))\n\
         \x20       var p = Path()\n\
         \x20       p.addRect(Brand.place(Brand.wordmarkL, origin, s))\n\
         \x20       p.addEllipse(in: Brand.place(Brand.wordmarkOOuter, origin, s))\n\
         \x20       p.addEllipse(in: Brand.place(Brand.wordmarkOInner, origin, s))\n\
         \x20       p.addLines(Brand.wordmarkW.map { CGPoint(x: origin.x + $0.x * s, y: origin.y + $0.y * s) })\n\
         \x20       p.closeSubpath()\n\
         \x20       return p\n\
         \x20   }\n\
         }\n",
    );
    o
}

/// `tests/fixtures/ui/logo-dots.json`: both dot maps with their sizes, for the apps' and the
/// terminal's tests.
pub fn logo_dots(mark: &Mark) -> String {
    let map = |m: &DotMap| {
        serde_json::json!({
            "cols": m.cols,
            "rows": m.rows,
            "count": m.count(),
            "pitch": (f64::from(m.pitch(mark)) * 1e6).round() / 1e6,
            "map": m.lines,
        })
    };
    let v = serde_json::json!({
        "note": format!(
            "The dot maps of low_view::brand (DOTS_1X, DOTS_2X), written by `{BRAND_COMMAND}`. \
             Dot centres are ((col + 0.5) * pitch, top + (row + 0.5) * pitch) in mark.toml's \
             unit, with the rows centred on the mark's height. Every lit dot is inside the \
             mark grown by 0.6 of the pitch, every dark one outside it shrunk by as much."
        ),
        "tolerance": 0.6,
        "1x": map(&DotMap::one()),
        "2x": map(&DotMap::two()),
    });
    serde_json::to_string_pretty(&v).expect("json") + "\n"
}

// ---------------------------------------------------------------------------------------
// ui-spec.md 3.4

/// The text roles of 3.4's first table, each on `background`, `surface`, `sidebar` and
/// `overlay`.
const TEXT_ROLES: [&str; 11] = [
    "text",
    "text_strong",
    "text_muted",
    "accent",
    "user",
    "thinking",
    "tool",
    "success",
    "warning",
    "error",
    "code",
];

/// The pairs of text on a fill, as `crates/low-view/tests/contrast.rs` reads them.
const TEXT_PAIRS: [&str; 22] = [
    "`text` on `user_bubble`",
    "`text` on selected sidebar row",
    "`text_muted` on selected sidebar row",
    "`text_muted` on hovered `overlay` row",
    "`on_accent` on `accent`",
    "`on_accent` on `accent_hover`",
    "`on_accent` on `accent_pressed`",
    "`on_error` on `error`",
    "`on_primary` on `primary`",
    "`code` on added line (`surface`)",
    "`code` on removed line (`surface`)",
    "`text` on `warning_soft` (`surface`)",
    "`text` on `error_soft` (`background`)",
    "`text` on `accent_soft` (`surface`)",
    "`text` on `selection`",
    "`text` on `raised`",
    "`text_muted` on `raised`",
    "`text` on `control`",
    "`quiet` on `background`",
    "`quiet` on `surface`",
    "`diff_add_quiet` on `background`",
    "`diff_del_quiet` on `background`",
];

/// The pairs that are not text.
const OTHER_PAIRS: [&str; 12] = [
    "`accent` (focus ring, fills) on `background`",
    "`accent` on `surface`",
    "`border_strong` on `background`",
    "`border_strong` on `surface`",
    "`border` on `background`",
    "`warning` glyph on `sidebar`",
    "`error` glyph on `sidebar`",
    "`error_quiet` glyph on `background`",
    "`diff_add` marker on added line",
    "`diff_del` marker on removed line",
    "`meter_ok` on `border` (track)",
    "`ink` on `background`",
];

fn ticked(s: &str) -> &str {
    s.trim_matches('`')
}

/// The opaque colour a background description of 3.4 stands for.
fn pair_background(p: &Palette, desc: &str) -> Rgb {
    let desc = desc.trim().trim_end_matches(" (track)");
    let role = |s: &str| p.color(ticked(s)).expect("a colour role");
    if let Some(rest) = desc.strip_prefix("selected ") {
        return p.selected.over(role(rest.trim_end_matches(" row")));
    }
    if let Some(rest) = desc.strip_prefix("hovered ") {
        return p.hover.over(role(rest.trim_end_matches(" row")));
    }
    if desc.starts_with("added line") {
        return p.diff_add_bg.over(p.base.surface);
    }
    if desc.starts_with("removed line") {
        return p.diff_del_bg.over(p.base.surface);
    }
    if let Some((layer, under)) = desc.split_once(" (") {
        let layer = p.layer(ticked(layer)).expect("a layer");
        return layer.over(role(under.trim_end_matches(')')));
    }
    role(desc)
}

fn pair_ratio(p: &Palette, label: &str) -> f64 {
    let fg = p
        .color(label.split('`').nth(1).expect("a role"))
        .expect("a colour role");
    let (_, on) = label.split_once(" on ").expect("x on y");
    low_view::contrast(fg, pair_background(p, on))
}

/// The tables of ui-spec.md 3.4, from `**`low-dark`**` to the last theme's last table.
pub fn contrast_tables() -> String {
    let mut o = String::new();
    for name in BUILTIN {
        let p = Palette::resolve(&theme::builtin(name).expect("a built-in theme"));
        let _ = writeln!(o, "**`{name}`**\n");
        o.push_str(
            "| Text role | on `background` | on `surface` | on `sidebar` | on `overlay` |\n",
        );
        o.push_str("|---|---|---|---|---|\n");
        for role in TEXT_ROLES {
            let fg = p.color(role).expect("a role");
            let cells: Vec<String> = ["background", "surface", "sidebar", "overlay"]
                .iter()
                .map(|s| format!("{:.1}", low_view::contrast(fg, p.color(s).expect("a role"))))
                .collect();
            let _ = writeln!(o, "| `{role}` {} | {} |", fg.hex(), cells.join(" | "));
        }
        o.push_str("\n| Pair | Ratio |\n|---|---|\n");
        for label in TEXT_PAIRS {
            let _ = writeln!(o, "| {label} | {:.1} |", pair_ratio(&p, label));
        }
        o.push_str("\n| Non-text pair | Ratio |\n|---|---|\n");
        for label in OTHER_PAIRS {
            // The high-contrast meter's track is its `surface`: its `border` is white.
            let label = if p.high_contrast && label.starts_with("`meter_ok`") {
                "`meter_ok` on `surface` (track)"
            } else {
                label
            };
            let _ = writeln!(o, "| {label} | {:.1} |", pair_ratio(&p, label));
        }
        o.push('\n');
    }
    o
}

// ---------------------------------------------------------------------------------------
// Motion vectors

/// A number with four decimals, as the vectors store it.
fn v4(x: f32) -> f64 {
    (f64::from(x) * 10_000.0).round() / 10_000.0
}

/// The motion vectors' two files.
pub fn motion_files() -> Vec<(&'static str, String)> {
    vec![
        (MOTION_PATH, motion_vectors()),
        (INTRO_PATH, intro_vectors()),
    ]
}

/// `tests/fixtures/ui/motion-vectors.json`: each spring of `[motion.spring]` from 0 to 100
/// at 60 frames a second until it settles, and each curve of `[motion.easing]` at tenths.
pub fn motion_vectors() -> String {
    use low_view::motion::{Curve, Settle, Spring, SpringState};
    let dt = 1.0 / 60.0;
    let mut springs = serde_json::Map::new();
    for (name, spring) in [
        ("snappy", Spring::snappy()),
        ("smooth", Spring::smooth()),
        ("gentle", Spring::gentle()),
    ] {
        let mut s = SpringState::at(0.0);
        let mut xs = Vec::new();
        loop {
            let done = s.step(spring, 100.0, dt, Settle::POINTS);
            xs.push(v4(s.x));
            if done || xs.len() >= 240 {
                break;
            }
        }
        springs.insert(
            name.into(),
            serde_json::json!({
                "response": v4(spring.response),
                "damping": v4(spring.damping),
                "frames": xs.len(),
                "x": xs,
            }),
        );
    }
    let mut curves = serde_json::Map::new();
    for (name, c) in [
        ("enter", Curve::enter()),
        ("in_out", Curve::in_out()),
        ("exit", Curve::exit()),
    ] {
        let ys: Vec<f64> = (0..=10).map(|i| v4(c.at(i as f32 / 10.0))).collect();
        curves.insert(
            name.into(),
            serde_json::json!({ "points": [v4(c.x1), v4(c.y1), v4(c.x2), v4(c.y2)], "y": ys }),
        );
    }
    let v = serde_json::json!({
        "note": format!(
            "low_view::motion, written by `{MOTION_COMMAND}`. Springs: from 0 at rest to 100, \
             semi-implicit Euler in 4 ms steps, one frame of 1/fps s each, x after each frame; \
             the last frame settles (within 0.5 and slower than 5 a second) and snaps to 100. \
             Curves: y at t = 0, 0.1, ..., 1. Ports agree within 0.01."
        ),
        "fps": 60,
        "settle": { "distance": 0.5, "speed": 5.0 },
        "springs": springs,
        "t": (0..=10).map(|i| f64::from(i) / 10.0).collect::<Vec<_>>(),
        "curves": curves,
    });
    serde_json::to_string_pretty(&v).expect("json") + "\n"
}

/// `tests/fixtures/ui/intro-vectors.json`: the 1x map's launch in an 80 x 24 dot field, 8
/// of its dots at 6 moments.
pub fn intro_vectors() -> String {
    use low_view::motion::intro::{self, Intro};
    let map = DotMap::one();
    let centre = [40.0f32, 12.0];
    let corners = [[0.0f32, 0.0], [80.0, 0.0], [80.0, 24.0], [0.0, 24.0]];
    let assemble = 1.2f32;
    let targets = intro::targets(&map, centre);
    let it = Intro::new(&targets, centre, corners, assemble, intro::SEED);
    let dots: Vec<usize> = (0..8).map(|i| i * targets.len() / 8).collect();
    let times = [0.0f32, 0.2, 0.4, 0.6, 0.9, 1.2];
    let samples: Vec<serde_json::Value> = dots
        .iter()
        .map(|&i| {
            let at: Vec<serde_json::Value> = times
                .iter()
                .map(|&t| {
                    let s = it.sample(i, t);
                    serde_json::json!({
                        "t": v4(t),
                        "x": v4(s.pos[0]),
                        "y": v4(s.pos[1]),
                        "tau": v4(s.tau),
                        "glyph": s.glyph.char().to_string(),
                    })
                })
                .collect();
            let d = &it.dots[i];
            serde_json::json!({
                "dot": i,
                "target": [v4(d.target[0]), v4(d.target[1])],
                "start": [v4(d.start[0]), v4(d.start[1])],
                "rank": d.rank,
                "at": at,
            })
        })
        .collect();
    let v = serde_json::json!({
        "note": format!(
            "low_view::motion::intro, written by `{MOTION_COMMAND}`. The lit dots of the 1x \
             map (row by row) centred on `centre`; dot i leaves corner i mod 4 (top-left, \
             top-right, bottom-right, bottom-left), jittered; xorshift64 from `seed` gives \
             per dot u, then the x and y jitter in [-3, 3). Ports agree within 0.001."
        ),
        "map": "1x",
        "centre": centre,
        "corners": corners,
        "assemble": v4(assemble),
        "seed": intro::SEED,
        "count": targets.len(),
        "dots": samples,
    });
    serde_json::to_string_pretty(&v).expect("json") + "\n"
}
