import Foundation
import LowClient
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// The highlighter's shared vectors (`tests/fixtures/ui/highlight.json`): the host classes
/// code with `low_view::highlight` and sends each token as a `Span` with `c`; the app
/// colours each class by its `[syntax]` role (ui-spec 3.3, 5.22). The Rust tests check the
/// same vectors against the lexer and the bridge.
@MainActor
@Suite("Highlighted code from the shared vectors (3.3, 5.22)")
struct HighlightVectorsTests {
    struct Vectors: Decodable {
        struct Case: Decodable {
            var lang: String
            var code: String
            /// `[text, class]` pairs.
            var tokens: [[String]]
        }

        var cases: [Case]
    }

    private func vectors() throws -> Vectors {
        let url = Fixture.directory.deletingLastPathComponent()
            .appendingPathComponent("ui/highlight.json")
        return try JSONDecoder().decode(Vectors.self, from: Data(contentsOf: url))
    }

    /// A case's tokens as the host sends them: plain spans have no `c`.
    private func spans(_ c: Vectors.Case) throws -> [Span] {
        try c.tokens.map { pair in
            #expect(pair.count == 2)
            let name = pair[1]
            if name == "plain" { return Span(pair[0]) }
            let tok = try #require(Tok(rawValue: name), "\(name) is a wire class")
            return Span(pair[0], c: tok)
        }
    }

    @Test("every class in the vectors is a wire class with a [syntax] role")
    func classesAreKnown() throws {
        let v = try vectors()
        #expect(v.cases.count >= 14)
        var seen = Set<String>()
        for c in v.cases {
            #expect(c.tokens.map { $0[0] }.joined() == c.code, "\(c.lang): the tokens cover it")
            for pair in c.tokens { seen.insert(pair[1]) }
        }
        #expect(
            seen == ["plain", "keyword", "string", "number", "type", "func", "comment", "punct"])
        for name in seen where name != "plain" {
            let tok = try #require(Tok(rawValue: name))
            #expect(tok != .unknown)
            #expect(MarkdownRenderer.role(tok).rawValue == Tokens.syntax[name])
        }
    }

    @Test("each token is drawn in its class's colour, comments in italic")
    func tokensAreColoured() throws {
        let look = Look()
        let renderer = MarkdownRenderer(look: look)
        for c in try vectors().cases {
            let block = Block(.code(lang: c.lang), try spans(c))
            guard case .code(let code) = renderer.segments([block]).first else {
                Issue.record("\(c.lang): a code segment")
                continue
            }
            #expect(code.source == c.code)
            let classed = c.tokens.contains { $0[1] != "plain" }
            #expect(code.colored == classed, "\(c.lang): coloured when classed")
            let runs = code.text.runs.map { run in
                (String(code.text.characters[run.range]), run.foregroundColor, run.font)
            }
            // Neighbouring tokens of one colour may share a run: compare character by
            // character.
            var expected: [(Color?, Font?)] = []
            for pair in c.tokens {
                let tok = pair[1] == "plain" ? nil : Tok(rawValue: pair[1])
                let font = tok == .comment ? look.font(.code).italic() : look.font(.code)
                let colour = look.color(MarkdownRenderer.role(tok))
                expected += Array(repeating: (colour, font), count: pair[0].count)
            }
            var got: [(Color?, Font?)] = []
            for (text, colour, font) in runs {
                got += Array(repeating: (colour, font), count: text.count)
            }
            #expect(got.count == expected.count, "\(c.lang)")
            for (i, (g, e)) in zip(got, expected).enumerated() {
                #expect(g.0 == e.0 && g.1 == e.1, "\(c.lang): character \(i)")
            }
        }
    }
}
