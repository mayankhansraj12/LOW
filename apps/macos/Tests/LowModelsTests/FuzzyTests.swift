import Foundation
import LowClient
import LowModels
import Testing

@Suite("The fuzzy scorer")
struct FuzzyTests {
    struct Vectors: Decodable {
        struct Order: Decodable {
            var query: String
            var candidates: [String]
            var expected: [String]
        }

        struct Position: Decodable {
            var query: String
            var candidate: String
            var positions: [Int]
        }

        struct Score: Decodable {
            var query: String
            var candidate: String
            var score: Int?
        }

        var order: [Order]
        var positions: [Position]
        var scores: [Score]
    }

    /// `tests/fixtures/ui/fuzzy.json`, beside the bridge fixtures: the vectors the egui app
    /// passes too.
    private func vectors() throws -> Vectors {
        let url = Fixture.directory.deletingLastPathComponent()
            .appendingPathComponent("ui/fuzzy.json")
        return try JSONDecoder().decode(Vectors.self, from: Data(contentsOf: url))
    }

    @Test("the shared vectors rank, place and score as the file says")
    func sharedVectors() throws {
        let v = try vectors()
        #expect(v.order.count >= 10)
        for vector in v.order {
            let ranked = Fuzzy.rank(vector.query, vector.candidates) { $0 }.map(\.item)
            #expect(ranked == vector.expected, "order for \(vector.query)")
        }
        for vector in v.positions {
            let match = Fuzzy.match(vector.query, in: vector.candidate)
            #expect(match?.positions == vector.positions, "\(vector.query) in \(vector.candidate)")
        }
        for vector in v.scores {
            let match = Fuzzy.match(vector.query, in: vector.candidate)
            #expect(match?.score == vector.score, "\(vector.query) in \(vector.candidate)")
        }
    }

    @Test("positions are the matched characters, in order, of the query's length")
    func positionsSpellTheQuery() {
        let titles = [
            "Compact the conversation", "Show or hide the inspector", "src/lexer.rs",
            "Next session that needs you", "Speed up zsh completion",
        ]
        for query in ["co", "the", "lx", "sn", "zc", "e"] {
            for title in titles {
                guard let match = Fuzzy.match(query, in: title) else { continue }
                let scalars = Array(title.lowercased().unicodeScalars)
                let spelled = String(String.UnicodeScalarView(match.positions.map { scalars[$0] }))
                #expect(match.positions.count == query.unicodeScalars.count)
                #expect(match.positions == match.positions.sorted())
                #expect(spelled == query)
            }
        }
    }

    @Test("a longer query never matches where its prefix does not")
    func prefixClosed() {
        for title in ["Copy the resume command", "Toggle compact density", "/compact"] {
            var matched = true
            for end in 1..."compactx".count {
                let query = String("compactx".prefix(end))
                let now = Fuzzy.match(query, in: title) != nil
                #expect(matched || !now, "\(query) in \(title)")
                matched = now
            }
        }
    }
}
