import AppKit
import LowModels
import LowProtocol
import SwiftUI

// The code rows of a diff laid out for a width and drawn in one Canvas (ui-spec 5.23,
// plan-design-pass 1.7): the Review tab's hunks, review mode's two sides and the diff view
// of approval and tool cards share them.
//
// - Shared indentation is trimmed (`DiffWrap.commonIndent`, the caller's choice); a line
//   that does not fit wraps at the shared break points with a hanging indent
//   (`DiffWrap.wrap`), at most `wrap_max_rows` rows, the last ending in "…". Continuation
//   rows show the `wrap` glyph in the number column, and the tint goes on under them.
// - Wrapping off, each line is one row; the code column scrolls sideways and a veil to the
//   row's fill marks a line that goes on.
// - In a run of removed lines followed by as many added ones (at most
//   `word_marks_max_lines`), the changed words get a stronger fill (`DiffWords.marks`).
// - Code takes the `[syntax]` colours (`DiffSyntax`).
//
// Rows are a fixed `code_small` line high, so a row is found from y by arithmetic.

/// A diff's rows laid out for a code column `cols` wide.
struct DiffLayout: Equatable {
    /// One drawn row: part of a line.
    struct Visual: Equatable {
        /// The line's index in `rows`.
        var line: Int
        /// UTF-8 bytes of the line's text.
        var start: Int
        var end: Int
        /// Columns into the code column.
        var indent: Int
        /// The line's first row: it has the number and the marker.
        var first: Bool
        /// The line goes on past this row, which ends in "…".
        var cut: Bool
    }

    let rows: [DiffRow]
    let cols: Int
    let trim: Int
    let wrap: Bool
    let visual: [Visual]
    /// The first visual row of each line.
    let firstOf: [Int]
    /// The changed words of paired lines, by line index (UTF-8 ranges).
    let marks: [Int: [Range<Int>]]
    /// Each line's syntax classes: the host's (`DiffRow.classes`), else the lexer's when
    /// the language is known; `nil` when neither colours any line.
    let classes: [[DiffSyntax.Token]]?
    /// The widest row, in columns (wrapping off: the code column's scroll width).
    let widest: Int

    static func == (a: DiffLayout, b: DiffLayout) -> Bool {
        a.cols == b.cols && a.trim == b.trim && a.wrap == b.wrap && a.rows == b.rows
            && (a.classes == nil) == (b.classes == nil)
    }

    /// - Parameters:
    ///   - rows: the lines, in order; hunk headers are left out by the caller.
    ///   - cols: the code column's width in columns.
    ///   - trim: columns of shared indentation to leave out.
    ///   - wrap: lines wrap; else each is one row.
    ///   - language: the syntax of the code (`DiffSyntax.language(path)`), if known.
    ///   - wordMarks: mark the changed words of paired lines.
    ///   - marks: those marks already worked out, by row id (`ReviewHunk.marks`).
    init(
        rows: [DiffRow], cols: Int, trim: Int, wrap: Bool,
        maxRows: Int = Tokens.Limits.wrapMaxRows, language: DiffSyntax.Language? = nil,
        wordMarks: Bool = true, marks known: [Int: [Range<Int>]]? = nil
    ) {
        self.rows = rows
        self.cols = max(cols, 1)
        self.trim = trim
        self.wrap = wrap
        var visual: [Visual] = []
        var firstOf: [Int] = []
        var widest = 0
        visual.reserveCapacity(rows.count)
        for (i, row) in rows.enumerated() {
            firstOf.append(visual.count)
            let parts =
                wrap
                ? DiffWrap.wrap(row.text, cols: self.cols, trim: trim, maxRows: maxRows)
                : DiffWrap.wrap(row.text, cols: 65_535, trim: trim, maxRows: 1)
            for (n, part) in parts.enumerated() {
                visual.append(
                    Visual(
                        line: i, start: part.start, end: part.end, indent: part.indent,
                        first: n == 0, cut: part.cut))
            }
            if !wrap, let part = parts.first {
                widest = max(
                    widest, DiffWrap.width(DiffLayout.slice(row.text, part.start, part.end)))
            }
        }
        self.visual = visual
        self.firstOf = firstOf
        self.widest = widest
        if !wordMarks {
            self.marks = [:]
        } else if let known {
            var marks: [Int: [Range<Int>]] = [:]
            for (i, row) in rows.enumerated() {
                if let m = known[row.id] { marks[i] = m }
            }
            self.marks = marks
        } else {
            self.marks = DiffLayout.wordMarks(rows)
        }
        self.classes = DiffSyntax.classes(rows, language: language)
    }

