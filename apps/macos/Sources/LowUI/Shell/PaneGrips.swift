import AppKit
import LowModels
import Observation

/// The pane grips' names and values (8.3): the dividers of the split views that
/// NavigationSplitView and the inspector make are AppKit's splitters, which SwiftUI gives no
/// name. The sidebar's is the first divider of the outermost split view; the inspector's is
/// the one whose right pane ends at the window's right edge. Each one's value is its pane's
/// width, "260 points": AppKit keeps a splitter's own value (the divider's position) and
/// lets its value description be set, which is what VoiceOver reads.
/// The panes' drawn widths as the window lays them out, for views that place things by
/// them (the header band keeps the inspector's width clear at its end). One per window;
/// `WindowHooks` keeps it.
@MainActor @Observable final class PaneMetrics {
    /// The inspector's drawn width while it shows, else 0.
    private(set) var inspector: CGFloat = 0
    /// The window's toolbar lays its items out over the inspector's column too (as a
    /// `Window` scene's does), so the band must keep that room clear itself; where the
    /// toolbar stops at the column (as a bare window's does) it is false.
    private(set) var toolbarSpansInspector = false

    /// The room the band keeps clear at its end for the inspector.
    var bandRoom: CGFloat { toolbarSpansInspector ? inspector : 0 }

    func set(inspector width: CGFloat) {
        let width = width.rounded()
        if width != inspector { inspector = width }
    }

    func set(toolbarSpansInspector spans: Bool) {
        if spans != toolbarSpansInspector { toolbarSpansInspector = spans }
    }
}

@MainActor enum PaneGrips {
    /// Name the splitters under `root`, and give each its pane's width. AppKit keeps each
    /// splitter's element while its divider exists, so this runs again when the split views
    /// change, a drag included.
    static func name(in root: NSView) {
        let views = splitViews(in: root)
        guard let outer = views.first else { return }
        let right = root.convert(root.bounds, to: nil).maxX
        for view in views {
            let splitters = (view.accessibilityChildren() ?? []).compactMap {
                $0 as? NSAccessibilityElement
            }
            .filter { $0.accessibilityRole() == .splitter }
            let panes = view.arrangedSubviews
            for (i, splitter) in splitters.enumerated() {
                let name: String?
                let pane: NSView?
                if view === outer && i == 0 {
                    name = A11y.resizeSidebar
                    pane = panes.first
                } else if i + 1 < panes.count,
                    abs(panes[i + 1].convert(panes[i + 1].bounds, to: nil).maxX - right) < 1
                {
                    name = A11y.resizeInspector
                    pane = panes[i + 1]
                } else {
                    name = nil
                    pane = nil
                }
                if let name, splitter.accessibilityLabel() != name {
                    splitter.setAccessibilityLabel(name)
                }
                if let pane {
                    let value = Self.value(width: pane.frame.width)
                    if splitter.accessibilityValueDescription() != value {
                        splitter.setAccessibilityValueDescription(value)
                    }
                }
            }
        }
    }

    /// A grip's value: its pane's width in whole points, "260 points".
    nonisolated static func value(width: CGFloat) -> String {
        "\(Int(width.rounded())) points"
    }

    /// Whether the window's toolbar lays items out over the inspector's column: its last
    /// item on screen ends past the inspector's left edge. Nil while the inspector is closed.
    static func toolbarSpansInspector(in window: NSWindow) -> Bool? {
        guard let root = window.contentView,
            let inspector = dividers(in: root).first(where: { $0.side == .inspector })
        else { return nil }
        let left = inspector.pane.convert(inspector.pane.bounds, to: nil).minX
        let ends = (window.toolbar?.items ?? []).compactMap { item -> CGFloat? in
            guard let view = item.view, view.window === window, view.frame.width > 0 else {
                return nil
            }
            return view.convert(view.bounds, to: nil).maxX
        }
        guard let last = ends.max() else { return nil }
        return last > left + 1
    }

    /// Turn off AppKit's autosave of the split views under `root`: the window model saves
    /// the panes' widths (4.4), and a second record made the sidebar open at an older width.
    static func forgetAutosave(in root: NSView) {
        for view in splitViews(in: root) where view.autosaveName != nil {
            view.autosaveName = nil
        }
    }

    /// Whether a pane drawn `drawn` wide is off the `saved` width by a point or more.
    nonisolated static func differs(drawn: CGFloat, saved: CGFloat) -> Bool {
        abs(drawn - saved) >= 1
    }

    /// The vertical split views under `view`, outermost first.
    static func splitViews(in view: NSView) -> [NSSplitView] {
        var out: [NSSplitView] = []
        if let split = view as? NSSplitView, split.isVertical { out.append(split) }
        for sub in view.subviews { out += splitViews(in: sub) }
        return out
    }

