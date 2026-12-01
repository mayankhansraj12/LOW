import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The command menu's words and checks, against `tests/fixtures/ui/slash.json`: the vectors
/// the terminal and the egui app pass too.
@MainActor
@Suite("The command menu: shared words, ranking and whether a command is known")
struct SlashMenuTests {
    struct Vectors: Decodable {
        struct Words: Decodable {
            var noMatch: String
            var keys: String
            var unknownHint: String
            var unknownNote: String

            enum CodingKeys: String, CodingKey {
                case noMatch = "no_match"
                case keys
                case unknownHint = "unknown_hint"
                case unknownNote = "unknown_note"
            }
        }

        struct Rank: Decodable {
            var query: String
            var expected: [String]
        }

        struct Check: Decodable {
            var line: String
            var user: [String]
            var expected: String
        }

        struct Enter: Decodable {
            var typed: String
            var name: String
            var expected: Bool
        }

        var words: Words
        var builtin: [String]
        var commands: [String]
        var rank: [Rank]
        var validity: [Check]
        var runsOnEnter: [Enter]

        enum CodingKeys: String, CodingKey {
            case words, builtin, commands, rank, validity
            case runsOnEnter = "runs_on_enter"
        }
    }

    private func vectors() throws -> Vectors {
        let url = Fixture.directory.deletingLastPathComponent()
            .appendingPathComponent("ui/slash.json")
        return try JSONDecoder().decode(Vectors.self, from: Data(contentsOf: url))
    }

    @Test("the words and the names the host knows are the shared ones")
    func words() throws {
        let v = try vectors()
        #expect(v.words.noMatch == ComposerCommands.noMatch)
        #expect(v.words.noMatch == ComposerCompletionKind.commands.emptyText)
        #expect(v.words.keys == ComposerCommands.keys)
        #expect(v.words.unknownHint == ComposerCommands.unknownHint("/xyz"))
        #expect(v.words.unknownNote == ComposerCommands.unknownNote("/xyz"))
        #expect(v.builtin == ComposerCommands.builtin)
        // The host lists the same commands, in the same order.
        let listed = try DockTestKit.hello().commands.map(\.name).filter { $0.hasPrefix("/") }
        #expect(listed == v.commands)
    }

    @Test("commands rank by prefix, then by the letters in order")
    func ranking() throws {
        let v = try vectors()
        let commands = v.commands.map { CommandInfo(name: $0, about: "") }
        for r in v.rank {
            #expect(
                ComposerCompletion.commands(commands, matching: r.query).map(\.name) == r.expected,
                "\(r.query)")
        }
    }

    @Test("a typed command is known, still being typed, or unknown")
    func validity() throws {
        let v = try vectors()
        for c in v.validity {
            let commands = (v.commands + c.user).map { CommandInfo(name: $0, about: "") }
            let got: String =
                switch ComposerCommands.validity(c.line, commands: commands) {
                case nil: "none"
                case .known?: "known"
                case .partial?: "partial"
                case .unknown?: "unknown"
                }
            #expect(got == c.expected, "\(c.line)")
        }
        for e in v.runsOnEnter {
            #expect(ComposerCommands.runsOnEnter(typed: e.typed, name: e.name) == e.expected)
        }
    }

    @Test("the composer knows its draft's command and where it is")
    func composerValidity() throws {
        let composer = try DockTestKit.composer()
        DockTestKit.type("/compact now", into: composer)
        #expect(composer.commandValidity == .known)
        #expect(composer.commandRange == NSRange(location: 0, length: 8))
        DockTestKit.type("/xyz", into: composer)
        #expect(composer.commandValidity == .unknown)
        DockTestKit.type("hello", into: composer)
        #expect(composer.commandValidity == nil && composer.commandRange == nil)
    }
}