    /// The text of UTF-8 bytes `start..<end` of a line.
    static func slice(_ text: String, _ start: Int, _ end: Int) -> String {
        let utf8 = text.utf8
        let a = utf8.index(utf8.startIndex, offsetBy: min(start, utf8.count))
        let b = utf8.index(utf8.startIndex, offsetBy: min(end, utf8.count))
        return String(text[a..<b])
    }

    /// The changed words of each removed line and the added line paired with it: in a run
    /// of removed lines followed at once by as many added ones, at most
    /// `word_marks_max_lines` long (1.7).
    static func wordMarks(_ rows: [DiffRow]) -> [Int: [Range<Int>]] {
        let byID = DiffWords.paired(rows)
        var out: [Int: [Range<Int>]] = [:]
        for (i, row) in rows.enumerated() {
            if let m = byID[row.id] { out[i] = m }
        }
        return out
    }

    /// The visual rows of the lines `lines`.
    func visualRange(_ lines: Range<Int>) -> Range<Int> {
        guard !lines.isEmpty else { return 0..<0 }
        let lo = lines.lowerBound < firstOf.count ? firstOf[lines.lowerBound] : visual.count
        let hi = lines.upperBound < firstOf.count ? firstOf[lines.upperBound] : visual.count
        return lo..<hi
    }

    /// The rows of a line.
    func rowCount(of line: Int) -> Int {
        let next = line + 1 < firstOf.count ? firstOf[line + 1] : visual.count
        return next - firstOf[line]
    }
}

/// What the number columns show.
enum DiffNumbers: Hashable {
    /// The new number, or the old one on removed lines (the inspector below 560).
    case one
    /// The old and the new number.
    case two
    /// Only the old (review mode's left side) or only the new (its right side).
    case old
    case new
    /// No number column (a card narrower than a number column makes sense).
    case none

    var columns: Int {
        switch self {
        case .one, .old, .new: 1
        case .two: 2
        case .none: 0
        }
    }
}

/// How a diff's code reads (1.9): tinted with markers, plain (a new file: no tint, no
/// "+"), or muted (a deleted file's lines in `text_muted`).
enum DiffTone: Hashable {
    case diff
    case plain
    case muted
}

/// The measures of the code rows at a look: the row height, the code font's advance and
/// the columns.
struct DiffMetrics: Equatable {
    var row: CGFloat
    /// The drawn advance of a column.
    var advance: CGFloat
    /// The tracking that brings the code font's advance to `advance`.
    var tracking: CGFloat
    var numberW: CGFloat
    var markerW: CGFloat
    var numbers: DiffNumbers
    var digits: Int

    @MainActor init(look: Look, digits: Int, numbers: DiffNumbers) {
        self.digits = digits
        let s = CGFloat(look.textScale)
        row = look.lineHeight(.codeSmall)
        // Columns are the shared code advance (7.22 at 12 pt), so both apps break a line at
        // the same column; the font's own advance (SF Mono is 7.42 at 12 pt on macOS 26) is
        // brought to it with tracking.
        advance = CGFloat(ReviewMeasure.codeAdvance) * s
        tracking = advance - DiffMetrics.advance(look.fontSize(.codeSmall))
        numberW = (CGFloat(ReviewLayout.numberColumn(digits: digits)) * s).rounded()
        markerW = (CGFloat(ReviewMeasure.markerW) * s).rounded()
        self.numbers = numbers
    }

    /// Where the code column starts.
    var codeX: CGFloat { CGFloat(numbers.columns) * numberW + markerW }

    /// The code columns a width holds: `ReviewLayout.codeColumns` at the look's scale, so
    /// both apps break a line at the same column.
    func cols(_ width: CGFloat, scale: Double) -> Int {
        let s = max(scale, 0.1)
        return max(
            ReviewLayout.codeColumns(
                width: Double(width) / s, digits: digits, numbers: numbers.columns), 8)
    }

    @MainActor private static var advances: [CGFloat: CGFloat] = [:]

