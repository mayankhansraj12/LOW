import AppKit
import LowModels
import LowProtocol
import SwiftUI

extension View {
    /// The command palette and the session switcher over the workspace (ui-spec 6.6): the
    /// palette above `scrim`, 96 below the top of the window's content; the switcher placed
    /// like it while Ctrl is held. Their keys (Mod+K and Mod+Shift+P, Ctrl+Tab and
    /// Ctrl+Shift+Tab, as the keymap binds them) are taken in this window before any view
    /// sees them, the terminal view included (7.1, G). `handOff` carries out the palette's
    /// choices that `AppModel.perform` leaves to the window: actions, settings, projects,
    /// models and text sizes.
    public func paletteOverlay(
        _ app: AppModel, handOff: @escaping @MainActor (PaletteItem.Target) -> Void
    ) -> some View {
        modifier(PaletteOverlay(app: app, handOff: handOff))
    }
}

struct PaletteOverlay: ViewModifier {
    let app: AppModel
    let handOff: @MainActor (PaletteItem.Target) -> Void
    @State private var keys = PaletteKeys()
    @Environment(\.look) private var look
    @Environment(\.keymap) private var keymap

    func body(content: Content) -> some View {
        content
            // A palette the composer opens (`/help`, `/theme`) hands its choices here too.
            .onAppear { [app, handOff] in app.paletteHandOff = handOff }
            .overlay {
                if let palette = app.palette {
                    Rectangle()
                        .fill(look.layer(.scrim))
                        .contentShape(Rectangle())
                        .onTapGesture { palette.close() }
                        .accessibilityHidden(true)
                        .transition(.opacity)
                }
            }
            // The palette arrives from 0.98 and fades in over `base_ms` (1.7 #14).
            .overlay(alignment: .top) {
                if let palette = app.palette {
                    PaletteView(model: palette)
                        .padding(.top, Tokens.Layout.paletteTop)
                        .transition(
                            .opacity.combined(
                                with: .scale(scale: Tokens.Motion.paletteScale, anchor: .top)))
                }
            }
            .overlay(alignment: .top) {
                if let switcher = keys.switcher, switcher.isShown {
                    SessionSwitcherView(model: switcher)
                        .padding(.top, Tokens.Layout.paletteTop)
                        .allowsHitTesting(false)
                }
            }
            .animation(look.animation(.base), value: app.palette == nil)
            .background(PaletteKeyMonitor(keys: keys))
            .onAppear {
                keys.app = app
                keys.handOff = handOff
                keys.keymap = keymap
            }
            .onChange(of: keymap) { _, new in keys.keymap = new }
            .onChange(of: app.palette == nil) { _, closed in
                if closed { keys.restoreFocus() } else { keys.saveFocus(fromKey: false) }
            }
            // States and titles change while the palette is open.
            .onChange(of: app.sessionsByProject) { app.refreshPalette() }
            .onChange(of: app.projects) { app.refreshPalette() }
            .onReceive(
                NotificationCenter.default.publisher(for: NSApplication.didResignActiveNotification)
            ) { _ in keys.cancel() }
    }
}

/// The palette's and the switcher's keys, read before the window's views get them.
@MainActor @Observable final class PaletteKeys {
    /// A key event, as much of it as the decision needs.
    struct Input: Hashable, Sendable {
        /// A key went down; otherwise a modifier changed.
        var isKeyDown: Bool
        var chord: KeyChord?
        /// The modifiers held after the event.
        var modifiers: KeyChord.Modifiers
        var windowNumber: Int

        init(
            isKeyDown: Bool, chord: KeyChord?, modifiers: KeyChord.Modifiers, windowNumber: Int = 0
        ) {
            self.isKeyDown = isKeyDown
            self.chord = chord
            self.modifiers = modifiers
            self.windowNumber = windowNumber
        }

        init(_ event: NSEvent) {
            var held: KeyChord.Modifiers = []
            let flags = event.modifierFlags
            if flags.contains(.control) { held.insert(.control) }
            if flags.contains(.option) { held.insert(.option) }
            if flags.contains(.shift) { held.insert(.shift) }
            if flags.contains(.command) { held.insert(.command) }
            self.init(
                isKeyDown: event.type == .keyDown, chord: KeyChord(event: event), modifiers: held,
                windowNumber: event.windowNumber)
        }
    }

    /// What a key does.
    enum Effect: Hashable, Sendable {
        case pass
        case togglePalette
        /// Ctrl+Tab: open the switcher; with Shift, on its last row.
        case begin(backwards: Bool)
        case next
        case previous
        /// Ctrl came up: open the row under the arrow keys.
        case release
        case cancel
    }

