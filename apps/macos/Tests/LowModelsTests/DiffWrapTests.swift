import Foundation
import LowClient
import LowModels
import Testing

/// `tests/fixtures/ui/diff-wrap.json` and `diff-words.json`, which `low_view::format`'s
/// tests also read: both apps break a line at the same column and mark the same words.
@Suite("Diff lines laid out for a width")
struct DiffWrapTests {
    static func fixture<T: Decodable>(_ name: String, as: T.Type) throws -> T {
        let url = Fixture.directory.deletingLastPathComponent().appendingPathComponent("ui/\(name)")
        return try JSONDecoder().decode(T.self, from: Data(contentsOf: url))
    }

    struct Wrap: Decodable {
        struct Width: Decodable {
            var text: String
            var cols: Int
        }
        struct Indent: Decodable {
            var lines: [String]
            var indent: Int
        }
        struct Case: Decodable {
            var name: String
            var text: String
            var cols: Int
            var trim: Int
            var maxRows: Int
            var rows: [[JSONNumberOrBool]]
            var shown: [String]
            enum CodingKeys: String, CodingKey {
                case name, text, cols, trim, rows, shown
                case maxRows = "max_rows"
            }
        }
        var widths: [Width]
        var indents: [Indent]
        var cases: [Case]
    }

    /// A row of the fixture: `[start, end, indent, cut]`.
    enum JSONNumberOrBool: Decodable, Equatable {
        case int(Int)
        case bool(Bool)
        init(from decoder: any Decoder) throws {
            let c = try decoder.singleValueContainer()
            if let b = try? c.decode(Bool.self) {
                self = .bool(b)
            } else {
                self = .int(try c.decode(Int.self))
            }
        }
    }

    @Test("wrap, widths and indents are the fixture's")
    func wrap() throws {
        let doc = try Self.fixture("diff-wrap.json", as: Wrap.self)
        for w in doc.widths { #expect(DiffWrap.width(w.text) == w.cols, "\(w.text)") }
        for i in doc.indents { #expect(DiffWrap.commonIndent(i.lines) == i.indent, "\(i.lines)") }
        for c in doc.cases {
            let rows = DiffWrap.wrap(c.text, cols: c.cols, trim: c.trim, maxRows: c.maxRows)
            let got: [[JSONNumberOrBool]] = rows.map {
                [.int($0.start), .int($0.end), .int($0.indent), .bool($0.cut)]
            }
            #expect(got == c.rows, "\(c.name)")
            #expect(rows.map { $0.text(in: c.text) } == c.shown, "\(c.name)")
        }
    }

    struct Words: Decodable {
        struct Case: Decodable {
            var name: String
            var old: String
            var new: String
            var oldMarks: [[Int]]
            var newMarks: [[Int]]
            enum CodingKeys: String, CodingKey {
                case name, old, new
                case oldMarks = "old_marks"
                case newMarks = "new_marks"
            }
        }
        var cases: [Case]
    }

    @Test("word marks are the fixture's")
    func words() throws {
        let doc = try Self.fixture("diff-words.json", as: Words.self)
        for c in doc.cases {
            let (a, b) = DiffWords.marks(old: c.old, new: c.new)
            #expect(a.map { [$0.lowerBound, $0.upperBound] } == c.oldMarks, "\(c.name)")
            #expect(b.map { [$0.lowerBound, $0.upperBound] } == c.newMarks, "\(c.name)")
        }
    }
}