    /// The code font's own advance at a size, measured: SF Mono is 7.42 at 12 pt on macOS
    /// 26 (the shared column advance is 7.22; `tracking` makes up the difference).
    @MainActor static func advance(_ size: CGFloat) -> CGFloat {
        if let known = advances[size] { return known }
        let font = NSFont.monospacedSystemFont(ofSize: size, weight: .regular)
        let w = ("0" as NSString).size(withAttributes: [.font: font]).width
        advances[size] = w
        return w
    }
}

/// The colours the rows are drawn with, resolved once per look.
struct DiffPaint {
    var addBg, delBg, addWord, delWord, selected, hover, accent: Color
    var number, numberHover, add, del, code, muted, background, surface: Color
    var syntax: [DiffSyntax.Class: Color]

    init(_ look: Look) {
        addBg = look.layer(.diffAddBg)
        delBg = look.layer(.diffDelBg)
        addWord = look.layer(.diffAddWord)
        delWord = look.layer(.diffDelWord)
        selected = look.layer(.selected)
        hover = look.layer(.hover)
        accent = look.color(.accent)
        number = look.color(.textDisabled)
        numberHover = look.color(.textMuted)
        add = look.color(.diffAdd)
        del = look.color(.diffDel)
        code = look.color(.code)
        muted = look.color(.textMuted)
        background = look.color(.background)
        surface = look.color(.surface)
        var syntax: [DiffSyntax.Class: Color] = [:]
        for c in DiffSyntax.Class.allCases {
            let role = Tokens.syntax[c.rawValue].flatMap { ColorRole(rawValue: $0) } ?? .code
            syntax[c] = look.color(role)
        }
        self.syntax = syntax
    }
}

/// Which part of the rows a canvas draws: everything; or, with wrapping off, the fixed
/// gutter and fills, the code that scrolls sideways, or the veils over its right edge.
enum DiffPart: Hashable {
    case all
    case gutter
    case code
    case veil
}

/// Visual rows of a layout drawn in one Canvas: the fills, the selection and its rail, the
/// word marks, the numbers (or the continuation glyph), the markers and the code.
struct DiffLinesCanvas: View, Equatable {
    let layout: DiffLayout
    /// The visual rows drawn, top to bottom.
    let range: Range<Int>
    let metrics: DiffMetrics
    var tone: DiffTone = .diff
    /// The ids of the selected rows.
    var selection: ClosedRange<Int>?
    var part: DiffPart = .all
    /// The code column's visible width, for the veils.
    var visibleCols = 0
    @Environment(\.look) private var look

    nonisolated static func == (a: DiffLinesCanvas, b: DiffLinesCanvas) -> Bool {
        a.range == b.range && a.metrics == b.metrics && a.tone == b.tone
            && a.selection == b.selection && a.part == b.part && a.visibleCols == b.visibleCols
            && a.layout == b.layout
    }

    var height: CGFloat { CGFloat(range.count) * metrics.row }

    var body: some View {
        let painter = DiffPainter(
            layout: layout, metrics: metrics, tone: tone, selection: selection, part: part,
            visibleCols: visibleCols, paint: DiffPaint(look), font: look.font(.codeSmall))
        let range = range
        let row = metrics.row
        Canvas(rendersAsynchronously: false) { ctx, size in
            for (n, v) in range.enumerated() {
                painter.draw(&ctx, v, y: CGFloat(n) * row, x0: 0, width: size.width)
            }
        }
        .frame(
            width: part == .code
                ? metrics.advance * CGFloat(layout.widest + 1) + CGFloat(ReviewMeasure.codePadRight)
                : nil,
            height: height
        )
        .frame(maxWidth: part == .code ? nil : .infinity, alignment: .leading)
        .accessibilityHidden(true)
    }
}

/// Draws one visual row of a layout into a Canvas, from `x0` across `width`.
struct DiffPainter {
    let layout: DiffLayout
    let metrics: DiffMetrics
    let tone: DiffTone
    let selection: ClosedRange<Int>?
    let part: DiffPart
    let visibleCols: Int
    let paint: DiffPaint
    let font: Font

