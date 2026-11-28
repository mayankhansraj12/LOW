import AppKit

/// The pane grips' names (8.3): the dividers of the split views that NavigationSplitView and
/// the inspector make are AppKit's splitters, which SwiftUI gives no name. The sidebar's is
/// the first divider of the outermost split view; the inspector's is the one whose right
/// pane ends at the window's right edge.
@MainActor enum PaneGrips {
    /// Name the splitters under `root`. AppKit keeps each splitter's element while its
    /// divider exists, so this runs again when the split views change.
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
                if view === outer && i == 0 {
                    name = A11y.resizeSidebar
                } else if i + 1 < panes.count,
                    abs(panes[i + 1].convert(panes[i + 1].bounds, to: nil).maxX - right) < 1
                {
                    name = A11y.resizeInspector
                } else {
                    name = nil
                }
                if let name, splitter.accessibilityLabel() != name {
                    splitter.setAccessibilityLabel(name)
                }
            }
        }
    }

    /// The vertical split views under `view`, outermost first.
    static func splitViews(in view: NSView) -> [NSSplitView] {
        var out: [NSSplitView] = []
        if let split = view as? NSSplitView, split.isVertical { out.append(split) }
        for sub in view.subviews { out += splitViews(in: sub) }
        return out
    }
}
