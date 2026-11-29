import AppKit
import LowModels
import LowProtocol
import SwiftUI

/// One hunk of the Review tab (plan-frontier 5.2, ui-spec 5.23): its bar, then its lines
/// with their comments. Everything on it acts:
///
/// - The bar is a button that folds and opens the hunk ("@@ impl Lexer · peek  40–47").
///   On hover and focus it shows Keep (A) and Revert (X); a kept hunk folds to the bar
///   with "kept" and a check, and its Keep reads "Kept". During a turn a revert waits:
///   "revert queued".
/// - A line is clicked to select it, Shift-click to select to it; the selection is lit and
///   C comments on it. The gutter's comment button (on hover) comments on one line.
/// - A comment opens as a field under its last line; saved, it stays as a card that is
///   clicked to edit and has a close button.
///
/// `code_small` lines 18 high, wrapped; one number column 36 wide below 420, else the old
/// and new numbers 32 wide each, in `text_disabled`; a marker column 16 wide. Added and
/// removed lines are filled across the width. In review mode from 900 wide the old and new
/// sides stand side by side.
struct InspectorDiffView: View {
    let model: InspectorModel
    let path: String
    let hunk: ReviewHunk
    /// The tab's width: the one-number form below 420.
    let width: CGFloat
    /// Old and new side by side (review mode, 900 wide and more).
    var sideBySide = false
    @State private var hoveredRow: Int?
    @State private var barHovered = false
    @FocusState private var barFocused: Bool
    @Environment(\.look) private var look

    static let binary = "Binary file changed"
    static let kept = "kept"
    static let queued = "revert queued"

    /// The width of the numbers and the marker: 36 + 16 in the one-number form, else
    /// 32 + 32 + 16.
    static func gutterWidth(oneColumn: Bool) -> CGFloat {
        oneColumn ? 36 + 16 : 32 + 32 + 16
    }

    /// The hunk's group (8.3): "Hunk at line 40", its value the label and what the user did.
    static func descriptor(_ hunk: ReviewHunk, kept: Bool, queued: Bool) -> A11yDescriptor {
        var value = [hunk.label, "lines \(hunk.range)"]
        if kept { value.append("kept") }
        if queued { value.append(Self.queued) }
        return A11yDescriptor(
            .group, A11y.hunk(hunk.newStart), value: value.joined(separator: ", "))
    }

    /// A whole diff's text area (8.3): "Diff of src/lexer.rs", its lines read as "added:
    /// …", "removed: …"; "Binary file changed" for a binary file.
    static func descriptor(path: String, rows: DiffRows) -> A11yDescriptor {
        A11yDescriptor(.textArea, A11y.diff(path), value: rows.isBinary ? binary : rows.spoken)
    }

    /// The lines' text area: "Diff of src/lexer.rs", read as "added: …", "removed: …".
    static func linesDescriptor(path: String, rows: [DiffRow]) -> A11yDescriptor {
        let spoken = rows.compactMap { row -> String? in
            switch row.kind {
            case .added: "added: \(row.text)"
            case .removed: "removed: \(row.text)"
            case .context: row.text
            case .hunk, .note: nil
            }
        }
        return A11yDescriptor(.textArea, A11y.diff(path), value: spoken.joined(separator: "\n"))
    }

    /// The header of the hunk each row belongs to, by the rows' ids.
    static func hunkHeaders(_ rows: [DiffRows.Row]) -> [Int: String] {
        var out: [Int: String] = [:]
        var header: String?
        for row in rows {
            if row.kind == .hunk { header = row.text }
            if let header { out[row.id] = header }
        }
        return out
    }

    private var mark: HunkMark { HunkMark(path: path, key: hunk.key) }
    private var isKept: Bool { model.isKept(path, hunk) }
    private var isQueued: Bool { model.isQueued(path, hunk) }
    private var isFocused: Bool { model.focusedHunk == mark }

