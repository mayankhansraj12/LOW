import AppKit
import SwiftUI

/// A shortcut capture field (ui-spec 5.6), for Settings › Keybindings: it shows the current
/// chord as a keycap. Enter or a click starts capture (an `accent` outline and "Press
/// keys"); the next chord is taken, Esc cancels and Backspace clears. A chord already in
/// use is the error state, "Used by {action}", with a "Replace" button.
///
/// While capturing, keys are read before the menus see them, so chords the menu bar uses
/// (⌘B) can be captured too.
public struct ShortcutField: View {
    let name: String
    @Binding var chord: KeyChord?
    let conflict: String?
    let onReplace: () -> Void
    @State private var capture = Capture()
    @State private var isCapturing = false
    @State private var isHovered = false
    @FocusState private var isFocused: Bool
    @Environment(\.look) private var look
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.previewInteraction) private var forced

    /// - Parameters:
    ///   - name: the action's name, the field's accessible name.
    ///   - conflict: the name of the action that already uses `chord`, if any.
    public init(
        _ name: String, chord: Binding<KeyChord?>, conflict: String? = nil,
        onReplace: @escaping () -> Void = {}
    ) {
        self.name = name
        self._chord = chord
        self.conflict = conflict
        self.onReplace = onReplace
    }

    /// The words shown while capturing.
    public nonisolated static let prompt = "Press keys"

    /// The error line for a chord in use.
    public nonisolated static func conflictText(_ action: String) -> String {
        "Used by \(action)"
    }

    /// What a key does while capturing: Esc cancels, Backspace alone clears, anything else
    /// that can be bound is taken.
    public enum Outcome: Hashable, Sendable {
        case cancel
        case clear
        case take(KeyChord)
        case ignore
    }

    /// The outcome of a chord pressed while capturing.
    public nonisolated static func outcome(_ pressed: KeyChord?) -> Outcome {
        guard let pressed else { return .ignore }
        if pressed == KeyChord(.escape) { return .cancel }
        if pressed == KeyChord(.backspace) { return .clear }
        return .take(pressed)
    }

    /// Role, name and value (8.3): a text field whose value is the chord.
    public nonisolated static func descriptor(_ name: String, chord: KeyChord?, capturing: Bool)
        -> A11yDescriptor
    {
        A11yDescriptor(.textField, name, value: capturing ? prompt : chord?.display ?? "")
    }

    public var body: some View {
        let capturing = isCapturing || (forced.contains(.pressed))
        let state = ControlState(
            isHovered: isEnabled && (isHovered || forced.contains(.hover)),
            isFocused: isEnabled && (isFocused || capturing || forced.contains(.focused)),
            isEnabled: isEnabled, isError: conflict != nil && !capturing)
        VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
            FieldBox(size: .regular, state: state) {
                HStack(spacing: Tokens.Space.sp6) {
                    if capturing {
                        Text(ShortcutField.prompt)
                            .lowFont(.ui)
                            .foregroundStyle(look.color(.textMuted))
                    } else if let chord {
                        Keycap(.chord(chord))
                    }
                    Spacer(minLength: 0)
                }
            }
            .frame(width: 220)
            .contentShape(Rectangle())
            .onHover { isHovered = $0 }
            .onTapGesture {
                if isEnabled { start() }
            }
            .focusable(isEnabled, interactions: .activate)
            .focused($isFocused)
            .focusEffectDisabled()
            .onKeyPress(.return) {
                start()
                return .handled
            }
            .onChange(of: isFocused) { _, focused in
                if !focused { stop() }
            }
            .onDisappear { stop() }
            .accessibility(
                ShortcutField.descriptor(name, chord: chord, capturing: capturing),
                grouping: .combine)
            if let conflict, !capturing {
                HStack(spacing: Tokens.Space.sp6) {
                    LowIcon(.error, size: .small)
                    Text(ShortcutField.conflictText(conflict)).lowFont(.small)
                    LowButton("Replace", size: .small, action: onReplace)
                }
                .foregroundStyle(look.color(.error))
            }
        }
    }

    private func start() {
        guard !isCapturing else { return }
        isCapturing = true
        isFocused = true
        let binding = $chord
        capture.begin { pressed in
            switch ShortcutField.outcome(pressed) {
            case .cancel:
                stop()
            case .clear:
                binding.wrappedValue = nil
                stop()
            case .take(let taken):
                binding.wrappedValue = taken
                stop()
            case .ignore:
                break
            }
        }
    }

    private func stop() {
        capture.end()
        isCapturing = false
    }
}

/// Reads key-down events before the menus do, for as long as a capture lasts.
@MainActor
final class Capture {
    private var monitor: Any?

    func begin(_ handle: @escaping @MainActor (KeyChord?) -> Void) {
        end()
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            let chord = KeyChord(event: event)
            MainActor.assumeIsolated { handle(chord) }
            return nil
        }
    }

    func end() {
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
    }
}
