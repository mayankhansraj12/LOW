import AppKit
import LowModels
import SwiftUI

/// The layouts of the Review tab's hunks, kept by what they depend on (1.15: "wraps are
/// cached by line, columns and trim"), so scrolling, hovering and keeping draw again
/// without laying out again.
@MainActor enum DiffLayoutCache {
    struct Key: Hashable {
        var path: String
        var hunk: String
        var firstRow: Int
        var count: Int
        var cols: Int
        var trim: Int
        var wrap: Bool
    }

    private static var store: [Key: DiffLayout] = [:]
    static let capacity = 600

    static func layout(
        path: String, hunk: String, rows: [DiffRow], cols: Int, trim: Int, wrap: Bool,
        marks: [Int: [Range<Int>]]? = nil
    ) -> DiffLayout {
        let key = Key(
            path: path, hunk: hunk, firstRow: rows.first?.id ?? -1, count: rows.count, cols: cols,
            trim: trim, wrap: wrap)
        if let known = store[key], known.rows == rows { return known }
        if store.count >= capacity { store.removeAll(keepingCapacity: true) }
        let made = DiffLayout(
            rows: rows, cols: cols, trim: trim, wrap: wrap, language: DiffSyntax.language(path),
            marks: marks)
        store[key] = made
        return made
    }
}

/// Where a hunk's comments sit (1.8): each saved draft and the open field under the line
/// it ends on, so the hunk's rows are drawn in segments between them.
struct ReviewAnchors {
    /// Saved drafts by the index of the line they end on.
    var after: [Int: [ReviewComment]] = [:]
    /// The open field's line.
    var editorAt: Int?
    var editor: ReviewComment?
    /// Drafts whose lines the filter hides: after the last row.
    var orphans: [ReviewComment] = []

    @MainActor init(model: InspectorModel, path: String, hunk: ReviewHunk, rows: [DiffRow]) {
        let open = model.composing.flatMap { c in
            c.path == path && ReviewAnchors.inHunk(c, hunk) ? c : nil
        }
        for draft in model.drafts where draft.path == path && ReviewAnchors.inHunk(draft, hunk) {
            if draft.id == open?.id { continue }
            if let at = rows.firstIndex(where: { ReviewAnchors.ends(draft, at: $0) }) {
                after[at, default: []].append(draft)
            } else {
                orphans.append(draft)
            }
        }
        if let open {
            editor = open
            editorAt = rows.firstIndex { ReviewAnchors.ends(open, at: $0) } ?? rows.indices.last
        }
    }

    /// The lines between comments: `0..<n` cut after each line a comment ends on.
    func segments(_ n: Int) -> [Range<Int>] {
        var cuts = Set(after.keys)
        if let editorAt { cuts.insert(editorAt) }
        var out: [Range<Int>] = []
        var lo = 0
        for at in cuts.sorted() where at >= lo && at < n {
            out.append(lo..<(at + 1))
            lo = at + 1
        }
        if lo < n { out.append(lo..<n) }
        return out
    }

    /// A comment's last line is this row, on its side.
    static func ends(_ comment: ReviewComment, at row: DiffRow) -> Bool {
        let last = comment.end ?? comment.line
        switch comment.side {
        case .old: return row.kind == .removed && row.old == last
        case .new: return row.kind != .removed && row.new == last
        }
    }

    /// A comment's lines are in a hunk.
    static func inHunk(_ comment: ReviewComment, _ hunk: ReviewHunk) -> Bool {
        let range = comment.side == .old ? hunk.oldStart...hunk.oldEnd : hunk.newStart...hunk.newEnd
        return range.contains(comment.line)
    }
}

/// A hunk's lines as one column (the inspector, a one-sided hunk in review mode): drawn
/// in segments between its comments, each segment one Canvas.
struct ReviewUnifiedLines: View {
    let model: InspectorModel
    let path: String
    let hunk: ReviewHunk
    let rows: [DiffRow]
    let geometry: ReviewGeometry
    let digits: Int
    let tone: DiffTone
    let trim: Int
    @Environment(\.look) private var look

