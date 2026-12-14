import AppKit
import LowModels
import LowProtocol
import SwiftUI

/// The Review tab (plan-design-pass section 1, ui-spec 6.1.5 and 6.9; kept identifier
/// `ChangesPanel`). At 360 pt it is for triage; review mode is for reading.
///
/// - The summary bar (`ReviewSummaryBar`): the review track and its words, one button that
///   goes to the next hunk to review (N); "Keep all" from 420; the view menu.
/// - One scroll: the file index (`ReviewIndex`, two files or more), then each file's
///   section, its header pinned while it scrolls (`ReviewFileHeader`), its hunks
///   (`ReviewHunkView`) drawn row by row in a Canvas (`ReviewLinesCanvas`), wrapped for
///   the width with a hanging indent and shared indentation trimmed below 480.
/// - The send bar (`ReviewSendBar`), only while there are drafts.
///
/// The scroll is lazy: a file's section, and its diff (asked for as it nears the view),
/// are made only when they come near the screen. Keys are `ReviewKeys`'.
struct ChangesPanel: View {
    let model: InspectorModel
    /// The width of the pane the diff is drawn in.
    let width: CGFloat
    /// In review mode, in place of the chat: its header band and rail replace the summary
    /// bar and the index.
    var isReviewMode = false
    /// Where the single-file revert popover is anchored.
    @State private var anchor: String?
    @State private var shortcutsShown = false
    @State private var viewport: CGFloat = 600
    /// The hunks' drawn heights, for scrolling one clear of the pinned header; not
    /// observed, so measuring draws nothing again.
    @State private var heights = HunkHeights()
    @FocusState private var focused: Bool
    @Environment(WindowModel.self) private var window: WindowModel?
    @Environment(\.look) private var look

    static let emptyTitle = "No changes yet"
    static let emptyText = "Files this session edits appear here."
    static let emptyBusy = "LOW is working. Edits appear as they are made."
    static let diffFailed = "Could not load the diff."
    static let tryAgain = "Try again"
    static let binary = "Binary file changed"
    /// How far the scroll goes from its top before changes wait behind the pill.
    static let awayAfter: CGFloat = 8

    private var access: ReviewPrefsAccess { ReviewPrefsAccess(window: window, model: model) }

    private var geometry: ReviewGeometry {
        ReviewGeometry(width: width, prefs: access.prefs, reviewMode: isReviewMode)
    }

    private var keys: ReviewKeys {
        ReviewKeys(
            model: model, access: access, onFiles: { model.showFileList() },
            onShortcuts: { shortcutsShown = true })
    }

    var body: some View {
        if model.changes.isEmpty {
            VStack(spacing: Tokens.Space.sp8) {
                EmptyState(ChangesPanel.emptyTitle, message: ChangesPanel.emptyText, icon: .diff)
                if model.busy {
                    Text(ChangesPanel.emptyBusy)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.quiet))
                        .multilineTextAlignment(.center)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            VStack(spacing: 0) {
                if !isReviewMode {
                    ReviewSummaryBar(
                        model: model, width: width, access: access,
                        onNext: {
                            model.nextHunkToReview()
                            focused = true
                        },
                        onShortcuts: { shortcutsShown = true })
                }
                sections
                if model.sendCount > 0 {
                    ReviewSendBar(model: model, width: width, panelFocused: focused)
                        .transition(.move(edge: .bottom).combined(with: .opacity))
                }
            }
            .animation(look.animation(.base), value: model.sendCount > 0)
            .overlay(alignment: .topTrailing) {
                Color.clear.frame(width: 1, height: 1)
                    .padding(.top, isReviewMode ? 0 : look.size.reviewSummary)
                    .padding(.trailing, Tokens.Space.sp16)
                    .lowPopover(isPresented: $shortcutsShown) { ReviewShortcuts() }
                    .accessibilityHidden(true)
            }
            .lowSheet(isPresented: revertAllShown) { RevertAllDialog(model: model) }
        }
    }

    // MARK: Sections

