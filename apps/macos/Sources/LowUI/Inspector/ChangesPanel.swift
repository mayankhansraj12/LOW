import LowModels
import LowProtocol
import SwiftUI

/// The Changes tab (ui-spec 6.1.5, 6.9): the summary with "Revert all…", the changed files
/// (six rows, then the list scrolls), the selected file's header and diff, and the
/// "Mark as reviewed" foot.
struct ChangesPanel: View {
    let model: InspectorModel
    /// The inspector's width: below 420 the diff has one number column.
    let width: CGFloat
    /// Where the single-file revert popover is anchored.
    @State private var anchor: RevertAnchor?
    /// The hunk last under the pointer, for "Comment to the agent".
    @State private var hunk: String?
    @State private var showAll = false
    @Environment(\.look) private var look

    enum RevertAnchor: Hashable {
        case row(String)
        case header
    }

    static let emptyTitle = "No changes yet"
    static let emptyText = "Files this session edits appear here."
    static let revertAll = "Revert all\u{2026}"
    static let diffFailed = "Could not load the diff."
    static let tryAgain = "Try again"
    static let commentName = "Comment to the agent"
    static let copyPathName = "Copy path"
    static let openName = "Open the file"
    /// The rows shown before the list scrolls.
    static let visibleRows = 6

    var body: some View {
        if model.changes.isEmpty {
            EmptyState(ChangesPanel.emptyTitle, message: ChangesPanel.emptyText, icon: .diff)
        } else {
            VStack(spacing: 0) {
                summary
                list
                if let file = model.selectedFile {
                    header(file)
                    diff(file)
                    foot(file)
                } else {
                    Spacer(minLength: 0)
                }
            }
            .lowSheet(isPresented: revertAllShown) { RevertAllDialog(model: model) }
            .onChange(of: model.selectedPath) {
                showAll = false
                hunk = nil
            }
        }
    }

    // MARK: Summary and list

    private var summary: some View {
        let totals = model.totals
        return HStack(spacing: Tokens.Space.sp8) {
            Text(model.changesSummary)
                .lowFont(.small, weight: .medium)
                .foregroundStyle(look.color(.text))
            HStack(spacing: Tokens.Space.sp6) {
                ForEach(
                    FileRow.counts(added: totals.added, removed: totals.removed, quiet: true),
                    id: \.0
                ) {
                    text, role in
                    Text(text).foregroundStyle(look.color(role))
                }
            }
            .lowFont(.codeSmall)
            Spacer(minLength: Tokens.Space.sp8)
            Button {
                model.askRevertAll()
            } label: {
                Text(ChangesPanel.revertAll)
            }
            .lowButtonStyle(.ghost, size: .small)
            .accessibilityLabel(Text(A11y.revertAll))
        }
        .padding(.leading, Tokens.Space.sp12)
        .padding(.trailing, Tokens.Space.sp8)
        .frame(height: look.scaled(36))
    }

