import AppKit
import Foundation
import LowModels
import LowUI

// The self-test's `review` case (the design pass, wave D1; `low_view::selftest::Case::
// Review`): the inspector open on Review, its divider moved `reviewMove` to the left and
// back as a drag moves it, review mode turned on and off, `settle_ms`, then two idle
// seconds. It reports the inspector's split item's range (300 to 640 to pass) and how far
// the move took it (the whole 200 pt to pass): `inspector_min`, `inspector_max`,
// `inspector_w` and `inspector_moved`; and `review_open_ms`, Review opened cold on the
// 30-file change set of `ReviewOpenProbe` to its first frame (at most 150, L-05).

extension SelfTest {
    /// How far the case moves the inspector's divider, in points.
    nonisolated static let reviewMove = 200.0

    func reviewCase(_ session: SessionModel) async -> SelfTestCase {
        // First, before anything else of Review has drawn: the cold open.
        let opened = await ReviewOpenProbe.measure()
        model.route = .workspace
        model.setView(.rich, for: session.id)
        model.window.setInspector(true)
        session.inspector.show(.changes)
        try? await Task.sleep(for: .milliseconds(Tokens.Motion.slowMs))
        try? await Task.sleep(for: Self.settle)
        guard let (split, item, index) = Self.inspectorItem(), !item.isCollapsed else {
            return SelfTestCase(name: "review", problem: "the inspector did not open")
        }
        let view = item.viewController.view
        let before = Double(view.frame.width)
        func left() -> CGFloat { view.convert(view.bounds, to: split).minX }
        let start = left()
        split.setPosition(start - CGFloat(Self.reviewMove), ofDividerAt: index)
        try? await Task.sleep(for: .milliseconds(Tokens.Motion.slowMs))
        let moved = Double(view.frame.width) - before
        split.setPosition(start, ofDividerAt: index)
        try? await Task.sleep(for: .milliseconds(Tokens.Motion.slowMs))
        session.inspector.setReviewMode(true)
        try? await Task.sleep(for: .milliseconds(Tokens.Motion.slowMs))
        session.inspector.setReviewMode(false)
        try? await Task.sleep(for: .milliseconds(Tokens.Motion.slowMs))
        try? await Task.sleep(for: .milliseconds(Tokens.Motion.settleMs))
        try? await Task.sleep(for: Self.settle)
        var result = await hold()
        result.reviewOpenMs = opened
        result.inspector = (
            Double(item.minimumThickness), Double(item.maximumThickness),
            Double(view.frame.width), moved
        )
        return result
    }

    /// The inspector's split item in the app's window, with its split view and the index
    /// of the divider before it.
    static func inspectorItem() -> (NSSplitView, NSSplitViewItem, Int)? {
        func controllers(_ view: NSView) -> [NSSplitViewController] {
            var out: [NSSplitViewController] = []
            if let split = view as? NSSplitView,
                let controller = split.delegate as? NSSplitViewController
            {
                out.append(controller)
            }
            for sub in view.subviews { out += controllers(sub) }
            return out
        }
        for window in NSApp.windows where window.isVisible {
            guard let content = window.contentView else { continue }
            for controller in controllers(content) {
                if let i = controller.splitViewItems.firstIndex(where: { $0.behavior == .inspector }
                ),
                    i > 0
                {
                    return (controller.splitView, controller.splitViewItems[i], i - 1)
                }
            }
        }
        return nil
    }
}
