import AppKit

/// The pane grips' names and values (8.3): the dividers of the split views that
/// NavigationSplitView and the inspector make are AppKit's splitters, which SwiftUI gives no
/// name. The sidebar's is the first divider of the outermost split view; the inspector's is
/// the one whose right pane ends at the window's right edge. Each one's value is its pane's
/// width, "260 points": AppKit keeps a splitter's own value (the divider's position) and
/// lets its value description be set, which is what VoiceOver reads.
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

    /// The vertical split views under `view`, outermost first.
    static func splitViews(in view: NSView) -> [NSSplitView] {
        var out: [NSSplitView] = []
        if let split = view as? NSSplitView, split.isVertical { out.append(split) }
        for sub in view.subviews { out += splitViews(in: sub) }
        return out
    }
}