    // MARK: Widths

    /// Which pane a divider sizes.
    enum Side: Hashable, Sendable {
        case sidebar
        case inspector

        /// The default width a double click or View › Reset Pane Widths gives back (4.4).
        var defaultWidth: CGFloat {
            switch self {
            case .sidebar: CGFloat(PaneRule.sidebarDefault)
            case .inspector: CGFloat(PaneRule.inspectorDefault)
            }
        }
    }

    /// A divider: its split view, its index, and the pane it sizes.
    struct Divider {
        let view: NSSplitView
        let index: Int
        let side: Side

        /// The pane the divider sizes.
        var pane: NSView {
            view.arrangedSubviews[side == .sidebar ? index : index + 1]
        }

        /// The divider's left edge, in its split view, that gives the pane `width`.
        func position(for width: CGFloat) -> CGFloat {
            switch side {
            case .sidebar: pane.frame.minX + width
            case .inspector: pane.frame.maxX - width - view.dividerThickness
            }
        }

        /// The divider's frame in its split view: at the sized pane's edge. (A pane beside
        /// it may run under the sized pane, as the content does under a floating sidebar or
        /// inspector, so its edge is not the divider's.)
        var frame: CGRect {
            let t = view.dividerThickness
            let x: CGFloat =
                switch side {
                case .sidebar: pane.frame.maxX
                case .inspector: pane.frame.minX - t
                }
            return CGRect(x: x, y: 0, width: t, height: view.bounds.height)
        }
    }

    /// The sidebar's and the inspector's dividers under `root`, while their panes show.
    static func dividers(in root: NSView) -> [Divider] {
        let views = splitViews(in: root)
        guard let outer = views.first else { return [] }
        let right = root.convert(root.bounds, to: nil).maxX
        var out: [Divider] = []
        for view in views {
            let panes = view.arrangedSubviews
            guard panes.count > 1 else { continue }
            for i in 0..<(panes.count - 1) {
                let side: Side
                if view === outer && i == 0 {
                    side = .sidebar
                } else if abs(panes[i + 1].convert(panes[i + 1].bounds, to: nil).maxX - right) < 1 {
                    side = .inspector
                } else {
                    continue
                }
                let pane = panes[side == .sidebar ? i : i + 1]
                guard !pane.isHidden, pane.frame.width >= 1 else { continue }
                out.append(Divider(view: view, index: i, side: side))
            }
        }
        return out
    }

    /// The drawn widths of the sidebar and the inspector, while they show: what the window
    /// saves (4.4: the saved width is the drawn width).
    static func widths(in root: NSView) -> (sidebar: CGFloat?, inspector: CGFloat?) {
        var sidebar: CGFloat?
        var inspector: CGFloat?
        for divider in dividers(in: root) {
            switch divider.side {
            case .sidebar: sidebar = divider.pane.frame.width
            case .inspector: inspector = divider.pane.frame.width
            }
        }
        return (sidebar, inspector)
    }

    /// How far from a divider a double click still resets it (4.4).
    static let reach: CGFloat = 4

    /// The divider within `reach` of a point in the window, if any.
    static func divider(at point: CGPoint, in root: NSView) -> Divider? {
        dividers(in: root).first { divider in
            let local = divider.view.convert(point, from: nil)
            let frame = divider.frame.insetBy(dx: -reach, dy: 0)
            return frame.contains(local)
        }
    }

    /// Put a divider where its pane is `width` wide, at once. The position is corrected once
    /// by what the first one gave: how a split view counts its divider's thickness differs.
    static func place(_ divider: Divider, width: CGFloat) {
        let position = divider.position(for: width)
        divider.view.setPosition(position, ofDividerAt: divider.index)
        let error = divider.pane.frame.width - width
        guard abs(error) >= 0.5 else { return }
        let sign: CGFloat = divider.side == .sidebar ? -1 : 1
        divider.view.setPosition(position + sign * error, ofDividerAt: divider.index)
    }

    /// Move a divider so its pane is `width` wide: on `smooth` (a glide of its response,
    /// easing out), or at once when motion is reduced.
    static func move(_ divider: Divider, to width: CGFloat, animated: Bool) {
        let from = divider.pane.frame.width
        guard abs(from - width) >= 0.5 else { return }
        guard animated else {
            place(divider, width: width)
            return
        }
        Glide.run(duration: MotionSpring.smooth.response) { t in
            let eased = 1 - pow(1 - t, 3)
            place(divider, width: from + (width - from) * eased)
        }
    }

