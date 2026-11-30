import SwiftUI

/// The opaque colour roles of ui-spec 3.2 (the 20 base roles) and 3.3 (the derived roles),
/// by their names in the token file.
public enum ColorRole: String, CaseIterable, Hashable, Sendable {
    case background
    case surface
    case border
    case text
    case textMuted = "text_muted"
    case accent
    case user
    case assistant
    case thinking
    case tool
    case success
    case warning
    case error
    case selection
    case code
    case diffAdd = "diff_add"
    case diffDel = "diff_del"
    case meterOk = "meter_ok"
    case meterWarn = "meter_warn"
    case meterCrit = "meter_crit"
    case sidebar
    case overlay
    case userBubble = "user_bubble"
    case borderSubtle = "border_subtle"
    case borderStrong = "border_strong"
    case textStrong = "text_strong"
    case textDisabled = "text_disabled"
    case accentHover = "accent_hover"
    case accentPressed = "accent_pressed"
    case onAccent = "on_accent"
    case onError = "on_error"
    case quiet
    case errorQuiet = "error_quiet"
    case warningQuiet = "warning_quiet"
    case successQuiet = "success_quiet"
    case diffAddQuiet = "diff_add_quiet"
    case diffDelQuiet = "diff_del_quiet"
    case primary
    case onPrimary = "on_primary"
    case raised
    /// The soft secondary button's fill (ui-spec 3.3).
    case control
    /// Marks that are data and not live: chart bars, the plan strip's done segments.
    case ink
}

/// The layers of ui-spec 3.3: a colour at an opacity, drawn over whatever is below it.
public enum LayerRole: String, CaseIterable, Hashable, Sendable {
    case hover
    case pressed
    case selected
    case accentSoft = "accent_soft"
    case successSoft = "success_soft"
    case warningSoft = "warning_soft"
    case errorSoft = "error_soft"
    case diffAddBg = "diff_add_bg"
    case diffDelBg = "diff_del_bg"
    /// The changed words of a paired removed and added line (ui-spec 5.23).
    case diffAddWord = "diff_add_word"
    case diffDelWord = "diff_del_word"
    /// A saved review comment's fill.
    case noteBg = "note_bg"
    case scrim
    case shadow
    case highlight
    case glow
}

extension Palette {
    /// The colour of a role.
    public func rgb(_ role: ColorRole) -> Rgb {
        switch role {
        case .background: base.background
        case .surface: base.surface
        case .border: base.border
        case .text: base.text
        case .textMuted: base.textMuted
        case .accent: base.accent
        case .user: base.user
        case .assistant: base.assistant
        case .thinking: base.thinking
        case .tool: base.tool
        case .success: base.success
        case .warning: base.warning
        case .error: base.error
        case .selection: base.selection
        case .code: base.code
        case .diffAdd: base.diffAdd
        case .diffDel: base.diffDel
        case .meterOk: base.meterOk
        case .meterWarn: base.meterWarn
        case .meterCrit: base.meterCrit
        case .sidebar: sidebar
        case .overlay: overlay
        case .userBubble: userBubble
        case .borderSubtle: borderSubtle
        case .borderStrong: borderStrong
        case .textStrong: textStrong
        case .textDisabled: textDisabled
        case .accentHover: accentHover
        case .accentPressed: accentPressed
        case .onAccent: onAccent
        case .onError: onError
        case .quiet: quiet
        case .errorQuiet: errorQuiet
        case .warningQuiet: warningQuiet
        case .successQuiet: successQuiet
        case .diffAddQuiet: diffAddQuiet
        case .diffDelQuiet: diffDelQuiet
        case .primary: primary
        case .onPrimary: onPrimary
        case .raised: raised
        case .control: control
        case .ink: ink
        }
    }

    /// A layer.
    public func layer(_ role: LayerRole) -> Layer {
        switch role {
        case .hover: hover
        case .pressed: pressed
        case .selected: selected
        case .accentSoft: accentSoft
        case .successSoft: successSoft
        case .warningSoft: warningSoft
        case .errorSoft: errorSoft
        case .diffAddBg: diffAddBg
        case .diffDelBg: diffDelBg
        case .diffAddWord: diffAddWord
        case .diffDelWord: diffDelWord
        case .noteBg: noteBg
        case .scrim: scrim
        case .shadow: shadow
        case .highlight: highlight
        case .glow: glow
        }
    }
}

extension Color {
    /// An sRGB colour from the token file.
    public init(_ rgb: Rgb) {
        self.init(
            .sRGB, red: Double(rgb.r) / 255, green: Double(rgb.g) / 255,
            blue: Double(rgb.b) / 255, opacity: 1)
    }

    /// A layer: its colour at its opacity, to draw over a fill.
    public init(_ layer: Layer) {
        self.init(
            .sRGB, red: Double(layer.color.r) / 255, green: Double(layer.color.g) / 255,
            blue: Double(layer.color.b) / 255, opacity: layer.alpha)
    }
}

extension Look {
    /// The colour of a role in this look's palette.
    public func color(_ role: ColorRole) -> Color {
        Color(palette.rgb(role))
    }

    /// A layer of this look's palette, as a translucent colour.
    public func layer(_ role: LayerRole) -> Color {
        Color(palette.layer(role))
    }
}
