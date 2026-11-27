//! Writes the design tokens of `docs/design/tokens.toml` for the macOS app and for the
//! mockups (ui-spec.md, 3.1):
//!
//! ```text
//! cargo run -p low-view --example design_tokens -- swift   # prints Tokens.generated.swift
//! cargo run -p low-view --example design_tokens -- css     # prints mockups/tokens.css
//! cargo run -p low-view --example design_tokens -- write   # writes both files in place
//! ```
//!
//! `tests/design_tokens.rs` fails when the checked-in files differ from this output.

use low_view::theme::{self, AppColors, BUILTIN, Colors};
use low_view::tokens::{IconPaths, Palette, TokenValue, Tokens};
use low_view::{Layer, Rgb};
use std::fmt::Write as _;
use std::path::PathBuf;

/// Where the generated files go, from the repository's root.
pub const SWIFT_PATH: &str = "apps/macos/Sources/LowUI/Design/Tokens.generated.swift";
pub const CSS_PATH: &str = "docs/design/mockups/tokens.css";

/// The command that writes both files.
pub const COMMAND: &str = "cargo run -p low-view --example design_tokens -- write";

fn main() {
    let tokens = Tokens::get();
    match std::env::args().nth(1).as_deref() {
        Some("swift") => print!("{}", swift(tokens)),
        Some("css") => print!("{}", css(tokens)),
        Some("write") => {
            let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
            for (path, text) in [(SWIFT_PATH, swift(tokens)), (CSS_PATH, css(tokens))] {
                let path = root.join(path);
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).expect("create the folder");
                }
                std::fs::write(&path, text).expect("write the file");
                eprintln!("wrote {}", path.display());
            }
        }
        _ => {
            eprintln!("usage: design_tokens swift|css|write");
            std::process::exit(2);
        }
    }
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
const DERIVED: [&str; 11] = AppColors::ROLES;

fn derived_values(p: &Palette) -> [Rgb; 11] {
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

    o.push_str("    /// `[motion]`: durations and rates.\n    public enum Motion {\n");
    for (key, value) in t.motion.entries() {
        let (ty, lit) = swift_value(value);
        let _ = writeln!(o, "        public static let {}: {ty} = {lit}", camel(key));
    }
    let bezier = |v: [f32; 4]| v.map(|x| x.to_string()).join(", ");
    let _ = writeln!(
        o,
        "\n        /// `[motion.easing]`: cubic Bézier control points x1, y1, x2, y2.\n\
         \x20       public enum Easing {{\n\
         \x20           public static let enter: [Double] = [{}]\n\
         \x20           public static let exit: [Double] = [{}]\n\
         \x20       }}\n\
         \x20   }}\n",
        bezier(t.motion.easing.enter),
        bezier(t.motion.easing.exit)
    );

    o.push_str("    /// `[elevation]`: the two shadows, drawn in the palette's `shadow` layer.\n");
    o.push_str("    public enum Elevation {\n");
    for (name, s) in [
        ("overlay", t.elevation.overlay),
        ("modal", t.elevation.modal),
    ] {
        let _ = writeln!(
            o,
            "        public static let {name} = Shadow(x: {}, y: {}, blur: {}, spread: {})",
            s.offset[0], s.offset[1], s.blur, s.spread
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
            "        public static let {} = TextStyle(size: {}, line: {}, weight: {}, mono: {})",
            camel(name),
            s.size,
            s.line,
            s.weight,
            s.mono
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
        "    /// One shadow: offset, blur and spread in points.\n\
         \x20   public struct Shadow: Hashable, Sendable {\n\
         \x20       public let x: CGFloat\n\
         \x20       public let y: CGFloat\n\
         \x20       public let blur: CGFloat\n\
         \x20       public let spread: CGFloat\n\
         \x20   }\n\n\
         \x20   /// One step of the type scale. `weight` is 400, 500 or 600.\n\
         \x20   public struct TextStyle: Hashable, Sendable {\n\
         \x20       public let size: CGFloat\n\
         \x20       public let line: CGFloat\n\
         \x20       public let weight: Int\n\
         \x20       public let mono: Bool\n\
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
    for (name, s) in [
        ("overlay", t.elevation.overlay),
        ("modal", t.elevation.modal),
    ] {
        let _ = writeln!(
            o,
            "  --shadow-{name}: {}px {}px {}px {}px var(--shadow);",
            s.offset[0], s.offset[1], s.blur, s.spread
        );
    }
    o.push_str("}\n");
    o
}
