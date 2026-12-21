import AppKit
import Testing

/// Where the UI tests put their windows. A local run shows nothing and takes no focus: the
/// test process stays in the background (no Dock icon, never the active app), and every
/// window a test makes (`TestWindow`) is never ordered in, so it lays out and draws into a
/// buffer only.
///
/// `LOW_UI_TESTS=1` opts into real windows: made where the test asks and ordered in when the
/// test asks, as the app's own are. CI sets it. The few tests that need a window on screen
/// run only then (`.shownWindow`).
enum OffScreen {
    /// `LOW_UI_TESTS=1`: windows may show on screen.
    static let shown = ProcessInfo.processInfo.environment["LOW_UI_TESTS"] == "1"

    /// Keep the test process a background one, before its first window. Without a bundle
    /// AppKit starts it so already; this holds it there whatever a view under test does.
    @MainActor static func prepare() {
        guard !shown, !prepared else { return }
        prepared = true
        NSApplication.shared.setActivationPolicy(.prohibited)
    }

    @MainActor private static var prepared = false
}

extension Trait where Self == ConditionTrait {
    /// A test that needs its window on screen (drawn by the window server, or a toolbar
    /// laid out by it): it runs with `LOW_UI_TESTS=1` only.
    static var shownWindow: Self {
        .enabled(
            if: OffScreen.shown,
            "puts a window on screen: runs with LOW_UI_TESTS=1 (CI sets it)")
    }
}

/// The window every UI test hosts its views in. Without `LOW_UI_TESTS=1` every request to
/// order it in (front, key, visible) is dropped, whoever makes it: the test or the view under
/// test. Its frame stays where the test puts it: a window moved off the screens has no
/// screen, and the scroll views in it then do not scroll as they do in the app. With
/// `LOW_UI_TESTS=1` it is a plain `NSWindow`.
@MainActor
final class TestWindow: NSWindow {
    override init(
        contentRect: NSRect, styleMask style: NSWindow.StyleMask,
        backing backingStoreType: NSWindow.BackingStoreType, defer flag: Bool
    ) {
        OffScreen.prepare()
        super.init(
            contentRect: contentRect, styleMask: style, backing: backingStoreType, defer: flag)
    }

    override func orderFront(_ sender: Any?) {
        if OffScreen.shown { super.orderFront(sender) }
    }

    override func orderFrontRegardless() {
        if OffScreen.shown { super.orderFrontRegardless() }
    }

    override func orderBack(_ sender: Any?) {
        if OffScreen.shown { super.orderBack(sender) }
    }

    override func makeKeyAndOrderFront(_ sender: Any?) {
        if OffScreen.shown { super.makeKeyAndOrderFront(sender) }
    }

    override func order(_ place: NSWindow.OrderingMode, relativeTo otherWin: Int) {
        if OffScreen.shown || place == .out { super.order(place, relativeTo: otherWin) }
    }

    override func setIsVisible(_ flag: Bool) {
        if OffScreen.shown || !flag { super.setIsVisible(flag) }
    }
}
