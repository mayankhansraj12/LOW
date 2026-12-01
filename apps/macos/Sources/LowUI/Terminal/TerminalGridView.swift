import AppKit
import LowModels
import LowProtocol
import SwiftUI

/// The size of one cell and where lines go in it: the `term` font's advance wide and its
/// row height tall (6.2), at the look's text size.
public struct TermMetrics: Hashable, Sendable {
    public var fontSize: Double
    public var cellWidth: Double
    public var cellHeight: Double
    /// From the top of a cell: the baseline, the underline and the line through.
    public var baseline: Double
    public var underline: Double
    public var strike: Double

    public init(fontSize: Double, lineHeight: Double) {
        let font = NSFont.monospacedSystemFont(ofSize: fontSize, weight: .regular)
        let advance = ("M" as NSString).size(withAttributes: [.font: font]).width
        self.fontSize = fontSize
        cellWidth = max(Double(advance), 1)
        cellHeight = max(lineHeight, 1)
        baseline =
            Double(font.ascender)
            + max(0, (lineHeight - Double(font.ascender - font.descender + font.leading)) / 2)
        underline = min(baseline - Double(font.underlinePosition) + 0.5, cellHeight - 0.5)
        strike = baseline - Double(font.xHeight) / 2
    }

    /// The cell of the look's `term` step.
    public static func of(_ look: Look) -> TermMetrics {
        TermMetrics(fontSize: look.fontSize(.term), lineHeight: look.lineHeight(.term))
    }

    func rect(x: Int, y: Int = 0, width: Int) -> CGRect {
        CGRect(
            x: Double(x) * cellWidth, y: Double(y) * cellHeight, width: Double(width) * cellWidth,
            height: cellHeight)
    }
}

/// The theme's colours the grid needs: cells with default colours use `text` on
/// `background`; the selection is `selection`; the cursor is `text` (6.2).
public struct TermPalette: Hashable, Sendable {
    public var text: Rgb
    public var background: Rgb
    public var selection: Rgb

    public init(text: Rgb, background: Rgb, selection: Rgb) {
        self.text = text
        self.background = background
        self.selection = selection
    }

    public init(_ look: Look) {
        self.init(
            text: look.palette.rgb(.text), background: look.palette.rgb(.background),
            selection: look.palette.rgb(.selection))
    }

    /// A run's colours after reverse and dim, and whether its background is painted (a
    /// colour of its own, or reverse).
    public func colors(fg: String?, bg: String?, a: TermAttr) -> (fg: Rgb, bg: Rgb, fill: Bool) {
        var front = fg.flatMap(Rgb.init(hex:)) ?? text
        var back = bg.flatMap(Rgb.init(hex:)) ?? background
        var fill = bg != nil
        if a.contains(.reverse) {
            swap(&front, &back)
            fill = true
        }
        if a.contains(.dim) { front = TermPalette.mix(front, back, 0.45) }
        return (front, back, fill)
    }

    /// `a` moved `t` of the way to `b`.
    public static func mix(_ a: Rgb, _ b: Rgb, _ t: Double) -> Rgb {
        func m(_ x: UInt8, _ y: UInt8) -> UInt8 {
            UInt8((Double(x) + (Double(y) - Double(x)) * t).rounded())
        }
        return Rgb(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b))
    }
}

/// The grid: one drawing per row, each redrawn only when its row, its part of the
/// selection, the cell size or the colours change; the cursor and the input method's text
/// above them, on their own, so moving the cursor redraws one cell.
struct TerminalGridView: View {
    let model: TerminalModel
    let metrics: TermMetrics
    let palette: TermPalette
    let focused: Bool