    /// View › Reset Pane Widths (4.4): every shown pane back to its default width.
    static func resetAll(in root: NSView, animated: Bool) {
        for divider in dividers(in: root) {
            move(divider, to: divider.side.defaultWidth, animated: animated)
        }
    }

    /// A drag that ends within `grip_snap` (8) of the default width glides to it.
    static func snap(in root: NSView, animated: Bool) {
        for divider in dividers(in: root) {
            let width = divider.pane.frame.width
            let target = divider.side.defaultWidth
            if abs(width - target) <= Tokens.Layout.gripSnap, abs(width - target) >= 0.5 {
                move(divider, to: target, animated: animated)
            }
        }
    }

    /// A short glide driven by a timer at 60 Hz that ends with its last step: no timer is
    /// left running.
    @MainActor final class Glide {
        private var timer: Timer?
        private let start = Date()
        private let duration: Double
        private let step: @MainActor (CGFloat) -> Void
        private static var glides: [ObjectIdentifier: Glide] = [:]

        private init(duration: Double, step: @escaping @MainActor (CGFloat) -> Void) {
            self.duration = max(duration, 0.01)
            self.step = step
        }

        static func run(duration: Double, step: @escaping @MainActor (CGFloat) -> Void) {
            let glide = Glide(duration: duration, step: step)
            glides[ObjectIdentifier(glide)] = glide
            let timer = Timer(timeInterval: 1.0 / 60, repeats: true) { _ in
                MainActor.assumeIsolated { glide.tick() }
            }
            glide.timer = timer
            RunLoop.main.add(timer, forMode: .common)
        }

        private func tick() {
            let t = min(1, Date().timeIntervalSince(start) / duration)
            step(CGFloat(t))
            guard t >= 1 else { return }
            timer?.invalidate()
            timer = nil
            Glide.glides[ObjectIdentifier(self)] = nil
        }
    }

    /// The double click on a divider and the snap after a drag (4.4), for one window: a
    /// local monitor of mouse-downs. A double click within `reach` of the sidebar's or the
    /// inspector's divider puts its pane back to the default width (and AppKit's own double
    /// click, which collapses the pane, does not happen); a single press there is a drag,
    /// and once AppKit's drag ends the pane snaps to its default when it ended close to it.
    @MainActor final class DoubleClick {
        private(set) weak var view: NSSplitView?
        private weak var window: NSWindow?
        nonisolated(unsafe) private var monitor: Any?
        private let look: () -> Look?

        init(on view: NSSplitView, look: @escaping () -> Look?) {
            self.view = view
            self.window = view.window
            self.look = look
            monitor = NSEvent.addLocalMonitorForEvents(matching: .leftMouseDown) {
                [weak self] event in
                let click = Click(
                    window: event.window, location: event.locationInWindow,
                    count: event.clickCount)
                let taken = MainActor.assumeIsolated {
                    guard let self, let window = click.window else { return false }
                    return self.mouseDown(in: window, at: click.location, count: click.count)
                }
                return taken ? nil : event
            }
        }

        deinit {
            if let monitor { NSEvent.removeMonitor(monitor) }
        }

        private var animated: Bool { look()?.reducesMotion != true }

        /// What the monitor needs of a mouse-down.
        private struct Click: @unchecked Sendable {
            weak var window: NSWindow?
            var location: CGPoint
            var count: Int
        }

        /// A mouse-down at a point in a window: whether it was taken (a double click on a
        /// divider).
        func mouseDown(in window: NSWindow, at point: CGPoint, count: Int) -> Bool {
            guard window === self.window, let root = window.contentView,
                let divider = PaneGrips.divider(at: point, in: root)
            else { return false }
            if count == 2 {
                PaneGrips.move(divider, to: divider.side.defaultWidth, animated: animated)
                return true
            }
            // AppKit's drag runs in its own loop until the mouse is up; this runs after it.
            let animated = animated
            RunLoop.main.perform(inModes: [.default]) { [weak root] in
                MainActor.assumeIsolated {
                    if let root { PaneGrips.snap(in: root, animated: animated) }
                }
            }
            return false
        }
    }

    // MARK: The hover line

    /// Half the grip's width: a pointer this close to a divider is on its grip (6 pt wide,
    /// centred on the line).
    static let gripHalf: CGFloat = 3

    /// The divider whose grip holds a point in the window, if any.
    static func grip(at point: CGPoint, in root: NSView) -> Divider? {
        dividers(in: root).first { divider in
            let local = divider.view.convert(point, from: nil)
            let line = divider.frame
            let grip = CGRect(
                x: line.midX - gripHalf, y: line.minY, width: gripHalf * 2, height: line.height)
            return grip.contains(local)
        }
    }

