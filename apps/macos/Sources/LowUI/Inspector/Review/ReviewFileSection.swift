import LowModels
import LowProtocol
import SwiftUI

/// A file section's header (plan-design-pass 1.5), pinned while its section scrolls: the
/// chevron, the name (a button that opens the file at its first change), the folder and
/// the kind word, space that folds the section, the counts, the hunk fraction or a check,
/// "Keep file" and "Revert…" from 480, and the "File actions" menu. 32 high [28], on
/// `surface`, a hairline below.
struct ReviewFileHeader: View {
    let model: InspectorModel
    let file: ChangedFile
    let width: CGFloat
    let onRevert: @MainActor () -> Void
    @State private var isHovered = false
    @Environment(\.look) private var look

    /// The header's group (8.3), named by the path, its value what it is.
    @MainActor static func descriptor(_ model: InspectorModel, _ file: ChangedFile)
        -> A11yDescriptor
    {
        A11yDescriptor(
            .group, file.path,
            value: [
                ReviewIndexRow.descriptor(model, file).value, ReviewWords.unkeptLine(file.unkept),
            ]
            .compactMap { $0 }.joined(separator: ". "))
    }

    /// The inline revert's word from 480: "Revert…", "Delete…", "Restore…".
    static func revertWord(_ file: ChangedFile) -> String {
        file.deleted ? "Restore\u{2026}" : file.created ? "Delete\u{2026}" : "Revert\u{2026}"
    }

    var body: some View {
        let cls = ReviewWidth.of(Double(width))
        let folded = model.folded.contains(file.path)
        let (name, folder) = ReviewWords.indexRow(file.path)
        let words = ReviewWords.kindWords(file)
        let n = model.hunkCount(file) ?? 0
        let kept = model.keptCount(file.path)
        HStack(spacing: Tokens.Space.sp6) {
            Button {
                model.toggleFolded(file.path)
            } label: {
                LowIcon(.chevronRight, size: .mini)
                    .rotationEffect(.degrees(folded ? 0 : 90))
                    .animation(look.animation(.fast), value: folded)
                    .foregroundStyle(look.color(isHovered ? .text : .textMuted))
                    .frame(width: look.scaled(20), height: look.size.reviewFile)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(folded ? "Show the file's changes" : "Fold the file's changes")
            .accessibilityHidden(true)
            HStack(spacing: Tokens.Space.sp6) {
                ReviewNameButton(name: name, path: file.path) {
                    model.select(file.path)
                    Task { await model.open(file.path) }
                }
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
                        .help(ReviewWords.unkeptLine(file.unkept) ?? "")
                }
            }
            .layoutPriority(1)
            Spacer(minLength: Tokens.Space.sp4)
                .frame(maxHeight: .infinity)
                .contentShape(Rectangle())
                .onTapGesture { model.toggleFolded(file.path) }
            ReviewCounts(added: file.added, removed: file.removed)
            if model.queuedReverts.contains(file.path) {
                Text(ReviewHunkHeader.queuedWords)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .fixedSize()
            } else if n > 0 && kept >= n {
                LowGlyph(.check).foregroundStyle(look.color(.successQuiet))
                    .help("Every hunk is kept")
            } else if cls.folders, n > 0 {
                Text(ReviewWords.fraction(kept: kept, hunks: n))
                    .lowFont(.micro, tabular: true)
                    .foregroundStyle(look.color(.textMuted))
                    .fixedSize()
                    .help("\(kept) of \(n) hunks kept")
            }
            if ReviewLayout.fileActions(at: Double(width)) {
                LowButton(
                    model.isFileKept(file.path) ? "Kept" : A11y.keepFile, variant: .ghost,
                    size: .small
                ) { model.toggleKeepFile(file.path) }
                .disabled(!model.connected)
                .help(model.connected ? "\(A11y.keepFile) (\u{21e7}A)" : ReviewWords.disconnected)
                // A file too large to keep has no revert (plan-windows-shell 2.4).
                if !model.queuedReverts.contains(file.path), ReviewWords.canRevert(file) {
                    LowButton(ReviewFileHeader.revertWord(file), variant: .ghost, size: .small) {
                        onRevert()
                    }
                    .disabled(!model.connected)
                    .help(
                        model.connected ? ReviewWords.revertLabel(file) : ReviewWords.disconnected)
                }
            }
            IconButton(
                .more, name: A11y.fileActions, size: .small,
                menu: ReviewFileMenu.entries(model, file, onRevert: onRevert))
        }
        .padding(.leading, Tokens.Space.sp4)
        .padding(.trailing, Tokens.Space.sp6)
        .frame(height: look.size.reviewFile)
        .background {
            ZStack {
                look.color(.surface)
                if isHovered { look.layer(.hover) }
            }
            .animation(look.animation(.micro), value: isHovered)
        }
        .overlay(alignment: .bottom) { CardDivider() }
        .onHover { isHovered = $0 }
        .contextMenu { ReviewFileMenu(model: model, file: file, onRevert: onRevert) }
        .accessibility(ReviewFileHeader.descriptor(model, file), grouping: .contain)
    }
}

