import Foundation
import LowProtocol

// The rows of a diff view (ui-spec 5.23) with their line numbers, as
// `low_view::format::diff_lines` numbers them: from the hunk headers. The host already puts
// `o` and `n` on the lines it sends (approval previews, `session.diff`); a diff that comes
// as text (an edit tool's output) is parsed here.

/// What a row of a diff view is.
public enum DiffRowKind: Hashable, Sendable {
    /// `@@ -40,8 +40,10 @@ impl Lexer {`, drawn whole on the `hover` layer.
    case hunk
    case context
    case added
    case removed
    /// "No newline at end of file", in `text_muted` italic.
    case note
}

/// One row of a diff view.
public struct DiffRow: Hashable, Sendable, Identifiable {
    /// Its position in the view.
    public var id: Int
    public var kind: DiffRowKind
    /// Its number before the change: context and removed lines.
    public var old: Int?
    /// Its number after the change: context and added lines.
    public var new: Int?
    /// The line without its marker; a hunk header whole; the note without its `\`.
    public var text: String
    /// The host's syntax classes for the text (`DiffLine.c`): runs over its UTF-8 bytes,
    /// covering the whole line. `nil` when the host did not class it (an unknown language,
    /// low-memory mode, an approval preview), so the view lexes it itself.
    public var classes: [DiffRun]?

    public init(
        id: Int, kind: DiffRowKind, old: Int? = nil, new: Int? = nil, text: String,
        classes: [DiffRun]? = nil
    ) {
        self.id = id
        self.kind = kind
        self.old = old
        self.new = new
        self.text = text
        self.classes = classes
    }

    /// The number of the one-column form: the new number, or the old one on removed lines.
    public var number: Int? { new ?? old }
}

/// What a diff view shows instead of rows.
public enum DiffBody: Hashable, Sendable {
    case rows([DiffRow])
    /// "Binary file changed".
    case binary
    /// "Too large to show (2 MB)": more than 1 MB of text.
    case tooLarge(bytes: Int)
}

/// Numbering and parsing diffs.
public enum DiffNumbering {
    /// A diff larger than this is not shown (`[limits] diff_max_bytes`).
    public static let maxBytes = 1_048_576

    /// `-a[,b] +c[,d]` of a hunk header: the starts and counts, a count of 1 when left out.
    public static func hunkHeader(_ line: String) -> (
        old: Int, oldCount: Int, new: Int, newCount: Int
    )? {
        guard line.hasPrefix("@@ -"), let close = line.range(of: " @@") else { return nil }
        let ranges = line[line.index(line.startIndex, offsetBy: 4)..<close.lowerBound]
        guard let plus = ranges.range(of: " +") else { return nil }
        func range(_ text: Substring) -> (Int, Int)? {
            let parts = text.split(separator: ",", omittingEmptySubsequences: false)
            guard let start = Int(parts[0]) else { return nil }
            if parts.count == 1 { return (start, 1) }
            guard parts.count == 2, let n = Int(parts[1]) else { return nil }
            return (start, n)
        }
        guard let old = range(ranges[..<plus.lowerBound]),
            let new = range(ranges[plus.upperBound...])
        else { return nil }
        return (old.0, old.1, new.0, new.1)
    }

