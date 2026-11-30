import LowModels
import LowProtocol
import SwiftUI

/// One hunk of the Review tab (plan-design-pass 1.6): its quiet header with Keep and
/// Revert always drawn, then its lines (`ReviewLinesCanvas`) with their comments, and a
/// foot with "Comment", "Revert" and "Keep" after a long hunk. The hunk the keys act on has
/// a 2 pt `accent` rail at its leading edge from its header's top to its last row. A kept
/// hunk folds to its header; a queued revert reads "revert queued" and has no lines.
///
/// A new or deleted file's one hunk is drawn without a header (`header: false`): plain
/// numbered lines, or muted ones.
struct ReviewHunkView: View {
    let model: InspectorModel
    let path: String
    let hunk: ReviewHunk
    let geometry: ReviewGeometry
    /// The digits of the file's largest line number.
    let digits: Int
    /// Its place among the file's hunks, for assistive technology: 1 of 2.
    let place: (n: Int, of: Int)
    /// Right under the file header: no hairline above.
    var first = false
    var header = true
    var tone: DiffTone = .diff
    /// The new file's lines shown before "Show all" (1.9).
    var limit: Int?
    @State private var isHot = false
    @Environment(\.look) private var look

    private var mark: HunkMark { HunkMark(path: path, key: hunk.key) }

    /// The hunk's group (8.3): "Hunk at line 58", its value "Hunk 2 of 3, impl Lexer next,
    /// lines 58 to 68, 5 added, 3 removed", and "kept" or "revert queued".
    static func descriptor(
        _ hunk: ReviewHunk, place: (n: Int, of: Int), kept: Bool, queued: Bool
    ) -> A11yDescriptor {
        var value = ReviewWords.hunkValue(
            place.n, of: place.of, label: hunk.label, span: "lines \(hunk.range)",
            added: hunk.added, removed: hunk.removed)
        if kept { value += ", kept" }
        if queued { value += ", \(ReviewHunkHeader.queuedWords)" }
        return A11yDescriptor(.group, A11y.hunk(hunk.newStart), value: value)
    }

    /// The hunk is drawn side by side: review mode's split view, and a hunk with both
    /// removed and added lines; a one-sided one is one full-width column (1.13).
    static func drawsSplit(_ rows: [DiffRow], geometry: ReviewGeometry, tone: DiffTone) -> Bool {
        geometry.split && tone == .diff && SplitPairs.isTwoSided(rows)
    }

    var body: some View {
        let open = !header || model.isOpen(path, hunk)
        let queued = model.isQueued(path, hunk)
        let kept = model.isKept(path, hunk)
        let focused = model.focusedHunk == mark
        let rows = shownRows
        VStack(alignment: .leading, spacing: 0) {
            if header {
                ReviewHunkHeader(
                    model: model, path: path, hunk: hunk, open: open, hot: isHot || focused,
                    trim: trim(rows), first: first, widthClass: geometry.widthClass)
            }
            if open && !queued {
                Group {
                    if ReviewHunkView.drawsSplit(rows, geometry: geometry, tone: tone) {
                        ReviewSplitLines(
                            model: model, path: path, hunk: hunk, rows: rows,
                            geometry: geometry, digits: digits)
                    } else {
                        ReviewUnifiedLines(
                            model: model, path: path, hunk: hunk, rows: rows,
                            geometry: geometry, digits: digits, tone: tone,
                            trim: trim(rows))
                    }
                }
                .transition(.opacity)
                if let limit, hunk.rows.count > limit, !model.expanded.contains(path) {
                    ReviewMessageRow(
                        text: "",
                        action: ("Show all \(InspectorWords.count(hunk.rows.count)) lines", {
                            model.toggleExpanded(path)
                        }))
                } else if header, rows.count > Tokens.Limits.reviewFootRows {
                    ReviewHunkFoot(model: model, path: path, hunk: hunk, kept: kept)
                }
            }
        }
        .overlay(alignment: .leading) {
            if focused && header {
                Rectangle().fill(look.color(.accent)).frame(width: 2)
                    .transition(.opacity)
                    .accessibilityHidden(true)
            }
        }
        .animation(look.animation(.base), value: open)
        .animation(look.spring(.snappy), value: focused)
        .contentShape(Rectangle())
        .onHover { isHot = $0 }
        .accessibility(
            ReviewHunkView.descriptor(hunk, place: place, kept: kept, queued: queued),
            grouping: .contain)
    }

