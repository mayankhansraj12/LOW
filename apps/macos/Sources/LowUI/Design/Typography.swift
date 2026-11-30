import AppKit
import SwiftUI

/// A step of the type scale (ui-spec 3.5), by its name in the token file. The interface
/// font is SF Pro and the monospace font SF Mono, both through `Font.system`.
public enum TypeRole: String, CaseIterable, Hashable, Sendable {
    case display
    case title
    case heading
    case subheading
    case body
    case bodyStrong = "body_strong"
    case ui
    case uiMedium = "ui_medium"
    case uiStrong = "ui_strong"
    case small
    case smallStrong = "small_strong"
    case micro
    case code
    case codeSmall = "code_small"
    case metric
    case term

    /// The step's size, line height, weight and family.
    public var style: Tokens.TextStyle {
        switch self {
        case .display: Tokens.TypeScale.display
        case .title: Tokens.TypeScale.title
        case .heading: Tokens.TypeScale.heading
        case .subheading: Tokens.TypeScale.subheading
        case .body: Tokens.TypeScale.body
        case .bodyStrong: Tokens.TypeScale.bodyStrong
        case .ui: Tokens.TypeScale.ui
        case .uiMedium: Tokens.TypeScale.uiMedium
        case .uiStrong: Tokens.TypeScale.uiStrong
        case .small: Tokens.TypeScale.small
        case .smallStrong: Tokens.TypeScale.smallStrong
        case .micro: Tokens.TypeScale.micro
        case .code: Tokens.TypeScale.code
        case .codeSmall: Tokens.TypeScale.codeSmall
        case .metric: Tokens.TypeScale.metric
        case .term: Tokens.TypeScale.term
        }
    }
}

extension Font.Weight {
    /// 400, 500 or 600, as the token file writes weights (`[font.weight]`).
    public init(tokenWeight: Int) {
        switch tokenWeight {
        case ..<Tokens.Fonts.medium: self = .regular
        case Tokens.Fonts.medium..<Tokens.Fonts.semibold: self = .medium
        default: self = .semibold
        }
    }
}

extension Look {
    /// The point size of a step at this look's text scale.
    public func fontSize(_ role: TypeRole) -> CGFloat {
        role.style.size * CGFloat(textScale)
    }

    /// The line height of a step at this look's text scale: `body` and `body_strong` take
    /// the density's `body_line` (22 [20]); `term` the font's own row height.
    public func lineHeight(_ role: TypeRole, weight: Font.Weight? = nil) -> CGFloat {
        switch role {
        case .body, .bodyStrong: size.bodyLine
        case .term: Look.naturalLineHeight(role, size: fontSize(role), weight: weight)
        default: scaled(role.style.line)
        }
    }

    /// The font of a step: SF Pro or SF Mono at the step's size and weight, or at `weight`
    /// where a component's anatomy states another ("`small` at weight 500"). A step whose
    /// token sets `tabular` (`metric`) always has tabular figures.
    public func font(_ role: TypeRole, weight: Font.Weight? = nil, tabular: Bool = false)
        -> Font
    {
        let style = role.style
        let font = Font.system(
            size: fontSize(role), weight: weight ?? Font.Weight(tokenWeight: style.weight),
            design: style.mono ? .monospaced : .default)
        return tabular || style.tabular ? font.monospacedDigit() : font
    }

    /// The space SwiftUI adds between lines so that lines of a step are `lineHeight` apart.
    public func lineSpacing(_ role: TypeRole, weight: Font.Weight? = nil) -> CGFloat {
        let natural = Look.naturalLineHeight(role, size: fontSize(role), weight: weight)
        return max(0, lineHeight(role, weight: weight) - natural)
    }

    /// The height the system font gives one line at a size: ascent, descent and leading.
    static func naturalLineHeight(_ role: TypeRole, size: CGFloat, weight: Font.Weight?)
        -> CGFloat
    {
        let weight = weight ?? Font.Weight(tokenWeight: role.style.weight)
        let nsWeight: NSFont.Weight =
            switch weight {
            case .medium: .medium
            case .semibold: .semibold
            default: .regular
            }
        let font =
            role.style.mono
            ? NSFont.monospacedSystemFont(ofSize: size, weight: nsWeight)
            : NSFont.systemFont(ofSize: size, weight: nsWeight)
        return ceil(font.ascender - font.descender + font.leading)
    }
}

extension View {
    /// Sets the font of a step of the type scale, with its line height for text that
    /// wraps. `weight` overrides the step's weight where an anatomy says so; `tabular` uses
    /// tabular figures, for numbers that change in place.
    public func lowFont(_ role: TypeRole, weight: Font.Weight? = nil, tabular: Bool = false)
        -> some View
    {
        modifier(LowFont(role: role, weight: weight, tabular: tabular))
    }
}

extension View {
    /// Gives a line of text at least the line height of its step (18 for `ui`), with the
    /// glyphs centred in it, as a line box does: rows built of lines then measure what the
    /// anatomy adds up to.
    public func lineBox(_ role: TypeRole) -> some View {
        modifier(LineBox(role: role))
    }
}

private struct LineBox: ViewModifier {
    let role: TypeRole
    @Environment(\.look) private var look

    func body(content: Content) -> some View {
        content.frame(minHeight: look.lineHeight(role))
    }
}

private struct LowFont: ViewModifier {
    let role: TypeRole
    let weight: Font.Weight?
    let tabular: Bool
    @Environment(\.look) private var look

    func body(content: Content) -> some View {
        content
            .font(look.font(role, weight: weight, tabular: tabular))
            .lineSpacing(look.lineSpacing(role, weight: weight))
    }
}
