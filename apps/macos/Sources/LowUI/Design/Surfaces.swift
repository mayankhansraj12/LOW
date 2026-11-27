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

    public init(
        fill: ColorRole? = nil, layers: [LayerRole] = [], outline: ColorRole? = nil,
        foreground: ColorRole, weight: Font.Weight? = nil
    ) {
        self.fill = fill
        self.layers = layers
        self.outline = outline
        self.foreground = foreground
        self.weight = weight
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
                shape.fill(look.color(fill))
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
    /// scrolling lists, where outside it would be clipped.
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
                AppearanceBackground(appearance: appearance, corner: corner)
                    .animation(look.animation(.fast), value: appearance)
            }
    }
}

private struct FocusRing: ViewModifier {
    let visible: Bool
    let corner: CGFloat
    let inside: Bool
    @Environment(\.look) private var look

    func body(content: Content) -> some View {
        content.overlay {
            if visible {
                let width = Tokens.Stroke.focus
                let gap = Tokens.Stroke.focusOffset
                if inside {
                    RoundedRectangle(cornerRadius: max(0, corner - gap), style: .continuous)
                        .strokeBorder(look.color(.accent), lineWidth: width)
                        .padding(gap)
                        .allowsHitTesting(false)
                } else {
                    RoundedRectangle(cornerRadius: corner + gap + width, style: .continuous)
                        .strokeBorder(look.color(.accent), lineWidth: width)
                        .padding(-(gap + width))
                        .allowsHitTesting(false)
                }
            }
        }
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
        content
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
            .clipShape(shape)
            .compositingGroup()
    }
}

/// Sizes its content to the content's own width, but never wider than `max` nor than the
/// width offered: a label in it is cut with an ellipsis instead of overflowing (an inline
/// picker is at most 220 wide, a tooltip 280).
struct CappedWidth: Layout {
    let max: CGFloat

    init(_ max: CGFloat) {
        self.max = max
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let child = subviews.first else { return .zero }
        let ideal = child.sizeThatFits(ProposedViewSize(width: nil, height: proposal.height))
        let width = Swift.min(ideal.width, max, proposal.width ?? .infinity)
        return child.sizeThatFits(ProposedViewSize(width: width, height: proposal.height))
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        subviews.first?.place(
            at: bounds.origin,
            proposal: ProposedViewSize(width: bounds.width, height: bounds.height))
    }
}

/// Lays its children out in lines, left to right, starting a new line when the next one
/// does not fit: each child at its own size, `spacing` apart, lines `lineSpacing` apart (the
/// legend of the memory-fit bar, rows of chips).
struct FlowLayout: Layout {
    var spacing: CGFloat
    var lineSpacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let lines = arrange(subviews, width: proposal.width ?? .infinity)
        let width = lines.map(\.width).max() ?? 0
        let height =
            lines.map(\.height).reduce(0, +) + lineSpacing * CGFloat(max(0, lines.count - 1))
        return CGSize(width: width, height: height)
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        var y = bounds.minY
        for line in arrange(subviews, width: bounds.width) {
            var x = bounds.minX
            for (index, size) in zip(line.indices, line.sizes) {
                subviews[index].place(
                    at: CGPoint(x: x, y: y + (line.height - size.height) / 2),
                    proposal: ProposedViewSize(size))
                x += size.width + spacing
            }
            y += line.height + lineSpacing
        }
    }

    private struct Line {
        var indices: [Int] = []
        var sizes: [CGSize] = []
        var width: CGFloat = 0
        var height: CGFloat = 0
    }

    private func arrange(_ subviews: Subviews, width: CGFloat) -> [Line] {
        var lines: [Line] = []
        var line = Line()
        for (index, subview) in subviews.enumerated() {
            let size = subview.sizeThatFits(.unspecified)
            let needed = line.indices.isEmpty ? size.width : line.width + spacing + size.width
            if !line.indices.isEmpty && needed > width {
                lines.append(line)
                line = Line()
            }
            line.width = line.indices.isEmpty ? size.width : line.width + spacing + size.width
            line.indices.append(index)
            line.sizes.append(size)
            line.height = max(line.height, size.height)
        }
        if !line.indices.isEmpty { lines.append(line) }
        return lines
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

extension EnvironmentValues {
    /// The pointer is down on the button around this view.
    var controlPressed: Bool {
        get { self[ControlPressedKey.self] }
        set { self[ControlPressedKey.self] = newValue }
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
    @Environment(\.isFocused) private var isFocused
    @Environment(\.controlPressed) private var isPressed
    @Environment(\.previewInteraction) private var forced
    @State private var isHovered = false

    var body: some View {
        content(state)
            .onHover { isHovered = $0 }
    }

    private var state: ControlState {
        let live = isEnabled && !isLoading
        return ControlState(
            isHovered: live && (isHovered || forced.contains(.hover)),
            isPressed: live && (isPressed || forced.contains(.pressed)),
            isFocused: isEnabled && (isFocused || forced.contains(.focused)),
            isEnabled: isEnabled, isSelected: isSelected, isLoading: isLoading,
            isError: isError)
    }
}