    /// The chords that open and close the palette: its own and, unless the user bound it,
    /// the second one of 7.1.
    static func paletteChords(_ keymap: Keymap) -> [KeyChord] {
        let own = keymap.chord(.palette)
        guard keymap.overrides[KeyAction.palette.rawValue] == nil,
            let second = KeyAction.palette.alternateChord, second != own
        else { return [own] }
        return [own, second]
    }

    /// The modifiers held to keep the switcher open: those of its chord but Shift.
    static func holding(_ keymap: Keymap) -> KeyChord.Modifiers {
        keymap.chord(.switcher).modifiers.subtracting(.shift)
    }

    /// What a key does, the switcher open or not.
    static func effect(of input: Input, switching: Bool, keymap: Keymap) -> Effect {
        let switcher = keymap.chord(.switcher)
        let hold = holding(keymap)
        guard input.isKeyDown else {
            return switching && !input.modifiers.isSuperset(of: hold) ? .release : .pass
        }
        guard let chord = input.chord else { return .pass }
        if switching {
            if chord.key == switcher.key && chord.modifiers.isSuperset(of: hold) {
                return chord.modifiers.contains(.shift) ? .previous : .next
            }
            return chord.key == .escape ? .cancel : .pass
        }
        if paletteChords(keymap).contains(chord) { return .togglePalette }
        if chord.key == switcher.key && chord.modifiers.subtracting(.shift) == hold {
            return .begin(backwards: chord.modifiers.contains(.shift))
        }
        return .pass
    }

    /// The open switcher.
    private(set) var switcher: SwitcherModel?
    @ObservationIgnored weak var app: AppModel?
    @ObservationIgnored var handOff: (@MainActor (PaletteItem.Target) -> Void)?
    @ObservationIgnored var keymap = Keymap()
    @ObservationIgnored private weak var window: NSWindow?
    @ObservationIgnored private weak var focusBeforePalette: NSResponder?
    @ObservationIgnored private var monitor: Any?

    /// Listen to the keys of `window`, or stop when it is nil.
    func attach(to window: NSWindow?) {
        self.window = window
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
        guard window != nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .flagsChanged]) {
            [weak self] event in
            let input = Input(event)
            let taken = MainActor.assumeIsolated { self?.handle(input) ?? false }
            return taken ? nil : event
        }
    }

    /// Do what a key does; true when it is taken.
    func handle(_ input: Input) -> Bool {
        guard let app, let window, input.windowNumber == window.windowNumber else { return false }
        switch PaletteKeys.effect(of: input, switching: switcher != nil, keymap: keymap) {
        case .pass:
            return false
        case .togglePalette:
            if app.palette == nil { saveFocus(fromKey: true) }
            app.togglePalette(handOff: handOff ?? { _ in })
            return true
        case .begin(let backwards):
            app.closePalette()
            let model = SwitcherModel(app.paletteCatalog(), backwards: backwards)
            switcher = model
            Task { [weak self, weak model] in
                try? await Task.sleep(for: SwitcherModel.revealAfter)
                guard let self, let model, self.switcher === model else { return }
                model.reveal()
            }
            return true
        case .next:
            switcher?.next()
            return true
        case .previous:
            switcher?.previous()
            return true
        case .release:
            // The modifier's own event goes on to the views.
            if let model = switcher, let id = model.release(current: app.selection) {
                Task { await app.select(id) }
            }
            switcher = nil
            return false
        case .cancel:
            switcher = nil
            return true
        }
    }

    /// LOW left the front, or Esc: close the switcher without switching.
    func cancel() {
        switcher = nil
    }

    /// The palette opened: remember what had focus (7.2). For a text field being edited,
    /// that is the field, not the window's shared editor; opened otherwise than by its key
    /// (a menu), the field may already be the palette's own input, so none is taken.
    func saveFocus(fromKey: Bool) {
        guard focusBeforePalette == nil, let responder = window?.firstResponder else { return }
        guard let editor = responder as? NSTextView, editor.isFieldEditor else {
            focusBeforePalette = responder
            return
        }
        if fromKey, let field = editor.delegate as? NSResponder { focusBeforePalette = field }
    }

    /// The palette closed: focus goes back to what opened it (7.2).
    func restoreFocus() {
        guard let window, let responder = focusBeforePalette else { return }
        focusBeforePalette = nil
        window.makeFirstResponder(responder)
    }
}

/// Hands its window to `PaletteKeys`, which listens to that window's keys.
private struct PaletteKeyMonitor: NSViewRepresentable {
    let keys: PaletteKeys

    func makeNSView(context: Context) -> Probe {
        let probe = Probe()
        probe.keys = keys
        return probe
    }

    func updateNSView(_ nsView: Probe, context: Context) {
        nsView.keys = keys
    }

    final class Probe: NSView {
        var keys: PaletteKeys?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            keys?.attach(to: window)
        }
    }
}
