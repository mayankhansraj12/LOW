import LowModels
import LowProtocol
import SwiftUI

// What the shell's views share: the window's look and key map from the app model, and the
// mapping of the models' values to the components' (states, toasts).

extension AppModel {
    /// The look of the window (12.3): the palette of the theme in effect (`env.info.theme`,
    /// which `/theme`, Settings and the palette's preview change), the density and text size
    /// the user chose, `[app] motion` and `[app] reduce_motion` (the window adds the
    /// system's Reduce motion), and low-memory mode from `hello`.
    public var look: Look {
        let theme = env.info.theme
        var look = Look(
            palette: Palette.resolved(theme, name: theme.name),
            density: display.compact ? .compact : .comfortable, textScale: display.textScale,
            reduceMotion: reduceMotionSetting, lowMemory: env.info.lowMemory)
        look.motionSetting = MotionSetting(rawValue: motionSetting) ?? .auto
        return look
    }

    /// The chords in effect: the defaults of 7.1 with the user's bindings over them.
    public var keymap: Keymap {
        Keymap(env.info.keymap)
    }

    /// Now, in Unix seconds, for relative times.
    var unixNow: Int {
        Int(env.clock.now().timeIntervalSince1970)
    }

    /// The user's offset from UTC now, for dates in the sidebar.
    var utcOffset: Int {
        RowText.utcOffset(at: env.clock.now())
    }
}

extension StatusKind {
    /// The component's state for a row's state (the same nine, by name).
    init(_ state: RowState) {
        self = StatusKind(rawValue: state.rawValue) ?? .idle
    }
}

extension ToastKind {
    init(_ kind: Toast.Kind) {
        switch kind {
        case .info: self = .info
        case .success: self = .success
        case .warning: self = .warning
        case .error: self = .error
        }
    }
}

extension View {
    /// A keyboard shortcut when there is a chord.
    func shortcut(_ chord: KeyChord?) -> some View {
        modifier(OptionalShortcut(chord: chord))
    }
}

private struct OptionalShortcut: ViewModifier {
    let chord: KeyChord?

    func body(content: Content) -> some View {
        if let chord {
            content.keyboardShortcut(chord.keyEquivalent, modifiers: chord.eventModifiers)
        } else {
            content
        }
    }
}
