import LowModels
import LowProtocol
import SwiftUI

/// The diff view (ui-spec 5.23): one component for the approval preview, edit tool cards
/// and the Changes tab. Rows are 18 high in `code_small`; the old and new line numbers
/// stand in two columns 32 wide, or in one column 36 wide when the view is narrower than
/// 420; a marker column 16 wide; then the code, which scrolls sideways as one while the
/// numbers and markers stay. Added and removed lines are filled across the whole width.
/// More than 400 lines show the first 200 and "Show all n lines".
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

    /// The one-number form is used below 420 (`layout.diff_one_number_below`).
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
        // Two number columns when the view is 420 wide or more, else one.
        ViewThatFits(in: .horizontal) {
            DiffTable(rows: rows, oneColumn: false)
                .frame(
                    minWidth: Tokens.Layout.diffOneNumberBelow,
                    idealWidth: Tokens.Layout.diffOneNumberBelow, maxWidth: .infinity,
                    alignment: .leading)
            DiffTable(rows: rows, oneColumn: true)
        }
    }

    /// At most `max` lines high, then it scrolls; with focus, Up and Down move a line, Page
    /// Up and Page Down a page, N and P to the next and previous hunk (5.23).
    private func scrolling(_ rows: [DiffRow], max: Int) -> some View {
        let lineHeight = look.lineHeight(.codeSmall)
        let height = rows.reduce(CGFloat(0)) { $0 + DiffTable.height(of: $1, look: look) }
        let visible = min(height, lineHeight * CGFloat(max))
        let page = Swift.max(1, max - 1)
        return ScrollViewReader { proxy in
            ScrollView(.vertical) {
                table(rows)
            }
            .frame(height: visible)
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

/// The rows of a diff: the numbers and markers at the left, the code scrolling sideways at
/// the right, and behind both the fills and the hunk headers across the whole width.
struct DiffTable: View {
    let rows: [DiffRow]
    let oneColumn: Bool
    @Environment(\.look) private var look

    /// A row's height: 24 for a hunk header, else the line height of `code_small` (18).
    static func height(of row: DiffRow, look: Look) -> CGFloat {
        row.kind == .hunk ? look.scaled(24) : look.lineHeight(.codeSmall)
    }

    var body: some View {
        ZStack(alignment: .topLeading) {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(rows) { row in band(row) }
            }
            HStack(alignment: .top, spacing: 0) {
                VStack(alignment: .leading, spacing: 0) {
                    // The rows' ids, for the keys: the gutter scrolls only up and down.
                    ForEach(rows) { row in gutter(row).id(row.id) }
                }
                ScrollView(.horizontal) {
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(rows) { row in code(row) }
                    }
                    .textSelection(.enabled)
                }
                .scrollIndicators(.automatic)
            }
        }
        .lowFont(.codeSmall)
    }

    /// The fill across the whole width, and a hunk header's text, which is cut with an
    /// ellipsis rather than scrolled.
    @ViewBuilder private func band(_ row: DiffRow) -> some View {
        let height = DiffTable.height(of: row, look: look)
        switch row.kind {
        case .hunk:
            Text(row.text)
                .lineLimit(1)
                .truncationMode(.tail)
                .foregroundStyle(look.color(.textMuted))
                .padding(.horizontal, Tokens.Space.sp12)
                .frame(
                    maxWidth: .infinity, minHeight: height, maxHeight: height, alignment: .leading
                )
                .background(look.layer(.hover))
        case .added:
            Rectangle().fill(look.layer(.diffAddBg)).frame(height: height)
        case .removed:
            Rectangle().fill(look.layer(.diffDelBg)).frame(height: height)
        case .context, .note:
            Color.clear.frame(height: height)
        }
    }

    /// The number columns and the marker.
    @ViewBuilder private func gutter(_ row: DiffRow) -> some View {
        let height = DiffTable.height(of: row, look: look)
        if row.kind == .hunk {
            Color.clear.frame(width: gutterWidth, height: height)
        } else {
            HStack(spacing: 0) {
                if oneColumn {
                    number(row.number, width: look.scaled(36))
                } else {
                    number(row.old, width: look.scaled(32))
                    number(row.new, width: look.scaled(32))
                }
                marker(row.kind)
            }
            .frame(height: height)
        }
    }

    private var gutterWidth: CGFloat {
        (oneColumn ? look.scaled(36) : look.scaled(32) * 2) + look.scaled(16)
    }

    /// A number column: right-aligned, 6 before the next column, in `text_disabled`.
    private func number(_ n: Int?, width: CGFloat) -> some View {
        Text(n.map(String.init) ?? "")
            .foregroundStyle(look.color(.textDisabled))
            .lineLimit(1)
            .padding(.trailing, Tokens.Space.sp6)
            .frame(width: width, alignment: .trailing)
    }

    /// "+" in `diff_add` or "−" in `diff_del`, centred in 16.
    private func marker(_ kind: DiffRowKind) -> some View {
        let mark: (String, ColorRole)? =
            switch kind {
            case .added: ("+", .diffAdd)
            case .removed: ("\u{2212}", .diffDel)
            default: nil
            }
        return Text(mark?.0 ?? "")
            .foregroundStyle(look.color(mark?.1 ?? .textDisabled))
            .frame(width: look.scaled(16), alignment: .center)
    }

    /// The code, on one line; "No newline at end of file" in `text_muted` italic.
    @ViewBuilder private func code(_ row: DiffRow) -> some View {
        let height = DiffTable.height(of: row, look: look)
        switch row.kind {
        case .hunk:
            Color.clear.frame(width: 1, height: height)
        case .note:
            Text(row.text)
                .italic()
                .foregroundStyle(look.color(.textMuted))
                .lineLimit(1)
                .fixedSize()
                .frame(height: height)
        default:
            Text(row.text.isEmpty ? " " : row.text)
                .foregroundStyle(look.color(.code))
                .lineLimit(1)
                .fixedSize()
                .frame(height: height)
        }
    }
}
