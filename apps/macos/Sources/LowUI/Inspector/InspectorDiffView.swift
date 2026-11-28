import LowModels
import LowProtocol
import SwiftUI

/// The Changes tab's diff view (ui-spec 5.23). It stays the inspector's own rather than the
/// shared `Common/DiffView.swift`, which does not yet tell its owner the hunk under the
/// pointer or reached with N and P (what "Comment to the agent" names), moves between hunks
/// only in its bounded form (the approval preview), and keeps "Show all" to itself, where
/// the Changes tab keeps it across a new answer for the same file. Its rows (`DiffRows`)
/// are numbered as `DiffNumbering` numbers the shared view's.
///
/// `code_small` lines 18 high; one number column 36 wide below 420, else old and new
/// numbers 32 wide each, in `text_disabled`; a marker column 16 wide; added and removed
/// lines filled across the whole width. The code column scrolls sideways as one while the
/// numbers and markers stay. Hunk headers are 24 high with the `hover` layer, cut with an
/// ellipsis. More than 400 lines show the first 200 and "Show all". N and P jump to the
/// next and previous hunk.
struct InspectorDiffView: View, Equatable {
    let diff: Diff
    let path: String
    /// The view's width: it picks the one-number form and the width rows are filled to.
    let width: CGFloat
    let showAll: Bool
    let onShowAll: () -> Void
    /// The header of the hunk under the pointer, or `nil`.
    let onHunk: (String?) -> Void
    @State private var current: Int?
    @FocusState private var isFocused: Bool
    @Environment(\.look) private var look

    static let binary = "Binary file changed"

    nonisolated static func == (a: InspectorDiffView, b: InspectorDiffView) -> Bool {
        a.diff == b.diff && a.path == b.path && a.width == b.width && a.showAll == b.showAll
    }

    /// The width of the numbers and the marker: 36 + 16 in the one-number form, else
    /// 32 + 32 + 16.
    static func gutterWidth(oneColumn: Bool) -> CGFloat {
        oneColumn ? 36 + 16 : 32 + 32 + 16
    }

    /// The accessible name and value (8.3): "Diff of src/lexer.rs", its lines read as
    /// "added: …", "removed: …".
    static func descriptor(path: String, rows: DiffRows) -> A11yDescriptor {
        A11yDescriptor(.textArea, A11y.diff(path), value: rows.isBinary ? binary : rows.spoken)
    }