    var body: some View {
        let numbers: DiffNumbers = tone == .muted ? .old : tone == .plain ? .new : geometry.numbers
        let metrics = DiffMetrics(look: look, digits: digits, numbers: numbers)
        let cols = metrics.cols(geometry.width, scale: look.textScale)
        let layout = DiffLayoutCache.layout(
            path: path, hunk: hunk.key, rows: rows, cols: cols, trim: trim,
            wrap: geometry.prefs.wrap, marks: hunk.marks)
        let anchors = ReviewAnchors(model: model, path: path, hunk: hunk, rows: rows)
        VStack(alignment: .leading, spacing: 0) {
            ForEach(anchors.segments(rows.count), id: \.lowerBound) { lines in
                ReviewLinesCanvas(
                    model: model, path: path, hunk: hunk, layout: layout, lines: lines,
                    metrics: metrics, tone: tone, visibleCols: cols)
                let last = lines.upperBound - 1
                ForEach(anchors.after[last] ?? []) { draft in
                    ReviewCommentNote(model: model, comment: draft)
                        .padding(.leading, metrics.codeX)
                }
                if anchors.editorAt == last, let open = anchors.editor {
                    ReviewCommentEditor(model: model, comment: open)
                        .padding(.leading, metrics.codeX)
                        .transition(.opacity.combined(with: .move(edge: .top)))
                }
            }
            ForEach(anchors.orphans) { draft in
                ReviewCommentNote(model: model, comment: draft)
                    .padding(.leading, metrics.codeX)
            }
        }
        .background(look.color(.background))
    }
}

/// One segment of a hunk's lines: a Canvas (`DiffLinesCanvas`), and over it, for the line
/// under the pointer only, its number brightened and the comment button in the marker
/// column. A click selects a line, Shift-click the lines to it. Rows are found by y.
struct ReviewLinesCanvas: View {
    let model: InspectorModel
    let path: String
    let hunk: ReviewHunk
    let layout: DiffLayout
    let lines: Range<Int>
    let metrics: DiffMetrics
    let tone: DiffTone
    let visibleCols: Int
    @State private var hovered: Int?
    @Environment(\.look) private var look

    /// The lines' text area (8.3): "Diff of src/lexer.rs", read as "line 62, removed: …".
    static func descriptor(path: String, rows: some Sequence<DiffRow>) -> A11yDescriptor {
        let spoken = rows.compactMap { row -> String? in
            let n = row.number.map { "line \($0), " } ?? ""
            switch row.kind {
            case .added: return "\(n)added: \(row.text)"
            case .removed: return "\(n)removed: \(row.text)"
            case .context: return "\(n)\(row.text)"
            case .hunk, .note: return nil
            }
        }
        return A11yDescriptor(.textArea, A11y.diff(path), value: spoken.joined(separator: "\n"))
    }

    var body: some View {
        let visual = layout.visualRange(lines)
        let selection = model.lineSelection.flatMap { s in
            s.path == path && s.key == hunk.key ? s.rows : nil
        }
        ZStack(alignment: .topLeading) {
            if layout.wrap {
                DiffLinesCanvas(
                    layout: layout, range: visual, metrics: metrics, tone: tone,
                    selection: selection
                )
                .equatable()
            } else {
                DiffLinesCanvas(
                    layout: layout, range: visual, metrics: metrics, tone: tone,
                    selection: selection, part: .gutter
                )
                .equatable()
                ScrollView(.horizontal, showsIndicators: false) {
                    DiffLinesCanvas(
                        layout: layout, range: visual, metrics: metrics, tone: tone,
                        selection: selection, part: .code
                    )
                    .equatable()
                }
                .scrollBounceBehavior(.basedOnSize)
                .padding(.leading, metrics.codeX)
                DiffLinesCanvas(
                    layout: layout, range: visual, metrics: metrics, tone: tone,
                    part: .veil, visibleCols: visibleCols
                )
                .equatable()
                .allowsHitTesting(false)
            }
            if let hovered, lines.contains(hovered) {
                hover(hovered, top: layout.firstOf[hovered] - visual.lowerBound)
            }
        }
        .frame(height: CGFloat(visual.count) * metrics.row)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .onContinuousHover { phase in
            switch phase {
            case .active(let at):
                let line = line(at: at.y, visual: visual)
                if line != hovered { hovered = line }
            case .ended:
                if hovered != nil { hovered = nil }
            }
        }
        .gesture(
            SpatialTapGesture().onEnded { tap in
                guard let line = line(at: tap.location.y, visual: visual) else { return }
                let extend = NSEvent.modifierFlags.contains(.shift)
                model.selectLine(path, hunk, layout.rows[line], extend: extend)
            }
        )
        .accessibility(
            ReviewLinesCanvas.descriptor(path: path, rows: layout.rows[lines]))
    }

