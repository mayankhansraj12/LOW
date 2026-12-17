import SwiftUI

/// The variants of a chip (ui-spec 5.8).
public enum ChipVariant: Hashable, Sendable, CaseIterable {
    /// File chips and plain facts.
    case neutral
    /// Licences, "Environment", "Default".
    case quiet
    /// "Fits", and other good results.
    case ok
    /// "Tight", and risks.
    case warn
    /// "Too big", and failures.
    case err
    /// "Suggested", "Recommended", "Running".
    case accent

    /// The colour of the mark of a status chip; nil when the mark takes the text's colour.
    public var markRole: ColorRole? {
        switch self {
        case .neutral, .quiet: nil
        case .ok: .success
        case .warn: .warning
        case .err: .error
        case .accent: .accent
        }
    }
}

/// What leads a chip's label, 12 high, 4 before it.
public enum ChipMark: Hashable, Sendable {
    case glyph(Glyph)
    case icon(Icon)
    /// The still spinner glyph, for something under way ("Checking").
    case spinner
}

/// A chip (5.8): a short fact, 20 high (28 for preset chips in forms). A chip with an
/// action can be clicked; it shows hover, selected and the focus ring.
public struct Chip: View {
    let label: String
    let variant: ChipVariant
    let mark: ChipMark?
    let mono: Bool
    let isPreset: Bool
    let isSelected: Bool
    let action: (() -> Void)?
    /// The accessible name, when it is not the label ("Stop allowing everything").
    var name: String?
    /// The mark's colour, when it is not the variant's (a quiet chip's `check` in
    /// `success_quiet`).
    var markRole: ColorRole?
    @Environment(\.look) private var look

    /// A chip that states a fact.
    public init(_ label: String, variant: ChipVariant = .neutral, mark: ChipMark? = nil) {
        self.init(
            label, variant: variant, mark: mark, mono: false, isPreset: false, isSelected: false,
            action: nil)
    }

    /// A chip that can be clicked. `name` is read in place of the label when what a click
    /// does is not what the chip says.
    public init(
        _ label: String, variant: ChipVariant = .neutral, mark: ChipMark? = nil,
        markRole: ColorRole? = nil, isSelected: Bool = false, name: String? = nil,
        action: @escaping () -> Void
    ) {
        self.init(
            label, variant: variant, mark: mark, mono: false, isPreset: false,
            isSelected: isSelected, action: action)
        self.name = name
        self.markRole = markRole
    }

    private init(
        _ label: String, variant: ChipVariant, mark: ChipMark?, mono: Bool, isPreset: Bool,
        isSelected: Bool, action: (() -> Void)?
    ) {
        self.label = label
        self.variant = variant
        self.mark = mark
        self.mono = mono
        self.isPreset = isPreset
        self.isSelected = isSelected
        self.action = action
    }

    /// A file chip (5.22): neutral, the `file` icon at 12 and the path, with an optional
    /// line range, in `code_small`.
    public static func file(_ path: String, action: (() -> Void)? = nil) -> Chip {
        Chip(
            path, variant: .neutral, mark: .icon(.file), mono: true, isPreset: false,
            isSelected: false, action: action)
    }

    /// A preset chip in a form, 28 high ("Ollama 127.0.0.1:11434").
    public static func preset(
        _ label: String, isSelected: Bool, action: @escaping () -> Void
    ) -> Chip {
        Chip(
            label, variant: .neutral, mark: nil, mono: false, isPreset: true,
            isSelected: isSelected, action: action)
    }

    /// The fit verdict of a model file (5.10): "Fits", "Tight", "Too big", or while the
    /// file is read "Checking", and with no network "Unknown".
    public static func fit(_ verdict: FitVerdict) -> Chip {
        Chip(verdict.word, variant: verdict.variant, mark: verdict.mark)
    }