    var body: some View {
        let open = model.isOpen(path, hunk)
        VStack(alignment: .leading, spacing: 0) {
            bar(open: open)
            if open && !isQueued {
                lines
                    .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
        .clipped()
        .animation(look.animation(.base), value: open)
        .accessibility(
            InspectorDiffView.descriptor(hunk, kept: isKept, queued: isQueued),
            grouping: .contain)
    }

    // MARK: The bar

    private func bar(open: Bool) -> some View {
        let showActions = (barHovered || barFocused || isFocused) && !isQueued
        return ZStack(alignment: .trailing) {
            Button {
                model.toggleOpen(path, hunk)
            } label: {
                Interactive { state in
                    HStack(spacing: Tokens.Space.sp6) {
                        LowIcon(.chevronRight, size: .mini)
                            .rotationEffect(.degrees(open ? 90 : 0))
                            .animation(look.animation(.fast), value: open)
                            .foregroundStyle(look.color(.textMuted))
                        Text(hunk.label)
                            .lowFont(.codeSmall, weight: .medium)
                            .foregroundStyle(
                                look.color(state.isHovered || isFocused ? .text : .textMuted)
                            )
                            .lineLimit(1)
                            .truncationMode(.tail)
                        Text(hunk.range)
                            .lowFont(.codeSmall, tabular: true)
                            .foregroundStyle(look.color(.quiet))
                            .lineLimit(1)
                            .fixedSize()
                        Spacer(minLength: Tokens.Space.sp4)
                        // The bar's buttons take the status's place on hover and focus.
                        status
                            .fixedSize()
                            .opacity(showActions ? 0 : 1)
                    }
                    .padding(.leading, Tokens.Space.sp8)
                    .padding(.trailing, Tokens.Space.sp4)
                    .frame(maxWidth: .infinity, minHeight: look.scaled(28), alignment: .leading)
                    .contentShape(Rectangle())
                    .focusRing(state.isFocused, corner: Tokens.Radius.sm, inside: true)
                }
            }
            .buttonStyle(PressReporting())
            .focusEffectDisabled()
            .focused($barFocused)
            .help(hunk.header)
            .accessibilityLabel(Text(A11y.hunk(hunk.newStart)))
            .accessibilityValue(Text(open ? "expanded" : "collapsed"))
            // In the tree always (the outline lists them); on screen with hover and focus.
            HStack(spacing: Tokens.Space.sp4) {
                KeepButton(isKept: isKept, name: A11y.keepHunk, keycap: "A") {
                    model.toggleKeep(path, hunk)
                }
                SmallAction(.undo, title: "Revert", name: A11y.revertHunk, keycap: "X") {
                    Task { await model.revertHunk(path, hunk) }
                }
            }
            .fixedSize()
            .padding(.leading, Tokens.Space.sp16)
            .padding(.trailing, Tokens.Space.sp6)
            .frame(maxHeight: .infinity)
            .background {
                // Over the label's end, fading in from the left.
                ZStack {
                    look.color(.surface)
                    if isFocused { look.layer(.selected) } else { look.layer(.hover) }
                }
                .mask(
                    LinearGradient(
                        stops: [
                            .init(color: .clear, location: 0), .init(color: .black, location: 0.15),
                        ],
                        startPoint: .leading, endPoint: .trailing))
            }
            .opacity(showActions ? 1 : 0)
            .allowsHitTesting(showActions)
            .animation(look.animation(.micro), value: showActions)
        }
        .background {
            ZStack {
                look.color(.surface)
                if isFocused { look.layer(.selected) } else if barHovered { look.layer(.hover) }
            }
            .animation(look.animation(.micro), value: barHovered)
        }
        .overlay(alignment: .leading) {
            // The hunk the keys act on: a 2 pt `accent` rail.
            if isFocused {
                Rectangle().fill(look.color(.accent)).frame(width: 2)
                    .transition(.opacity)
                    .accessibilityHidden(true)
            }
        }
        .overlay(alignment: .bottom) { CardDivider() }
        .onHover { barHovered = $0 }
    }

    @ViewBuilder private var status: some View {
        if isQueued {
            Text(InspectorDiffView.queued)
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
                .transition(.opacity)
        } else if isKept {
            HStack(spacing: Tokens.Space.sp4) {
                LowGlyph(.check).foregroundStyle(look.color(.successQuiet))
                Text(InspectorDiffView.kept)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
            }
            .transition(.opacity.combined(with: .scale(scale: 0.9)))
        } else {
            HStack(spacing: Tokens.Space.sp4) {
                if hunk.added > 0 {
                    Text("+\(hunk.added)").foregroundStyle(look.color(.diffAddQuiet))
                }
                if hunk.removed > 0 {
                    Text("\u{2212}\(hunk.removed)").foregroundStyle(look.color(.diffDelQuiet))
                }
            }
            .lowFont(.codeSmall, tabular: true)
        }
    }

    // MARK: The lines

    private var oneColumn: Bool { width < Tokens.Layout.diffOneNumberBelow }

    @ViewBuilder private var lines: some View {
        let rows = hunk.rows(model.filter(of: path))
        let drafts = model.drafts(on: path).filter { InspectorDiffView.inHunk($0, hunk) }
        VStack(alignment: .leading, spacing: 0) {
            if sideBySide {
                ForEach(SideBySide.pairs(rows), id: \.id) { pair in
                    SideBySideRow(
                        model: model, path: path, hunk: hunk, pair: pair,
                        hovered: $hoveredRow)
                    comments(after: pair.left, drafts: drafts)
                    if pair.right?.id != pair.left?.id {
                        comments(after: pair.right, drafts: drafts)
                    }
                }
            } else {
                ForEach(rows) { row in
                    DiffLineRow(
                        model: model, path: path, hunk: hunk, row: row,
                        oneColumn: oneColumn, hovered: $hoveredRow)
                    comments(after: row, drafts: drafts)
                }
            }
            // Comments whose lines the filter hides.
            ForEach(drafts.filter { d in !rows.contains { InspectorDiffView.ends(d, at: $0) } }) {
                draft in
                CommentView(model: model, comment: draft)
            }
        }
        .lowFont(.codeSmall)
        .background(look.color(.background))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(A11y.diff(path)))
    }

    /// The comment field and the saved comments that end at a row.
    @ViewBuilder private func comments(after row: DiffRow?, drafts: [ReviewComment]) -> some View {
        if let row {
            ForEach(drafts.filter { InspectorDiffView.ends($0, at: row) }) { draft in
                if model.composing?.id != draft.id {
                    CommentView(model: model, comment: draft)
                }
            }
            if let open = model.composing, open.path == path, InspectorDiffView.ends(open, at: row)
            {
                CommentEditor(model: model, comment: open)
                    .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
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

// MARK: - A line

/// One line of a hunk: its numbers, its marker (or, on hover, the button that comments on
/// it) and its code, wrapped. Hovered it lifts; clicked it is selected; Shift-click
/// selects the lines between.
struct DiffLineRow: View {
    let model: InspectorModel
    let path: String
    let hunk: ReviewHunk
    let row: DiffRow
    let oneColumn: Bool
    @Binding var hovered: Int?
    @Environment(\.look) private var look

    var body: some View {
        let isHovered = hovered == row.id
        let isSelected = model.isSelected(path, hunk, row)
        HStack(alignment: .top, spacing: 0) {
            if oneColumn {
                DiffNumber(row.number, width: 36)
            } else {
                DiffNumber(row.old, width: 32)
                DiffNumber(row.new, width: 32)
            }
            DiffMarker(
                model: model, path: path, hunk: hunk, row: row, showsComment: isHovered)
            DiffCode(row: row)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background { DiffFill(kind: row.kind, hovered: isHovered, selected: isSelected) }
        .contentShape(Rectangle())
        .onHover { inside in
            if inside {
                hovered = row.id
            } else if hovered == row.id {
                hovered = nil
            }
        }
        .onTapGesture {
            // Shift-click selects the lines between the last click and this one.
            let extend = NSEvent.modifierFlags.contains(.shift)
            model.selectLine(path, hunk, row, extend: extend)
        }
        .help(DiffLineRow.tooltip(row))
    }

    /// "Line 43 · click to select, C to comment".
    static func tooltip(_ row: DiffRow) -> String {
        guard let n = row.number else { return "" }
        return "Line \(n) \u{00b7} click to select, C to comment"
    }
}

/// A line number, right-aligned, 6 before the next column, in `text_disabled`.
struct DiffNumber: View {
    let n: Int?
    let width: CGFloat
    @Environment(\.look) private var look

    init(_ n: Int?, width: CGFloat) {
        self.n = n
        self.width = width
    }

    var body: some View {
        Text(n.map(String.init) ?? "")
            .lowFont(.codeSmall, tabular: true)
            .foregroundStyle(look.color(.textDisabled))
            .lineLimit(1)
            .padding(.trailing, Tokens.Space.sp6)
            .frame(width: look.scaled(width), height: look.scaled(18), alignment: .trailing)
            .accessibilityHidden(true)
    }
}

/// The marker column: "+" in `diff_add`, "−" in `diff_del`; on hover the comment button
/// (a small `plus` in a ring, `accent` when pressed).
struct DiffMarker: View {
    let model: InspectorModel
    let path: String
    let hunk: ReviewHunk
    let row: DiffRow
    let showsComment: Bool
    @Environment(\.look) private var look

    var body: some View {
        let side = look.scaled(16)
        ZStack {
            Text(row.kind == .added ? "+" : row.kind == .removed ? "\u{2212}" : "")
                .lowFont(.codeSmall)
                .foregroundStyle(look.color(row.kind == .added ? .diffAdd : .diffDel))
                .opacity(showsComment ? 0 : 1)
            if showsComment, let line = row.kind == .removed ? row.old : row.new {
                Button {
                    model.selectLine(path, hunk, row, extend: false)
                    model.commentOnSelection()
                } label: {
                    Interactive { state in
                        LowIcon(.plus, size: .mini)
                            .foregroundStyle(
                                look.color(state.isPressed ? .onAccent : .accent)
                            )
                            .frame(width: side - 2, height: side - 2)
                            .background(
                                Circle().fill(
                                    state.isPressed
                                        ? look.color(.accent) : look.layer(.accentSoft))
                            )
                            .scaleEffect(state.isHovered && !look.reducesMotion ? 1.12 : 1)
                            .animation(look.spring(.snappy), value: state.isHovered)
                    }
                }
                .buttonStyle(PressReporting())
                .focusEffectDisabled()
                .help(A11y.commentOnLine(line))
                .accessibilityLabel(Text(A11y.commentOnLine(line)))
                .transition(.scale(scale: 0.6).combined(with: .opacity))
            }
        }
        .frame(width: side, height: look.scaled(18))
        .animation(look.animation(.micro), value: showsComment)
    }
}

/// A line's code, wrapped so nothing is cut in a narrow inspector.
struct DiffCode: View {
    let row: DiffRow
    @Environment(\.look) private var look

    var body: some View {
        Text(row.text.isEmpty ? " " : row.text)
            .lowFont(.codeSmall)
            .italic(row.kind == .note)
            .foregroundStyle(look.color(row.kind == .note ? .textMuted : .code))
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, minHeight: look.scaled(18), alignment: .leading)
            .padding(.trailing, Tokens.Space.sp8)
            .accessibilityHidden(true)
    }
}

/// A line's fill: added and removed lines at their soft fills; the `hover` layer under the
/// pointer, the `selected` layer while selected.
struct DiffFill: View {
    let kind: DiffRowKind
    let hovered: Bool
    let selected: Bool
    @Environment(\.look) private var look

    var body: some View {
        ZStack {
            switch kind {
            case .added: look.layer(.diffAddBg)
            case .removed: look.layer(.diffDelBg)
            default: Color.clear
            }
            if selected {
                look.layer(.selected)
            } else if hovered {
                look.layer(.hover)
            }
        }
        .overlay(alignment: .leading) {
            if selected {
                Rectangle().fill(look.color(.accent)).frame(width: 2)
            }
        }
        .animation(look.animation(.micro), value: hovered)
        .animation(look.animation(.micro), value: selected)
    }
}

// MARK: - Side by side

/// Rows of a hunk paired for the side-by-side form: context with itself, removed lines
/// beside the added lines that follow them.
enum SideBySide {
    struct Pair: Hashable {
        var left: DiffRow?
        var right: DiffRow?
        var id: Int { (left ?? right)?.id ?? 0 }
    }

    static func pairs(_ rows: [DiffRow]) -> [Pair] {
        var out: [Pair] = []
        var removed: [DiffRow] = []
        var added: [DiffRow] = []
        func flush() {
            for i in 0..<max(removed.count, added.count) {
                out.append(
                    Pair(
                        left: i < removed.count ? removed[i] : nil,
                        right: i < added.count ? added[i] : nil))
            }
            removed = []
            added = []
        }
        for row in rows {
            switch row.kind {
            case .removed:
                if !added.isEmpty { flush() }
                removed.append(row)
            case .added: added.append(row)
            default:
                flush()
                out.append(Pair(left: row, right: row))
            }
        }
        flush()
        return out
    }
}

/// One line of the side-by-side form: the old side at the left, the new at the right.
struct SideBySideRow: View {
    let model: InspectorModel
    let path: String
    let hunk: ReviewHunk
    let pair: SideBySide.Pair
    @Binding var hovered: Int?
    @Environment(\.look) private var look

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            half(pair.left, old: true)
            Rectangle().fill(look.color(.borderSubtle)).frame(width: Tokens.Stroke.hairline)
            half(pair.right, old: false)
        }
    }

    @ViewBuilder private func half(_ row: DiffRow?, old: Bool) -> some View {
        if let row {
            let isHovered = hovered == row.id
            HStack(alignment: .top, spacing: 0) {
                DiffNumber(old ? row.old : row.new, width: 36)
                DiffMarker(
                    model: model, path: path, hunk: hunk, row: row, showsComment: isHovered)
                DiffCode(row: row)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .background {
                DiffFill(
                    kind: row.kind, hovered: isHovered, selected: model.isSelected(path, hunk, row))
            }
            .contentShape(Rectangle())
            .onHover { inside in
                if inside { hovered = row.id } else if hovered == row.id { hovered = nil }
            }
            .onTapGesture {
                let extend = NSEvent.modifierFlags.contains(.shift)
                model.selectLine(path, hunk, row, extend: extend)
            }
        } else {
            Color.clear.frame(maxWidth: .infinity)
        }
    }
}

// MARK: - Comments

/// The comment field (plan-frontier 5.2): under the comment's last line, a raised card
/// with the place ("Line 43", "Lines 40–47", "Line 43, removed"), a field that takes focus,
/// Discard (Esc) and Save comment (Cmd+Enter).
struct CommentEditor: View {
    let model: InspectorModel
    let comment: ReviewComment
    @State private var text = ""
    @FocusState private var focused: Bool
    @Environment(\.look) private var look

    /// "Line 43", "Lines 40–47", "Line 43, removed".
    static func place(_ c: ReviewComment) -> String {
        let lines =
            (c.end ?? c.line) > c.line
            ? "Lines \(c.line)\u{2013}\(c.end ?? c.line)" : "Line \(c.line)"
        return c.side == .old ? "\(lines), removed" : lines
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            Text(CommentEditor.place(comment))
                .lowFont(.small, weight: .medium)
                .foregroundStyle(look.color(.textMuted))
            TextField(
                "", text: $text, prompt: Text("Say what to change\u{2026}"), axis: .vertical
            )
            .lineLimit(2...8)
            .textFieldStyle(.plain)
            .lowFont(.ui)
            .foregroundStyle(look.color(.text))
            .tint(look.color(.accent))
            .focused($focused)
            .focusEffectDisabled()
            .padding(Tokens.Space.sp8)
            .background(
                RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                    .fill(look.color(.background))
            )
            .overlay(
                RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                    .strokeBorder(
                        look.color(focused ? .accent : .border), lineWidth: Tokens.Stroke.hairline)
            )
            .accessibilityLabel(Text(A11y.comment))
            .onChange(of: text) { _, new in model.setCommentText(new) }
            .onKeyPress(.return, phases: .down) { press in
                guard press.modifiers.contains(.command) else { return .ignored }
                model.saveComment()
                return .handled
            }
            .onExitCommand { model.discardComment() }
            HStack(spacing: Tokens.Space.sp8) {
                Spacer(minLength: 0)
                LowButton("Discard", variant: .ghost, size: .small) { model.discardComment() }
                    .accessibilityLabel(Text(A11y.discardComment))
                LowButton("Save comment", variant: .primary, size: .small) {
                    model.saveComment()
                }
                .accessibilityLabel(Text(A11y.saveComment))
                .help("Save comment (\u{2318}\u{21a9})")
            }
        }
        .padding(Tokens.Space.sp12)
        .background(
            RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
                .fill(look.color(.raised))
                .shadow(color: look.layer(.shadow), radius: 2, y: 1)
        )
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
                .strokeBorder(look.color(.borderSubtle), lineWidth: Tokens.Stroke.hairline)
        )
        .padding(.vertical, Tokens.Space.sp6)
        .padding(.leading, look.scaled(36))
        .padding(.trailing, Tokens.Space.sp8)
        .onAppear {
            text = comment.text
            focused = true
        }
        .accessibilityElement(children: .contain)
    }
}

/// A saved comment: the place and the words on a raised card with an `accent` rail;
/// clicked, it opens in the field again; its close button drops it.
struct CommentView: View {
    let model: InspectorModel
    let comment: ReviewComment
    @State private var isHovered = false
    @Environment(\.look) private var look

    var body: some View {
        HStack(alignment: .top, spacing: Tokens.Space.sp8) {
            Button {
                model.beginComment(
                    comment.path, line: comment.line, end: comment.end, side: comment.side,
                    code: comment.code)
            } label: {
                VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                    HStack(spacing: Tokens.Space.sp4) {
                        LowIcon(.chat, size: .mini).foregroundStyle(look.color(.accent))
                        Text(CommentEditor.place(comment))
                            .lowFont(.small, weight: .medium)
                            .foregroundStyle(look.color(.textMuted))
                    }
                    Text(comment.text)
                        .lowFont(.ui)
                        .foregroundStyle(look.color(.text))
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("Edit this comment")
            .accessibilityLabel(Text(A11y.comment))
            .accessibilityValue(Text(comment.text))
            IconButton(.close, name: A11y.discardComment, size: .small) {
                model.dropComment(comment)
            }
            .opacity(isHovered ? 1 : 0.4)
        }
        .padding(Tokens.Space.sp8)
        .background(
            RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
                .fill(look.color(.raised))
        )
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
                .strokeBorder(
                    look.color(isHovered ? .border : .borderSubtle),
                    lineWidth: Tokens.Stroke.hairline)
        )
        .overlay(alignment: .leading) {
            Rectangle().fill(look.color(.accent)).frame(width: 2)
                .padding(.vertical, Tokens.Space.sp6)
        }
        .padding(.vertical, Tokens.Space.sp4)
        .padding(.leading, look.scaled(36))
        .padding(.trailing, Tokens.Space.sp8)
        .onHover { isHovered = $0 }
        .animation(look.animation(.micro), value: isHovered)
    }
}

// MARK: - Small controls

/// Keep on a hunk bar or a file header: `check` and "Keep"; on, the `success_soft` layer
/// and "Kept". A toggle named "Keep hunk" or "Keep file" (8.3) that reads as a button.
struct KeepButton: View {
    let isKept: Bool
    let name: String
    var keycap: String?
    /// The words off and on: "Keep" and "Kept", or "Keep all" and "All kept".
    var words = ("Keep", "Kept")
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            Interactive { state in
                HStack(spacing: Tokens.Space.sp4) {
                    LowGlyph(.check)
                        .foregroundStyle(look.color(isKept ? .success : .textMuted))
                        .scaleEffect(isKept && !look.reducesMotion ? 1 : 0.9)
                    Text(isKept ? words.1 : words.0)
                        .lowFont(.small, weight: .medium)
                        .foregroundStyle(look.color(isKept || state.isHovered ? .text : .textMuted))
                }
                .padding(.horizontal, Tokens.Space.sp6)
                .frame(height: look.scaled(22))
                .background {
                    let shape = RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                    ZStack {
                        if isKept { shape.fill(look.layer(.successSoft)) }
                        if state.isPressed {
                            shape.fill(look.layer(.pressed))
                        } else if state.isHovered {
                            shape.fill(look.layer(.hover))
                        }
                    }
                    .animation(look.animation(.micro), value: state)
                }
                .focusRing(state.isFocused, corner: Tokens.Radius.sm)
                .pressScale(state.isPressed)
                .animation(look.spring(.snappy), value: isKept)
            }
        }
        .buttonStyle(PressReporting())
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .help(keycap.map { "\(name) (\($0))" } ?? name)
        .accessibilityLabel(Text(name))
        .accessibilityAddTraits(isKept ? [.isButton, .isSelected] : .isButton)
    }
}