    /// The line at a y in the segment.
    private func line(at y: CGFloat, visual: Range<Int>) -> Int? {
        guard y >= 0 else { return nil }
        let i = visual.lowerBound + Int(y / metrics.row)
        guard visual.contains(i) else { return nil }
        return layout.visual[i].line
    }

    /// The hovered line's number in `text_muted` and its comment button: `plus` 12 in a
    /// 16 pt `accent_soft` circle.
    @ViewBuilder private func hover(_ line: Int, top: Int) -> some View {
        let row = layout.rows[line]
        let y = CGFloat(top) * metrics.row
        let numbers: [Int?] =
            switch metrics.numbers {
            case .one: [row.number]
            case .two: [row.old, row.new]
            case .old: [row.old]
            case .new: [row.new]
            case .none: []
            }
        ForEach(Array(numbers.enumerated()), id: \.offset) { i, n in
            if let n {
                Text(String(n))
                    .lowFont(.codeSmall, tabular: true)
                    .foregroundStyle(look.color(.textMuted))
                    .frame(width: metrics.numberW - 5, height: metrics.row, alignment: .trailing)
                    .background(look.color(.background).opacity(0.0001))
                    .offset(x: CGFloat(i) * metrics.numberW, y: y)
                    .allowsHitTesting(false)
            }
        }
        if row.kind != .note, let n = row.kind == .removed ? row.old : row.new {
            CommentDot(line: n) {
                model.selectLine(path, hunk, row, extend: false)
                model.commentOnSelection()
            }
            .frame(width: metrics.markerW + 6, height: metrics.row)
            .offset(x: CGFloat(metrics.numbers.columns) * metrics.numberW - 3, y: y)
        }
    }
}

/// The comment button in the marker column: `plus` 12 in a 16 pt `accent_soft` circle.
struct CommentDot: View {
    let line: Int
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            Interactive { state in
                let side = look.scaled(16)
                return LowIcon(.plus, size: .mini)
                    .foregroundStyle(look.color(state.isPressed ? .onAccent : .accent))
                    .frame(width: side, height: side)
                    .background(
                        Circle().fill(
                            state.isPressed ? look.color(.accent) : look.layer(.accentSoft))
                    )
                    .scaleEffect(state.isHovered && !look.reducesMotion ? 1.1 : 1)
                    .animation(look.spring(.snappy), value: state.isHovered)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .help("\(A11y.commentOnLine(line)) (C)")
        .accessibilityLabel(Text(A11y.commentOnLine(line)))
    }
}

// MARK: - Split

/// A two-sided hunk in review mode's split view (1.13): the old lines at the left, the new
/// at the right, each side wrapped on its own and a pair as tall as its taller side. A cell
/// with no line gets `surface` at half strength. A comment sits in its own side's column.
struct ReviewSplitLines: View {
    let model: InspectorModel
    let path: String
    let hunk: ReviewHunk
    let rows: [DiffRow]
    let geometry: ReviewGeometry
    let digits: Int
    @Environment(\.look) private var look

