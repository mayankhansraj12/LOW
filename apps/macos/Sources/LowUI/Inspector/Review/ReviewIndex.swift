import LowModels
import LowProtocol
import SwiftUI

/// The file index (plan-design-pass 1.4): the first block inside the Review tab's scroll
/// when the session changed two files or more, so it gives the overview on opening and
/// scrolls away. A list named "Files"; past 10 files, the first 10 and "Show all 23 files".
struct ReviewIndex: View {
    let model: InspectorModel
    let width: CGFloat
    let onRevert: @MainActor (ChangedFile) -> Void
    @Environment(\.look) private var look

    /// The key of `InspectorModel.expanded` that shows every file.
    static let allFiles = "index:all"

    /// The files the index lists: the first `review_index_files`, or all of them.
    @MainActor static func shown(_ model: InspectorModel) -> [ChangedFile] {
        let limit = Tokens.Limits.reviewIndexFiles
        guard model.changes.count > limit, !model.expanded.contains(allFiles) else {
            return model.changes
        }
        return Array(model.changes.prefix(limit))
    }

    var body: some View {
        let shown = ReviewIndex.shown(model)
        let largest = model.changes.map { $0.added + $0.removed }.max() ?? 0
        VStack(alignment: .leading, spacing: 0) {
            ForEach(shown) { file in
                ReviewIndexRow(
                    model: model, file: file, width: width, largest: largest,
                    onRevert: { onRevert(file) })
            }
            if model.changes.count > Tokens.Limits.reviewIndexFiles {
                let all = model.expanded.contains(ReviewIndex.allFiles)
                LowButton(
                    all ? "Show fewer files" : "Show all \(model.changes.count) files",
                    variant: .ghost, size: .small
                ) { model.toggleExpanded(ReviewIndex.allFiles) }
                .padding(.leading, Tokens.Space.sp6)
                .padding(.vertical, Tokens.Space.sp2)
            }
        }
        .padding(.vertical, Tokens.Space.sp4)
        .overlay(alignment: .bottom) { CardDivider() }
        .accessibility(A11yDescriptor(.list, A11y.files), grouping: .contain)
    }
}

/// One file of the index: its state glyph, the name, the folder (which gives way first,
/// cut at its head), the kind word, the drafted comments, the weight bar from 420, and the
/// counts in a 64 pt column. A click goes to the file's first hunk not kept.
struct ReviewIndexRow: View {
    let model: InspectorModel
    let file: ChangedFile
    let width: CGFloat
    let largest: Int
    let onRevert: @MainActor () -> Void
    @Environment(\.look) private var look

    /// The row's descriptor (1.4): a row named by the path, its value what it is.
    @MainActor static func descriptor(_ model: InspectorModel, _ file: ChangedFile)
        -> A11yDescriptor
    {
        let value = ReviewWords.indexValue(
            FileKind.of(file), added: file.added, removed: file.removed,
            kept: model.keptCount(file.path), hunks: model.hunkCount(file),
            comments: model.commentCount(file.path))
        return A11yDescriptor(.row, file.path, value: ReviewWords.taggedValue(value, file))
    }

    /// The state glyph: a ring with no hunk kept, a half ring with some, a check with all.
    @MainActor static func glyph(_ model: InspectorModel, _ file: ChangedFile) -> Glyph {
        let n = model.hunkCount(file) ?? 0
        let kept = model.keptCount(file.path)
        if n > 0, kept >= n { return .check }
        return kept > 0 ? .halfRing : .todoPending
    }

    var body: some View {
        let cls = ReviewWidth.of(Double(width))
        let (name, folder) = ReviewWords.indexRow(file.path)
        let words = ReviewWords.kindWords(file)
        let isCursor = model.selectedPath == file.path
        let comments = model.commentCount(file.path)
        let glyph = ReviewIndexRow.glyph(model, file)
        Button {
            model.goToFile(file.path)
        } label: {
            Interactive { state in
                HStack(spacing: Tokens.Space.sp8) {
                    LowGlyph(glyph)
                        .foregroundStyle(look.color(glyph == .check ? .successQuiet : .textMuted))
                    HStack(spacing: Tokens.Space.sp6) {
                        Text(name)
                            .lowFont(isCursor ? .uiMedium : .ui)
                            .foregroundStyle(look.color(.text))
                            .lineLimit(1)
                            .truncationMode(.middle)
                            .layoutPriority(2)
                        if cls.folders, !folder.isEmpty {
                            Text(folder)
                                .lowFont(.small)
                                .foregroundStyle(look.color(.textMuted))
                                .lineLimit(1)
                                .truncationMode(.head)
                        }
                        if cls.folders, !words.isEmpty {
                            Text(words)
                                .lowFont(.micro)
                                .foregroundStyle(look.color(.textMuted))
                                .fixedSize()
                        }
                    }
                    Spacer(minLength: Tokens.Space.sp4)
                    if comments > 0 {
                        HStack(spacing: Tokens.Space.sp2) {
                            LowIcon(.chat, size: .mini)
                            Text("\(comments)").lowFont(.micro, tabular: true)
                        }
                        .foregroundStyle(look.color(.accent))
                        .fixedSize()
                    }
                    if cls.wide {
                        WeightBar(added: file.added, removed: file.removed, largest: largest)
                    }
                    ReviewCounts(added: file.added, removed: file.removed)
                        .frame(width: look.scaled(64), alignment: .trailing)
                }
                .padding(.leading, Tokens.Space.sp12 - Tokens.Space.sp4)
                .padding(.trailing, Tokens.Space.sp8 - Tokens.Space.sp4)
                .frame(height: look.size.reviewIndexRow)
                .contentShape(Rectangle())
                .paint(
                    RowLook.appearance(state: state, highContrast: look.palette.highContrast),
                    corner: Tokens.Radius.sm
                )
                .focusRing(state.isFocused, corner: Tokens.Radius.sm)
                .padding(.horizontal, Tokens.Space.sp4)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .help(file.path)
        .contextMenu { ReviewFileMenu(model: model, file: file, onRevert: onRevert) }
        .accessibility(ReviewIndexRow.descriptor(model, file))
    }
}

/// "+21  −6" in `small`, tabular, quiet: a zero count is left out (a binary file has
/// none).
struct ReviewCounts: View {
    let added: Int
    let removed: Int
    var quiet = true
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp6) {
            if added > 0 {
                Text("+\(added)").foregroundStyle(look.color(quiet ? .diffAddQuiet : .diffAdd))
            }
            if removed > 0 {
                Text("\u{2212}\(removed)")
                    .foregroundStyle(look.color(quiet ? .diffDelQuiet : .diffDel))
            }
        }
        .lowFont(.small, tabular: true)
        .lineLimit(1)
        .fixedSize()
    }
}

