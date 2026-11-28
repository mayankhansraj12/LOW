import Foundation
import LowProtocol

/// A grid's size in cells.
public struct TermGridSize: Hashable, Sendable, CustomStringConvertible {
    public var cols: Int
    public var rows: Int

    public init(cols: Int, rows: Int) {
        self.cols = cols
        self.rows = rows
    }

    /// Big enough for the terminal view: 20 x 5 cells or more (6.2, States).
    public var fits: Bool { cols >= TermGeometry.minCols && rows >= TermGeometry.minRows }

    public var description: String { "\(cols) x \(rows)" }
}

/// Where the grid goes and how big it is (ui-spec 6.2, The grid).
public enum TermGeometry {
    /// The grid sits 8 in from each side of the chat area.
    public static let inset: Double = 8
    /// Smaller than this, the area shows "Make the window larger for the terminal view".
    public static let minCols = 20
    public static let minRows = 5
    /// The limits of `term.open` and `term.resize` (protocol 7.4).
    public static let maxCols = 1000
    public static let maxRows = 500
    /// Lines the terminal program's transcript moves for one notch of a wheel.
    public static let linesPerNotch: Double = 3
    /// What the area shows when it is too small for the grid.
    public static let tooSmall = "Make the window larger for the terminal view"

    /// What fits: `floor((width − 16) / cell width)` by `floor((height − 16) / cell height)`,
    /// within the protocol's limits.
    public static func fit(width: Double, height: Double, cellWidth: Double, cellHeight: Double)
        -> TermGridSize
    {
        guard cellWidth > 0, cellHeight > 0, width.isFinite, height.isFinite else {
            return TermGridSize(cols: 0, rows: 0)
        }
        let cols = ((width - 2 * inset) / cellWidth).rounded(.down)
        let rows = ((height - 2 * inset) / cellHeight).rounded(.down)
        return TermGridSize(
            cols: Int(min(max(cols, 0), Double(maxCols))),
            rows: Int(min(max(rows, 0), Double(maxRows))))
    }

    /// Lines to scroll for a wheel or trackpad movement, positive up. A trackpad reports
    /// points, which become lines of the grid; a wheel reports notches.
    public static func wheelLines(delta: Double, precise: Bool, cellHeight: Double) -> Double {
        precise ? delta / max(cellHeight, 1) : delta * linesPerNotch
    }
}

/// How many columns a grapheme takes: two for wide characters (CJK, emoji), else one. The
/// host sends a two-column grapheme as a run of its own, so this is asked only of those.
public enum TermWidth {
    public static func columns(_ c: Character) -> Int {
        guard let scalar = c.unicodeScalars.first else { return 1 }
        if c.unicodeScalars.count > 1, c.unicodeScalars.contains(where: { $0.value == 0xFE0F }) {
            return 2
        }
        if scalar.properties.isEmojiPresentation { return 2 }
        switch scalar.value {
        case 0x1100...0x115F, 0x231A...0x231B, 0x2329...0x232A, 0x2E80...0x303E,
            0x3041...0x33FF, 0x3400...0x4DBF, 0x4E00...0x9FFF, 0xA000...0xA4CF,
            0xA960...0xA97F, 0xAC00...0xD7A3, 0xF900...0xFAFF, 0xFE10...0xFE19,
            0xFE30...0xFE6F, 0xFF00...0xFF60, 0xFFE0...0xFFE6, 0x1F300...0x1F64F,
            0x1F900...0x1F9FF, 0x20000...0x2FFFD, 0x30000...0x3FFFD:
            return 2
        default:
            return 1
        }
    }
}

/// One drawable piece of a row: printable ASCII side by side, or one other grapheme held to
/// its own cells, so a glyph from a fallback font cannot push the rest of the row along.
public struct TermPiece: Hashable, Sendable {
    /// Its first column.
    public var x: Int
    /// Columns it covers.
    public var width: Int
    public var text: String
    /// Whether every character is printable ASCII, drawn at the font's own advance.
    public var ascii: Bool

    public init(x: Int, width: Int, text: String, ascii: Bool) {
        self.x = x
        self.width = width
        self.text = text
        self.ascii = ascii
    }
}

/// A run laid out on the grid: the columns it covers, its style and its pieces.
public struct TermSpan: Hashable, Sendable {
    public var x: Int
    public var width: Int
    public var fg: String?
    public var bg: String?
    public var a: TermAttr
    public var pieces: [TermPiece]