    /// The rows the file's filter shows, cut to the new file's first lines until "Show all".
    private var shownRows: [DiffRow] {
        let rows = hunk.rows(model.filter(of: path))
        guard let limit, rows.count > limit, !model.expanded.contains(path) else { return rows }
        return Array(rows.prefix(Tokens.Limits.reviewNewFileLines / 2))
    }

    private func trim(_ rows: [DiffRow]) -> Int {
        guard !geometry.split else { return 0 }
        return geometry.prefs.trimColumns(
            at: Double(geometry.width), lines: rows.lazy.filter { $0.kind != .note }.map(\.text))
    }
}

/// A hunk's header (1.6): the label in `code_small` at weight 500, the range, the trim
/// chip "⇥4", the counts, and Keep and Revert as small icons, always drawn: `quiet` at
/// rest, `text` with the pointer in the hunk or the cursor on it. 24 high [22], padded
/// 0 6 0 24, a hairline above except right under a file header.
struct ReviewHunkHeader: View {
    let model: InspectorModel
    let path: String
    let hunk: ReviewHunk
    let open: Bool
    let hot: Bool
    let trim: Int
    let first: Bool
    /// The narrowest class shows the label and the buttons only (1.12).
    var widthClass = ReviewWidth.s
    @Environment(\.look) private var look

    static let keptWords = "kept"
    static let queuedWords = "revert queued"

    var body: some View {
        let kept = model.isKept(path, hunk)
        let queued = model.isQueued(path, hunk)
        HStack(spacing: Tokens.Space.sp6) {
            Button {
                model.toggleOpen(path, hunk)
            } label: {
                Interactive { state in
                    HStack(spacing: Tokens.Space.sp8) {
                        Text(hunk.label)
                            .lowFont(.codeSmall, weight: .medium)
                            .foregroundStyle(
                                look.color(
                                    kept ? .textDisabled : (hot || state.isHovered ? .text : .textMuted))
                            )
                            .lineLimit(1)
                            .truncationMode(.tail)
                        if widthClass > .xs {
                            Text(hunk.range)
                                .lowFont(.small, tabular: true)
                                .foregroundStyle(look.color(.quiet))
                                .lineLimit(1)
                                .fixedSize()
                        }
                        if trim > 0 && !kept && widthClass > .xs {
                            Text("\u{21e5}\(trim)")
                                .lowFont(.micro, tabular: true)
                                .foregroundStyle(look.color(.textDisabled))
                                .fixedSize()
                                .help(
                                    "\(trim) columns of shared indentation are hidden at this width"
                                )
                        }
                        Spacer(minLength: 0)
                    }
                    .frame(maxWidth: .infinity, minHeight: look.size.reviewHunk, alignment: .leading)
                    .contentShape(Rectangle())
                    .focusRing(state.isFocused, corner: Tokens.Radius.sm, inside: true)
                }
            }
            .pressReporting()
            .focusEffectDisabled()
            .help(open ? "Fold this hunk (Enter)" : "Show this hunk (Enter)")
            .accessibilityLabel(Text(hunk.label))
            .accessibilityValue(Text(open ? "expanded" : "collapsed"))
            if queued {
                HStack(spacing: Tokens.Space.sp4) {
                    LowGlyph(.clock)
                    Text(ReviewHunkHeader.queuedWords).lowFont(.small)
                }
                .foregroundStyle(look.color(.textMuted))
                .fixedSize()
            } else {
                if kept {
                    Text(ReviewHunkHeader.keptWords)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                        .fixedSize()
                } else if widthClass > .xs {
                    ReviewCounts(added: hunk.added, removed: hunk.removed)
                }
                HunkIconButton(
                    icon: .check, name: A11y.keepHunk, key: "A", hot: hot, on: kept,
                    action: { model.toggleKeep(path, hunk) })
                HunkIconButton(
                    icon: .undo, name: A11y.revertHunk, key: "X", hot: hot, danger: true,
                    action: { Task { await model.revertHunk(path, hunk) } }
                )
                .opacity(kept ? 0 : 1)
                .allowsHitTesting(!kept)
            }
        }
        .padding(.leading, look.scaled(24))
        .padding(.trailing, Tokens.Space.sp6)
        .frame(height: look.size.reviewHunk)
        .overlay(alignment: .top) { if !first { CardDivider() } }
    }
}

