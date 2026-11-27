import Foundation
import LowProtocol

/// A `session.diff` answer as the diff view draws it (ui-spec 5.23): the file headers left
/// out (the path is in the view's own header), notes such as "No newline at end of file"
/// kept, a binary file told apart, and a long diff cut to its first 200 lines.
public struct DiffRows: Equatable, Sendable {
    public enum Kind: Equatable, Sendable {
        case context
        case added
        case removed
        /// The whole `@@ … @@` header.
        case hunk
        /// A note in `text_muted` italic: "No newline at end of file".
        case note
    }

    public struct Row: Equatable, Sendable, Identifiable {
        /// The row's place in the whole diff, from 0.
        public var id: Int
        public var kind: Kind
        public var old: Int?
        public var new: Int?
        public var text: String

        /// The number of the one-column form, below 420 wide: the new number, or the old
        /// one on removed lines.
        public var number: Int? { new ?? old }

        /// The marker column: "+" or "−".
        public var marker: String {
            switch kind {
            case .added: "+"
            case .removed: "\u{2212}"
            default: ""
            }
        }

        /// How a screen reader reads the line (8.3): "added: …", "removed: …".
        public var spoken: String {
            switch kind {
            case .added: "added: \(text)"
            case .removed: "removed: \(text)"
            default: text
            }
        }
    }

    /// More lines than this are cut to `head` until the user asks for all.
    public static let limit = 400
    public static let head = 200

    /// The rows to draw.
    public var rows: [Row]
    /// The rows of the whole diff.
    public var total: Int
    /// A binary file: the view reads "Binary file changed".
    public var isBinary: Bool

    /// The diff is cut: "Show all 1,240 lines" follows the rows.
    public var isCut: Bool { rows.count < total }

    /// "Show all 1,240 lines".
    public var showAllLabel: String { "Show all \(InspectorWords.count(total)) lines" }

    public init(_ lines: [DiffLine], showAll: Bool = false) {
        isBinary = lines.contains {
            $0.k == .meta && ($0.t.hasPrefix("Binary files ") || $0.t.hasPrefix("GIT binary patch"))
        }
        var all: [Row] = []
        if !isBinary {
            for line in lines {
                let kind: Kind
                var text = line.t
                switch line.k {
                case .ctx, .unknown: kind = .context
                case .add: kind = .added
                case .del: kind = .removed
                case .hunk: kind = .hunk
                case .meta:
                    if DiffRows.isFileHeader(line.t) { continue }
                    kind = .note
                    text = DiffRows.note(line.t)
                }
                let numbered = kind == .context || kind == .added || kind == .removed
                all.append(
                    Row(
                        id: all.count, kind: kind, old: numbered ? line.o : nil,
                        new: numbered ? line.n : nil, text: text))
            }
        }
        total = all.count
        rows = !showAll && all.count > DiffRows.limit ? Array(all.prefix(DiffRows.head)) : all
    }

    /// The ids of the hunk headers, for N and P.
    public var hunks: [Int] { rows.filter { $0.kind == .hunk }.map(\.id) }

    /// The accessible value of the whole view: one line each, added and removed lines
    /// named.
    public var spoken: String { rows.map(\.spoken).joined(separator: "\n") }

    /// The `---`, `+++`, `diff` and `index` lines of a file's header.
    static func isFileHeader(_ text: String) -> Bool {
        ["--- ", "+++ ", "diff ", "index "].contains { text.hasPrefix($0) }
    }

    /// A note without git's leading backslash: "No newline at end of file".
    static func note(_ text: String) -> String {
        var t = Substring(text)
        if t.hasPrefix("\\") { t = t.dropFirst() }
        return t.trimmingCharacters(in: .whitespaces)
    }
}
