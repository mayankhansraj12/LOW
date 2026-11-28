import Foundation
import LowProtocol

/// A `session.diff` answer as the Changes tab's diff view draws it (ui-spec 5.23): the rows
/// and numbers of the shared diff view (`DiffNumbering`), a binary file told apart, and a
/// long diff cut to its first 200 lines.
public struct DiffRows: Equatable, Sendable {
    /// The kinds of the shared diff view's rows.
    public typealias Kind = DiffRowKind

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
        // One numbering for every diff view (`DiffNumbering`): file headers left out,
        // notes kept, lines the host left unnumbered numbered from their hunk.
        let all =
            isBinary
            ? []
            : DiffNumbering.rows(lines).map {
                Row(id: $0.id, kind: $0.kind, old: $0.old, new: $0.new, text: $0.text)
            }
        total = all.count
        rows = !showAll && all.count > DiffRows.limit ? Array(all.prefix(DiffRows.head)) : all
    }

    /// The ids of the hunk headers, for N and P.
    public var hunks: [Int] { rows.filter { $0.kind == .hunk }.map(\.id) }

    /// The accessible value of the whole view: one line each, added and removed lines
    /// named.
    public var spoken: String { rows.map(\.spoken).joined(separator: "\n") }
}
