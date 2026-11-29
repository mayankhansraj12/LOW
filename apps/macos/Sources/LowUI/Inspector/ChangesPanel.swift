import AppKit
import LowModels
import LowProtocol
import SwiftUI

/// The Review tab (plan-frontier 5.2, ui-spec 6.1.5 and 6.9; kept identifier
/// `ChangesPanel`). One scroll of files and their hunks, where everything acts:
///
/// - The summary ("2 of 5 hunks kept · 1 comment") is a button that goes to the next hunk
///   not kept; "Keep all" and "Revert all…" stand beside it.
/// - Each file's header stays at the top while its section scrolls: the chevron folds the
///   section, the path opens the file at its first change (`[app] editor`, else the
///   system's default application), the counts filter the lines to added or removed ones,
///   "Keep file" keeps every hunk, and the last button reverts (or deletes) the file after
///   asking.
/// - Each hunk (`InspectorDiffView`) has its bar with Keep and Revert, its lines to select
///   and comment on, and its comments.
/// - With drafted comments, the foot sends them as one message (Cmd+Enter).
///
/// Keys, with focus in the tab: N and P the next and previous hunk, Shift+N and Shift+P
/// the file, A keep (Shift+A the file), X revert, C comment, O open, Esc leaves review mode.
/// A file's diff is asked for when its section nears the view.
struct ChangesPanel: View {
    let model: InspectorModel
    /// The tab's width: below 420 the diff has one number column; in review mode from 900
    /// the sides stand side by side.
    let width: CGFloat
    /// The tab is in review mode's window-wide sheet.
    var isReviewMode = false
    /// Where the single-file revert popover is anchored.
    @State private var anchor: RevertAnchor?
    /// Files whose long diff the user asked to see whole.
    @State private var showAll: Set<String> = []
    @FocusState private var focused: Bool
    @Environment(\.look) private var look

    enum RevertAnchor: Hashable {
        case file(String)
    }

    static let emptyTitle = "No changes yet"
    static let emptyText = "Files this session edits appear here."
    static let revertAll = "Revert all\u{2026}"
    static let diffFailed = "Could not load the diff."
    static let tryAgain = "Try again"
    static let keys = "N P hunks \u{00b7} A keep \u{00b7} C comment \u{00b7} O open"
    /// Side by side from this width, in review mode.
    static let sideBySideFrom: CGFloat = 900

    var body: some View {
        if model.changes.isEmpty {
            EmptyState(ChangesPanel.emptyTitle, message: ChangesPanel.emptyText, icon: .diff)
        } else {
            VStack(spacing: 0) {
                summary
                sections
                if !model.drafts.isEmpty {
                    foot.transition(.move(edge: .bottom).combined(with: .opacity))
                }
            }
            .animation(look.animation(.base), value: model.drafts.isEmpty)
            .lowSheet(isPresented: revertAllShown) { RevertAllDialog(model: model) }
        }
    }

    // MARK: Summary

    /// The summary's descriptor (8.3): a button "Next hunk to review", its value the line.
    static func summaryDescriptor(_ model: InspectorModel) -> A11yDescriptor {
        A11yDescriptor(.button, A11y.nextHunkToReview, value: model.reviewSummary)
    }