    /// The rows of a diff's lines, numbered from the hunk headers. A number the line
    /// carries (`o`, `n`) is taken as it is and the count goes on from it. File headers
    /// (`---`, `+++`, `diff`, `index`) are left out: the path is in the view's own header.
    public static func rows(_ lines: [DiffLine]) -> [DiffRow] {
        var rows: [DiffRow] = []
        var old = 0
        var new = 0
        func add(
            _ kind: DiffRowKind, _ o: Int?, _ n: Int?, _ text: String, _ c: [DiffRun]? = nil
        ) {
            rows.append(
                DiffRow(id: rows.count, kind: kind, old: o, new: n, text: text, classes: c))
        }
        for line in lines {
            switch line.k {
            case .hunk:
                if let h = hunkHeader(line.t) {
                    old = h.old
                    new = h.new
                }
                add(.hunk, nil, nil, line.t)
            case .ctx:
                let o = line.o ?? old
                let n = line.n ?? new
                add(.context, o, n, line.t, line.c)
                old = o + 1
                new = n + 1
            case .del:
                let o = line.o ?? old
                add(.removed, o, nil, line.t, line.c)
                old = o + 1
            case .add:
                let n = line.n ?? new
                add(.added, nil, n, line.t, line.c)
                new = n + 1
            case .meta:
                if line.t.hasPrefix("\\") {
                    add(.note, nil, nil, line.t.dropFirst().trimmingCharacters(in: .whitespaces))
                }
            case .unknown:
                break
            }
        }
        return rows
    }

    /// What a diff view shows for these lines: a binary file, one too large, or its rows.
    public static func body(_ lines: [DiffLine]) -> DiffBody {
        if isBinary(lines) { return .binary }
        let bytes = lines.reduce(0) { $0 + $1.t.utf8.count + 1 }
        if bytes > maxBytes { return .tooLarge(bytes: bytes) }
        return .rows(rows(lines))
    }

    /// The diff is of a binary file: "Binary file changed".
    public static func isBinary(_ lines: [DiffLine]) -> Bool {
        lines.prefix { $0.k != .hunk }.contains {
            $0.k == .meta && ($0.t.hasPrefix("Binary files ") || $0.t.hasPrefix("GIT binary patch"))
        }
    }

    /// Lines added and removed: an edit's counts ("+1 −1").
    public static func counts(_ lines: [DiffLine]) -> (added: Int, removed: Int) {
        (lines.filter { $0.k == .add }.count, lines.filter { $0.k == .del }.count)
    }

    /// The lines of a unified diff as text (an edit tool's output), numbered from its hunk
    /// headers, as the host would send them. What comes before the first hunk, and between
    /// a complete hunk and the next header, is left out; `Binary files ...` stays as meta.
    public static func parse(unified: String) -> [DiffLine] {
        var out: [DiffLine] = []
        var old = 0
        var new = 0
        var oldLeft = 0
        var newLeft = 0
        var inHunk = false
        var lines = unified.split(separator: "\n", omittingEmptySubsequences: false)
        // A newline ends the last line; it does not start another.
        if unified.hasSuffix("\n") { lines.removeLast() }
        for line in lines {
            let line = String(line.hasSuffix("\r") ? line.dropLast() : line)
            if let h = hunkHeader(line) {
                (old, oldLeft, new, newLeft) = (h.old, h.oldCount, h.new, h.newCount)
                inHunk = true
                out.append(DiffLine(.hunk, line))
                continue
            }
            guard inHunk else {
                if line.hasPrefix("Binary files ") || line.hasPrefix("GIT binary patch") {
                    out.append(DiffLine(.meta, line))
                }
                continue
            }
            if line.hasPrefix("\\") {
                out.append(DiffLine(.meta, line))
                continue
            }
            if oldLeft == 0 && newLeft == 0 {
                // The hunk is complete: what follows is the next file's header.
                inHunk = false
                continue
            }
            let body = String(line.dropFirst())
            switch line.first {
            case "+":
                newLeft = max(0, newLeft - 1)
                out.append(DiffLine(.add, body, n: new))
                new += 1
            case "-":
                oldLeft = max(0, oldLeft - 1)
                out.append(DiffLine(.del, body, o: old))
                old += 1
            case " ", nil:
                oldLeft = max(0, oldLeft - 1)
                newLeft = max(0, newLeft - 1)
                out.append(DiffLine(.ctx, body, o: old, n: new))
                old += 1
                new += 1
            default:
                inHunk = false
            }
        }
        return out
    }
}
