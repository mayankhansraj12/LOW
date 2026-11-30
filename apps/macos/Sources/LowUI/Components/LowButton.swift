import SwiftUI

/// The variants of a button (ui-spec 5.2). At most one primary button is visible in a
/// region (3.3).
public enum ButtonVariant: Hashable, Sendable, CaseIterable {
    /// The default, soft: fill `control`, no outline (a 1 pt `border_strong` outline in
    /// the high-contrast profile).
    case secondary
    /// Fill `accent`, text `on_accent` at weight 600.
    case primary
    /// No fill, no outline.
    case ghost
    /// A ghost button with text in `error`.
    case danger
    /// Fill `error`, text `on_error` at weight 600; in dialogs only.
    case dangerSolid

    /// Primary and solid danger buttons are filled: keycaps on them have no fill.
    var isFilled: Bool { self == .primary || self == .dangerSolid }
}

/// The sizes of a button (5.2).
public enum ButtonSize: Hashable, Sendable, CaseIterable {
    /// 24 high, side padding 8, `small` at weight 500.
    case small
    /// `control` high (28 [24]), side padding 12, `ui_medium`.
    case medium
    /// `control_lg` high (32 [28]), side padding 16, `ui_medium`: dialogs, onboarding.
    case large

    var padding: CGFloat {
        switch self {
        case .small: Tokens.Space.sp8
        case .medium: Tokens.Space.sp12
        case .large: Tokens.Space.sp16
        }
    }
}

private struct DialogActionsKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// The buttons are in a dialog's action row, where each is at least 72 wide (5.2).
    public var inDialogActions: Bool {
        get { self[DialogActionsKey.self] }
        set { self[DialogActionsKey.self] = newValue }
    }
}

/// A button (5.2): an optional icon 16, the label and an optional keycap, 6 apart and
/// centred. A button with a menu ends in `chevron_down` at 12 and opens the system's menu.
///
///     LowButton("Allow once", variant: .primary, keycap: .allowOnce) { decide(.allowOnce) }
public struct LowButton: View {
    let title: String
    let variant: ButtonVariant
    let size: ButtonSize
    let icon: Icon?
    let keycap: KeyAction?
    let isLoading: Bool
    let menu: [MenuEntry]?
    let action: () -> Void
    @State private var menuOpen = false
    @Environment(\.look) private var look
    @Environment(\.keymap) private var keymap
    @Environment(\.inDialogActions) private var inDialog
    @Environment(\.isEnabled) private var isEnabled

    public init(
        _ title: String, variant: ButtonVariant = .secondary, size: ButtonSize = .medium,
        icon: Icon? = nil, keycap: KeyAction? = nil, isLoading: Bool = false,
        action: @escaping () -> Void
    ) {
        self.title = title
        self.variant = variant
        self.size = size
        self.icon = icon
        self.keycap = keycap
        self.isLoading = isLoading
        self.menu = nil
        self.action = action
    }

    /// A button that opens a menu.
    public init(
        _ title: String, variant: ButtonVariant = .secondary, size: ButtonSize = .medium,
        icon: Icon? = nil, menu: [MenuEntry]
    ) {
        self.title = title
        self.variant = variant
        self.size = size
        self.icon = icon
        self.keycap = nil
        self.isLoading = false
        self.menu = menu
        self.action = {}
    }

    /// The height of a size in a look: 24, `control` or `control_lg`.
    public static func height(_ size: ButtonSize, look: Look) -> CGFloat {
        switch size {
        case .small: look.scaled(24)
        case .medium: look.size.control
        case .large: look.size.controlLg
        }
    }

    /// How a button is painted (the table of 5.2). A loading button keeps its variant's
    /// shape and shows its text in `text_muted`; a filled one drops its fill to stay legible.
    /// The soft secondary has no outline of its own (3.3 rule 7) except in the
    /// high-contrast profile, which keeps a 1 pt `border_strong` one.
    public static func appearance(
        _ variant: ButtonVariant, state: ControlState, highContrast: Bool = false
    ) -> Appearance {
        let strong: Font.Weight? = variant.isFilled ? .semibold : nil
        let softOutline: ColorRole? = highContrast ? .borderStrong : nil
        if !state.isEnabled {
            switch variant {
            case .secondary:
                return Appearance(
                    fill: .control, outline: highContrast ? .borderSubtle : nil,
                    foreground: .textDisabled, fillOpacity: 0.5)
            case .primary, .dangerSolid:
                return Appearance(
                    fill: .surface, outline: .borderSubtle, foreground: .textDisabled,
                    weight: strong)
            case .ghost, .danger:
                return Appearance(foreground: .textDisabled)
            }
        }
        if state.isLoading {
            switch variant {
            case .secondary:
                return Appearance(fill: .control, outline: softOutline, foreground: .textMuted)
            case .primary, .dangerSolid:
                return Appearance(
                    fill: .surface, outline: .borderSubtle, foreground: .textMuted,
                    weight: strong)
            case .ghost, .danger:
                return Appearance(foreground: .textMuted)
            }
        }
        let hover = state.isHovered && !state.isPressed
        let pressed = state.isPressed
        switch variant {
        case .secondary:
            return Appearance(
                fill: .control, layers: pressed ? [.pressed] : hover ? [.hover] : [],
                outline: softOutline, foreground: .text)
        case .primary:
            // Paper on ink (dark), ink on paper (light): `accent` is the light, not a fill
            // (5.2).
            return Appearance(
                fill: .primary, layers: pressed ? [.pressed] : hover ? [.hover] : [],
                foreground: .onPrimary, weight: strong)
        case .ghost:
            return Appearance(
                layers: pressed ? [.pressed] : hover ? [.hover] : [], foreground: .text)
        case .danger:
            return Appearance(
                layers: pressed ? [.errorSoft, .pressed] : hover ? [.errorSoft] : [],
                foreground: .error)
        case .dangerSolid:
            return Appearance(
                fill: .error, layers: pressed ? [.pressed] : hover ? [.hover] : [],
                foreground: .onError, weight: strong)
        }
    }

