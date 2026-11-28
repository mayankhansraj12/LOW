import Foundation
import LowModels
import LowProtocol
import Testing

@Suite("A message's blocks as plain text")
struct MarkdownTextTests {
    @Test("list markers, indents and table columns are kept")
    func plain() {
        let blocks = [
            Block(.heading(level: 3), [Span("What changed")]),
            Block(.item(depth: 0, marker: "1."), [Span("number", .code), Span(" parses 007")]),
            Block(.item(depth: 1, marker: "•"), [Span("including "), Span("this", .bold)]),
            Block(.code(lang: "rust"), [Span("let n = 7;")]),
            Block(.rule),
            Block(.row(header: true, cells: [[Span("input")], [Span("time")]])),
            Block(.row(header: false, cells: [[Span("1 KB")], [Span("2.07 µs")]])),
            Block(.quote, [Span("Not committed.")]),
        ]
        #expect(
            MarkdownText.plain(blocks)
                == """
                What changed
                1. number parses 007
                  • including this
                let n = 7;
                —
                input | time
                1 KB | 2.07 µs
                Not committed.
                """)
    }
}