    /// The lit line of a divider, in its split view: 2 pt, centred on the divider.
    nonisolated static func lineRect(divider: CGRect) -> CGRect {
        CGRect(x: divider.midX - 1, y: divider.minY, width: 2, height: divider.height)
    }

    /// The grip's hover line (D2-19, ui-spec 4.4): after `grip_dwell_ms` (150) on a
    /// divider's grip, the line is drawn 2 pt in `accent`; it stays while the divider is
    /// dragged and goes when the pointer leaves the grip. An overlay over the window's
    /// content draws it and takes no hits; its tracking area follows the pointer only while
    /// the window is key. One timer waits out the dwell; nothing runs while the pointer
    /// rests.
    @MainActor final class HoverLine {
        private weak var window: NSWindow?
        let overlay: LineView
        private var pending: Timer?
        /// The divider whose line is lit or waiting.
        private(set) var side: Side?
        private(set) var isLit = false
        private let look: () -> Look?

        init(on window: NSWindow, look: @escaping () -> Look?) {
            self.window = window
            self.look = look
            overlay = LineView(frame: window.contentView?.bounds ?? .zero)
            overlay.owner = self
            overlay.autoresizingMask = [.width, .height]
            raise()
        }

        deinit {
            MainActor.assumeIsolated {
                pending?.invalidate()
                overlay.removeFromSuperview()
            }
        }

        /// Keep the overlay over the content's other views.
        func raise() {
            guard let root = window?.contentView else { return }
            if overlay.superview !== root || root.subviews.last !== overlay {
                overlay.removeFromSuperview()
                overlay.frame = root.bounds
                root.addSubview(overlay, positioned: .above, relativeTo: nil)
            }
        }

        /// The pointer moved, in window coordinates.
        func moved(to point: CGPoint) {
            guard let root = window?.contentView else { return }
            let now = PaneGrips.grip(at: point, in: root)?.side
            guard now != side else { return }
            pending?.invalidate()
            pending = nil
            side = now
            isLit = false
            redraw()
            guard now != nil else { return }
            let timer = Timer(
                timeInterval: Double(Tokens.Motion.gripDwellMs) / 1000, repeats: false
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.dwelt() }
            }
            pending = timer
            RunLoop.main.add(timer, forMode: .common)
        }

        /// The pointer left the window's content.
        func left() {
            pending?.invalidate()
            pending = nil
            side = nil
            isLit = false
            redraw()
        }

        /// The dwell passed on the grip: the line lights.
        func dwelt() {
            pending = nil
            guard side != nil else { return }
            isLit = true
            redraw()
        }

        /// A split view laid out (a drag moves the divider): the lit line follows it.
        func splitViewsChanged() {
            if isLit { redraw() }
        }

        private func redraw() {
            var rect: CGRect?
            if isLit, let side, let root = window?.contentView,
                let divider = PaneGrips.dividers(in: root).first(where: { $0.side == side })
            {
                let line = PaneGrips.lineRect(divider: divider.frame)
                rect = overlay.convert(line, from: divider.view)
            }
            if let look = look() { overlay.color = NSColor(look.color(.accent)) }
            overlay.line = rect
        }

        /// The overlay: it draws the lit line, follows the pointer and takes no hits.
        final class LineView: NSView {
            weak var owner: HoverLine?
            var color = NSColor.controlAccentColor
            var line: CGRect? {
                didSet {
                    guard line != oldValue else { return }
                    if let oldValue { setNeedsDisplay(oldValue.insetBy(dx: -1, dy: 0)) }
                    if let line { setNeedsDisplay(line.insetBy(dx: -1, dy: 0)) }
                }
            }
            private var area: NSTrackingArea?

            override func hitTest(_ point: NSPoint) -> NSView? { nil }
            override func isAccessibilityElement() -> Bool { false }
            override var isOpaque: Bool { false }

            override func updateTrackingAreas() {
                super.updateTrackingAreas()
                if let area { removeTrackingArea(area) }
                let next = NSTrackingArea(
                    rect: .zero,
                    options: [
                        .mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect,
                    ],
                    owner: self, userInfo: nil)
                addTrackingArea(next)
                area = next
            }

            override func mouseMoved(with event: NSEvent) {
                owner?.moved(to: event.locationInWindow)
            }

            override func mouseExited(with event: NSEvent) {
                owner?.left()
            }

            override func draw(_ dirtyRect: NSRect) {
                guard let line, line.intersects(dirtyRect) else { return }
                color.setFill()
                line.fill()
            }
        }
    }
}