    var body: some View {
        let rows = DiffRows(diff.lines, showAll: showAll)
        let oneColumn = width < Tokens.Layout.diffOneNumberBelow
        Group {
            if rows.isBinary {
                Text(InspectorDiffView.binary)
                    .lowFont(.ui)
                    .foregroundStyle(look.color(.textMuted))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                lines(rows, oneColumn: oneColumn)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(A11y.diff(path)))
        .accessibilityValue(Text(InspectorDiffView.descriptor(path: path, rows: rows).value))
        .accessibilityAddTraits(.isStaticText)
    }

    private var lineHeight: CGFloat { look.scaled(18) }
    private var hunkHeight: CGFloat { look.scaled(24) }

    private func height(_ row: DiffRows.Row) -> CGFloat {
        row.kind == .hunk ? hunkHeight : lineHeight
    }

    private func lines(_ rows: DiffRows, oneColumn: Bool) -> some View {
        let gutter = InspectorDiffView.gutterWidth(oneColumn: oneColumn)
        let hunkOf = InspectorDiffView.hunkHeaders(rows.rows)
        return ScrollViewReader { proxy in
            ScrollView(.vertical) {
                VStack(alignment: .leading, spacing: 0) {
                    ZStack(alignment: .topLeading) {
                        HStack(alignment: .top, spacing: 0) {
                            numbers(rows.rows, oneColumn: oneColumn)
                                .frame(width: gutter, alignment: .leading)
                            ScrollView(.horizontal) {
                                code(rows.rows, hunkOf: hunkOf)
                                    .frame(minWidth: max(0, width - gutter), alignment: .leading)
                            }
                            .scrollBounceBehavior(.basedOnSize)
                        }
                        headers(rows.rows)
                    }
                    if rows.isCut {
                        LowButton(
                            rows.showAllLabel, variant: .ghost, size: .small, action: onShowAll
                        )
                        .padding(Tokens.Space.sp8)
                    }
                }
            }
            .focusable()
            .focused($isFocused)
            .focusEffectDisabled()
            .focusRing(isFocused, corner: 0, inside: true)
            .onKeyPress(characters: CharacterSet(charactersIn: "np")) { press in
                let hunks = rows.hunks
                guard !hunks.isEmpty else { return .ignored }
                let next = press.characters == "n"
                let at = current ?? (next ? -1 : hunks.count)
                let to = min(max(at + (next ? 1 : -1), 0), hunks.count - 1)
                current = to
                proxy.scrollTo(hunks[to], anchor: .top)
                // The hunk with keyboard focus is the one "Comment to the agent" names.
                onHunk(rows.rows.first { $0.id == hunks[to] }?.text)
                return .handled
            }
        }
    }

    /// The number and marker columns; they do not scroll sideways.
    private func numbers(_ rows: [DiffRows.Row], oneColumn: Bool) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(rows) { row in
                HStack(spacing: 0) {
                    if row.kind != .hunk {
                        if oneColumn {
                            number(row.number, width: 36)
                        } else {
                            number(row.old, width: 32)
                            number(row.new, width: 32)
                        }
                        Text(row.marker)
                            .foregroundStyle(look.color(row.kind == .added ? .diffAdd : .diffDel))
                            .frame(width: 16)
                    }
                }
                .frame(maxWidth: .infinity, minHeight: height(row), maxHeight: height(row))
                .background(fill(row.kind))
            }
        }
        .lowFont(.codeSmall)
    }

    private func number(_ n: Int?, width: CGFloat) -> some View {
        Text(n.map(String.init) ?? "")
            .foregroundStyle(look.color(.textDisabled))
            .lineLimit(1)
            .padding(.trailing, Tokens.Space.sp6)
            .frame(width: width, alignment: .trailing)
    }

    /// The code, one column that scrolls sideways as one, at least as wide as the view.
    private func code(_ rows: [DiffRows.Row], hunkOf: [Int: String]) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(rows) { row in
                Group {
                    if row.kind == .hunk {
                        Color.clear
                    } else {
                        Text(row.text.isEmpty ? " " : row.text)
                            .italic(row.kind == .note)
                            .foregroundStyle(look.color(row.kind == .note ? .textMuted : .code))
                            .lineLimit(1)
                            .fixedSize(horizontal: true, vertical: false)
                    }
                }
                .frame(height: height(row), alignment: .leading)
                .padding(.trailing, Tokens.Space.sp12)
                .onHover { inside in
                    if inside { onHunk(hunkOf[row.id]) }
                }
            }
        }
        .lowFont(.codeSmall)
        .background(alignment: .topLeading) {
            // The fills run across the whole width, however long the longest line.
            VStack(spacing: 0) {
                ForEach(rows) { row in
                    fill(row.kind).frame(maxWidth: .infinity).frame(height: height(row))
                }
            }
        }
    }

    /// Hunk headers across the whole width, over both columns, cut with an ellipsis.
    private func headers(_ rows: [DiffRows.Row]) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(rows) { row in
                if row.kind == .hunk {
                    Text(row.text)
                        .lowFont(.codeSmall)
                        .foregroundStyle(look.color(.textMuted))
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .padding(.horizontal, Tokens.Space.sp12)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .frame(height: hunkHeight)
                        .background(look.layer(.hover))
                        .help(row.text)
                        .onHover { inside in
                            if inside { onHunk(row.text) }
                        }
                        .id(row.id)
                } else {
                    Color.clear
                        .frame(height: lineHeight)
                        .allowsHitTesting(false)
                        .id(row.id)
                }
            }
        }
    }

    private func fill(_ kind: DiffRows.Kind) -> Color {
        switch kind {
        case .added: look.layer(.diffAddBg)
        case .removed: look.layer(.diffDelBg)
        default: .clear
        }
    }

    /// The header of the hunk each row belongs to.
    static func hunkHeaders(_ rows: [DiffRows.Row]) -> [Int: String] {
        var out: [Int: String] = [:]
        var header: String?
        for row in rows {
            if row.kind == .hunk { header = row.text }
            if let header { out[row.id] = header }
        }
        return out
    }
}
