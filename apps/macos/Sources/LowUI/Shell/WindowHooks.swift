import AppKit
import LowModels
import SwiftUI

/// What the shell needs from the window it is in, and SwiftUI does not give: whether it is
/// key (relative times, `session.seen`), whether it is on screen (`ui.visible`, 10.4),
/// whether LOW is the front application (toasts or notifications, 6.7), window tabs off
/// (9.2), growing it to 700 when the inspector opens in a narrow window (4.5), the window's
/// real width before the first frame (so a window that opens narrow shows one pane), the
/// panes' drawn widths, a double click on a divider, and focus on a page after a route
/// change.
struct WindowHooks: NSViewRepresentable {
    let model: AppModel
    /// The width the window should grow to, and the request's serial.
    let grow: (width: Double, serial: Int)?
    /// The route on screen: a new one gives focus to the page, not to the sidebar's field.
    var route: Route = .workspace
    /// Where the panes' drawn widths go for the views.
    var panes: PaneMetrics?

    func makeCoordinator() -> Coordinator {
        Coordinator(model: model, panes: panes)
    }

    func makeNSView(context: Context) -> HookView {
        let view = HookView()
        view.coordinator = context.coordinator
        return view
    }

    func updateNSView(_ view: HookView, context: Context) {
        context.coordinator.grow(to: grow, in: view.window)
        context.coordinator.route(route, in: view.window)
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

    /// A one-line field, or its field editor; never a text view such as the composer's.
    static func isField(_ responder: NSResponder) -> Bool {
        responder is NSTextField || (responder as? NSTextView)?.isFieldEditor == true
    }

    @MainActor final class Coordinator: NSObject {
        let model: AppModel
        let panes: PaneMetrics?
        private weak var window: NSWindow?
        private var observers: [NSObjectProtocol] = []
        private var lastGrow = 0
        /// The window has been on screen: only then does covering it count (a window that
        /// never showed, as on a machine without a display, keeps the updates coming).
        private var wasVisible = false
        /// Watches the window's first responder until something first takes focus.
        private var firstFocus: NSKeyValueObservation?
        private var lastRoute: Route?
        /// The double click on a divider (4.4), on the window's outermost split view.
        private var dividerClicks: PaneGrips.DoubleClick?
        /// The grips' hover line (D2-19).
        private var hoverLine: PaneGrips.HoverLine?
        /// The sidebar has been put at the window model's saved width once.
        private var sidebarPlaced = false

        init(model: AppModel, panes: PaneMetrics?) {
            self.model = model
            self.panes = panes
        }

        func attach(_ window: NSWindow?) {
            guard window !== self.window else { return }
            for observer in observers { NotificationCenter.default.removeObserver(observer) }
            observers = []
            dividerClicks = nil
            hoverLine = nil
            sidebarPlaced = false
            self.window = window
            guard let window else { return }
            window.tabbingMode = .disallowed
            // The real width before the first frame: the pane rule holds from the first
            // frame, so a window that opens narrow shows one pane (4.5, bug 3).
            let width = window.contentView?.bounds.width ?? window.contentLayoutRect.width
            if width > 0 { model.windowResized(to: Double(width)) }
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
            // The pane grips' names and the panes' drawn widths, whenever a split view in
            // this window lays out.
            observers.append(
                center.addObserver(
                    forName: NSSplitView.didResizeSubviewsNotification, object: nil, queue: .main
                ) { [weak self, weak window] note in
                    let view = ObjectIdentifier.init(note.object as AnyObject)
                    MainActor.assumeIsolated {
                        guard let self, let window, let root = window.contentView,
                            PaneGrips.splitViews(in: root).contains(where: {
                                ObjectIdentifier($0) == view
                            })
                        else { return }
                        self.splitViewsChanged(root)
                    }
                })
            if let root = window.contentView { splitViewsChanged(root) }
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
                    guard !byUser, WindowHooks.isField(responder) else { return }
                    DispatchQueue.main.async { [weak window] in
                        MainActor.assumeIsolated { _ = window?.makeFirstResponder(nil) }
                    }
                }
            }
        }

