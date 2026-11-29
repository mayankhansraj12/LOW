import Foundation
import LowClient
import LowProtocol
import Testing

@testable import LowModels

/// The chat's token words (ui-spec 7.9): input, output and cached, never read or wrote,
/// against the cases `low_view::format` checks too (`turn_words`, `speeds` and
/// `token_facts` in `tests/fixtures/ui/usage-format.json`).
@Suite("Turn and token words")
struct TurnWordsTests {
    struct Words: Decodable {
        struct Turn: Decodable {
            var `case`: String
            var stats: TurnStats
            var summary: String
            var tokens: String
            var foot: String
            var status: String
        }
        struct Speeds: Decodable {
            var inputTps: Double?
            var outputTps: Double?
            var line: String?
            var facts: [[String]]

            enum CodingKeys: String, CodingKey {
                case line, facts
                case inputTps = "input_tps"
                case outputTps = "output_tps"
            }
        }
        struct Tokens: Decodable {
            var usage: Usage
            var rows: [[String]]
        }
        var turnWords: [Turn]
        var speeds: [Speeds]
        var tokenFacts: [Tokens]

        enum CodingKeys: String, CodingKey {
            case speeds
            case turnWords = "turn_words"
            case tokenFacts = "token_facts"
        }
    }

    static func words() throws -> Words {
        let url = UsageFormatTests.ui.appendingPathComponent("usage-format.json")
        return try JSONDecoder().decode(Words.self, from: Data(contentsOf: url))
    }

    @Test("a turn's summary, tokens, foot and idle status line read as the fixture says")
    func turnWords() throws {
        let cases = try Self.words().turnWords
        #expect(cases.count == 4)
        for c in cases {
            #expect(StatusFormat.turnSummary(c.stats) == c.summary, "\(c.case)")
            #expect(StatusFormat.turnTokens(c.stats) == c.tokens, "\(c.case)")
            #expect(StatusFormat.turnFoot(c.stats) == c.foot, "\(c.case)")
            #expect(ChatStatusLine.of(.done(c.stats), elapsed: 0).detail == c.status, "\(c.case)")
        }
    }

    @Test("a local model's speeds on the status line, the Model tab and the model cards")
    @MainActor func speeds() throws {
        let cases = try Self.words().speeds
        #expect(cases.count == 3)
        for c in cases {
            #expect(StatusFormat.speeds(input: c.inputTps, output: c.outputTps) == c.line)
            let facts = StatusFormat.speedFacts(input: c.inputTps, output: c.outputTps)
            #expect(facts.map { [$0.label, $0.value] } == c.facts)
            // The status line's right side and the Model tab use the same words.
            var status = Status(model: "local/granite-4.2-3b")
            status.billing = .local
            status.stats.lastReadTps = c.inputTps
            status.stats.lastGenTps = c.outputTps
            let id: SessionID = "20261129-0915-k3f9aq"
            let line = StatusModel(session: id, client: FakeHost(), env: .testing())
            line.reset(SessionState(id: id, cwd: "/p", totalCells: 0, cells: [], status: status))
            #expect(line.rates == c.line)
            let model = ModelFacts(status: status, session: id, cwd: "")
            #expect(model.speeds == c.facts.map { $0.joined(separator: " ") })
        }
    }

    @Test("the Model tab's token rows read as the fixture says, after Turns and Requests")
    func tokenFacts() throws {
        let cases = try Self.words().tokenFacts
        #expect(cases.count == 2)
        for c in cases {
            #expect(StatusFormat.tokenFacts(c.usage).map { [$0.label, $0.value] } == c.rows)
            var status = Status(model: "anthropic/claude-opus-5-5")
            status.stats.usage = c.usage
            let facts = ModelFacts(status: status, session: "20261129-0915-k3f9aq", cwd: "")
            let labels = facts.session.map(\.label)
            #expect(Array(labels.prefix(2)) == ["Turns", "Requests"])
            #expect(
                Array(facts.session.dropFirst(2).prefix(c.rows.count)).map { [$0.label, $0.value] }
                    == c.rows)
            #expect(labels.dropFirst(2 + c.rows.count).first == "Time reading")
        }
    }
}