    private var summary: some View {
        HStack(spacing: Tokens.Space.sp6) {
            Button {
                model.nextHunkToReview()
                focused = true
            } label: {
                Interactive { state in
                    HStack(spacing: Tokens.Space.sp6) {
                        ReviewProgress(model: model)
                        Text(model.reviewSummary)
                            .lowFont(.small, weight: .medium, tabular: true)
                            .foregroundStyle(look.color(state.isHovered ? .textStrong : .text))
                            // Narrow, the line wraps rather than losing its comments.
                            .lineLimit(2)
                            .fixedSize(horizontal: false, vertical: true)
                            .contentTransition(.numericText())
                        LowIcon(.arrowDown, size: .mini)
                            .foregroundStyle(look.color(.textMuted))
                            .opacity(state.isHovered || state.isFocused ? 1 : 0)
                            .offset(y: state.isPressed && !look.reducesMotion ? 2 : 0)
                    }
                    .padding(.horizontal, Tokens.Space.sp6)
                    .frame(minHeight: look.scaled(26))
                    .paint(
                        RowLook.appearance(state: state, highContrast: look.palette.highContrast),
                        corner: Tokens.Radius.sm
                    )
                    .focusRing(state.isFocused, corner: Tokens.Radius.sm)
                    .pressScale(state.isPressed)
                    .animation(look.animation(.fast), value: model.reviewSummary)
                }
            }
            .buttonStyle(PressReporting())
            .focusEffectDisabled()
            .help("\(A11y.nextHunkToReview) (N)")
            .accessibility(ChangesPanel.summaryDescriptor(model))
            Spacer(minLength: Tokens.Space.sp4)
            KeepButton(isKept: model.allKept, name: A11y.keepAll, words: ("Keep all", "All kept")) {
                model.toggleKeepAll()
            }
            Button {
                model.askRevertAll()
            } label: {
                Text(ChangesPanel.revertAll)
            }
            .lowButtonStyle(.ghost, size: .small)
            .accessibilityLabel(Text(A11y.revertAll))
        }
        .padding(.leading, Tokens.Space.sp6)
        .padding(.trailing, Tokens.Space.sp8)
        .frame(minHeight: look.scaled(40))
        .overlay(alignment: .bottom) { CardDivider() }
    }

    // MARK: Sections

