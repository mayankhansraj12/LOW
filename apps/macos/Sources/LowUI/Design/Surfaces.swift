import SwiftUI

/// The state a control is drawn in (ui-spec 5.1). Hover, pressed and focused come from the
/// pointer and the keyboard (or a preview); the rest from the component's inputs.
public struct ControlState: Hashable, Sendable {
    public var isHovered: Bool
    public var isPressed: Bool
    /// Focus arrived by keyboard (on macOS, controls other than fields take focus only so).
    public var isFocused: Bool
    public var isEnabled: Bool
    public var isSelected: Bool
    public var isLoading: Bool
    public var isError: Bool

    public init(
        isHovered: Bool = false, isPressed: Bool = false, isFocused: Bool = false,
        isEnabled: Bool = true, isSelected: Bool = false, isLoading: Bool = false,
        isError: Bool = false
    ) {
        self.isHovered = isHovered
        self.isPressed = isPressed
        self.isFocused = isFocused
        self.isEnabled = isEnabled
        self.isSelected = isSelected
        self.isLoading = isLoading
        self.isError = isError
    }

    /// At rest.
    public static let normal = ControlState()
    /// The pointer is over it.
    public static let hovered = ControlState(isHovered: true)
    /// The pointer is down on it.
    public static let pressed = ControlState(isHovered: true, isPressed: true)
    /// It has keyboard focus.
    public static let focused = ControlState(isFocused: true)
    /// It cannot be used now.
    public static let disabled = ControlState(isEnabled: false)
    /// The current choice in a group.
    public static let selected = ControlState(isSelected: true)
    /// It started something that has not finished.
    public static let loading = ControlState(isLoading: true)
    /// Its value is invalid or its action failed.
    public static let error = ControlState(isError: true)

    /// Hover and press count only while the control can be used (5.1: no hover when
    /// disabled; a loading control is not clickable).
    public var isLive: Bool { isEnabled && !isLoading }
}

/// How a component is painted in one state, as roles of the palette: an opaque fill, the
/// layers drawn over it, a 1 pt outline inside its edge, and the colour of its text and
/// icons. Components compute it with a pure function, so tests read the tables of
/// section 5 straight off it.
public struct Appearance: Hashable, Sendable {
    public var fill: ColorRole?
    public var layers: [LayerRole]
    public var outline: ColorRole?
    public var foreground: ColorRole
    /// The label's weight where the state changes it (a primary button's 600).
    public var weight: Font.Weight?
    /// The fill's opacity: a disabled soft button keeps its `control` fill at half (5.2).
    public var fillOpacity: Double

    public init(
        fill: ColorRole? = nil, layers: [LayerRole] = [], outline: ColorRole? = nil,
        foreground: ColorRole, weight: Font.Weight? = nil, fillOpacity: Double = 1
    ) {
        self.fill = fill
        self.layers = layers
        self.outline = outline
        self.foreground = foreground
        self.weight = weight
        self.fillOpacity = fillOpacity
    }
}

/// The fill, layers and outline of an appearance in a rounded rectangle.
struct AppearanceBackground: View {
    let appearance: Appearance
    let corner: CGFloat
    @Environment(\.look) private var look

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: corner, style: .continuous)
        ZStack {
            if let fill = appearance.fill {
                shape.fill(look.color(fill).opacity(appearance.fillOpacity))
            }
            ForEach(appearance.layers, id: \.self) { layer in
                shape.fill(look.layer(layer))
            }
            if let outline = appearance.outline {
                shape.strokeBorder(look.color(outline), lineWidth: Tokens.Stroke.hairline)
            }
        }
    }
}

extension View {
    /// Paints an appearance behind this view and colours its text and icons.
    func paint(_ appearance: Appearance, corner: CGFloat) -> some View {
        modifier(Painted(appearance: appearance, corner: corner))
    }

    /// The focus ring (3.6): 2 pt of `accent`, 1 pt outside the element, its radius the
    /// element's plus 3. `inside` draws it 1 pt inside the edge instead, for rows in
    /// scrolling lists, where outside it would be clipped. It grows from 0 to 2 pt with its
    /// opacity over `fast_ms` (3.8, 1.7 #2), from the element's edge outwards (inside: from
    /// the edge inwards).
    public func focusRing(_ visible: Bool, corner: CGFloat, inside: Bool = false) -> some View {
        modifier(FocusRing(visible: visible, corner: corner, inside: inside))
    }