/// A small ghost action with an icon and a word ("Revert"), named for assistive
/// technology by its 8.3 name.
struct SmallAction: View {
    let icon: Icon
    let title: String
    let name: String
    var keycap: String?
    var danger = false
    let action: () -> Void
    @Environment(\.look) private var look

    init(
        _ icon: Icon, title: String, name: String, keycap: String? = nil, danger: Bool = false,
        action: @escaping () -> Void
    ) {
        self.icon = icon
        self.title = title
        self.name = name
        self.keycap = keycap
        self.danger = danger
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            Interactive { state in
                HStack(spacing: Tokens.Space.sp4) {
                    LowIcon(icon, size: .mini)
                    Text(title).lowFont(.small, weight: .medium)
                }
                .foregroundStyle(
                    look.color(
                        danger && state.isHovered ? .error : state.isHovered ? .text : .textMuted)
                )
                .padding(.horizontal, Tokens.Space.sp6)
                .frame(height: look.scaled(22))
                .background {
                    let shape = RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                    ZStack {
                        if state.isPressed {
                            shape.fill(look.layer(danger ? .errorSoft : .pressed))
                        } else if state.isHovered {
                            shape.fill(look.layer(danger ? .errorSoft : .hover))
                        }
                    }
                    .animation(look.animation(.micro), value: state)
                }
                .focusRing(state.isFocused, corner: Tokens.Radius.sm)
                .pressScale(state.isPressed)
            }
        }
        .buttonStyle(PressReporting())
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .help(keycap.map { "\(name) (\($0))" } ?? name)
        .accessibilityLabel(Text(name))
    }
}