    var body: some View {
        let cols = model.cols
        let selection = model.selection
        ZStack(alignment: .topLeading) {
            VStack(spacing: 0) {
                ForEach(0..<model.rows, id: \.self) { y in
                    TermRowView(
                        line: model.lines[y], cols: cols,
                        selected: selection?.columns(row: y, cols: cols), metrics: metrics,
                        palette: palette
                    )
                    .equatable()
                }
            }
            TermCursorLayer(model: model, metrics: metrics, palette: palette, focused: focused)
        }
        .frame(
            width: Double(cols) * metrics.cellWidth,
            height: Double(model.rows) * metrics.cellHeight, alignment: .topLeading
        )
        .accessibilityHidden(true)
    }
}

/// One row, drawn from its runs: backgrounds, the selection, text, then underlines and
/// lines through.
struct TermRowView: View, Equatable {
    let line: TermLine?
    let cols: Int
    let selected: Range<Int>?
    let metrics: TermMetrics
    let palette: TermPalette

    var body: some View {
        Canvas { context, _ in
            TermDraw.row(
                TermRow.spans(line, cols: cols), selected: selected, in: &context,
                metrics: metrics, palette: palette)
        }
        .frame(width: Double(cols) * metrics.cellWidth, height: metrics.cellHeight)
    }
}

enum TermDraw {
    static func font(_ a: TermAttr, size: Double) -> Font {
        let font = Font.system(
            size: size, weight: a.contains(.bold) ? .semibold : .regular, design: .monospaced)
        return a.contains(.italic) ? font.italic() : font
    }

    static func row(
        _ spans: [TermSpan], selected: Range<Int>?, in context: inout GraphicsContext,
        metrics: TermMetrics, palette: TermPalette
    ) {
        for span in spans {
            let c = palette.colors(fg: span.fg, bg: span.bg, a: span.a)
            if c.fill {
                context.fill(
                    Path(metrics.rect(x: span.x, width: span.width)), with: .color(Color(c.bg)))
            }
        }
        if let selected {
            context.fill(
                Path(metrics.rect(x: selected.lowerBound, width: selected.count)),
                with: .color(Color(palette.selection)))
        }
        for span in spans {
            let c = palette.colors(fg: span.fg, bg: span.bg, a: span.a)
            pieces(span.pieces, a: span.a, color: Color(c.fg), in: &context, metrics: metrics)
            lines(span, color: Color(c.fg), in: &context, metrics: metrics)
        }
    }

    /// The block elements of the header's mark: the part of the cell each fills (left, top,
    /// right, bottom, as fractions of it). They are drawn as rectangles, not from the font,
    /// whose glyphs would leave gaps between rows taller than the font.
    static func block(_ text: String) -> (Double, Double, Double, Double)? {
        switch text {
        case "█": return (0, 0, 1, 1)
        case "▀": return (0, 0, 1, 0.5)
        case "▄": return (0, 0.5, 1, 1)
        case "▌": return (0, 0, 0.5, 1)
        case "▐": return (0.5, 0, 1, 1)
        default: return nil
        }
    }

    /// Text of one style: ASCII at the font's own advance, which is the cell's width; block
    /// elements filled edge to edge; any other grapheme centred on its cells and narrowed if
    /// it is wider than them.
    static func pieces(
        _ pieces: [TermPiece], a: TermAttr, color: Color, in context: inout GraphicsContext,
        metrics: TermMetrics
    ) {
        let font = font(a, size: metrics.fontSize)
        for piece in pieces where piece.text.contains(where: { !$0.isWhitespace }) {
            let cell = metrics.rect(x: piece.x, width: piece.width)
            if !piece.ascii, let (l, t, r, b) = block(piece.text) {
                let part = CGRect(
                    x: cell.minX + cell.width * l, y: cell.minY + cell.height * t,
                    width: cell.width * (r - l), height: cell.height * (b - t))
                context.fill(Path(part), with: .color(color))
                continue
            }
            let text = context.resolve(Text(piece.text).font(font).foregroundColor(color))
            if piece.ascii {
                context.draw(text, at: CGPoint(x: cell.minX, y: 0), anchor: .topLeading)
                continue
            }
            let width = text.measure(in: CGSize(width: 1000, height: 1000)).width
            if width <= cell.width {
                context.draw(
                    text, at: CGPoint(x: cell.minX + (cell.width - width) / 2, y: 0),
                    anchor: .topLeading)
            } else {
                var narrow = context
                narrow.translateBy(x: cell.minX, y: 0)
                narrow.scaleBy(x: cell.width / width, y: 1)
                narrow.draw(text, at: .zero, anchor: .topLeading)
            }
        }
    }