    /// A floating surface (3.7): fill `overlay`, a 1 pt `border` outline and the shadow of
    /// its level, under the surface's shape only. In the high-contrast profile and in
    /// low-memory mode there is no shadow and the outline is `border_strong`.
    public func floatingSurface(_ elevation: Elevation, corner: CGFloat) -> some View {
        modifier(FloatingSurface(elevation: elevation, corner: corner))
    }
}

private struct Painted: ViewModifier {
    let appearance: Appearance
    let corner: CGFloat
    @Environment(\.look) private var look

    func body(content: Content) -> some View {
        content
            .foregroundStyle(look.color(appearance.foreground))
            .background {
                // The hover and press layers change in `micro_ms` (3.8, 1.7 #1).
                AppearanceBackground(appearance: appearance, corner: corner)
                    .animation(look.animation(.micro), value: appearance)
            }
    }
}

private struct FocusRing: ViewModifier {
    let visible: Bool
    let corner: CGFloat
    let inside: Bool
    @Environment(\.look) private var look

    func body(content: Content) -> some View {
        let full = Tokens.Stroke.focus
        let gap = Tokens.Stroke.focusOffset
        let band = FocusBand(
            width: visible ? full : 0, full: full,
            corner: inside ? max(0, corner - gap) : corner + gap + full, outward: !inside)
        return content.overlay {
            band
                .fill(look.color(.accent), style: FillStyle(eoFill: true))
                .padding(inside ? gap : -(gap + full))
                .opacity(visible ? 1 : 0)
                .allowsHitTesting(false)
                .animation(look.animation(.fast), value: visible)
        }
    }
}

/// The focus ring's band, `width` of `full` thick, inside a rounded rectangle of `corner`:
/// `outward`, it keeps its inner edge (the element's, plus the gap) and grows out; else it
/// keeps its outer edge and grows in. Its width animates.
struct FocusBand: Shape {
    var width: CGFloat
    let full: CGFloat
    let corner: CGFloat
    let outward: Bool

    var animatableData: CGFloat {
        get { width }
        set { width = newValue }
    }

    func path(in rect: CGRect) -> Path {
        let w = min(max(width, 0), full)
        let outer = outward ? full - w : 0
        let inner = outward ? full : w
        var path = Path()
        guard w > 0.01 else { return path }
        path.addRoundedRect(
            in: rect.insetBy(dx: outer, dy: outer),
            cornerSize: CGSize(width: max(0, corner - outer), height: max(0, corner - outer)),
            style: .continuous)
        path.addRoundedRect(
            in: rect.insetBy(dx: inner, dy: inner),
            cornerSize: CGSize(width: max(0, corner - inner), height: max(0, corner - inner)),
            style: .continuous)
        return path
    }
}

extension View {
    /// Disables a control that applies but cannot run now, and states why in its tooltip
    /// (5.1: "Stop the turn first"). An action that cannot apply is hidden instead.
    public func disabled(_ isDisabled: Bool, reason: String?) -> some View {
        modifier(DisabledReason(isDisabled: isDisabled, reason: reason))
    }
}

private struct DisabledReason: ViewModifier {
    let isDisabled: Bool
    let reason: String?

    func body(content: Content) -> some View {
        if isDisabled, let reason {
            content.disabled(true).help(reason)
        } else {
            content.disabled(isDisabled)
        }
    }
}

/// The two levels of floating surfaces (3.7).
public enum Elevation: Hashable, Sendable {
    /// Menus, popovers, the completion popup, tooltips, toasts, the "Jump to latest" pill.
    case overlay
    /// The command palette and dialogs, over `scrim`.
    case modal

    /// The shadow's offset, blur and spread.
    public var shadow: Tokens.Shadow {
        switch self {
        case .overlay: Tokens.Elevation.overlay
        case .modal: Tokens.Elevation.modal
        }
    }
}