/// The file's name in a header: `ui_medium` `text_strong`; hovered, underlined in
/// `accent`. Named "Open {path}".
struct ReviewNameButton: View {
    let name: String
    let path: String
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            Interactive { state in
                Text(name)
                    .lowFont(.uiMedium)
                    .foregroundStyle(look.color(state.isHovered ? .accent : .textStrong))
                    .underline(state.isHovered, color: look.color(.accent))
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .padding(.horizontal, Tokens.Space.sp2)
                    .frame(height: look.scaled(24))
                    .contentShape(Rectangle())
                    .focusRing(state.isFocused, corner: Tokens.Radius.sm)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .help("Open \(path) at its first change (O)")
        .accessibilityLabel(Text(A11y.openPath(path)))
    }
}

/// A one-line row in a file's section (1.9, 1.10): "86 lines deleted · Show", "Binary file
/// changed · Open", "No lines changed", "Could not load the diff. · Try again". 28 high,
/// from the code column.
struct ReviewMessageRow: View {
    let text: String
    var icon: Icon?
    var iconRole: ColorRole = .textMuted
    var action: (String, () -> Void)?
    var details: String?
    /// The text wraps rather than ending at one line (a file too large to keep).
    var wraps = false
    @State private var detailsShown = false
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Tokens.Space.sp8) {
                if let icon {
                    LowIcon(icon, size: .small).foregroundStyle(look.color(iconRole))
                }
                Text(text)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(wraps ? nil : 1)
                    .fixedSize(horizontal: false, vertical: wraps)
                if let action {
                    LowButton(action.0, variant: .ghost, size: .small, action: action.1)
                }
                if details != nil {
                    LowButton(
                        "Details", variant: .ghost, size: .small,
                        icon: detailsShown ? .chevronDown : .chevronRight
                    ) { detailsShown.toggle() }
                }
                Spacer(minLength: 0)
            }
            .frame(minHeight: look.scaled(28))
            if detailsShown, let details {
                Text(details)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.bottom, Tokens.Space.sp6)
            }
        }
        .padding(.leading, look.scaled(24))
        .padding(.trailing, Tokens.Space.sp8)
        .padding(.vertical, Tokens.Space.sp2)
    }
}

/// The skeleton of a diff on its way (1.10): three code rows at 62 %, 80 % and 45 % of
/// the code column, after 150 ms.
struct ReviewSkeleton: View {
    @Environment(\.look) private var look

    var body: some View {
        Skeleton(lines: 3)
            .padding(.leading, look.scaled(44))
            .padding(.trailing, look.scaled(48))
            .padding(.vertical, Tokens.Space.sp8)
            .frame(maxWidth: .infinity, alignment: .topLeading)
    }
}
