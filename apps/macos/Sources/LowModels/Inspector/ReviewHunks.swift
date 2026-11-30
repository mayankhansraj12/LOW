import Foundation
import LowProtocol

/// One hunk of a changed file as the Review tab shows it (plan-frontier 5.2): its bar
/// ("impl Lexer · peek", lines 40–47) with Keep and Revert, and its lines.
public struct ReviewHunk: Hashable, Sendable, Identifiable {
    /// Its position among the diff's `@@` hunks, from 0: what `Op.revertHunks` names.
    public var index: Int
    /// The `@@ -40,8 +40,8 @@ impl Lexer {` line.
    public var header: String
    /// Its kept mark's key (`ReviewWords.hunkKey` of its body).
    public var key: String
    /// The first and last line of the file as it is now that it covers.
    public var newStart: Int
    public var newEnd: Int
    /// The first and last line of the file before the change.
    public var oldStart: Int
    public var oldEnd: Int
    /// The bar's words: the header's section and the function the change is in, "impl
    /// Lexer · peek"; "line 40" when the header names neither.
    public var label: String
    /// Its lines, numbered (`DiffNumbering`), without the header.
    public var rows: [DiffRow]
    public var added: Int
    public var removed: Int
    /// The changed words of its paired lines, by row id (`DiffWords.paired`), worked out
    /// with the hunk, off the main thread.
    public var marks: [Int: [Range<Int>]]

    public var id: Int { index }

    /// "40–47", or "40" for one line.
    public var range: String {
        newEnd > newStart ? "\(newStart)\u{2013}\(newEnd)" : "\(newStart)"
    }

    /// The lines the hunk's revert puts back, for the notice: "lines 60–62", "line 43".
    public var changedLines: String {
        let changed = rows.filter { $0.kind == .added }.compactMap(\.new)
        guard let first = changed.first, let last = changed.last else {
            return "line \(newStart)"
        }
        return first == last ? "line \(first)" : "lines \(first)\u{2013}\(last)"
    }

    /// The rows a filter shows: all of them, only added or only removed lines.
    public func rows(_ filter: ReviewFilter) -> [DiffRow] {
        switch filter {
        case .all: rows
        case .added: rows.filter { $0.kind == .added }
        case .removed: rows.filter { $0.kind == .removed }
        }
    }
}

/// The file header's counts as filters: everything, or only the added or removed lines.
public enum ReviewFilter: String, Codable, Hashable, Sendable {
    case all
    case added
    case removed
}

/// A changed file's diff as the Review tab draws it.
public struct ReviewFile: Hashable, Sendable {
    public var path: String
    /// The content the diff was made from (`Diff.rev`): what a hunk revert names.
    public var rev: String
    public var hunks: [ReviewHunk]
    /// "Binary file changed".
    public var isBinary: Bool
    /// More than 400 lines: the first hunks up to 200 lines show until "Show all".
    public var lineCount: Int
    /// The diff's text is larger than `DiffNumbering.maxBytes`: "Too large to show".
    public var tooLarge: Int?
    /// The largest line number it shows, old or new: the number column's digits.
    public var largestLine: Int

    public init(_ diff: Diff) {
        path = diff.path
        rev = diff.rev
        isBinary = DiffNumbering.isBinary(diff.lines)
        let bytes = diff.lines.reduce(0) { $0 + $1.t.utf8.count + 1 }
        tooLarge = !isBinary && bytes > DiffNumbering.maxBytes ? bytes : nil
        hunks =
            isBinary || tooLarge != nil ? [] : ReviewFile.hunks(DiffNumbering.rows(diff.lines))
        lineCount = hunks.reduce(0) { $0 + $1.rows.count + 1 }
        largestLine = hunks.reduce(1) { max($0, $1.newEnd, $1.oldEnd) }
    }

    /// The hunk with a key, if the file has it.
    public func hunk(key: String) -> ReviewHunk? { hunks.first { $0.key == key } }

    /// The hunks shown before "Show all": all of them up to 400 lines, else those that
    /// start within the first 200.
    public func shown(showAll: Bool) -> [ReviewHunk] {
        guard !showAll, lineCount > DiffRows.limit else { return hunks }
        var out: [ReviewHunk] = []
        var lines = 0
        for hunk in hunks {
            guard lines < DiffRows.head else { break }
            out.append(hunk)
            lines += hunk.rows.count + 1
        }
        return out
    }

    /// The hunks of numbered rows: each header with the rows up to the next.
    static func hunks(_ rows: [DiffRow]) -> [ReviewHunk] {
        var out: [ReviewHunk] = []
        var header: String?
        var body: [DiffRow] = []
        func close() {
            guard let header else { return }
            out.append(ReviewFile.hunk(index: out.count, header: header, rows: body))
        }
        for row in rows {
            if row.kind == .hunk {
                close()
                header = row.text
                body = []
            } else if header != nil {
                body.append(row)
            }
        }
        close()
        return out
    }

    static func hunk(index: Int, header: String, rows: [DiffRow]) -> ReviewHunk {
        let h = DiffNumbering.hunkHeader(header)
        let body = body(rows)
        let news = rows.compactMap(\.new)
        let olds = rows.compactMap(\.old)
        let newStart = h?.new ?? news.first ?? 1
        let oldStart = h?.old ?? olds.first ?? 1
        return ReviewHunk(
            index: index, header: header, key: ReviewWords.hunkKey(body), newStart: newStart,
            newEnd: news.last ?? newStart, oldStart: oldStart, oldEnd: olds.last ?? oldStart,
            label: label(header: header, rows: rows, line: newStart), rows: rows,
            added: rows.filter { $0.kind == .added }.count,
            removed: rows.filter { $0.kind == .removed }.count, marks: DiffWords.paired(rows))
    }

    /// The header's label (`low_view::app::review::hunk_label`): the section the header
    /// names as an item's short name, then the function the change is in ("impl Lexer ·
    /// next"); "line 40" without either.
    public static func label(header: String, rows: [DiffRow], line: Int) -> String {
        ReviewWords.hunkLabel(context: context(header), body: body(rows), line: line)
    }

    /// The text after a header's closing `@@`: `impl Lexer {`.
    public static func context(_ header: String) -> String {
        // The opening `@@` has no space before it, so the first " @@" closes the ranges.
        guard let close = header.range(of: " @@") else { return "" }
        return String(header[close.upperBound...])
    }

    /// A hunk's lines with their `+`, `-` or space, as `hunkKey` and `hunkLabel` take them.
    static func body(_ rows: [DiffRow]) -> [String] {
        rows.compactMap { row -> String? in
            switch row.kind {
            case .context: " " + row.text
            case .added: "+" + row.text
            case .removed: "-" + row.text
            case .hunk, .note: nil
            }
        }
    }
}