    private var list: some View {
        let rowHeight = look.scaled(32)
        return ScrollView(.vertical) {
            LazyVStack(spacing: 0) {
                ForEach(model.changes) { file in row(file) }
            }
        }
        .scrollBounceBehavior(.basedOnSize)
        .frame(height: rowHeight * CGFloat(min(model.changes.count, ChangesPanel.visibleRows)))
        // The file rows are one list (8.3), named as the tab is.
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(A11y.changes))
    }

    @ViewBuilder private func row(_ file: ChangedFile) -> some View {
        let selected = model.selectedPath == file.path
        if model.queuedReverts.contains(file.path) {
            QueuedFileRow(file: file, isSelected: selected) { model.select(file.path) }
        } else {
            FileRow(
                path: file.path, change: file.created ? .created : .changed, added: file.added,
                removed: file.removed, isReviewed: model.isReviewed(file.path),
                isSelected: selected,
                onRevert: {
                    anchor = .row(file.path)
                    model.askRevert(file.path)
                },
                action: { model.select(file.path) }
            )
            .lowPopover(isPresented: revertShown(.row(file.path)), arrowEdge: .leading) {
                RevertPopover(model: model)
            }
        }
    }

    // MARK: The selected file

    private func header(_ file: ChangedFile) -> some View {
        HStack(spacing: Tokens.Space.sp6) {
            Text(file.path)
                .lowFont(.codeSmall, weight: .medium)
                .foregroundStyle(look.color(.text))
                .lineLimit(1)
                .truncationMode(.middle)
                .help(file.path)
                .frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: Tokens.Space.sp4) {
                if model.onComment != nil {
                    IconButton(.chat, name: ChangesPanel.commentName, size: .small) {
                        model.comment(hunk: hunk)
                    }
                }
                IconButton(.copy, name: ChangesPanel.copyPathName, size: .small) {
                    model.copyPath(file.path)
                }
                IconButton(.external, name: ChangesPanel.openName, size: .small) {
                    model.openFile(file.path)
                }
                IconButton(.undo, name: A11y.revertThisFile, size: .small) {
                    anchor = .header
                    model.askRevert(file.path)
                }
                .lowPopover(isPresented: revertShown(.header)) { RevertPopover(model: model) }
            }
        }
        .padding(.leading, Tokens.Space.sp12)
        .padding(.trailing, Tokens.Space.sp6)
        .frame(height: look.scaled(36))
        .background(look.color(.surface))
        .overlay(alignment: .top) { CardDivider() }
        .overlay(alignment: .bottom) { CardDivider() }
    }

    @ViewBuilder private func diff(_ file: ChangedFile) -> some View {
        Group {
            switch model.diff {
            case .none:
                Color.clear
            case .loading:
                Skeleton(lines: 3)
                    .padding(Tokens.Space.sp12)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            case .failed(let reason):
                VStack(spacing: Tokens.Space.sp8) {
                    Text(ChangesPanel.diffFailed)
                        .lowFont(.ui)
                        .foregroundStyle(look.color(.textMuted))
                        .help(reason)
                    LowButton(ChangesPanel.tryAgain, size: .small) { model.retryDiff() }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            case .loaded(let diff):
                // A new answer for the same file keeps the view, and where it was scrolled;
                // another file starts at its top.
                InspectorDiffView(
                    diff: diff, path: file.path, width: width, showAll: showAll,
                    onShowAll: { showAll = true }, onHunk: { hunk = $0 }
                )
                .equatable()
                .id(file.path)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(look.color(.surface))
    }

    private func foot(_ file: ChangedFile) -> some View {
        HStack(spacing: Tokens.Space.sp8) {
            Checkbox(
                A11y.markAsReviewed,
                isOn: Binding(
                    get: { model.isReviewed(file.path) },
                    set: { model.setReviewed(file.path, $0) }))
            Spacer(minLength: Tokens.Space.sp8)
            Text(model.reviewedSummary)
                .lowFont(.small, tabular: true)
                .foregroundStyle(look.color(.textMuted))
        }
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(height: look.scaled(40))
        .overlay(alignment: .top) { CardDivider() }
    }

    // MARK: Asking first

    private func revertShown(_ at: RevertAnchor) -> Binding<Bool> {
        Binding(
            get: {
                guard anchor == at, case .file = model.revertScope else { return false }
                return true
            },
            set: { shown in
                guard !shown, anchor == at else { return }
                anchor = nil
                if case .file = model.revertScope { model.cancelRevert() }
            })
    }

    private var revertAllShown: Binding<Bool> {
        Binding(
            get: {
                guard case .all = model.revertScope else { return false }
                return true
            },
            set: { shown in
                if !shown, case .all = model.revertScope { model.cancelRevert() }
            })
    }
}

/// The kind mark of a changed file (1.2, 5.13): an outlined 14 pt mark in `text_muted`,
/// "~" changed, "+" created; `micro`, mono, weight 600, in a 16 column.
struct KindMark: View {
    let created: Bool
    var isEnabled = true
    @Environment(\.look) private var look

    var body: some View {
        let side = look.scaled(14)
        Text((created ? FileChange.created : FileChange.changed).mark)
            .font(.system(size: look.fontSize(.micro), weight: .semibold, design: .monospaced))
            .foregroundStyle(look.color(isEnabled ? .textMuted : .textDisabled))
            .frame(width: side, height: side)
            .overlay(
                RoundedRectangle(cornerRadius: Tokens.Radius.xs, style: .continuous)
                    .strokeBorder(
                        look.color(isEnabled ? .border : .borderSubtle),
                        lineWidth: Tokens.Stroke.hairline)
            )
            .frame(width: look.scaled(16))
            .accessibilityHidden(true)
    }
}

/// A path in `code_small`, the folders in `text_muted` and the name in `text`, cut in the
/// middle.
struct PathText: View {
    let path: String
    var isEnabled = true
    @Environment(\.look) private var look

    var body: some View {
        let parts = FileRow.split(path)
        return
            (Text(parts.folders).foregroundStyle(look.color(isEnabled ? .textMuted : .textDisabled))
            + Text(parts.name).foregroundStyle(look.color(isEnabled ? .text : .textDisabled)))
            .lowFont(.codeSmall)
            .lineLimit(1)
            .truncationMode(.middle)
    }
}

/// A file whose revert waits for the running turn (6.9): its row reads "revert queued"
/// in place of its counts until the turn ends.
struct QueuedFileRow: View {
    let file: ChangedFile
    let isSelected: Bool
    let action: () -> Void
    @Environment(\.look) private var look

    static let words = "revert queued"

    /// The file row's descriptor, with the queued revert added to its value.
    static func descriptor(_ file: ChangedFile, isSelected: Bool) -> A11yDescriptor {
        var d = FileRow.descriptor(
            path: file.path, change: file.created ? .created : .changed, added: file.added,
            removed: file.removed, isReviewed: false, isSelected: isSelected)
        d.value += ", \(words)"
        return d
    }

    var body: some View {
        Button(action: action) {
            Interactive(isSelected: isSelected) { state in
                HStack(spacing: Tokens.Space.sp8) {
                    KindMark(created: file.created)
                    PathText(path: file.path).frame(maxWidth: .infinity, alignment: .leading)
                    Text(QueuedFileRow.words)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                }
                .padding(.leading, Tokens.Space.sp12)
                .padding(.trailing, Tokens.Space.sp8)
                .frame(height: look.scaled(32))
                .contentShape(Rectangle())
                .rowChrome(state)
            }
        }
        .buttonStyle(PressReporting())
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .help(file.path)
        .accessibility(QueuedFileRow.descriptor(file, isSelected: isSelected))
    }
}

/// The popover that confirms reverting one file (6.9).
struct RevertPopover: View {
    let model: InspectorModel
    @Environment(\.look) private var look

    var body: some View {
        if let ask = model.revert {
            VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
                Text([ask.title, ask.message].compactMap { $0 }.joined(separator: " "))
                    .lowFont(.ui)
                    .foregroundStyle(look.color(.text))
                    .fixedSize(horizontal: false, vertical: true)
                HStack(spacing: Tokens.Space.sp8) {
                    Spacer(minLength: 0)
                    // Reverting destroys the session's work on the file: Cancel is the default.
                    LowButton("Cancel", size: .small) { model.cancelRevert() }
                        .keyboardShortcut(.defaultAction)
                    LowButton(
                        ask.action, variant: ask.isDeletion ? .danger : .primary, size: .small
                    ) {
                        Task { await model.confirmRevert() }
                    }
                }
            }
        }
    }
}

/// The dialog of "Revert all…" (6.9): every file and what happens to it, "Cancel" (the
/// default) and a solid danger "Revert 2 files".
struct RevertAllDialog: View {
    let model: InspectorModel
    @Environment(\.look) private var look

    /// The rows shown before the list scrolls.
    static let visibleRows = 8

    var body: some View {
        let ask = model.revert
        let files = ask?.files ?? []
        DialogShell(ask?.title ?? "") {
            ScrollView(.vertical) {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(files) { file in
                        HStack(spacing: Tokens.Space.sp8) {
                            KindMark(created: file.created)
                            PathText(path: file.path)
                                .frame(maxWidth: .infinity, alignment: .leading)
                            Text(RevertConfirmation.outcome(file))
                                .lowFont(.small)
                                .foregroundStyle(look.color(.textMuted))
                        }
                        .frame(height: look.scaled(28))
                        .accessibilityElement(children: .combine)
                    }
                }
            }
            .scrollBounceBehavior(.basedOnSize)
            .frame(
                height: look.scaled(28) * CGFloat(min(files.count, RevertAllDialog.visibleRows)))
        } actions: {
            LowButton("Cancel") { model.cancelRevert() }
                .keyboardShortcut(.defaultAction)
            LowButton(ask?.action ?? "", variant: .dangerSolid) {
                Task { await model.confirmRevert() }
            }
        }
        .onExitCommand { model.cancelRevert() }
    }
}