    var body: some View {
        let half = ((geometry.width - Tokens.Stroke.hairline) / 2).rounded(.down)
        let left = DiffMetrics(look: look, digits: digits, numbers: .old)
        let right = DiffMetrics(look: look, digits: digits, numbers: .new)
        let cols = left.cols(half, scale: look.textScale)
        let layout = DiffLayoutCache.layout(
            path: path, hunk: hunk.key, rows: rows, cols: cols, trim: 0, wrap: geometry.prefs.wrap,
            marks: hunk.marks)
        let pairs = SplitPairs.pairs(rows)
        let anchors = ReviewAnchors(model: model, path: path, hunk: hunk, rows: rows)
        let cuts = ReviewSplitLines.cuts(anchors, pairs: pairs)
        let segments = ReviewSplitLines.segments(pairs.count, cuts: Set(cuts.keys))
        VStack(alignment: .leading, spacing: 0) {
            ForEach(segments, id: \.lowerBound) { range in
                SplitSegment(
                    model: model, path: path, hunk: hunk, layout: layout, pairs: pairs,
                    range: range, left: left, right: right, half: half)
                let lines = cuts[range.upperBound - 1] ?? []
                ForEach(lines, id: \.self) { line in
                    let old = rows[line].kind == .removed
                    HStack(alignment: .top, spacing: 0) {
                        side(old ? line : nil, anchors: anchors, inset: left.codeX)
                            .frame(width: half)
                        Rectangle().fill(look.color(.borderSubtle))
                            .frame(width: Tokens.Stroke.hairline)
                        side(old ? nil : line, anchors: anchors, inset: right.codeX)
                            .frame(maxWidth: .infinity)
                    }
                }
            }
            ForEach(anchors.orphans) { draft in
                ReviewCommentNote(model: model, comment: draft).padding(.leading, right.codeX)
            }
        }
        .background(look.color(.background))
    }

    @ViewBuilder private func side(_ line: Int?, anchors: ReviewAnchors, inset: CGFloat)
        -> some View
    {
        VStack(alignment: .leading, spacing: 0) {
            if let line {
                ForEach(anchors.after[line] ?? []) { draft in
                    ReviewCommentNote(model: model, comment: draft)
                }
                if anchors.editorAt == line, let open = anchors.editor {
                    ReviewCommentEditor(model: model, comment: open)
                }
            }
        }
        .padding(.leading, line == nil ? 0 : inset)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// The lines comments end on, by the pair they are on.
    static func cuts(_ anchors: ReviewAnchors, pairs: [SplitPairs.Pair]) -> [Int: [Int]] {
        func pair(_ line: Int) -> Int? { pairs.firstIndex { $0.left == line || $0.right == line } }
        var out: [Int: [Int]] = [:]
        for line in anchors.after.keys.sorted() {
            if let p = pair(line) { out[p, default: []].append(line) }
        }
        if let at = anchors.editorAt, let p = pair(at), !(out[p]?.contains(at) ?? false) {
            out[p, default: []].append(at)
        }
        return out
    }

    static func segments(_ n: Int, cuts: Set<Int>) -> [Range<Int>] {
        var out: [Range<Int>] = []
        var lo = 0
        for at in cuts.sorted() where at >= lo && at < n {
            out.append(lo..<(at + 1))
            lo = at + 1
        }
        if lo < n { out.append(lo..<n) }
        return out
    }
}

/// Pairs of a split hunk drawn in one Canvas, with the hover and the clicks of
/// `ReviewLinesCanvas` on the side under the pointer.
struct SplitSegment: View {
    let model: InspectorModel
    let path: String
    let hunk: ReviewHunk
    let layout: DiffLayout
    let pairs: [SplitPairs.Pair]
    let range: Range<Int>
    let left: DiffMetrics
    let right: DiffMetrics
    let half: CGFloat
    @State private var hovered: Int?
    @Environment(\.look) private var look

    /// Each pair's height in rows.
    private func heights() -> [Int] {
        pairs[range].map { p in
            max(p.left.map(layout.rowCount) ?? 1, p.right.map(layout.rowCount) ?? 1)
        }
    }

