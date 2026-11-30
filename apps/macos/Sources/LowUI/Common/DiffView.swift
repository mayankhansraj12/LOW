import LowModels
import LowProtocol
import SwiftUI

/// The diff view (ui-spec 5.23): one component for the approval preview and edit tool
/// cards. Rows are 18 high in `code_small`, drawn by `DiffLinesCanvas`: the old and new
/// line numbers in two columns, or one below 560 wide; a marker column; then the code,
/// wrapped for the width with a hanging indent and a continuation mark, so nothing is cut;
/// changed words of paired lines marked; `[syntax]` colours where the path says the
/// language. Added and removed lines are filled across the whole width. More than 400
/// lines show the first 200 and "Show all n lines".
///
///     DiffView(lines: approval.preview, path: "src/parse.rs", maxVisibleLines: 18)
///     DiffView(unified: toolOutput)
public struct DiffView: View {
    let content: DiffBody
    let path: String?
    let maxVisibleLines: Int?
    @State private var showAll = false
    @State private var top = 0
    @FocusState private var isFocused: Bool
    @Environment(\.look) private var look

    /// A diff as the host sends it (`DiffLine`s, numbered or not).
    /// - Parameters:
    ///   - path: names the view for assistive technology ("Diff of src/parse.rs").
    ///   - maxVisibleLines: at most this many lines high, then it scrolls (the approval
    ///     preview: 18). Without it the view is as high as its rows, for a parent that
    ///     scrolls.
    public init(lines: [DiffLine], path: String? = nil, maxVisibleLines: Int? = nil) {
        self.content = DiffNumbering.body(lines)
        self.path = path
        self.maxVisibleLines = maxVisibleLines
    }

    /// A unified diff as text (an edit tool's output).
    public init(unified: String, path: String? = nil, maxVisibleLines: Int? = nil) {
        self.init(
            lines: DiffNumbering.parse(unified: unified), path: path,
            maxVisibleLines: maxVisibleLines)
    }

    /// The one-number form is used below 560 (`layout.diff_one_number_below`).
    public static func usesOneColumn(width: CGFloat) -> Bool {
        width < Tokens.Layout.diffOneNumberBelow
    }

    /// The rows shown: all of them, or the first 200 of more than 400 until "Show all".
    public static func shown(_ rows: [DiffRow], showAll: Bool) -> [DiffRow] {
        rows.count > Tokens.Limits.diffLines && !showAll
            ? Array(rows.prefix(Tokens.Limits.diffHead)) : rows
    }

    /// Role, name and value (8.3): a read-only text area named "Diff of {path}", its lines
    /// read as "added: …", "removed: …".
    public nonisolated static func descriptor(path: String?, rows: [DiffRow]) -> A11yDescriptor {
        let lines = rows.compactMap { row -> String? in
            switch row.kind {
            case .added: "added: \(row.text)"
            case .removed: "removed: \(row.text)"
            case .context: row.text
            case .hunk, .note: nil
            }
        }
        return A11yDescriptor(
            .textArea, A11y.diff(path ?? ""), value: lines.joined(separator: "\n"))
    }

    public var body: some View {
        switch content {
        case .binary:
            message("Binary file changed")
        case .tooLarge(let bytes):
            message("Too large to show (\(StatusFormat.bytes(bytes)))")
        case .rows(let rows):
            let shown = DiffView.shown(rows, showAll: showAll)
            VStack(alignment: .leading, spacing: 0) {
                if let maxVisibleLines {
                    scrolling(shown, max: maxVisibleLines)
                } else {
                    table(shown)
                }
                if shown.count < rows.count {
                    LowButton(
                        "Show all \(StatusFormat.count(rows.count)) lines", variant: .ghost,
                        size: .small
                    ) { showAll = true }
                    .padding(.horizontal, Tokens.Space.sp12)
                    .padding(.vertical, Tokens.Space.sp4)
                }
            }
            .accessibility(DiffView.descriptor(path: path, rows: shown), grouping: .combine)
        }
    }