    func draw(_ ctx: inout GraphicsContext, _ index: Int, y: CGFloat, x0: CGFloat, width: CGFloat) {
        let m = metrics
        let v = layout.visual[index]
        let row = layout.rows[v.line]
        let band = CGRect(x: x0, y: y, width: width, height: m.row)
        let selected = selection?.contains(row.id) ?? false
        let codeX = part == .code ? x0 : x0 + m.codeX
        if part == .all || part == .gutter {
            if tone == .diff {
                if row.kind == .added { ctx.fill(Path(band), with: .color(paint.addBg)) }
                if row.kind == .removed { ctx.fill(Path(band), with: .color(paint.delBg)) }
            }
            if selected {
                ctx.fill(Path(band), with: .color(paint.selected))
                ctx.fill(
                    Path(CGRect(x: x0, y: y, width: 2, height: m.row)), with: .color(paint.accent))
            }
            gutter(&ctx, v, row, y: y, x0: x0)
        }
        if part == .veil {
            veil(&ctx, v, row, y: y, right: x0 + width)
            return
        }
        guard part == .all || part == .code else { return }
        if tone == .diff, let marks = layout.marks[v.line] {
            mark(&ctx, marks, v, row, y: y, codeX: codeX)
        }
        code(&ctx, v, row, y: y, codeX: codeX)
    }

    /// The numbers, or the continuation glyph, and the marker.
    private func gutter(
        _ ctx: inout GraphicsContext, _ v: DiffLayout.Visual, _ row: DiffRow, y: CGFloat,
        x0: CGFloat
    ) {
        let m = metrics
        let mid = y + m.row / 2
        guard v.first else {
            if m.numbers.columns > 0 {
                let side = (m.row * 0.62).rounded()
                let x = x0 + CGFloat(m.numbers.columns) * m.numberW - side - 5
                let rect = CGRect(x: x, y: mid - side / 2, width: side, height: side)
                let path = GridShape(Glyph.wrap.shape.stroke, grid: 12).path(in: rect)
                ctx.stroke(
                    path, with: .color(paint.number),
                    style: StrokeStyle(
                        lineWidth: Tokens.Stroke.icon * side / 12, lineCap: .round,
                        lineJoin: .round))
            }
            return
        }
        let numbers: [Int?] =
            switch m.numbers {
            case .one: [row.number]
            case .two: [row.old, row.new]
            case .old: [row.old]
            case .new: [row.new]
            case .none: []
            }
        for (i, n) in numbers.enumerated() {
            guard let n else { continue }
            let x = x0 + CGFloat(i + 1) * m.numberW - 5
            ctx.draw(
                Text(String(n)).font(font.monospacedDigit()).foregroundStyle(paint.number),
                at: CGPoint(x: x, y: mid), anchor: .trailing)
        }
        guard tone == .diff, row.kind == .added || row.kind == .removed else { return }
        let x = x0 + CGFloat(m.numbers.columns) * m.numberW + m.markerW / 2
        ctx.draw(
            Text(row.kind == .added ? "+" : "\u{2212}").font(font)
                .foregroundStyle(row.kind == .added ? paint.add : paint.del),
            at: CGPoint(x: x, y: mid), anchor: .center)
    }

    /// The changed words' stronger fill, radius 3, 1 pt in from the row's top and bottom.
    private func mark(
        _ ctx: inout GraphicsContext, _ marks: [Range<Int>], _ v: DiffLayout.Visual,
        _ row: DiffRow, y: CGFloat, codeX: CGFloat
    ) {
        let m = metrics
        let color = row.kind == .added ? paint.addWord : paint.delWord
        for r in marks {
            let a = max(r.lowerBound, v.start)
            let b = min(r.upperBound, v.end)
            guard a < b else { continue }
            let before = DiffWrap.width(DiffLayout.slice(row.text, v.start, a))
            let width = DiffWrap.width(DiffLayout.slice(row.text, a, b))
            let rect = CGRect(
                x: codeX + CGFloat(v.indent + before) * m.advance, y: y + 1,
                width: CGFloat(width) * m.advance, height: m.row - 2)
            ctx.fill(Path(roundedRect: rect, cornerRadius: 3), with: .color(color))
        }
    }

