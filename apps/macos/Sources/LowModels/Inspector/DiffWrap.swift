import Foundation

// How a diff line is laid out for a width (ui-spec 5.23), the Swift twin of
// `low_view::format::{cell_width, common_indent, wrap_code}`. Both match
// `tests/fixtures/ui/diff-wrap.json`, so the two apps break a line at the same column.
// Offsets are UTF-8 byte offsets into the line, as in Rust; widths are columns of the code
// font's advance.

/// One visual row of a wrapped line: the UTF-8 bytes `start..<end` of the line, drawn
/// `indent` columns into the code column. `cut`: the line goes on past this, its last row,
/// which ends in "…".
public struct WrapRow: Hashable, Sendable {
    public var start: Int
    public var end: Int
    public var indent: Int
    public var cut: Bool

    public init(start: Int, end: Int, indent: Int, cut: Bool) {
        self.start = start
        self.end = end
        self.indent = indent
        self.cut = cut
    }

    /// The row's text in `line`.
    public func text(in line: String) -> String {
        let bytes = Array(line.utf8)
        return String(decoding: bytes[start..<end], as: UTF8.self)
    }
}

public enum DiffWrap {
    /// The columns a tab takes.
    public static let tabCols = 4
    /// Shared indentation is trimmed only when it is at least this many columns.
    public static let trimMin = 4
    /// Continuation rows start this many columns deeper than the line's own indent.
    public static let hang = 4

    /// Characters that take no column (`low_view::format::ZERO_WIDTH`).
    public static let zeroWidth: [ClosedRange<UInt32>] = [
        0x0300...0x036F, 0x0483...0x0489, 0x0591...0x05BD, 0x0610...0x061A, 0x064B...0x065F,
        0x0E31...0x0E31, 0x0E34...0x0E3A, 0x1AB0...0x1AFF, 0x1DC0...0x1DFF, 0x200B...0x200F,
        0x20D0...0x20FF, 0xFE00...0xFE0F, 0xFE20...0xFE2F, 0xE0100...0xE01EF,
    ]

    /// Characters that take two columns (`low_view::format::WIDE`).
    public static let wide: [ClosedRange<UInt32>] = [
        0x1100...0x115F, 0x2E80...0x303E, 0x3041...0x33FF, 0x3400...0x4DBF, 0x4E00...0x9FFF,
        0xA000...0xA4CF, 0xAC00...0xD7A3, 0xF900...0xFAFF, 0xFE30...0xFE4F, 0xFF00...0xFF60,
        0xFFE0...0xFFE6, 0x1F300...0x1F64F, 0x1F900...0x1F9FF, 0x20000...0x2FFFD,
        0x30000...0x3FFFD,
    ]

    /// The columns a character takes, as on the terminal grid.
    public static func cellWidth(_ c: Unicode.Scalar) -> Int {
        if c == "\t" { return tabCols }
        let u = c.value
        if zeroWidth.contains(where: { $0.contains(u) }) { return 0 }
        if wide.contains(where: { $0.contains(u) }) { return 2 }
        return 1
    }

    /// The columns a text takes.
    public static func width<S: StringProtocol>(_ text: S) -> Int {
        text.unicodeScalars.reduce(0) { $0 + cellWidth($1) }
    }

    /// The columns of a line's leading spaces and tabs.
    static func indent(_ line: [Unicode.Scalar]) -> Int {
        line.prefix { $0 == " " || $0 == "\t" }.reduce(0) { $0 + cellWidth($1) }
    }