/// Keep or Revert on a hunk header: an icon in a 24 × 24 box. `quiet` at rest, `text`
/// when hot; Revert hovered is `error` on the `error_soft` layer; Keep on is `success` on
/// `success_soft`, pressed.
struct HunkIconButton: View {
    let icon: Icon
    let name: String
    let key: String
    let hot: Bool
    var on = false
    var danger = false
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            Interactive { state in
                let role: ColorRole =
                    on ? .success
                    : danger && state.isHovered ? .error : (hot || state.isHovered ? .text : .quiet)
                let side = look.scaled(24)
                return LowIcon(icon, size: icon == .check ? .mini : .small)
                    .foregroundStyle(look.color(role))
                    .scaleEffect(on && !look.reducesMotion ? 1.0 : 0.96)
                    .frame(width: side, height: side)
                    .background {
                        let shape = RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                        ZStack {
                            if on { shape.fill(look.layer(.successSoft)) }
                            if state.isPressed {
                                shape.fill(look.layer(danger ? .errorSoft : .pressed))
                            } else if state.isHovered {
                                shape.fill(look.layer(danger ? .errorSoft : .hover))
                            }
                        }
                    }
                    .contentShape(Rectangle())
                    .focusRing(state.isFocused, corner: Tokens.Radius.sm)
                    .pressScale(state.isPressed)
                    .animation(look.animation(.micro), value: state)
                    .animation(look.spring(.snappy), value: on)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .help("\(name) (\(key))")
        .accessibilityLabel(Text(name))
        .accessibilityAddTraits(on ? [.isButton, .isSelected] : .isButton)
    }
}

/// After a hunk of more than 16 rows (1.6): "Comment", "Revert" and "Keep", right-aligned,
/// where the reading ends. 28 high.
struct ReviewHunkFoot: View {
    let model: InspectorModel
    let path: String
    let hunk: ReviewHunk
    let kept: Bool
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp4) {
            Spacer(minLength: 0)
            LowButton(A11y.comment, variant: .ghost, size: .small) {
                model.focus(path, hunk)
                model.commentOnSelection()
            }
            LowButton("Revert", variant: .ghost, size: .small) {
                Task { await model.revertHunk(path, hunk) }
            }
            .help("\(A11y.revertHunk) (X)")
            LowButton(kept ? "Kept" : "Keep", variant: .ghost, size: .small) {
                model.toggleKeep(path, hunk)
            }
            .help("\(A11y.keepHunk) (A)")
        }
        .padding(.horizontal, Tokens.Space.sp8)
        .frame(height: look.scaled(28))
        .accessibilityElement(children: .contain)
    }
}

/// Which hunks pair old and new lines (review mode's split view, 1.13): a hunk with only
/// additions or only removals is one-sided, and is drawn as one full-width column.
enum SplitPairs {
    struct Pair: Hashable {
        var left: Int?
        var right: Int?
    }

    /// The hunk has both removed and added lines.
    static func isTwoSided(_ rows: [DiffRow]) -> Bool {
        rows.contains { $0.kind == .removed } && rows.contains { $0.kind == .added }
    }

    /// Rows paired by index: context with itself, removed lines beside the added lines
    /// that follow them.
    static func pairs(_ rows: [DiffRow]) -> [Pair] {
        var out: [Pair] = []
        var removed: [Int] = []
        var added: [Int] = []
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
        for (i, row) in rows.enumerated() {
            switch row.kind {
            case .removed:
                if !added.isEmpty { flush() }
                removed.append(i)
            case .added: added.append(i)
            default:
                flush()
                out.append(Pair(left: i, right: i))
            }
        }
        flush()
        return out
    }
}
