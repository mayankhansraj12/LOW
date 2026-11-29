import LowModels
import LowProtocol
import SwiftUI

/// What a square button of the composer is: Send or Stop (5.17).
enum SquareButtonKind: Hashable {
    case send(enabled: Bool)
    case stop
}

/// Send and Stop (5.17), each `control` square with radius `r.sm`: Send without text is
/// disabled on the `hover` layer; with text it is filled with `accent`. Stop is filled with
/// `overlay` inside a 1 pt `border_strong` line. When a turn starts, Stop arrives by a
/// cross-fade and a 0.9 to 1 scale (1.7 #5), and leaves the same way.
struct SendStopButtons: View {
    let controls: ComposerControls
    let send: () -> Void
    let stop: () -> Void
    @Environment(\.look) private var look
    @Environment(\.keymap) private var keymap

    /// How each is painted (the table of 5.17; hover and press as 5.1 says).
    static func appearance(_ kind: SquareButtonKind, state: ControlState) -> Appearance {
        switch kind {
        case .send(false):
            return Appearance(layers: [.hover], foreground: .textDisabled)
        case .send(true):
            let fill: ColorRole =
                state.isPressed ? .accentPressed : state.isHovered ? .accentHover : .accent
            return Appearance(fill: fill, foreground: .onAccent)
        case .stop:
            let layers: [LayerRole] = state.isPressed ? [.pressed] : state.isHovered ? [.hover] : []
            return Appearance(
                fill: .overlay, layers: layers, outline: .borderStrong, foreground: .text)
        }
    }

    var body: some View {
        HStack(spacing: Tokens.Space.sp6) {
            if controls.stop {
                square(.stop, icon: .stop, name: A11y.stop) { stop() }
                    .help(IconButton.tooltip(A11y.stop, shortcut: keymap.chord(.stopTurn)))
                    .transition(SendStopButtons.morph)
            }
            if let button = controls.send {
                // "Send", or "Remember" while the composer holds a `# ` note (8.3).
                let name = button.name == A11y.remember ? A11y.remember : A11y.send
                square(.send(enabled: button.enabled), icon: .arrowUp, name: name) { send() }
                    .disabled(!button.enabled)
                    .help(button.tooltip)
                    .transition(SendStopButtons.morph)
            }
        }
        .animation(look.animation(.base), value: controls.stop)
        .animation(look.animation(.base), value: controls.send == nil)
    }

    /// A cross-fade with a 0.9 to 1 scale.
    static let morph = AnyTransition.opacity.combined(with: .scale(scale: 0.9))

    private func square(
        _ kind: SquareButtonKind, icon: Icon, name: String, action: @escaping () -> Void
    )
        -> some View
    {
        Button(action: action) {
            Interactive { state in
                let side = look.size.control
                return LowIcon(icon)
                    .frame(width: side, height: side)
                    .paint(SendStopButtons.appearance(kind, state: state), corner: Tokens.Radius.sm)
                    .focusRing(state.isFocused, corner: Tokens.Radius.sm)
            }
        }
        .buttonStyle(PressReporting())
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .accessibility(LowButton.descriptor(name, isEnabled: kind != .send(enabled: false)))
    }
}