    /// The shared indentation to trim from a hunk's code lines at a narrow width: the
    /// smallest indent of the lines that are not blank, when at least `trimMin`; else 0.
    public static func commonIndent<S: Sequence>(_ lines: S) -> Int where S.Element == String {
        let least =
            lines
            .filter { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
            .map { indent(Array($0.unicodeScalars)) }
            .min() ?? 0
        return least >= trimMin ? least : 0
    }

    /// A line as rows of at most `cols` columns after `trim` columns of its leading white
    /// space are taken off, by the rules of `low_view::format::wrap_code`.
    public static func wrap(_ text: String, cols: Int, trim: Int, maxRows: Int) -> [WrapRow] {
        let line = Line(text)
        let cols = max(cols, 1)
        let maxRows = max(maxRows, 1)
        var start = 0
        var trimmed = 0
        while start < line.count, line.isBlank(start),
            trimmed + cellWidth(line.chars[start]) <= trim
        {
            trimmed += cellWidth(line.chars[start])
            start += 1
        }
        let lead = indent(Array(line.chars[start...]))
        let hanging = min(lead + hang, cols / 2)
        var rows: [WrapRow] = []
        var pos = start
        while true {
            let indent = rows.isEmpty ? 0 : hanging
            let limit = cols - indent
            let drawnEnd = line.trimEnd(pos, line.count)
            if line.width(pos, drawnEnd) <= limit {
                rows.append(line.row(pos, drawnEnd, indent: indent, cut: false))
                return rows
            }
            if rows.count + 1 == maxRows {
                let end = line.trimEnd(pos, line.hardFit(pos, max(limit - 1, 1)))
                rows.append(line.row(pos, end, indent: indent, cut: true))
                return rows
            }
            let at = line.breakAt(pos, limit)
            rows.append(line.row(pos, line.trimEnd(pos, at), indent: indent, cut: false))
            pos = at
            while pos < line.count, line.isBlank(pos) { pos += 1 }
            if pos >= line.count { return rows }
        }
    }

    /// A line as characters (Unicode scalars, as Rust's `char`) with their UTF-8 offsets.
    struct Line {
        var chars: [Unicode.Scalar]
        /// The UTF-8 offset of each character, and of the end.
        var offsets: [Int]

        init(_ text: String) {
            chars = Array(text.unicodeScalars)
            offsets = [0]
            for c in chars { offsets.append(offsets.last! + UTF8.width(c)) }
        }

        var count: Int { chars.count }

        func isBlank(_ i: Int) -> Bool { chars[i] == " " || chars[i] == "\t" }

        func width(_ from: Int, _ to: Int) -> Int {
            chars[from..<to].reduce(0) { $0 + DiffWrap.cellWidth($1) }
        }

        /// `to`, less the spaces and tabs before it.
        func trimEnd(_ from: Int, _ to: Int) -> Int {
            var end = to
            while end > from, isBlank(end - 1) { end -= 1 }
            return end
        }

        func row(_ from: Int, _ to: Int, indent: Int, cut: Bool) -> WrapRow {
            WrapRow(start: offsets[from], end: offsets[to], indent: indent, cut: cut)
        }

        /// The end of the longest run from `from` that fits in `limit`; at least one
        /// character.
        func hardFit(_ from: Int, _ limit: Int) -> Int {
            var col = 0
            for i in from..<count {
                let w = DiffWrap.cellWidth(chars[i])
                if col + w > limit { return i == from ? i + 1 : i }
                col += w
            }
            return count
        }

        /// Where a row from `from` that does not fit in `limit` ends: its last break point
        /// (after white space, after `, ; ( [ {`, before a `.` a letter or `_` follows; not
        /// in its first third), else `hardFit`.
        func breakAt(_ from: Int, _ limit: Int) -> Int {
            func ok(_ drawn: Int) -> Bool { drawn <= limit && drawn * 3 >= limit }
            var best: Int?
            var col = 0
            var drawn = 0
            for i in from..<count {
                if drawn > limit { break }
                let c = chars[i]
                if c == ".", i > from, i + 1 < count, ok(col) {
                    let n = chars[i + 1]
                    if n.properties.isAlphabetic || n == "_" { best = i }
                }
                col += DiffWrap.cellWidth(c)
                if c == " " || c == "\t" {
                    if ok(drawn) { best = i + 1 }
                    continue
                }
                drawn = col
                if ",;([{".unicodeScalars.contains(c), ok(drawn) { best = i + 1 }
            }
            return best ?? hardFit(from, limit)
        }
    }
}