        /// Name the grips, keep the panes' drawn widths, and put the double click on the
        /// outermost split view once it exists.
        private func splitViewsChanged(_ root: NSView) {
            PaneGrips.name(in: root)
            // The window model's saved width is the one source (4.4): AppKit's own autosave
            // of the split view (the scene names it) would bring back an older width, so it
            // is turned off and the sidebar is put at the model's width the first time.
            PaneGrips.forgetAutosave(in: root)
            if !sidebarPlaced,
                let sidebar = PaneGrips.dividers(in: root).first(where: { $0.side == .sidebar })
            {
                sidebarPlaced = true
                let saved = CGFloat(model.window.sidebarWidth)
                if PaneGrips.differs(drawn: sidebar.pane.frame.width, saved: saved) {
                    PaneGrips.place(sidebar, width: saved)
                    return
                }
            }
            let widths = PaneGrips.widths(in: root)
            if let sidebar = widths.sidebar { model.window.setSidebarWidth(Double(sidebar)) }
            // Not while the inspector closes (the window's toggle, or review mode taking the
            // chat's place): its width passes through the range on the way out, and the
            // last of those would be saved and come back when it opens again.
            if let inspector = widths.inspector, inspectorPresented {
                model.window.setInspectorWidth(Double(inspector))
            }
            // Only a width in the column's range: while the split view first lays out, the
            // pane can pass through the whole window's width.
            let range = (PaneRule.inspectorMin - 1)...(PaneRule.inspectorMax + 1)
            if let inspector = widths.inspector, range.contains(Double(inspector)) {
                panes?.set(inspector: inspector)
            } else if widths.inspector == nil {
                panes?.set(inspector: 0)
            }
            // Once the toolbar has laid out with the panes as they are now; it may take a
            // pass or two, so again a little later.
            for delay in [0.0, 0.1, 0.4] where panes?.toolbarSpansInspector == false {
                let timer = Timer(timeInterval: delay, repeats: false) { [weak self] _ in
                    MainActor.assumeIsolated { self?.measureToolbar() }
                }
                RunLoop.main.add(timer, forMode: .common)
            }
            if let outer = PaneGrips.splitViews(in: root).first, dividerClicks?.view !== outer {
                dividerClicks = PaneGrips.DoubleClick(
                    on: outer,
                    look: { [weak self] in
                        self?.model.look
                    })
            }
            if let window {
                if hoverLine == nil {
                    hoverLine = PaneGrips.HoverLine(on: window) { [weak self] in self?.model.look }
                }
                hoverLine?.raise()
                hoverLine?.splitViewsChanged()
            }
        }

        /// The inspector is meant to show: the window has it open and the session on screen
        /// is not in review mode.
        private var inspectorPresented: Bool {
            guard model.window.inspectorOpen else { return false }
            guard let id = model.selection else { return true }
            return model.sessions.model(for: id)?.inspector.reviewMode != true
        }

        /// Whether the toolbar spans the inspector's column, for the band's room (4.1). It is
        /// how the window's toolbar works, so once seen it holds.
        private func measureToolbar() {
            guard let window, let panes, !panes.toolbarSpansInspector,
                PaneGrips.toolbarSpansInspector(in: window) == true
            else { return }
            panes.set(toolbarSpansInspector: true)
        }

        /// A new route: when a field takes focus by itself as the old route's views leave
        /// (AppKit gives it to the sidebar's search field), it lets go, so focus is on the
        /// page and no field shows a ring it was not given (bug 8).
        func route(_ route: Route, in window: NSWindow?) {
            defer { lastRoute = route }
            guard let window, let last = lastRoute, last != route else { return }
            let before = window.firstResponder
            RunLoop.main.perform(inModes: [.common]) { [weak window] in
                MainActor.assumeIsolated {
                    guard let window, let now = window.firstResponder, now !== before,
                        WindowHooks.isField(now)
                    else { return }
                    _ = window.makeFirstResponder(nil)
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