    /// How a chip is painted in a state (5.8).
    public static func appearance(_ variant: ChipVariant, clickable: Bool, state: ControlState)
        -> Appearance
    {
        guard state.isEnabled else {
            return Appearance(outline: .borderSubtle, foreground: .textDisabled)
        }
        var a: Appearance =
            switch variant {
            case .neutral: Appearance(fill: .surface, outline: .borderSubtle, foreground: .text)
            case .quiet: Appearance(outline: .border, foreground: .textMuted)
            case .ok: Appearance(layers: [.successSoft], foreground: .text)
            case .warn: Appearance(layers: [.warningSoft], foreground: .text)
            case .err: Appearance(layers: [.errorSoft], foreground: .text)
            case .accent: Appearance(layers: [.accentSoft], foreground: .text)
            }
        guard clickable else { return a }
        if state.isSelected {
            a.outline = .accent
            a.layers.append(.accentSoft)
        } else if state.isHovered {
            a.outline = .borderStrong
        }
        if state.isPressed {
            a.layers.append(.pressed)
        } else if state.isHovered {
            a.layers.append(.hover)
        }
        return a
    }

    /// Role, name and value (8.3): a chip that can be clicked is a button; any other chip
    /// is text, as the fit chip is.
    public nonisolated static func descriptor(
        _ label: String, clickable: Bool, isSelected: Bool = false
    ) -> A11yDescriptor {
        A11yDescriptor(
            clickable ? .button : .text, label, state: clickable && isSelected ? .selected : [])
    }

    public var body: some View {
        if let action {
            Button(action: action) {
                Interactive(isSelected: isSelected) { state in
                    content(state)
                        .hitTarget(
                            width: look.fixed.hitMin,
                            height: isPreset ? look.scaled(28) : look.fixed.chip, look: look)
                }
            }
            .pressReporting()
            .focusEffectDisabled()
            .activatesOnEnter(action)
            .accessibility(
                Chip.descriptor(name ?? label, clickable: true, isSelected: isSelected))
        } else {
            content(.normal)
                .accessibility(Chip.descriptor(label, clickable: false), grouping: .combine)
        }
    }

    private func content(_ state: ControlState) -> some View {
        let a = Chip.appearance(variant, clickable: action != nil, state: state)
        let markRole = state.isEnabled ? self.markRole ?? variant.markRole : nil
        return HStack(spacing: Tokens.Space.sp4) {
            if let mark {
                Group {
                    switch mark {
                    case .glyph(let glyph): LowGlyph(glyph)
                    case .icon(let icon): LowIcon(icon, size: .mini)
                    case .spinner: LowGlyph(.spinner)
                    }
                }
                .foregroundStyle(markRole.map { look.color($0) } ?? look.color(a.foreground))
            }
            Text(label)
                .lowFont(mono ? .codeSmall : .small)
                .lineLimit(1)
                .truncationMode(mono ? .middle : .tail)
        }
        .padding(.horizontal, Tokens.Space.sp6)
        .frame(height: isPreset ? look.scaled(28) : look.fixed.chip)
        .paint(a, corner: Tokens.Radius.xs)
        .focusRing(state.isFocused, corner: Tokens.Radius.xs)
        .pressScale(state.isPressed)
        .help(mono ? label : "")
    }
}

/// The verdict of the fit planner on one model file, as its chip shows it (5.10).
public enum FitVerdict: Hashable, Sendable, CaseIterable {
    case fits
    case tight
    case tooBig
    /// The file's header is being read.
    case checking
    /// No network.
    case unknown

    /// The chip's word.
    public var word: String {
        switch self {
        case .fits: A11y.fits
        case .tight: A11y.tight
        case .tooBig: A11y.tooBig
        case .checking: "Checking"
        case .unknown: "Unknown"
        }
    }

    var variant: ChipVariant {
        switch self {
        case .fits: .ok
        case .tight: .warn
        case .tooBig: .err
        case .checking, .unknown: .quiet
        }
    }

    var mark: ChipMark? {
        switch self {
        case .fits: .glyph(.check)
        case .tight: .icon(.alert)
        case .tooBig: .glyph(.cross)
        case .checking: .spinner
        case .unknown: nil
        }
    }
}