    private func message(_ text: String) -> some View {
        Text(text)
            .lowFont(.small)
            .foregroundStyle(look.color(.textMuted))
            .padding(.horizontal, Tokens.Space.sp12)
            .padding(.vertical, Tokens.Space.sp8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibility(A11yDescriptor(.textArea, A11y.diff(path ?? ""), value: text))
    }

    private func table(_ rows: [DiffRow]) -> some View {
        DiffViewLines(rows: rows, path: path)
    }

    /// At most `max` lines high, then it scrolls; with focus, Up and Down move a line, Page
    /// Up and Page Down a page, N and P to the next and previous hunk (5.23).
    private func scrolling(_ rows: [DiffRow], max: Int) -> some View {
        let lineHeight = look.lineHeight(.codeSmall)
        let page = Swift.max(1, max - 1)
        return ScrollViewReader { proxy in
            ScrollView(.vertical) {
                DiffViewLines(rows: rows, path: path, anchors: true)
            }
            .frame(maxHeight: lineHeight * CGFloat(max))
            .fixedSize(horizontal: false, vertical: true)
            .focusable()
            .focused($isFocused)
            .focusEffectDisabled()
            .onKeyPress(keys: [.upArrow, .downArrow, .pageUp, .pageDown, "n", "p"]) { press in
                let hunks = rows.indices.filter { rows[$0].kind == .hunk }
                switch press.key {
                case .upArrow: top -= 1
                case .downArrow: top += 1
                case .pageUp: top -= page
                case .pageDown: top += page
                case "n": top = hunks.first { $0 > top } ?? top
                default: top = hunks.last { $0 < top } ?? top
                }
                top = Swift.min(Swift.max(0, top), Swift.max(0, rows.count - 1))
                proxy.scrollTo(rows[top].id, anchor: .top)
                return .handled
            }
            .focusRing(isFocused, corner: 0, inside: true)
        }
    }
}

/// The rows of a diff for the diff view: each hunk's header band across the width
/// (`code_small` in `text_muted` on the `hover` layer, cut with an ellipsis), then its
/// lines in one Canvas (`DiffLinesCanvas`), wrapped for the width with a hanging indent;
/// two number columns from 560 wide, else one.
struct DiffViewLines: View {
    let rows: [DiffRow]
    /// The file, for the syntax colours.
    var path: String?
    /// Give each line an id the keys scroll to.
    var anchors = false
    @State private var width: CGFloat = 0
    @Environment(\.look) private var look

    /// The rows cut at the hunk headers: each header, and the lines up to the next.
    static func segments(_ rows: [DiffRow]) -> [(header: DiffRow?, lines: [DiffRow])] {
        var out: [(header: DiffRow?, lines: [DiffRow])] = []
        var header: DiffRow?
        var lines: [DiffRow] = []
        for row in rows {
            if row.kind == .hunk {
                if header != nil || !lines.isEmpty { out.append((header, lines)) }
                header = row
                lines = []
            } else {
                lines.append(row)
            }
        }
        if header != nil || !lines.isEmpty { out.append((header, lines)) }
        return out
    }

    var body: some View {
        let largest = rows.reduce(1) { Swift.max($0, $1.old ?? 0, $1.new ?? 0) }
        let numbers: DiffNumbers = DiffView.usesOneColumn(width: width) ? .one : .two
        let metrics = DiffMetrics(
            look: look, digits: ReviewLayout.digits(largest), numbers: numbers)
        let cols = metrics.cols(Swift.max(width, 120), scale: look.textScale)
        let segments = DiffViewLines.segments(rows)
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(segments.enumerated()), id: \.offset) { _, segment in
                if let header = segment.header {
                    Text(header.text)
                        .lowFont(.codeSmall)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .foregroundStyle(look.color(.textMuted))
                        .padding(.horizontal, Tokens.Space.sp12)
                        .frame(maxWidth: .infinity, minHeight: look.scaled(24), alignment: .leading)
                        .background(look.layer(.hover))
                        .id(header.id)
                }
                if !segment.lines.isEmpty, width > 0 {
                    let layout = DiffLayout(
                        rows: segment.lines, cols: cols, trim: 0, wrap: true,
                        language: path.flatMap(DiffSyntax.language))
                    DiffLinesCanvas(
                        layout: layout, range: 0..<layout.visual.count, metrics: metrics
                    )
                    .equatable()
                    .background(alignment: .topLeading) {
                        if anchors {
                            VStack(spacing: 0) {
                                ForEach(Array(segment.lines.enumerated()), id: \.element.id) {
                                    i, row in
                                    Color.clear
                                        .frame(
                                            height: CGFloat(layout.rowCount(of: i)) * metrics.row
                                        )
                                        .id(row.id)
                                }
                            }
                        }
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .onGeometryChange(for: CGFloat.self) {
            $0.size.width
        } action: {
            width = $0
        }
    }
}
