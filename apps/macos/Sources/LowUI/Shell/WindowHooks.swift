import AppKit
import LowModels
import SwiftUI

/// What the shell needs from the window it is in, and SwiftUI does not give: whether it is
/// key (relative times, `session.seen`), whether it is on screen (`ui.visible`, 10.4),
/// whether LOW is the front application (toasts or notifications, 6.7), window tabs off
/// (9.2), and growing it to 700 when the inspector opens in a narrow window (4.5).
struct WindowHooks: NSViewRepresentable {
    let model: AppModel
    /// The width the window should grow to, and the request's serial.
    let grow: (width: Double, serial: Int)?

    func makeCoordinator() -> Coordinator {
        Coordinator(model: model)
    }

    func makeNSView(context: Context) -> HookView {
        let view = HookView()
        view.coordinator = context.coordinator
        return view
    }

    func updateNSView(_ view: HookView, context: Context) {
        context.coordinator.grow(to: grow, in: view.window)
    }

    static func dismantleNSView(_ view: HookView, coordinator: Coordinator) {
        coordinator.attach(nil)
    }

    final class HookView: NSView {
        weak var coordinator: Coordinator?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            coordinator?.attach(window)
        }
    }

    @MainActor final class Coordinator: NSObject {
        let model: AppModel
        private weak var window: NSWindow?
        private var observers: [NSObjectProtocol] = []
        private var lastGrow = 0
        /// The window has been on screen: only then does covering it count (a window that
        /// never showed, as on a machine without a display, keeps the updates coming).
        private var wasVisible = false
        /// Watches the window's first responder until something first takes focus.
        private var firstFocus: NSKeyValueObservation?

        init(model: AppModel) {
            self.model = model
        }

        func attach(_ window: NSWindow?) {
            guard window !== self.window else { return }
            for observer in observers { NotificationCenter.default.removeObserver(observer) }
            observers = []
            self.window = window
            guard let window else { return }
            window.tabbingMode = .disallowed
            let center = NotificationCenter.default
            func on(
                _ name: Notification.Name, _ object: AnyObject?,
                _ act: @escaping @MainActor () -> Void
            ) {
                observers.append(
                    center.addObserver(forName: name, object: object, queue: .main) { _ in
                        MainActor.assumeIsolated { act() }
                    })
            }
            on(NSWindow.didBecomeKeyNotification, window) { [weak self] in
                self?.model.windowFocusChanged(true)
            }
            on(NSWindow.didResignKeyNotification, window) { [weak self] in
                self?.model.windowFocusChanged(false)
            }
            on(NSWindow.didChangeOcclusionStateNotification, window) { [weak self] in
                self?.occlusionChanged()
            }
            on(NSApplication.didBecomeActiveNotification, nil) { [weak self] in
                self?.model.appActiveChanged(true)
            }
            on(NSApplication.didResignActiveNotification, nil) { [weak self] in
                self?.model.appActiveChanged(false)
            }
            // The pane grips' names, whenever a split view in this window lays out.
            observers.append(
                center.addObserver(
                    forName: NSSplitView.didResizeSubviewsNotification, object: nil, queue: .main
                ) { [weak window] note in
                    let view = ObjectIdentifier.init(note.object as AnyObject)
                    MainActor.assumeIsolated {
                        guard let window, let root = window.contentView,
                            PaneGrips.splitViews(in: root).contains(where: {
                                ObjectIdentifier($0) == view
                            })
                        else { return }
                        PaneGrips.name(in: root)
                    }
                })
            if let root = window.contentView { PaneGrips.name(in: root) }
            model.windowFocusChanged(window.isKeyWindow)
            model.appActiveChanged(NSApp.isActive)
            occlusionChanged()
            watchFirstFocus(window)
        }

        /// AppKit gives a new window's focus to its first text field, which is the sidebar's
        /// search field; focus starts in the composer instead (7.2), whose package takes it,
        /// and a focused field keeps waking the app while it is idle. So the first time a
        /// field editor takes focus without the user's click or key, it lets go; after that
        /// focus is left alone.
        private func watchFirstFocus(_ window: NSWindow) {
            firstFocus = window.observe(\.firstResponder, options: [.initial, .new]) {
                [weak self] window, _ in
                MainActor.assumeIsolated {
                    guard let self, let responder = window.firstResponder,
                        responder !== window
                    else { return }
                    self.firstFocus = nil
                    let byUser: Bool = {
                        guard let event = NSApp.currentEvent else { return false }
                        let input: [NSEvent.EventType] = [
                            .leftMouseDown, .rightMouseDown, .otherMouseDown, .keyDown,
                        ]
                        return input.contains(event.type)
                    }()
                    // A one-line field, or its field editor; never a text view such as the
                    // composer's.
                    let field =
                        responder is NSTextField
                        || (responder as? NSTextView)?.isFieldEditor == true
                    guard !byUser, field else { return }
                    DispatchQueue.main.async { [weak window] in
                        MainActor.assumeIsolated { _ = window?.makeFirstResponder(nil) }
                    }
                }
            }
        }

        private func occlusionChanged() {
            guard let window else { return }
            let visible = window.occlusionState.contains(.visible)
            if visible { wasVisible = true }
            if visible || wasVisible { model.windowVisibilityChanged(visible) }
        }

        func grow(to request: (width: Double, serial: Int)?, in window: NSWindow?) {
            guard let request, request.serial != lastGrow, let window else { return }
            lastGrow = request.serial
            let width = window.contentLayoutRect.width
            guard width < request.width else { return }
            var frame = window.frame
            frame.size.width += request.width - width
            if let screen = window.screen?.visibleFrame, frame.maxX > screen.maxX {
                frame.origin.x = max(screen.minX, screen.maxX - frame.width)
            }
            window.setFrame(frame, display: true, animate: !model.look.reducesMotion)
        }
    }
}
