import AppKit
import LowModels
import SwiftUI

/// The approval keys that work anywhere in the window (5.21): Mod+Enter, Mod+Shift+Enter and
/// Mod+Shift+Backspace, as the key map binds `approval.allow_once`, `approval.allow_always`
/// and `approval.deny`.
enum ApprovalKeys {
    static func windowKey(_ chord: KeyChord, keymap: Keymap) -> ApprovalKey? {
        if chord == keymap.chord(.allowOnce) { return .allowOnce }
        if chord == keymap.chord(.allowAlways) { return .allowAlways }
        if chord == keymap.chord(.deny) { return .deny }
        return nil
    }

    /// Where focus is in a window: text being typed is never taken by the approval keys,
    /// in the composer or in any other field (the deny note).
    @MainActor static func context(in window: NSWindow) -> ApprovalKeyContext {
        let text = window.firstResponder as? NSTextView
        return ApprovalKeyContext(
            composerFocused: text != nil, composerHasText: !(text?.string.isEmpty ?? true),
            dialogOpen: window.attachedSheet != nil || NSApp.modalWindow != nil)
    }
}

/// Watches the window's key presses for the approval keys while a card is shown. It exists
/// only with the card, so nothing listens when nothing waits.
struct ApprovalKeyMonitor: NSViewRepresentable {
    let keymap: Keymap
    let handle: @MainActor (ApprovalKey, ApprovalKeyContext) -> Bool

    func makeNSView(context: Context) -> MonitorView {
        let view = MonitorView()
        view.keymap = keymap
        view.handle = handle
        return view
    }

    func updateNSView(_ view: MonitorView, context: Context) {
        view.keymap = keymap
        view.handle = handle
    }

    static func dismantleNSView(_ view: MonitorView, coordinator: ()) {
        view.stop()
    }

    final class MonitorView: NSView {
        var keymap = Keymap()
        var handle: (@MainActor (ApprovalKey, ApprovalKeyContext) -> Bool)?
        private var monitor: Any?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if window == nil { stop() } else { start() }
        }

        private func start() {
            guard monitor == nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                // Local monitors run on the main thread, before the window sees the event.
                let taken = MainActor.assumeIsolated { () -> Bool in
                    guard let self, let window = self.window, event.window === window,
                        let chord = KeyChord(event: event),
                        let key = ApprovalKeys.windowKey(chord, keymap: self.keymap)
                    else { return false }
                    return self.handle?(key, ApprovalKeys.context(in: window)) ?? false
                }
                return taken ? nil : event
            }
        }

        func stop() {
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
        }
    }
}