    var body: some View {
        let heights = heights()
        let selection = model.lineSelection.flatMap { s in
            s.path == path && s.key == hunk.key ? s.rows : nil
        }
        let total = CGFloat(heights.reduce(0, +)) * left.row
        ZStack(alignment: .topLeading) {
            SplitCanvas(
                layout: layout, pairs: Array(pairs[range]), heights: heights, left: left,
                right: right, half: half, selection: selection
            )
            .equatable()
            if let hovered, let (y, x, n) = place(of: hovered, heights: heights) {
                CommentDot(line: n) {
                    model.selectLine(path, hunk, layout.rows[hovered], extend: false)
                    model.commentOnSelection()
                }
                .frame(width: left.markerW + 6, height: left.row)
                .offset(x: x + left.numberW - 3, y: y)
            }
        }
        .frame(height: total)
        .contentShape(Rectangle())
        .onContinuousHover { phase in
            switch phase {
            case .active(let at):
                let line = line(at: at, heights: heights)
                if line != hovered { hovered = line }
            case .ended:
                if hovered != nil { hovered = nil }
            }
        }
        .gesture(
            SpatialTapGesture().onEnded { tap in
                guard let line = line(at: tap.location, heights: heights) else { return }
                model.selectLine(
                    path, hunk, layout.rows[line],
                    extend: NSEvent.modifierFlags.contains(.shift))
            }
        )
        .accessibility(
            ReviewLinesCanvas.descriptor(
                path: path,
                rows: pairs[range].flatMap { p in
                    [p.left, p.right == p.left ? nil : p.right].compactMap { $0 }
                }.map { layout.rows[$0] }))
    }

    private func line(at point: CGPoint, heights: [Int]) -> Int? {
        var y: CGFloat = 0
        for (i, h) in heights.enumerated() {
            let next = y + CGFloat(h) * left.row
            if point.y >= y && point.y < next {
                let p = pairs[range.lowerBound + i]
                return point.x < half ? p.left : p.right
            }
            y = next
        }
        return nil
    }

    /// The comment button's place for a line: its pair's y, its side's x and its number.
    private func place(of line: Int, heights: [Int]) -> (CGFloat, CGFloat, Int)? {
        var y: CGFloat = 0
        for (i, h) in heights.enumerated() {
            let p = pairs[range.lowerBound + i]
            let row = layout.rows[line]
            if p.left == line, let n = row.kind == .added ? nil : row.old {
                return (y, 0, n)
            }
            if p.right == line, let n = row.new {
                return (y, half + Tokens.Stroke.hairline, n)
            }
            y += CGFloat(h) * left.row
        }
        return nil
    }
}

/// The Canvas of split pairs: each side's rows from its x, an empty cell on `surface` at
/// half strength, a hairline between the sides.
struct SplitCanvas: View, Equatable {
    let layout: DiffLayout
    let pairs: [SplitPairs.Pair]
    let heights: [Int]
    let left: DiffMetrics
    let right: DiffMetrics
    let half: CGFloat
    let selection: ClosedRange<Int>?
    @Environment(\.look) private var look

    nonisolated static func == (a: SplitCanvas, b: SplitCanvas) -> Bool {
        a.pairs == b.pairs && a.heights == b.heights && a.left == b.left && a.half == b.half
            && a.selection == b.selection && a.layout == b.layout
    }

    var body: some View {
        let paint = DiffPaint(look)
        let font = look.font(.codeSmall)
        let l = DiffPainter(
            layout: layout, metrics: left, tone: .diff, selection: selection, part: .all,
            visibleCols: 0, paint: paint, font: font)
        let r = DiffPainter(
            layout: layout, metrics: right, tone: .diff, selection: selection, part: .all,
            visibleCols: 0, paint: paint, font: font)
        let row = left.row
        let half = half
        let divider = look.color(.borderSubtle)
        let empty = look.color(.surface).opacity(0.5)
        Canvas(rendersAsynchronously: false) { ctx, size in
            var y: CGFloat = 0
            let rightX = half + Tokens.Stroke.hairline
            let rightW = size.width - rightX
            for (i, p) in pairs.enumerated() {
                let h = CGFloat(heights[i]) * row
                for (side, line, x, w) in [
                    (l, p.left, CGFloat(0), half), (r, p.right, rightX, rightW),
                ] {
                    guard let line else {
                        ctx.fill(Path(CGRect(x: x, y: y, width: w, height: h)), with: .color(empty))
                        continue
                    }
                    let range = layout.visualRange(line..<(line + 1))
                    for (n, v) in range.enumerated() {
                        side.draw(&ctx, v, y: y + CGFloat(n) * row, x0: x, width: w)
                    }
                }
                y += h
            }
            ctx.fill(
                Path(CGRect(x: half, y: 0, width: Tokens.Stroke.hairline, height: size.height)),
                with: .color(divider))
        }
        .frame(height: CGFloat(heights.reduce(0, +)) * row)
        .accessibilityHidden(true)
    }
}