/// The index's weight bar from 420 (1.4): 32 × 4, added and removed, scaled by square
/// root to the largest file.
struct WeightBar: View {
    let added: Int
    let removed: Int
    let largest: Int
    @Environment(\.look) private var look

    var body: some View {
        let w: CGFloat = 32
        let total = Double(added + removed)
        let share = largest > 0 ? (total / Double(largest)).squareRoot() : 0
        let filled = w * CGFloat(share)
        let a = total > 0 ? filled * CGFloat(Double(added) / total) : 0
        HStack(spacing: 0) {
            Rectangle().fill(look.color(.diffAddQuiet)).frame(width: a)
            Rectangle().fill(look.color(.diffDelQuiet)).frame(width: max(filled - a, 0))
            Spacer(minLength: 0)
        }
        .frame(width: w, height: 4)
        .background(look.layer(.hover))
        .clipShape(RoundedRectangle(cornerRadius: 2))
        .accessibilityHidden(true)
    }
}

/// A file's menu (1.5), as the header's `more` and the context menus give it.
struct ReviewFileMenu: View {
    let model: InspectorModel
    let file: ChangedFile
    let onRevert: @MainActor () -> Void

    @MainActor static func entries(
        _ model: InspectorModel, _ file: ChangedFile, onRevert: @escaping @MainActor () -> Void
    ) -> [MenuEntry] {
        let filter = model.filter(of: file.path)
        var out: [MenuEntry] = [
            .item(
                MenuItem("Open in the editor", trailing: .chord(KeyChord(.character("o")))) {
                    Task { await model.open(file.path) }
                }),
            .item(MenuItem("Copy path") { model.copyPath(file.path) }),
        ]
        if model.onComment != nil {
            out.append(
                .item(MenuItem("Mention in the message") { model.onComment?("@" + file.path) }))
        }
        out += [
            .separator,
            .item(
                MenuItem(
                    model.isFileKept(file.path) ? "Unkeep file" : A11y.keepFile,
                    trailing: .chord(KeyChord(.character("a"), .shift)),
                    isEnabled: model.connected,
                    reason: model.connected ? nil : ReviewWords.disconnected
                ) { model.toggleKeepFile(file.path) }),
            .separator,
            .item(
                MenuItem(A11y.allLines, isCurrent: filter == .all) {
                    if filter != .all { model.toggleFilter(file.path, filter) }
                }),
            .item(
                MenuItem("Only added lines", isCurrent: filter == .added) {
                    if filter != .added { model.toggleFilter(file.path, .added) }
                }),
            .item(
                MenuItem("Only removed lines", isCurrent: filter == .removed) {
                    if filter != .removed { model.toggleFilter(file.path, .removed) }
                }),
        ]
        // A file too large to keep has no revert (plan-windows-shell 2.4).
        if !model.queuedReverts.contains(file.path), ReviewWords.canRevert(file) {
            out += [
                .separator,
                .item(
                    MenuItem(
                        ReviewWords.revertLabel(file), isEnabled: model.connected,
                        reason: model.connected ? nil : ReviewWords.disconnected,
                        isDestructive: true, action: onRevert)),
            ]
        }
        return out
    }

    var body: some View {
        ForEach(ReviewFileMenu.entries(model, file, onRevert: onRevert)) { entry in
            switch entry {
            case .item(let item):
                Button(item.isCurrent ? "\u{2713} " + item.title : item.title) { item.action() }
            case .separator: Divider()
            case .head, .note: EmptyView()
            }
        }
    }
}