    /// Role, name and value (8.3): a button, or a button with a menu; the keycap is the
    /// element's shortcut, not part of its name.
    public nonisolated static func descriptor(
        _ title: String, hasMenu: Bool = false, keycap: KeyChord? = nil, isEnabled: Bool = true
    ) -> A11yDescriptor {
        A11yDescriptor(
            hasMenu ? .menuButton : .button, title, state: isEnabled ? [] : .disabled,
            shortcut: keycap?.display)
    }

    public var body: some View {
        Button(action: activate) {
            parts
        }
        .buttonStyle(
            LowButtonStyle(variant, size: size, isLoading: isLoading, isActive: menuOpen)
        )
        .focusEffectDisabled()
        .modifier(OwnFocus())
        .activatesOnEnter(activate)
        .background {
            if menuOpen, let menu {
                NativeMenuHost(entries: menu, above: false, look: look) { menuOpen = false }
            }
        }
        .accessibility(
            LowButton.descriptor(
                title, hasMenu: menu != nil, keycap: keycap.map { keymap.chord($0) },
                isEnabled: isEnabled))
    }

    private func activate() {
        if menu != nil {
            menuOpen = true
        } else if !isLoading {
            action()
        }
    }

    private var parts: some View {
        HStack(spacing: Tokens.Space.sp6) {
            if let icon {
                LowIcon(icon)
            }
            Text(title).lineLimit(1)
            if let keycap {
                Keycap(keycap)
            }
            if menu != nil {
                LowIcon(.chevronDown, size: .mini)
            }
        }
        // Loading keeps the button's width: the spinner and the label are laid over the
        // parts they replace, and the label is cut if they do not fit.
        .opacity(isLoading ? 0 : 1)
        .overlay {
            if isLoading {
                HStack(spacing: Tokens.Space.sp6) {
                    LowGlyph(.spinner, size: .large)
                    Text(title).lineLimit(1)
                }
            }
        }
    }
}

/// The chrome of a button (5.2) around any label: its height, side padding, radius, fill,
/// outline, text colour and weight, hover, pressed, disabled and the focus ring. `LowButton`
/// uses it; a screen uses it for a button whose label is its own (the header's changes chip,
/// a rule in the mono font):
///
///     Button(action: open) { changes }.lowButtonStyle(.ghost)
public struct LowButtonStyle: ButtonStyle {
    let variant: ButtonVariant
    let size: ButtonSize
    let isLoading: Bool
    let isActive: Bool

    public init(_ variant: ButtonVariant = .secondary, size: ButtonSize = .medium) {
        self.init(variant, size: size, isLoading: false, isActive: false)
    }

    /// - Parameter isActive: drawn as hovered, as while its menu is open.
    init(_ variant: ButtonVariant, size: ButtonSize, isLoading: Bool, isActive: Bool) {
        self.variant = variant
        self.size = size
        self.isLoading = isLoading
        self.isActive = isActive
    }

    public func makeBody(configuration: Configuration) -> some View {
        ButtonChrome(
            label: configuration.label, variant: variant, size: size, isLoading: isLoading,
            isActive: isActive
        )
        .environment(\.controlPressed, configuration.isPressed)
    }
}

extension View {
    /// Draws a `Button` as a LOW button of a variant and size, without the system's focus
    /// effect: the focus ring is LOW's.
    public func lowButtonStyle(_ variant: ButtonVariant = .secondary, size: ButtonSize = .medium)
        -> some View
    {
        buttonStyle(LowButtonStyle(variant, size: size)).focusEffectDisabled().modifier(OwnFocus())
    }
}

private struct ButtonChrome<Label: View>: View {
    let label: Label
    let variant: ButtonVariant
    let size: ButtonSize
    let isLoading: Bool
    let isActive: Bool
    @Environment(\.look) private var look
    @Environment(\.inDialogActions) private var inDialog

    var body: some View {
        Interactive(isLoading: isLoading) { state in
            var state = state
            if isActive { state.isHovered = true }
            let a = LowButton.appearance(
                variant, state: state, highContrast: look.palette.highContrast)
            let small = size == .small
            return
                label
                .lowFont(small ? .small : .uiMedium, weight: a.weight ?? (small ? .medium : nil))
                .environment(
                    \.keycapOnFill,
                    variant.isFilled && state.isEnabled && !isLoading ? a.foreground : nil
                )
                .padding(.horizontal, size.padding)
                .frame(height: LowButton.height(size, look: look))
                .frame(minWidth: inDialog ? 72 : nil)
                .paint(a, corner: Tokens.Radius.sm)
                .focusRing(state.isFocused, corner: Tokens.Radius.sm)
                .pressScale(state.isPressed)
        }
    }
}

extension View {
    /// A press scales a button or a chip to `press_scale` (0.97) on `snappy`, and lets go
    /// on the same spring (3.8, 1.7 #1); at once in the reduced tier.
    func pressScale(_ isPressed: Bool) -> some View {
        modifier(PressScale(isPressed: isPressed))
    }
}

private struct PressScale: ViewModifier {
    let isPressed: Bool
    @Environment(\.look) private var look

    func body(content: Content) -> some View {
        content
            .scaleEffect(isPressed && !look.reducesMotion ? Tokens.Motion.pressScale : 1)
            .animation(look.spring(.snappy), value: isPressed)
    }
}