/// The variants of a badge (5.8).
public enum BadgeVariant: Hashable, Sendable, CaseIterable {
    /// A count beside a label.
    case neutral
    case accent
    /// Something needs the user ("2 more waiting").
    case warning
}

/// A badge (5.8): a count or a short state beside a label, 16 high, a pill. Its parent's
/// descriptor says what it means ("2 files"), so the badge itself is not read.
public struct Badge: View {
    let text: String
    let variant: BadgeVariant
    @Environment(\.look) private var look

    /// A count; above 99 it reads "99+".
    public init(count: Int, variant: BadgeVariant = .neutral) {
        self.init(Badge.text(count: count), variant: variant)
    }

    /// A short state ("3/5").
    public init(_ text: String, variant: BadgeVariant = .neutral) {
        self.text = text
        self.variant = variant
    }

    /// The text of a count: "99+" above 99.
    public nonisolated static func text(count: Int) -> String {
        count > 99 ? "99+" : String(max(0, count))
    }

    /// How a badge is painted.
    public static func appearance(_ variant: BadgeVariant) -> Appearance {
        switch variant {
        case .neutral: Appearance(layers: [.selected], foreground: .textMuted)
        case .accent: Appearance(layers: [.accentSoft], foreground: .text)
        case .warning: Appearance(layers: [.warningSoft], foreground: .text)
        }
    }

    public var body: some View {
        let height = look.fixed.badge
        Text(text)
            .lowFont(.micro, tabular: true)
            .lineLimit(1)
            .fixedSize()
            .padding(.horizontal, 5)
            .frame(minWidth: height, minHeight: height, maxHeight: height)
            .paint(Badge.appearance(variant), corner: height / 2)
            .accessibilityHidden(true)
    }
}

private struct KeycapOnFillKey: EnvironmentKey {
    static let defaultValue: ColorRole? = nil
}

extension EnvironmentValues {
    /// Keycaps sit on a filled button (primary, danger solid) whose text is this role: the
    /// text in it at 70 % on a 1 pt outline of it at 25 % (design pass, bug 10: the keycap
    /// of "Allow once" did not read).
    var keycapOnFill: ColorRole? {
        get { self[KeycapOnFillKey.self] }
        set { self[KeycapOnFillKey.self] = newValue }
    }
}

/// A keycap (5.8): a shortcut, 18 high. On macOS a chord is one keycap ("⌘K"). Keycaps are
/// not read as part of a name; the control they sit in exposes its shortcut.
public struct Keycap: View {
    let label: KeycapLabel
    @Environment(\.look) private var look
    @Environment(\.keymap) private var keymap
    @Environment(\.keycapOnFill) private var onFill

    public init(_ label: KeycapLabel) {
        self.label = label
    }

    /// The keycap of an action of the keyboard map, as the user bound it.
    public init(_ action: KeyAction) {
        self.label = .action(action)
    }

    /// On a filled button: the text's and the outline's opacity of the button's text colour.
    static let onFillText = 0.7
    static let onFillOutline = 0.25

    public var body: some View {
        let height = look.scaled(18)
        let shape = RoundedRectangle(cornerRadius: Tokens.Radius.xs, style: .continuous)
        Text(label.text(keymap))
            .lowFont(.micro)
            .lineLimit(1)
            .fixedSize()
            .padding(.horizontal, Tokens.Space.sp4)
            .frame(minWidth: height, minHeight: height, maxHeight: height)
            .background {
                if let onFill {
                    shape.strokeBorder(
                        look.color(onFill).opacity(Keycap.onFillOutline),
                        lineWidth: Tokens.Stroke.hairline)
                } else {
                    shape.fill(look.color(.background))
                    shape.strokeBorder(look.color(.border), lineWidth: Tokens.Stroke.hairline)
                }
            }
            .foregroundStyle(
                onFill.map { look.color($0).opacity(Keycap.onFillText) }
                    ?? look.color(.textMuted)
            )
            .accessibilityHidden(true)
    }
}
