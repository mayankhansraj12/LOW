import SwiftUI

/// Lines that never wrap (7.7: a line of code, a table, tool output) and scroll sideways
/// only when they are wider than their box; otherwise no scroll view sits in the column.
struct SidewaysScroll<Content: View>: View {
    @ViewBuilder let content: () -> Content

    var body: some View {
        ViewThatFits(in: .horizontal) {
            content()
            ScrollView(.horizontal) { content() }
        }
    }
}