    /// The row's code in its syntax colours; "…" after a cut row.
    private func code(
        _ ctx: inout GraphicsContext, _ v: DiffLayout.Visual, _ row: DiffRow, y: CGFloat,
        codeX: CGFloat
    ) {
        let m = metrics
        if row.kind == .note {
            ctx.draw(
                Text(row.text).font(font).italic().tracking(m.tracking)
                    .foregroundStyle(paint.muted),
                at: CGPoint(x: codeX, y: y + m.row / 2), anchor: .leading)
            return
        }
        var text = AttributedString()
        let base = tone == .muted ? paint.muted : paint.code
        if tone != .muted, let classes = layout.classes?[v.line], !classes.isEmpty {
            var at = v.start
            for token in classes where token.range.upperBound > v.start {
                guard token.range.lowerBound < v.end else { break }
                let a = max(token.range.lowerBound, v.start)
                let b = min(token.range.upperBound, v.end)
                if a > at { text += piece(row.text, at, a, base) }
                var p = piece(row.text, a, b, paint.syntax[token.cls] ?? base)
                if token.cls == .comment { p.font = font.italic() }
                text += p
                at = b
            }
            if at < v.end { text += piece(row.text, at, v.end, base) }
        } else {
            text = piece(row.text, v.start, v.end, base)
        }
        if v.cut { text += piece("\u{2026}", 0, 3, paint.muted) }
        guard !text.characters.isEmpty else { return }
        ctx.draw(
            Text(text).font(font).tracking(m.tracking),
            at: CGPoint(x: codeX + CGFloat(v.indent) * m.advance, y: y + m.row / 2),
            anchor: .leading)
    }

    private func piece(_ line: String, _ a: Int, _ b: Int, _ color: Color) -> AttributedString {
        var s = AttributedString(
            DiffLayout.slice(line, a, b).replacingOccurrences(of: "\t", with: "    "))
        s.foregroundColor = color
        return s
    }

    /// Wrapping off: a 16 pt veil from clear to the row's fill where its line goes on past
    /// the visible code column.
    private func veil(
        _ ctx: inout GraphicsContext, _ v: DiffLayout.Visual, _ row: DiffRow, y: CGFloat,
        right: CGFloat
    ) {
        let width = DiffWrap.width(DiffLayout.slice(row.text, v.start, v.end))
        guard visibleCols > 0, width > visibleCols else { return }
        let w: CGFloat = 16
        let rect = CGRect(x: right - w, y: y, width: w, height: metrics.row)
        let from = CGPoint(x: rect.minX, y: 0)
        let to = CGPoint(x: rect.maxX, y: 0)
        ctx.fill(
            Path(rect),
            with: .linearGradient(
                Gradient(colors: [paint.background.opacity(0), paint.background]),
                startPoint: from, endPoint: to))
        if tone == .diff, row.kind == .added || row.kind == .removed {
            let tint = row.kind == .added ? paint.addBg : paint.delBg
            ctx.fill(
                Path(rect),
                with: .linearGradient(
                    Gradient(colors: [tint.opacity(0), tint]), startPoint: from, endPoint: to))
        }
    }
}

// MARK: - Syntax

/// A small lexer for the `[syntax]` classes of diff lines: keywords, strings, numbers,
/// types (capitalised names), functions (a name before `(`), comments and punctuation, per
/// line, for the languages a session most often edits. Lines are lexed alone, so a block
/// comment or string that spans lines colours only its own line's part. Unknown files
/// stay in the plain `code` colour.
enum DiffSyntax {
    enum Class: String, CaseIterable, Hashable, Sendable {
        case plain
        case keyword
        case string
        case number
        case type
        case `func`
        case comment
        case punct
    }

    struct Token: Hashable, Sendable {
        /// UTF-8 bytes of the line.
        var range: Range<Int>
        var cls: Class
    }

    /// A family of languages that lex alike.
    struct Language: Hashable, Sendable {
        var keywords: Set<String>
        /// `//` comments (else `#`).
        var slashComments: Bool
        var hashComments: Bool
        /// `'a` is a lifetime, not a character.
        var lifetimes = false
        var backticks = false
    }

    static let cLike: Set<String> = [
        "if", "else", "for", "while", "do", "return", "break", "continue", "switch", "case",
        "default", "struct", "enum", "const", "static", "void", "true", "false", "null",
        "new", "class", "public", "private", "protected", "import", "package", "this",
        "try", "catch", "throw", "throws", "finally", "extends", "implements", "interface",
        "final", "abstract", "typedef", "sizeof", "goto", "volatile", "extern", "inline",
        "int", "char", "long", "short", "float", "double", "bool", "unsigned", "signed",
        "auto", "nullptr", "namespace", "template", "typename", "using", "virtual",
        "override", "fun", "val", "var", "object", "when", "is", "in", "as", "super",
    ]