    private var sections: some View {
        let geometry = geometry
        return ScrollViewReader { proxy in
            ScrollView(.vertical) {
                LazyVStack(alignment: .leading, spacing: 0, pinnedViews: [.sectionHeaders]) {
                    if !isReviewMode && model.changes.count >= 2 {
                        ReviewIndex(model: model, width: width, onRevert: askRevert)
                            .id(ReviewScroll.index)
                    }
                    ForEach(model.changes) { file in
                        Section {
                            body(of: file, geometry: geometry)
                        } header: {
                            ReviewFileHeader(
                                model: model, file: file, width: width,
                                onRevert: { askRevert(file) }
                            )
                            .lowPopover(isPresented: revertShown(file.path)) {
                                RevertPopover(model: model)
                            }
                            .id(ReviewScroll.id(file: file.path))
                        }
                    }
                    if model.reviewDone {
                        ReviewAllKept(count: model.reviewTotals.hunks ?? 0)
                    }
                }
                .padding(.bottom, Tokens.Space.sp24)
                .onGeometryChange(for: Bool.self) {
                    $0.frame(in: .scrollView).minY < -ChangesPanel.awayAfter
                } action: { away in
                    model.reviewScrolled(away: away)
                }
            }
            .scrollBounceBehavior(.basedOnSize)
            .overlay(alignment: .bottom) {
                if model.scrolledAway, !model.unseenChanges.isEmpty {
                    ReviewChangesPill(count: model.unseenChanges.count) {
                        model.showUnseenChanges()
                    }
                    .padding(.bottom, Tokens.Space.sp12)
                    .transition(.opacity.combined(with: .move(edge: .bottom)))
                }
            }
            .animation(
                look.animation(.base), value: model.scrolledAway && !model.unseenChanges.isEmpty
            )
            .onGeometryChange(for: CGFloat.self) {
                $0.size.height
            } action: {
                viewport = $0
            }
            .onChange(of: model.scrollRequest) { _, request in
                guard let request else { return }
                let at = ChangesPanel.anchor(
                    request, viewport: viewport, header: look.size.reviewFile,
                    height: heights.of[request.id] ?? 0)
                withAnimation(look.moveAnimation(.base)) {
                    proxy.scrollTo(request.id, anchor: at)
                }
            }
        }
        .focusable()
        .focused($focused)
        .focusEffectDisabled()
        .onKeyPress(phases: .down) { press in keys.handle(press) }
        .onExitCommand { keys.escape() }
        .simultaneousGesture(TapGesture().onEnded { if model.composing == nil { focused = true } })
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder private func body(of file: ChangedFile, geometry: ReviewGeometry) -> some View {
        if !model.folded.contains(file.path) {
            if model.changedSince.contains(file.path) {
                ReviewChangedSinceRow()
                    .transition(.opacity)
            }
            switch FileKind.of(file) {
            case _ where file.unkept != nil:
                // Changed by a command while too large to keep (plan-windows-shell 2.4).
                ReviewMessageRow(text: ReviewWords.unkeptLine(file.unkept) ?? "", wraps: true)
            case .binary:
                ReviewMessageRow(
                    text: ChangesPanel.binary,
                    action: ("Open", { Task { await model.open(file.path) } }))
            case .deleted where !model.expanded.contains(file.path):
                ReviewMessageRow(
                    text: "\(InspectorWords.count(file.removed)) "
                        + "\(file.removed == 1 ? "line" : "lines") deleted",
                    action: (
                        "Show",
                        {
                            model.toggleExpanded(file.path)
                            model.needDiff(file.path)
                        }
                    ))
            default:
                loaded(file, geometry: geometry)
            }
        }
    }

    @ViewBuilder private func loaded(_ file: ChangedFile, geometry: ReviewGeometry) -> some View {
        switch model.diffs[file.path] ?? .none {
        case .none, .loading:
            ReviewSkeleton().onAppear { model.needDiff(file.path) }
        case .failed(let reason):
            ReviewMessageRow(
                text: ChangesPanel.diffFailed, icon: .alert, iconRole: .warningQuiet,
                action: (ChangesPanel.tryAgain, { model.retryDiff(file.path) }), details: reason)
        case .loaded:
            if let diff = model.files[file.path] {
                hunks(diff, file: file, geometry: geometry)
            }
        }
    }

    @ViewBuilder private func hunks(
        _ diff: ReviewFile, file: ChangedFile, geometry: ReviewGeometry
    ) -> some View {
        let kind = FileKind.of(file)
        if diff.isBinary {
            ReviewMessageRow(
                text: ChangesPanel.binary,
                action: ("Open", { Task { await model.open(file.path) } }))
        } else if let bytes = diff.tooLarge {
            ReviewMessageRow(
                text: "Too large to show (\(StatusFormat.bytes(bytes)))",
                action: ("Open in the editor", { Task { await model.open(file.path) } }))
        } else if diff.hunks.isEmpty {
            ReviewMessageRow(text: "No lines changed")
        } else {
            let digits = ReviewLayout.digits(diff.largestLine)
            let header = kind != .created && kind != .deleted
            let shown =
                header ? diff.shown(showAll: model.expanded.contains(file.path)) : diff.hunks
            ForEach(Array(shown.enumerated()), id: \.element.id) { i, hunk in
                let id = ReviewScroll.id(hunk: HunkMark(path: file.path, key: hunk.key))
                ReviewHunkView(
                    model: model, path: file.path, hunk: hunk, geometry: geometry,
                    digits: digits, place: (i + 1, diff.hunks.count), first: i == 0,
                    header: header,
                    tone: kind == .created ? .plain : kind == .deleted ? .muted : .diff,
                    limit: kind == .created ? Tokens.Limits.reviewNewFileLines : nil
                )
                .onGeometryChange(for: CGFloat.self) {
                    $0.size.height
                } action: { [heights] in
                    heights.of[id] = $0
                }
                .id(id)
            }
            if shown.count < diff.hunks.count {
                ReviewMessageRow(
                    text: "",
                    action: (
                        "Show all \(InspectorWords.count(diff.lineCount)) lines",
                        { model.toggleExpanded(file.path) }
                    ))
            }
        }
    }

    /// Where a scroll request lands (1.11): a hunk clear of the pinned file header, its
    /// top `header` below the view's; a file's header or the index at the top. A
    /// `UnitPoint` puts the same fraction of the item and of the view together, so the
    /// fraction is `header / (viewport − height)`.
    static func anchor(
        _ request: ReviewScroll, viewport: CGFloat, header: CGFloat, height: CGFloat
    ) -> UnitPoint {
        guard case .hunk = request.target else { return .top }
        let room = viewport - height
        guard abs(room) > 1 else { return .top }
        return UnitPoint(x: 0, y: header / room)
    }

    // MARK: Asking first

    private func askRevert(_ file: ChangedFile) {
        anchor = file.path
        model.askRevert(file.path)
    }

    private func revertShown(_ path: String) -> Binding<Bool> {
        Binding(
            get: {
                guard anchor == path, case .file = model.revertScope else { return false }
                return true
            },
            set: { shown in
                guard !shown, anchor == path else { return }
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

/// "Changed since you opened it. Showing the new diff." (D2-18): a 24 pt row at the top of
/// a file's section whose diff on screen changed again, gone after 4 s.
struct ReviewChangedSinceRow: View {
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp6) {
            LowIcon(.refresh, size: .mini).foregroundStyle(look.color(.textMuted))
            Text(ReviewWords.changedSince)
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
                .lineLimit(1)
                .truncationMode(.tail)
            Spacer(minLength: 0)
        }
        .padding(.leading, look.scaled(24))
        .padding(.trailing, Tokens.Space.sp8)
        .frame(height: look.scaled(24))
        .background(look.layer(.hover))
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isStaticText)
    }
}

/// The changes pill (D2-18), the "Jump to latest" pill's shape at the panel's foot:
/// "1 file changed · Show", while the reader is scrolled away. A click scrolls to the file.
struct ReviewChangesPill: View {
    let count: Int
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            Interactive { state in
                HStack(spacing: Tokens.Space.sp6) {
                    LowIcon(.arrowDown, size: .small)
                    LowGlyph(.dot).foregroundStyle(look.color(.accent))
                    Text(ReviewWords.changesPill(count))
                        .lowFont(.small, weight: .medium)
                        .lineLimit(1)
                }
                .foregroundStyle(look.color(.text))
                .padding(.leading, Tokens.Space.sp8)
                .padding(.trailing, Tokens.Space.sp12)
                .frame(height: look.scaled(28))
                .background {
                    if state.isPressed {
                        Capsule().fill(look.layer(.pressed))
                    } else if state.isHovered {
                        Capsule().fill(look.layer(.hover))
                    }
                }
                .floatingSurface(.overlay, corner: Tokens.Radius.pill)
                .focusRing(state.isFocused, corner: Tokens.Radius.pill)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .accessibility(ReviewChangesPill.descriptor(count))
    }

    /// A button named by its words (8.3).
    static func descriptor(_ count: Int) -> A11yDescriptor {
        A11yDescriptor(.button, ReviewWords.changesPill(count))
    }
}

/// The hunks' drawn heights by their scroll ids.
final class HunkHeights {
    var of: [String: CGFloat] = [:]
}

/// The end of the scroll when every hunk is kept (1.10): `check` and "All 6 hunks kept.".
struct ReviewAllKept: View {
    let count: Int
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp6) {
            LowGlyph(.check).foregroundStyle(look.color(.successQuiet))
            Text("All \(count) \(count == 1 ? "hunk" : "hunks") kept.")
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, Tokens.Space.sp16)
        .accessibilityElement(children: .combine)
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
