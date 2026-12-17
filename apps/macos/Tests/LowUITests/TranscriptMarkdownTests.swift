import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// Markdown blocks render to the expected segments (12.4, M3): prose merged so a selection
/// can span it, lists and quotes on their own, code coloured by class, tables as grids.
@MainActor
@Suite("Markdown blocks render to segments (5.19, 5.22)")
struct TranscriptMarkdownTests {
    let look = Look()
    var renderer: MarkdownRenderer { MarkdownRenderer(look: look) }

    /// Each run's text, font and colour.
    struct Run: Equatable {
        var text: String
        var font: Font?
        var color: Color?
    }

    func runs(_ text: AttributedString) -> [Run] {
        text.runs.map { run in
            Run(
                text: String(text.characters[run.range]), font: run.font,
                color: run.foregroundColor)
        }
    }

    /// A cell's blocks as the fixture's attach reply has them.
    func blocks(_ name: String, session: SessionID, cell: Int, window: Int = 200) throws
        -> [Block]
    {
        let replay = try TranscriptReplay(name, id: session, window: window, through: 0)
        return try #require(replay.transcript.cell(at: cell)).blocks
    }

    @Test("a paragraph, a list and a paragraph: three segments, 10 apart")
    func basicReply() throws {
        let blocks = try blocks("chat_basic", session: TranscriptReplay.basic, cell: 1)
        let segments = renderer.segments(blocks)
        guard segments.count == 3, case .prose(let first) = segments[0],
            case .list(let items) = segments[1], case .prose(let last) = segments[2]
        else {
            Issue.record("expected prose, list, prose: \(segments)")
            return
        }
        #expect(!first.startsWithHeading && !first.endsWithHeading)
        let firstRuns = runs(first.text)
        #expect(
            firstRuns.map(\.text) == [
                "parsekit",
                " is a small parser combinator library for Rust. It builds parsers out of functions:",
            ])
        #expect(firstRuns[0].font == look.font(.code))
        #expect(firstRuns[0].color == look.color(.code))
        #expect(first.text.runs.first?.backgroundColor == look.color(.surface))
        #expect(firstRuns[1].font == look.font(.body))
        #expect(firstRuns[1].color == look.color(.assistant))
        #expect(items.map(\.marker) == ["•", "•"])
        #expect(items.map(\.depth) == [0, 0])
        #expect(String(items[0].text.characters) == "primitives such as tag, digit1 and alpha1")
        let bold = runs(items[0].text)[0]
        #expect(bold.text == "primitives")
        #expect(bold.font == look.font(.body, weight: .semibold))
        #expect(bold.color == look.color(.textStrong))
        #expect(String(last.text.characters).hasPrefix("Each parser takes &str"))
        #expect(renderer.gap(after: segments[0], before: segments[1]) == 10)
        #expect(renderer.gap(after: segments[1], before: segments[2]) == 10)
    }

    @Test("a heading, a nested list, highlighted code, a quote, a rule, a link and a strike")
    func toolsReply() throws {
        let replay = try TranscriptReplay("chat_tools_approval", id: TranscriptReplay.tools)
        let blocks = try #require(replay.transcript.cell(at: 9)).blocks
        let segments = renderer.segments(blocks)
        guard segments.count == 6, case .prose(let heading) = segments[0],
            case .list(let items) = segments[1], case .code(let code) = segments[2],
            case .quote(let quote) = segments[3], case .rule = segments[4],
            case .prose(let last) = segments[5]
        else {
            Issue.record("expected heading, list, code, quote, rule, prose: \(segments)")
            return
        }
        // `###` is drawn in body_strong and text_strong, with 6 below it.
        #expect(heading.startsWithHeading && heading.endsWithHeading)
        #expect(
            runs(heading.text) == [
                Run(
                    text: "What changed", font: look.font(.bodyStrong),
                    color: look.color(.textStrong))
            ])
        #expect(renderer.gap(after: segments[0], before: segments[1]) == 6)
        #expect(items.map { "\($0.depth)\($0.marker)" } == ["01.", "02.", "1•"])

        #expect(code.lang == "rust")
        #expect(code.lines == 3)
        #expect(code.colored)
        #expect(code.source.hasPrefix("// leading zeros are fine now\nlet (rest, n)"))
        let colours = Dictionary(
            runs(code.text).map { ($0.text, $0.color) }, uniquingKeysWith: { first, _ in first })
        #expect(colours["// leading zeros are fine now"] == look.color(.thinking))
        #expect(colours["let"] == look.color(.accent))
        #expect(colours["str"] == look.color(.tool))
        #expect(colours["number"] == look.color(.user))
        #expect(colours["\"007\""] == look.color(.success))
        #expect(colours["7"] == look.color(.warning))
        #expect(colours[")?;"] == look.color(.textMuted))
        #expect(colours[" (rest, n): (&"] == look.color(.code))
        #expect(
            runs(code.text).allSatisfy {
                $0.font == look.font(.code)
                    || ($0.color == look.color(.thinking)
                        && $0.font == look.font(.code).italic())
            })

        // The quote: italic text_muted; its bold word in text_strong.
        let quoteRuns = runs(quote)
        #expect(
            quoteRuns.map(\.text) == [
                "I did ", "not", " commit: you want to review the change first.",
            ])
        #expect(quoteRuns[0].font == look.font(.body).italic())
        #expect(quoteRuns[0].color == look.color(.textMuted))
        #expect(quoteRuns[1].font == look.font(.body, weight: .semibold).italic())
        #expect(quoteRuns[1].color == look.color(.textStrong))
        #expect(renderer.gap(after: segments[3], before: segments[4]) == 12)
        #expect(renderer.gap(after: segments[4], before: segments[5]) == 12)

        // The link opens its address and is drawn in accent; the strike has its line.
        let link = try #require(last.text.runs.first { $0.link != nil })
        #expect(link.link == URL(string: "https://docs.rs/parsekit"))
        #expect(link.foregroundColor == look.color(.accent))
        #expect(String(last.text.characters[link.range]) == "the parsekit docs")
        let strike = try #require(last.text.runs.first { $0.strikethroughStyle != nil })
        #expect(String(last.text.characters[strike.range]) == "leading-zero check")
        #expect(strike.strikethroughStyle == .single)
    }

    @Test("a link to a path with spaces, brackets or accents is still a link, decoded once")
    func fileLinks() throws {
        let hrefs = [
            "out dir/my clip.mp4", "out%20dir/my%20clip.mp4", "renders/[final] café.mp4",
            "/tmp/100% done.txt", "low:file:out%20dir/my%20clip.mp4",
        ]
        for href in hrefs {
            let text = renderer.inline(
                [Span("the clip", .link, href: href)], role: .body, color: .text)
            let url = try #require(text.runs.first?.link, "\(href)")
            #expect(text.runs.first?.foregroundColor == look.color(.accent))
            if href.hasPrefix("low:") {
                #expect(url.absoluteString == href)
            } else {
                // What the transcript reads back as the file's path.
                #expect(TranscriptModel.filePath(of: url) == href.removingPercentEncoding ?? href)
            }
        }
    }

    @Test("table rows become one grid; the header row in body_strong")
    func table() throws {
        let blocks = try blocks("paging", session: TranscriptReplay.paged, cell: 9, window: 3)
        let segments = renderer.segments(blocks)
        guard segments.count == 2, case .table(let table) = segments[1] else {
            Issue.record("expected prose, table: \(segments)")
            return
        }
        #expect(table.rows.map(\.header) == [true, false, false])
        #expect(
            table.rows.map { $0.cells.map { String($0.characters) } } == [
                ["input", "time per run"], ["1 KB", "2.07 µs"], ["1 MB", "2.30 ms"],
            ])
        #expect(runs(table.rows[0].cells[0])[0].font == look.font(.bodyStrong))
        #expect(runs(table.rows[2].cells[1])[0].font == look.font(.body, weight: .semibold))
    }

    @Test("code is coloured only when complete, at most 400 lines, and not in low-memory mode")
    func colouring() {
        let classes = Block(.code(lang: "rust"), [Span("let", c: .keyword), Span(" x = 1;")])
        /// Whether the message's code block is coloured.
        func colored(_ blocks: [Block], streaming: Bool = false, look: Look = Look()) -> Bool {
            let segments = MarkdownRenderer(look: look).segments(blocks, streaming: streaming)
            for case .code(let code) in segments { return code.colored }
            return false
        }
        #expect(colored([classes]))
        #expect(!colored([classes], streaming: true))
        #expect(colored([classes, Block(.paragraph, [Span("after")])], streaming: true))
        #expect(!colored([classes], look: Look(lowMemory: true)))
        let long = Block(
            .code(lang: "rust"),
            [Span("let", c: .keyword)] + (0..<400).map { _ in Span("\nx") })
        #expect(!colored([long]))
        #expect(!colored([Block(.code(lang: ""), [Span("plain")])]))
        for tok in Tok.allCases where tok != .unknown {
            let name = try! #require(Tokens.syntax[tok.rawValue])
            #expect(MarkdownRenderer.role(tok).rawValue == name)
        }
        #expect(MarkdownRenderer.role(nil) == .code)
    }

    @Test("paragraphs merge into one text, 10 apart; a long run is cut at a paragraph")
    func merging() throws {
        let blocks = ["a", "b", "c"].map { Block(.paragraph, [Span($0)]) }
        let segments = renderer.segments(blocks)
        guard segments.count == 1, case .prose(let prose) = segments[0] else {
            Issue.record("one prose segment")
            return
        }
        #expect(String(prose.text.characters) == "a\n\nb\n\nc")
        // The empty line between paragraphs is set in a small size, so the next one
        // starts 10 below the line box of the last: as texts in line boxes 10 apart do.
        let half = MarkdownRenderer.halfLeading(look)
        let merged = rendered(Text(prose.text).lowFont(.body).padding(.vertical, half))
        let apart = rendered(
            VStack(spacing: 10) {
                ForEach(["a", "b", "c"], id: \.self) {
                    Text($0).lowFont(.body).padding(.vertical, half)
                }
            })
        #expect(abs(merged - apart) <= 1.5, "merged \(merged), apart \(apart)")
        #expect(abs(apart - (3 * look.size.bodyLine + 20)) <= 1.5)

        let long = (0..<4).map { _ in
            Block(.paragraph, [Span(String(repeating: "x", count: 1500))])
        }
        #expect(renderer.segments(long).count == 2)
        let mixed = [
            Block(.paragraph, [Span("p")]), Block(.heading(level: 2), [Span("H")]),
            Block(.paragraph, [Span("q")]),
        ]
        guard case .prose(let withHeading) = try #require(renderer.segments(mixed).first) else {
            Issue.record("prose")
            return
        }
        #expect(runs(withHeading.text).first { $0.text == "H" }?.font == look.font(.subheading))
    }

    private func rendered(_ view: some View) -> CGFloat {
        ImageRenderer(content: view.fixedSize()).cgImage.map { CGFloat($0.height) } ?? 0
    }

    @Test("the first 24 lines of a long code block")
    func head() {
        var text = AttributedString((1...50).map(String.init).joined(separator: "\n"))
        text.font = look.font(.code)
        let head = MarkdownRenderer.head(text, lines: 24)
        #expect(String(head.characters).split(separator: "\n").count == 24)
        #expect(String(head.characters).hasSuffix("24"))
    }
}
