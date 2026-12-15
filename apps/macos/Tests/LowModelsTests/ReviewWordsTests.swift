import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The design pass's Review words and layout: `summariesShort` and `fractions` of
/// `review-message.json`, and `review-labels.json`, which `low_view::app::review`'s tests
/// also read.
@Suite("Review words and layout of the design pass")
struct ReviewWordsTests {
    static func fixture<T: Decodable>(_ name: String, as: T.Type) throws -> T {
        let url = Fixture.directory.deletingLastPathComponent().appendingPathComponent("ui/\(name)")
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return try decoder.decode(T.self, from: Data(contentsOf: url))
    }

    struct Message: Decodable {
        struct Short: Decodable {
            var kept: Int
            var hunks: Int?
            var files: Int
            var text: String
        }
        struct Fraction: Decodable {
            var kept: Int
            var hunks: Int
            var text: String
        }
        var summariesShort: [Short]
        var fractions: [Fraction]
    }

    struct Labels: Decodable {
        struct Label: Decodable {
            var name: String
            var context: String
            var body: [String]
            var line: Int
            var label: String
        }
        struct Row: Decodable {
            var path: String
            var name: String
            var folder: String
        }
        struct Kind: Decodable {
            var created: Bool
            var deleted: Bool
            var binary: Bool
            var word: String
            var revert: String
        }
        struct Width: Decodable {
            var width: Double
            var `class`: String
            var trackMax: Double
            var trims: Bool
            var fileActions: Bool
            var codeCols: Int
        }
        struct Cols: Decodable {
            var width: Double
            var digits: Int
            var numbers: Int
            var cols: Int
        }
        struct Mode: Decodable {
            var width: Double
            var rail: Bool
            var split: Bool
        }
        var labels: [Label]
        var indexRows: [Row]
        var kinds: [Kind]
        var widths: [Width]
        var codeCols: [Cols]
        var reviewMode: [Mode]
    }

    /// `review-labels.json`'s parts of plan-windows-shell 2.4.
    struct Commands: Decodable {
        struct File: Decodable {
            var edits: Int
            var commands: Int
            var unkept: Int?
            var created: Bool?
            var deleted: Bool?
            var binary: Bool?
            var tag: String?
            var words: String
            var line: String?
            var canRevert: Bool
        }
        struct Notes: Decodable {
            var notes: [String]
            var files: Bool
            var shown: [String]
        }
        var commands: [File]
        var rewindNotes: [Notes]
    }

    @Test("the short summary and fractions are the fixture's")
    func short() throws {
        let doc = try Self.fixture("review-message.json", as: Message.self)
        for c in doc.summariesShort {
            #expect(
                ReviewWords.summaryShort(kept: c.kept, hunks: c.hunks, files: c.files) == c.text)
        }
        for c in doc.fractions {
            #expect(ReviewWords.fraction(kept: c.kept, hunks: c.hunks) == c.text)
        }
    }

    @Test("labels, index rows, kinds and widths are the fixture's")
    func labels() throws {
        let doc = try Self.fixture("review-labels.json", as: Labels.self)
        for c in doc.labels {
            #expect(
                ReviewWords.hunkLabel(context: c.context, body: c.body, line: c.line) == c.label,
                "\(c.name)")
        }
        for r in doc.indexRows {
            let (name, folder) = ReviewWords.indexRow(r.path)
            #expect(name == r.name && folder == r.folder, "\(r.path)")
        }
        for k in doc.kinds {
            let f = ChangedFile(
                path: "a", created: k.created, added: 0, removed: 0, deleted: k.deleted,
                binary: k.binary)
            #expect(FileKind.of(f).word == k.word)
            #expect(ReviewWords.revertLabel(f) == k.revert)
        }
        for w in doc.widths {
            let c = ReviewWidth.of(w.width)
            #expect("\(c)" == w.class, "\(w.width)")
            #expect(c.trackMax == w.trackMax)
            #expect(ReviewLayout.trims(at: w.width) == w.trims)
            #expect(ReviewLayout.fileActions(at: w.width) == w.fileActions)
            let cols = ReviewLayout.codeColumns(
                width: w.width, digits: 3, numbers: c.twoNumbers ? 2 : 1)
            #expect(cols == w.codeCols, "\(w.width)")
        }
        for c in doc.codeCols {
            #expect(
                ReviewLayout.codeColumns(width: c.width, digits: c.digits, numbers: c.numbers)
                    == c.cols)
        }
        for m in doc.reviewMode {
            #expect(ReviewLayout.rail(at: m.width) == m.rail)
            #expect(ReviewLayout.split(at: m.width, .auto) == m.split)
        }
        #expect(ReviewLayout.digits(999) == 3 && ReviewLayout.digits(1000) == 4)
    }

    @Test("what commands changed: the tags, the unkept line and the rewind notes")
    func commands() throws {
        let doc = try Self.fixture("review-labels.json", as: Commands.self)
        #expect(!doc.commands.isEmpty && !doc.rewindNotes.isEmpty)
        for c in doc.commands {
            let f = ChangedFile(
                path: "a", created: c.created ?? false, added: 0, removed: 0, edits: c.edits,
                deleted: c.deleted ?? false, binary: c.binary ?? false, commands: c.commands,
                unkept: c.unkept)
            #expect(ReviewWords.commandTag(edits: c.edits, commands: c.commands) == c.tag)
            #expect(ReviewWords.kindWords(f) == c.words)
            #expect(ReviewWords.unkeptLine(c.unkept) == c.line)
            #expect(ReviewWords.canRevert(f) == c.canRevert)
        }
        for n in doc.rewindNotes {
            #expect(ReviewWords.rewindNotes(n.notes, files: n.files) == n.shown)
        }
    }

    @Test("the view prefs decode with their defaults")
    func prefs() throws {
        let p = try JSONDecoder().decode(ReviewPrefs.self, from: Data(#"{"wrap":false}"#.utf8))
        #expect(p == ReviewPrefs(wrap: false, trim: true, split: .auto))
        #expect(ReviewPrefs().trimColumns(at: 360, lines: ["        a", "            b"]) == 8)
        #expect(ReviewPrefs().trimColumns(at: 480, lines: ["        a"]) == 0)
    }
}
