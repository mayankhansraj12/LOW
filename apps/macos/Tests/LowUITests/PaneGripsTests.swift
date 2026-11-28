import AppKit
import Testing

@testable import LowUI

/// The pane grips (8.3): AppKit's splitters, named here, with their pane's width as the
/// value VoiceOver reads ("260 points").
@MainActor
@Suite("Pane grips")
struct PaneGripsTests {
    @Test("the sidebar's grip is named and says the sidebar's width")
    func sidebarGrip() throws {
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 800, height: 400), styleMask: [.titled],
            backing: .buffered, defer: true)
        let split = NSSplitView(frame: NSRect(x: 0, y: 0, width: 800, height: 400))
        split.isVertical = true
        split.addArrangedSubview(NSView(frame: NSRect(x: 0, y: 0, width: 260, height: 400)))
        split.addArrangedSubview(NSView(frame: NSRect(x: 0, y: 0, width: 539, height: 400)))
        window.contentView = split
        split.adjustSubviews()
        split.setPosition(260, ofDividerAt: 0)
        PaneGrips.name(in: split)
        let grip = try #require(
            (split.accessibilityChildren() ?? []).compactMap { $0 as? NSAccessibilityElement }
                .first { $0.accessibilityRole() == .splitter })
        #expect(grip.accessibilityLabel() == A11y.resizeSidebar)
        #expect(grip.accessibilityValueDescription() == "260 points")
        #expect(PaneGrips.value(width: 359.6) == "360 points")
    }
}