    static func lines(
        _ span: TermSpan, color: Color, in context: inout GraphicsContext, metrics: TermMetrics
    ) {
        let rect = metrics.rect(x: span.x, width: span.width)
        for (attr, y) in [(TermAttr.underline, metrics.underline), (.crossedOut, metrics.strike)]
        where span.a.contains(attr) {
            var path = Path()
            path.move(to: CGPoint(x: rect.minX, y: y))
            path.addLine(to: CGPoint(x: rect.maxX, y: y))
            context.stroke(path, with: .color(color), lineWidth: 1)
        }
    }
}

/// The cursor and the input method's text. The cursor is a filled block in `text`, the
/// glyph under it in `background`, while the grid has the keyboard focus, and an outline
/// when it has not (6.2); there is no focus ring.
struct TermCursorLayer: View {
    let model: TerminalModel
    let metrics: TermMetrics
    let palette: TermPalette
    let focused: Bool

    var body: some View {
        if let cursor = model.cursor ?? (model.composing.isEmpty ? nil : TermCursor(x: 0, y: 0)),
            cursor.y < model.rows, cursor.x < max(model.cols, 1)
        {
            let under = TermRow.piece(at: cursor.x, in: model.lines[cursor.y], cols: model.cols)
            Group {
                if model.composing.isEmpty {
                    TermCursorView(
                        piece: under?.0, span: under?.1, metrics: metrics, palette: palette,
                        focused: focused
                    )
                    .equatable()
                } else {
                    TermCompositionView(text: model.composing, metrics: metrics, palette: palette)
                }
            }
            .offset(
                x: Double(under?.0.x ?? cursor.x) * metrics.cellWidth,
                y: Double(cursor.y) * metrics.cellHeight)
        }
    }
}

struct TermCursorView: View, Equatable {
    let piece: TermPiece?
    let span: TermSpan?
    let metrics: TermMetrics
    let palette: TermPalette
    let focused: Bool

    var body: some View {
        let width = piece?.width ?? 1
        Canvas { context, size in
            let rect = CGRect(origin: .zero, size: size)
            guard focused else {
                context.stroke(
                    Path(rect.insetBy(dx: 0.5, dy: 0.5)), with: .color(Color(palette.text)),
                    lineWidth: 1)
                return
            }
            context.fill(Path(rect), with: .color(Color(palette.text)))
            if let piece, let span {
                var cell = piece
                cell.x = 0
                TermDraw.pieces(
                    [cell], a: span.a, color: Color(palette.background), in: &context,
                    metrics: metrics)
            }
        }
        .frame(width: Double(width) * metrics.cellWidth, height: metrics.cellHeight)
        .allowsHitTesting(false)
    }
}

/// Text an input method is composing, at the cursor, underlined (6.2, Input).
struct TermCompositionView: View {
    let text: String
    let metrics: TermMetrics
    let palette: TermPalette

    var body: some View {
        let width = text.reduce(0) { $0 + TermWidth.columns($1) }
        Text(text)
            .font(TermDraw.font([], size: metrics.fontSize))
            .underline()
            .foregroundStyle(Color(palette.text))
            .fixedSize()
            .frame(
                minWidth: Double(width) * metrics.cellWidth, minHeight: metrics.cellHeight,
                alignment: .leading
            )
            .background(Color(palette.background))
            .allowsHitTesting(false)
    }
}