private struct FloatingSurface: ViewModifier {
    let elevation: Elevation
    let corner: CGFloat
    @Environment(\.look) private var look

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: corner, style: .continuous)
        let shadow = elevation.shadow
        // The content is clipped to the shape; the shadow, outside it, is not.
        content
            .clipShape(shape)
            .background {
                if look.shadows {
                    shape.fill(look.color(.overlay))
                        .shadow(
                            color: look.layer(.shadow), radius: shadow.blur / 2, x: shadow.x,
                            y: shadow.y)
                } else {
                    shape.fill(look.color(.overlay))
                }
            }
            .overlay {
                shape.strokeBorder(
                    look.color(look.shadows ? .border : .borderStrong),
                    lineWidth: Tokens.Stroke.hairline
                )
                .allowsHitTesting(false)
            }
    }
}

extension View {
    /// Lets a control smaller than `hit_min` (24 x 24) be clicked over at least that much,
    /// centred on it, without changing its size in the layout (5.1: "Every pointer target is
    /// at least 24 x 24").
    func hitTarget(width: CGFloat, height: CGFloat, look: Look) -> some View {
        let minimum = look.fixed.hitMin
        return contentShape(
            HitArea(dx: max(0, (minimum - width) / 2), dy: max(0, (minimum - height) / 2)))
    }

    /// Enter activates the focused control, as Space does (5.1). On macOS a focused button
    /// takes Space only; Return goes to the window's default button unless a control
    /// takes it, as every LOW control does.
    public func activatesOnEnter(_ action: @escaping () -> Void) -> some View {
        onKeyPress(.return) {
            action()
            return .handled
        }
    }
}

/// A rectangle grown by `dx` and `dy` beyond its frame, where a click still lands.
private struct HitArea: Shape {
    let dx: CGFloat
    let dy: CGFloat

    func path(in rect: CGRect) -> Path {
        Path(rect.insetBy(dx: -dx, dy: -dy))
    }
}

/// Reports a button's pressed state to its label, which draws the whole component. The
/// style itself draws nothing.
struct PressReporting: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .contentShape(Rectangle())
            .environment(\.controlPressed, configuration.isPressed)
    }
}

private struct ControlPressedKey: EnvironmentKey {
    static let defaultValue = false
}

private struct ControlFocusedKey: EnvironmentKey {
    static let defaultValue = false
}

/// Tracks the focus of the button it is applied to and hands it to the button's label, as
/// `PressReporting` hands down the press. The label must not read `\.isFocused`: it is
/// true in every view inside a focused focusable ancestor (a card, the transcript), which
/// lit every button of a focused card (design pass, bug 9).
struct OwnFocus: ViewModifier {
    @FocusState private var focused: Bool

    func body(content: Content) -> some View {
        content
            .focused($focused)
            .environment(\.controlFocused, focused)
    }
}

extension View {
    /// The button style of LOW's controls, with the button's own focus for its label.
    func pressReporting() -> some View {
        buttonStyle(PressReporting()).modifier(OwnFocus())
    }
}

extension EnvironmentValues {
    /// The pointer is down on the button around this view.
    var controlPressed: Bool {
        get { self[ControlPressedKey.self] }
        set { self[ControlPressedKey.self] = newValue }
    }

    /// The button around this view has the focus itself (`OwnFocus`).
    var controlFocused: Bool {
        get { self[ControlFocusedKey.self] }
        set { self[ControlFocusedKey.self] = newValue }
    }
}

/// Reads the pointer and focus state of the control a view sits in, with the states a
/// preview forces, and hands it to `content`.
struct Interactive<Content: View>: View {
    var isSelected = false
    var isLoading = false
    var isError = false
    let content: (ControlState) -> Content
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.controlFocused) private var isFocused
    @Environment(\.controlPressed) private var isPressed
    @Environment(\.previewInteraction) private var forced
    @State private var isHovered = false

    var body: some View {
        content(state)
            .onHover { isHovered = $0 }
    }

    /// A control draws its focus ring for its own focus only, never a focused ancestor's.
    static func showsFocus(own: Bool, forced: Bool, enabled: Bool) -> Bool {
        enabled && (own || forced)
    }

    private var state: ControlState {
        let live = isEnabled && !isLoading
        return ControlState(
            isHovered: live && (isHovered || forced.contains(.hover)),
            isPressed: live && (isPressed || forced.contains(.pressed)),
            isFocused: Self.showsFocus(
                own: isFocused, forced: forced.contains(.focused), enabled: isEnabled),
            isEnabled: isEnabled, isSelected: isSelected, isLoading: isLoading,
            isError: isError)
    }
}