    static let rust = Language(
        keywords: [
            "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else",
            "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match",
            "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct",
            "super", "trait", "true", "type", "unsafe", "use", "where", "while",
        ], slashComments: true, hashComments: false, lifetimes: true)
    static let swift = Language(
        keywords: [
            "associatedtype", "class", "deinit", "enum", "extension", "fileprivate", "func",
            "import", "init", "inout", "internal", "let", "open", "operator", "private",
            "protocol", "public", "static", "struct", "subscript", "typealias", "var", "break",
            "case", "continue", "default", "defer", "do", "else", "fallthrough", "for",
            "guard", "if", "in", "repeat", "return", "switch", "where", "while", "as", "catch",
            "false", "is", "nil", "rethrows", "super", "self", "Self", "throw", "throws", "true",
            "try", "async", "await", "some", "any", "final", "override", "mutating", "lazy",
            "weak", "actor", "nonisolated", "let",
        ], slashComments: true, hashComments: false)
    static let python = Language(
        keywords: [
            "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class",
            "continue", "def", "del", "elif", "else", "except", "finally", "for", "from",
            "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass",
            "raise", "return", "try", "while", "with", "yield", "self", "match", "case",
        ], slashComments: false, hashComments: true)
    static let script = Language(
        keywords: [
            "break", "case", "catch", "class", "const", "continue", "debugger", "default",
            "delete", "do", "else", "export", "extends", "false", "finally", "for", "function",
            "if", "import", "in", "instanceof", "let", "new", "null", "return", "super",
            "switch", "this", "throw", "true", "try", "typeof", "undefined", "var", "void",
            "while", "with", "yield", "async", "await", "of", "from", "as", "interface",
            "type", "enum", "implements", "private", "public", "protected", "readonly",
        ], slashComments: true, hashComments: false, backticks: true)
    static let go = Language(
        keywords: [
            "break", "case", "chan", "const", "continue", "default", "defer", "else",
            "fallthrough", "for", "func", "go", "goto", "if", "import", "interface", "map",
            "package", "range", "return", "select", "struct", "switch", "type", "var", "nil",
            "true", "false",
        ], slashComments: true, hashComments: false, backticks: true)
    static let shell = Language(
        keywords: [
            "if", "then", "else", "elif", "fi", "for", "in", "do", "done", "while", "until",
            "case", "esac", "function", "return", "export", "local", "set", "unset", "exit",
        ], slashComments: false, hashComments: true)
    static let ruby = Language(
        keywords: [
            "def", "end", "if", "elsif", "else", "unless", "while", "until", "for", "in", "do",
            "return", "class", "module", "self", "nil", "true", "false", "and", "or", "not",
            "then", "yield", "begin", "rescue", "ensure", "require", "attr_reader",
        ], slashComments: false, hashComments: true)
    static let config = Language(
        keywords: ["true", "false", "null"], slashComments: false, hashComments: true)

    /// The class of a host token (`low_view::highlight`); `nil` for plain text.
    static func of(_ tok: Tok?) -> Class? {
        switch tok {
        case .keyword: .keyword
        case .string: .string
        case .comment: .comment
        case .number: .number
        case .type: .type
        case .func: .func
        case .punct: .punct
        case .unknown, nil: nil
        }
    }

    /// A line's tokens from the host's runs over its UTF-8 bytes (`DiffLine.c`): plain runs
    /// left out, runs past the line's end cut to it.
    static func tokens(runs: [DiffRun], length: Int) -> [Token] {
        var out: [Token] = []
        var at = 0
        for run in runs where run.len > 0 {
            guard at < length else { break }
            let end = min(at + run.len, length)
            if let cls = of(run.tok) {
                if let last = out.last, last.cls == cls, last.range.upperBound == at {
                    out[out.count - 1].range = last.range.lowerBound..<end
                } else {
                    out.append(Token(range: at..<end, cls: cls))
                }
            }
            at = end
        }
        return out
    }

    /// The rows' classes (D2-17): each row's from the host when it sent them, else lexed
    /// when the language is known; `nil` when no row has any.
    static func classes(_ rows: [DiffRow], language: Language?) -> [[Token]]? {
        guard language != nil || rows.contains(where: { $0.classes != nil }) else { return nil }
        return rows.map { row in
            if let runs = row.classes {
                return tokens(runs: runs, length: row.text.utf8.count)
            }
            return language.map { tokens(row.text, $0) } ?? []
        }
    }

