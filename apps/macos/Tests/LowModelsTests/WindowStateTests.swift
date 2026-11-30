import Foundation
import LowModels
import Testing

/// The window state of the design pass: the Review prefs are kept with it, and a window
/// that opens narrow follows the pane rule from its first frame (bug 3).
@MainActor
@Suite("Window state")
struct WindowStateTests {
    @Test("a window opened at 800 with both panes saved shows one")
    func opensNarrowWithOnePane() {
        let defaults = MemoryDefaults()
        let wide = WindowModel(defaults: defaults, width: 1400)
        wide.setInspector(true)
        #expect(wide.sidebarOpen && wide.inspectorOpen)
        let narrow = WindowModel(defaults: defaults, width: 800)
        #expect(narrow.width == 800)
        #expect(!(narrow.sidebarOpen && narrow.inspectorOpen))
        #expect(narrow.sidebarOpen || narrow.inspectorOpen)
    }

    @Test("the Review prefs are saved and restored")
    func reviewPrefs() throws {
        let defaults = MemoryDefaults()
        let window = WindowModel(defaults: defaults)
        #expect(window.review == ReviewPrefs())
        window.setReview(ReviewPrefs(wrap: false, split: .split))
        #expect(WindowModel(defaults: defaults).review == ReviewPrefs(wrap: false, split: .split))
        // A state saved before the prefs existed reads with their defaults.
        let old = try JSONDecoder().decode(
            WindowState.self, from: Data(#"{"route":"models"}"#.utf8))
        #expect(old.review == ReviewPrefs() && old.route == "models")
    }
}
