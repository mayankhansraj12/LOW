import AppKit
import LowModels
import SwiftUI

/// The session keys of 7.1 that belong to the rich view, wherever focus is in it: ⌃T
/// (reasoning), ⌃O (the last tool), End and ⌘↓ (the latest), ⌥↑ and ⌥↓ (the user's
/// messages), ⇧⌘C (the last reply), ⇧⌘I (attach an image) and `queued.send_now` when
/// bound, as the key map binds them. They are not menu items, so the terminal view and
/// other windows keep them.
enum SessionKeys {
    /// The request a chord makes. Text being typed keeps the keys that edit or move in it:
    /// End, ⌘↓, ⌥↑ and ⌥↓ go to a field only while it holds text. Nothing is taken while a
    /// dialog is open.
    static func request(_ chord: KeyChord, keymap: Keymap, context: ApprovalKeyContext)
        -> SessionRequest?
    {
        guard !context.dialogOpen else { return nil }
        let editing = context.composerFocused && context.composerHasText
        if chord == keymap.chord(.toggleReasoning) { return .toggleReasoning }
        if chord == keymap.chord(.toggleLastTool) { return .toggleLastTool }
        if chord == keymap.chord(.copyReply) { return .copyReply }
        if chord == keymap.chord(.attachFiles) { return .attachFiles }
        // Only when the user bound it: it has no chord of its own.
        if let bound = keymap.overrides[SessionKeys.sendQueuedNow], chord == bound {
            return .sendQueuedNow
        }
        guard !editing else { return nil }
        if chord == keymap.chord(.latest) { return .latest }
        // The second chord of 7.1, while the user has not bound the action.
        if keymap.overrides[KeyAction.latest.rawValue] == nil,
            chord == KeyAction.latest.alternateChord
        {
            return .latest
        }
        if chord == keymap.chord(.previousUserMessage) { return .previousUserMessage }
        if chord == keymap.chord(.nextUserMessage) { return .nextUserMessage }
        return nil
    }

    /// The key map's name of "Send the queued message now", which has no default chord.
    static let sendQueuedNow = "queued.send_now"
}

/// Watches the window's key presses for the session keys while the rich view of a session
/// is on screen.
struct SessionKeyMonitor: NSViewRepresentable {
    let keymap: Keymap
    let handle: @MainActor (SessionRequest) -> Void
    /// A screen kept hidden (L-04) is disabled: its keys stay with the shown one.
    @Environment(\.isEnabled) private var isEnabled

    func makeNSView(context: Context) -> MonitorView {
        let view = MonitorView()
        view.keymap = keymap
        view.handle = handle
        view.isActive = isEnabled
        return view
    }

    func updateNSView(_ view: MonitorView, context: Context) {
        view.keymap = keymap
        view.handle = handle
        view.isActive = isEnabled
    }

    static func dismantleNSView(_ view: MonitorView, coordinator: ()) {
        view.stop()
    }

    final class MonitorView: NSView {
        var keymap = Keymap()
        var handle: (@MainActor (SessionRequest) -> Void)?
        var isActive = true
        private var monitor: Any?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if window == nil { stop() } else { start() }
        }

        private func start() {
            guard monitor == nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                let taken = MainActor.assumeIsolated { () -> Bool in
                    guard let self, self.isActive, let window = self.window,
                        event.window === window,
                        let chord = KeyChord(event: event),
                        let request = SessionKeys.request(
                            chord, keymap: self.keymap,
                            context: ApprovalKeys.context(in: window))
                    else { return false }
                    self.handle?(request)
                    return true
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