    private var sections: some View {
        ScrollViewReader { proxy in
            ScrollView(.vertical) {
                LazyVStack(alignment: .leading, spacing: 0, pinnedViews: [.sectionHeaders]) {
                    ForEach(model.changes) { file in
                        Section {
                            body(of: file)
                        } header: {
                            FileHeader(
                                model: model, file: file,
                                onRevert: {
                                    anchor = .file(file.path)
                                    model.askRevert(file.path)
                                }
                            )
                            .lowPopover(isPresented: revertShown(.file(file.path))) {
                                RevertPopover(model: model)
                            }
                            .id(ReviewScroll.id(file: file.path))
                        }
                    }
                }
                .padding(.bottom, Tokens.Space.sp24)
            }
            .scrollBounceBehavior(.basedOnSize)
            .onChange(of: model.scrollRequest) { _, request in
                guard let request else { return }
                withAnimation(look.moveAnimation(.base)) {
                    proxy.scrollTo(request.id, anchor: .top)
                }
            }
        }
        .focusable()
        .focused($focused)
        .focusEffectDisabled()
        .onKeyPress(phases: .down) { press in key(press) }
        .onExitCommand {
            if model.reviewMode { model.setReviewMode(false) }
        }
        .simultaneousGesture(TapGesture().onEnded { if model.composing == nil { focused = true } })
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder private func body(of file: ChangedFile) -> some View {
        if !model.folded.contains(file.path) {
            Group {
                switch model.diffs[file.path] ?? .none {
                case .none, .loading:
                    Skeleton(lines: 3)
                        .padding(Tokens.Space.sp12)
                        .frame(maxWidth: .infinity, alignment: .topLeading)
                        .onAppear { model.needDiff(file.path) }
                case .failed(let reason):
                    HStack(spacing: Tokens.Space.sp8) {
                        Text(ChangesPanel.diffFailed)
                            .lowFont(.small)
                            .foregroundStyle(look.color(.textMuted))
                            .help(reason)
                        LowButton(ChangesPanel.tryAgain, size: .small) {
                            model.retryDiff(file.path)
                        }
                    }
                    .padding(Tokens.Space.sp12)
                case .loaded:
                    if let diff = model.files[file.path] {
                        hunks(diff, file: file)
                    }
                }
            }
            .transition(.opacity)
        }
    }

    @ViewBuilder private func hunks(_ diff: ReviewFile, file: ChangedFile) -> some View {
        if diff.isBinary {
            Text(InspectorDiffView.binary)
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
                .padding(Tokens.Space.sp12)
        } else if diff.hunks.isEmpty {
            Text("No lines changed")
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
                .padding(Tokens.Space.sp12)
        } else {
            let all = showAll.contains(file.path)
            let shown = diff.shown(showAll: all)
            ForEach(shown) { hunk in
                InspectorDiffView(
                    model: model, path: file.path, hunk: hunk, width: width,
                    sideBySide: isReviewMode && width >= ChangesPanel.sideBySideFrom
                )
                .id(ReviewScroll.id(hunk: HunkMark(path: file.path, key: hunk.key)))
            }
            if shown.count < diff.hunks.count {
                LowButton(
                    "Show all \(InspectorWords.count(diff.lineCount)) lines", variant: .ghost,
                    size: .small
                ) { showAll.insert(file.path) }
                .padding(Tokens.Space.sp8)
            }
        }
    }

    // MARK: Foot

    private var foot: some View {
        HStack(spacing: Tokens.Space.sp8) {
            LowButton(
                ReviewWords.sendLabel(model.drafts.count), variant: .primary, size: .small,
                icon: .chat
            ) {
                Task { await model.sendComments() }
            }
            // Cmd+Enter while the tab has focus; the composer keeps its own.
            .keyboardShortcut(focused ? KeyboardShortcut(.return, modifiers: .command) : nil)
            .accessibilityLabel(Text(A11y.sendComments))
            .help("\(A11y.sendComments) (\u{2318}\u{21a9})")
            Spacer(minLength: Tokens.Space.sp8)
            Text(ChangesPanel.keys)
                .lowFont(.micro)
                .foregroundStyle(look.color(.quiet))
                .lineLimit(1)
                .truncationMode(.head)
                .layoutPriority(-1)
        }
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(height: look.scaled(44))
        .background(look.color(.surface))
        .overlay(alignment: .top) { CardDivider() }
    }

    // MARK: Keys

    private func key(_ press: KeyPress) -> KeyPress.Result {
        guard model.composing == nil else { return .ignored }
        let shift = press.modifiers.contains(.shift)
        guard press.modifiers.subtracting([.shift, .capsLock]).isEmpty else { return .ignored }
        switch press.characters.lowercased() {
        case "n": shift ? model.moveFile(forward: true) : model.moveHunk(forward: true)
        case "p": shift ? model.moveFile(forward: false) : model.moveHunk(forward: false)
        case "a":
            if shift, let path = model.selectedPath {
                model.toggleKeepFile(path)
            } else if let (path, hunk) = model.focused {
                model.toggleKeep(path, hunk)
            } else {
                return .ignored
            }
        case "x":
            guard let (path, hunk) = model.focused else { return .ignored }
            Task { await model.revertHunk(path, hunk) }
        case "c":
            model.commentOnSelection()
        case "o":
            guard let path = model.selectedPath else { return .ignored }
            let line =
                model.lineSelection.flatMap { s in
                    model.files[s.path]?.hunk(key: s.key)?.rows.first { s.rows.contains($0.id) }?
                        .new
                } ?? model.focused?.hunk.newStart
            Task { await model.open(path, line: line) }
        default:
            return .ignored
        }
        return .handled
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

/// The summary's ring: the share of loaded hunks kept, drawn as an arc that grows on the
/// smooth spring; a check when all are.
struct ReviewProgress: View {
    let model: InspectorModel
    @Environment(\.look) private var look

    var body: some View {
        let hunks = model.loadedHunks
        let kept = hunks.filter { model.isKept($0.path, $0.hunk) }.count
        let share = hunks.isEmpty ? 0 : Double(kept) / Double(hunks.count)
        let side = look.scaled(14)
        ZStack {
            Circle().stroke(look.color(.border), lineWidth: 1.5)
            Circle()
                .trim(from: 0, to: share)
                .stroke(
                    look.color(share >= 1 ? .success : .accent),
                    style: StrokeStyle(lineWidth: 1.5, lineCap: .round)
                )
                .rotationEffect(.degrees(-90))
            if share >= 1 {
                LowGlyph(.check)
                    .foregroundStyle(look.color(.success))
                    .scaleEffect(0.7)
                    .transition(.scale.combined(with: .opacity))
            }
        }
        .frame(width: side, height: side)
        .animation(look.spring(.smooth), value: share)
        .accessibilityHidden(true)
    }
}

// MARK: - The file header

/// A file's header in the Review tab, pinned while its section scrolls: the chevron, the
/// kind mark and the path (a button that opens the file), the counts (toggles that filter
/// the lines), "Keep file" and the revert (or, for a file the session created, delete)
/// button. Hovered, it lifts; clicked anywhere else, its section folds.
struct FileHeader: View {
    let model: InspectorModel
    let file: ChangedFile
    let onRevert: () -> Void
    @State private var isHovered = false
    @Environment(\.look) private var look

    /// The header's group (8.3), named by the path.
    static func descriptor(_ file: ChangedFile, kept: Bool) -> A11yDescriptor {
        var value = [
            file.created ? "created" : "changed", "\(file.added) added",
            "\(file.removed) removed",
        ]
        if kept { value.append("kept") }
        return A11yDescriptor(.group, file.path, value: value.joined(separator: ", "))
    }

    /// The counts as toggles (8.3): "Added lines", "Removed lines"; a zero count is left
    /// out unless both are.
    static func filters(_ file: ChangedFile) -> [(ReviewFilter, String, String, ColorRole)] {
        FileRow.counts(added: file.added, removed: file.removed).map { text, role in
            role == .diffAdd
                ? (.added, text, A11y.addedLines, .diffAdd)
                : (.removed, text, A11y.removedLines, .diffDel)
        }
    }

    /// The last button's name: "Delete this file" for a file the session created, else
    /// "Revert this file".
    static func revertName(_ file: ChangedFile) -> String {
        file.created ? A11y.deleteThisFile : A11y.revertThisFile
    }

    var body: some View {
        let folded = model.folded.contains(file.path)
        let selected = model.selectedPath == file.path
        HStack(spacing: Tokens.Space.sp6) {
            Button {
                model.toggleFolded(file.path)
            } label: {
                LowIcon(.chevronRight, size: .mini)
                    .rotationEffect(.degrees(folded ? 0 : 90))
                    .animation(look.animation(.fast), value: folded)
                    .foregroundStyle(look.color(isHovered ? .text : .textMuted))
                    .frame(width: look.scaled(16), height: look.scaled(24))
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHidden(true)
            KindMark(created: file.created)
            PathButton(path: file.path) {
                model.select(file.path)
                Task { await model.open(file.path) }
            }
            .layoutPriority(-1)
            Spacer(minLength: Tokens.Space.sp4)
                .contentShape(Rectangle())
                .onTapGesture { model.toggleFolded(file.path) }
            HStack(spacing: Tokens.Space.sp2) {
                ForEach(FileHeader.filters(file), id: \.0) { filter, text, name, role in
                    CountToggle(
                        text: text, name: name, role: role,
                        isOn: model.filter(of: file.path) == filter,
                        quiet: !(isHovered || selected)
                    ) {
                        model.toggleFilter(file.path, filter)
                    }
                }
            }
            KeepButton(
                isKept: model.isFileKept(file.path), name: A11y.keepFile, keycap: "\u{21e7}A"
            ) {
                model.toggleKeepFile(file.path)
            }
            if model.queuedReverts.contains(file.path) {
                Text(QueuedFileRow.words)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
            } else {
                IconButton(
                    file.created ? .trash : .undo, name: FileHeader.revertName(file), size: .small,
                    action: onRevert)
            }
        }
        .padding(.leading, Tokens.Space.sp4)
        .padding(.trailing, Tokens.Space.sp6)
        .frame(height: look.scaled(36))
        .background {
            ZStack {
                look.color(.background)
                if isHovered { look.layer(.hover) }
            }
            .animation(look.animation(.micro), value: isHovered)
        }
        .overlay(alignment: .leading) {
            if selected {
                Rectangle().fill(look.color(.accent)).frame(width: 2)
                    .accessibilityHidden(true)
            }
        }
        .overlay(alignment: .bottom) { CardDivider() }
        .onHover { isHovered = $0 }
        .contextMenu {
            Button("Open the file") { Task { await model.open(file.path) } }
            Button("Copy path") { model.copyPath(file.path) }
            if model.onComment != nil {
                Button("Mention in the message") { model.onComment?("@" + file.path) }
            }
            Divider()
            Button(model.isFileKept(file.path) ? "Unkeep file" : "Keep file") {
                model.toggleKeepFile(file.path)
            }
            Button(
                file.created ? "Delete this file\u{2026}" : "Revert this file\u{2026}",
                action: onRevert)
        }
        .accessibility(
            FileHeader.descriptor(file, kept: model.isFileKept(file.path)), grouping: .contain)
    }
}

/// The path in a file header: folders in `text_muted`, the name in `text`; hovered, it is
/// underlined and the `external` icon shows. Named "Open {path}".
struct PathButton: View {
    let path: String
    let action: () -> Void
    @State private var isHovered = false
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            Interactive { state in
                HStack(spacing: Tokens.Space.sp4) {
                    let parts = FileRow.split(path)
                    (Text(parts.folders).foregroundStyle(look.color(.textMuted))
                        + Text(parts.name).foregroundStyle(
                            look.color(state.isHovered ? .accent : .text)))
                        .lowFont(.codeSmall, weight: .medium)
                        .underline(state.isHovered, color: look.color(.accent))
                        .lineLimit(1)
                        .truncationMode(.middle)
                    LowIcon(.external, size: .mini)
                        .foregroundStyle(look.color(.accent))
                        .opacity(state.isHovered ? 1 : 0)
                }
                .padding(.horizontal, Tokens.Space.sp2)
                .frame(height: look.scaled(24))
                .contentShape(Rectangle())
                .focusRing(state.isFocused, corner: Tokens.Radius.sm)
                .animation(look.animation(.micro), value: state.isHovered)
            }
        }
        .buttonStyle(PressReporting())
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .help("Open \(path) at its first change")
        .accessibilityLabel(Text(A11y.openPath(path)))
    }
}

/// A count in a file header ("+18", "−4") that filters its lines: quiet at rest, full
/// colour on hover and while on, when it sits on the `selected` layer.
struct CountToggle: View {
    let text: String
    let name: String
    let role: ColorRole
    let isOn: Bool
    let quiet: Bool
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            Interactive { state in
                Text(text)
                    .lowFont(.codeSmall, weight: .medium, tabular: true)
                    .foregroundStyle(
                        look.color(
                            isOn || state.isHovered || !quiet
                                ? role : role == .diffAdd ? .diffAddQuiet : .diffDelQuiet)
                    )
                    .padding(.horizontal, Tokens.Space.sp4)
                    .frame(height: look.scaled(22))
                    .background {
                        let shape = RoundedRectangle(
                            cornerRadius: Tokens.Radius.sm, style: .continuous)
                        ZStack {
                            if isOn { shape.fill(look.layer(.selected)) }
                            if state.isPressed {
                                shape.fill(look.layer(.pressed))
                            } else if state.isHovered {
                                shape.fill(look.layer(.hover))
                            }
                        }
                    }
                    .focusRing(state.isFocused, corner: Tokens.Radius.sm)
                    .pressScale(state.isPressed)
                    .animation(look.animation(.micro), value: state)
            }
        }
        .buttonStyle(PressReporting())
        .focusEffectDisabled()
        .help(isOn ? "Show all lines" : "Show only the \(name.lowercased())")
        .accessibilityLabel(Text(name))
        .accessibilityAddTraits(
            isOn ? [.isButton, .isToggle, .isSelected] : [.isButton, .isToggle])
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