    public init(x: Int, width: Int, fg: String?, bg: String?, a: TermAttr, pieces: [TermPiece]) {
        self.x = x
        self.width = width
        self.fg = fg
        self.bg = bg
        self.a = a
        self.pieces = pieces
    }
}

/// A row of the grid, in columns.
public enum TermRow {
    /// The runs of a row placed on `cols` columns. Each grapheme takes one column, except a
    /// wide one alone in its run (two, or the room up to the next run); nothing goes past
    /// the last column.
    public static func spans(_ line: TermLine?, cols: Int) -> [TermSpan] {
        guard let runs = line?.runs, !runs.isEmpty, cols > 0 else { return [] }
        var out: [TermSpan] = []
        for (i, run) in runs.enumerated() where run.x < cols && run.x >= 0 {
            let next = i + 1 < runs.count ? runs[i + 1].x : cols
            let room = max(0, min(next, cols) - run.x)
            var pieces: [TermPiece] = []
            var col = run.x
            var ascii = ""
            var asciiStart = col
            func flush() {
                guard !ascii.isEmpty else { return }
                pieces.append(
                    TermPiece(x: asciiStart, width: ascii.count, text: ascii, ascii: true))
                ascii = ""
            }
            let graphemes = Array(run.t)
            for g in graphemes {
                guard col < cols else { break }
                if g.isASCII, let v = g.asciiValue, v >= 0x20, v < 0x7F {
                    if ascii.isEmpty { asciiStart = col }
                    ascii.append(g)
                    col += 1
                } else {
                    flush()
                    let wide = graphemes.count == 1 ? min(TermWidth.columns(g), max(room, 1)) : 1
                    let width = min(wide, cols - col)
                    pieces.append(TermPiece(x: col, width: width, text: String(g), ascii: false))
                    col += width
                }
            }
            flush()
            guard col > run.x else { continue }
            out.append(
                TermSpan(
                    x: run.x, width: col - run.x, fg: run.fg, bg: run.bg, a: run.a, pieces: pieces))
        }
        return out
    }

    /// The row as text: blanks where no run is, wide graphemes once.
    public static func text(_ line: TermLine?, cols: Int) -> String {
        cells(line, cols: cols).compactMap { $0 }.joined()
    }

    /// What each column holds: a grapheme, a blank (" "), or nil for the second column of a
    /// wide grapheme.
    public static func cells(_ line: TermLine?, cols: Int) -> [String?] {
        var out = [String?](repeating: " ", count: max(cols, 0))
        for span in spans(line, cols: cols) {
            for piece in span.pieces {
                if piece.ascii {
                    for (k, c) in piece.text.enumerated() { out[piece.x + k] = String(c) }
                } else {
                    out[piece.x] = piece.text
                    for k in 1..<max(piece.width, 1) { out[piece.x + k] = nil }
                }
            }
        }
        return out
    }

    /// The piece under a column, with its style, for the cursor: nil on a blank cell.
    public static func piece(at x: Int, in line: TermLine?, cols: Int) -> (TermPiece, TermSpan)? {
        for span in spans(line, cols: cols) where x >= span.x && x < span.x + span.width {
            for piece in span.pieces where x >= piece.x && x < piece.x + piece.width {
                guard piece.ascii else { return (piece, span) }
                let k = x - piece.x
                let c = piece.text[piece.text.index(piece.text.startIndex, offsetBy: k)]
                return (TermPiece(x: x, width: 1, text: String(c), ascii: true), span)
            }
            return nil
        }
        return nil
    }
}

/// Cells selected by a drag, in reading order, both ends included.
public struct TermSelection: Hashable, Sendable {
    public var anchor: TermCursor
    public var head: TermCursor

    public init(anchor: TermCursor, head: TermCursor) {
        self.anchor = anchor
        self.head = head
    }

    /// The first and the last selected cell.
    public var ordered: (start: TermCursor, end: TermCursor) {
        (anchor.y, anchor.x) <= (head.y, head.x) ? (anchor, head) : (head, anchor)
    }

    /// The selected columns of row `y`, or nil when none are.
    public func columns(row y: Int, cols: Int) -> Range<Int>? {
        let (start, end) = ordered
        guard y >= start.y, y <= end.y, cols > 0 else { return nil }
        let from = y == start.y ? min(max(start.x, 0), cols) : 0
        let to = y == end.y ? min(max(end.x + 1, 0), cols) : cols
        return from < to ? from..<to : nil
    }
}