    /// The language of a path, by its extension; nil for one it does not know.
    static func language(_ path: String) -> Language? {
        let ext = (path as NSString).pathExtension.lowercased()
        switch ext {
        case "rs": return rust
        case "swift": return swift
        case "py", "pyi": return python
        case "js", "jsx", "ts", "tsx", "mjs", "cjs": return script
        case "go": return go
        case "c", "h", "cc", "cpp", "cxx", "hpp", "hh", "m", "mm", "java", "kt", "kts", "cs",
            "scala", "dart":
            return Language(keywords: cLike, slashComments: true, hashComments: false)
        case "sh", "bash", "zsh", "fish": return shell
        case "rb": return ruby
        case "toml", "yaml", "yml": return config
        default: return nil
        }
    }

    /// A line's tokens that are not plain, in order (UTF-8 ranges).
    static func tokens(_ line: String, _ lang: Language) -> [Token] {
        let b = Array(line.utf8)
        var out: [Token] = []
        var i = 0
        func isWordStart(_ c: UInt8) -> Bool {
            (c >= 65 && c <= 90) || (c >= 97 && c <= 122) || c == 95 || c >= 0x80
        }
        func isWord(_ c: UInt8) -> Bool { isWordStart(c) || (c >= 48 && c <= 57) }
        func add(_ a: Int, _ e: Int, _ c: Class) {
            if let last = out.last, last.cls == c, last.range.upperBound == a {
                out[out.count - 1].range = last.range.lowerBound..<e
            } else {
                out.append(Token(range: a..<e, cls: c))
            }
        }
        while i < b.count {
            let c = b[i]
            if c == 32 || c == 9 {
                i += 1
                continue
            }
            if lang.slashComments, c == 47, i + 1 < b.count, b[i + 1] == 47 {
                add(i, b.count, .comment)
                break
            }
            if lang.slashComments, c == 47, i + 1 < b.count, b[i + 1] == 42 {
                var j = i + 2
                while j + 1 < b.count, !(b[j] == 42 && b[j + 1] == 47) { j += 1 }
                let end = min(j + 2, b.count)
                add(i, end, .comment)
                i = end
                continue
            }
            if lang.hashComments, c == 35 {
                add(i, b.count, .comment)
                break
            }
            if lang.slashComments, c == 42, out.isEmpty,
                b[..<i].allSatisfy({ $0 == 32 || $0 == 9 }),
                i + 1 >= b.count || b[i + 1] == 32 || b[i + 1] == 47
            {
                // A continuation line of a block comment (" * text").
                add(i, b.count, .comment)
                break
            }
            if c == 34 || (c == 39 && !lang.lifetimes) || (c == 96 && lang.backticks)
                || (c == 39 && lang.lifetimes && i + 2 < b.count && b[i + 2] == 39)
                || (c == 39 && lang.lifetimes && i + 1 < b.count && b[i + 1] == 92)
            {
                var j = i + 1
                while j < b.count, b[j] != c {
                    j += b[j] == 92 ? 2 : 1
                }
                let end = min(j + 1, b.count)
                add(i, end, .string)
                i = end
                continue
            }
            if c == 39, lang.lifetimes, i + 1 < b.count, isWordStart(b[i + 1]) {
                var j = i + 1
                while j < b.count, isWord(b[j]) { j += 1 }
                add(i, j, .type)
                i = j
                continue
            }
            if c >= 48 && c <= 57 {
                var j = i + 1
                while j < b.count,
                    isWord(b[j])
                        || (b[j] == 46 && j + 1 < b.count && b[j + 1] >= 48 && b[j + 1] <= 57)
                {
                    j += 1
                }
                add(i, j, .number)
                i = j
                continue
            }
            if isWordStart(c) {
                var j = i + 1
                while j < b.count, isWord(b[j]) { j += 1 }
                let word = String(decoding: b[i..<j], as: UTF8.self)
                var k = j
                while k < b.count, b[k] == 32 { k += 1 }
                if lang.keywords.contains(word) {
                    add(i, j, .keyword)
                } else if k < b.count, b[k] == 40 || (b[k] == 33 && lang.lifetimes) {
                    add(i, j, .func)
                } else if c >= 65 && c <= 90 {
                    add(i, j, .type)
                }
                i = j
                continue
            }
            add(i, i + 1, .punct)
            i += 1
        }
        return out
    }
}
