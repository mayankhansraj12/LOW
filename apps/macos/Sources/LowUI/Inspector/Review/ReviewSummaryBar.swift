import LowModels
import SwiftUI

/// What the Review tab's views share: the pane's width, the view prefs and the mode.
struct ReviewGeometry: Equatable {
    /// The width of the pane the diff is drawn in.
    var width: CGFloat
    var prefs: ReviewPrefs
    /// In review mode, in place of the chat.
    var reviewMode = false

    var widthClass: ReviewWidth { ReviewWidth.of(Double(width)) }
    /// Review mode's diff is side by side (`ReviewLayout.split`); the inspector never is.
    var split: Bool { reviewMode && ReviewLayout.split(at: Double(width), prefs.split) }
    /// The number columns of a unified diff at this width.
    var numbers: DiffNumbers { widthClass.twoNumbers ? .two : .one }
}

/// Where the view prefs live: the window's (`WindowModel.review`), else the model's own.
@MainActor struct ReviewPrefsAccess {
    let window: WindowModel?
    let model: InspectorModel

    var prefs: ReviewPrefs { window?.review ?? model.reviewPrefs }

    @MainActor func set(_ prefs: ReviewPrefs) {
        if let window { window.setReview(prefs) } else { model.reviewPrefs = prefs }
    }

    @MainActor func toggleWrap() {
        var p = prefs
        p.wrap.toggle()
        set(p)
    }
}

/// The Review tab's summary bar (plan-design-pass 1.3): the review track and its words as
/// one button that goes to the next hunk to review (N), "Keep all" from 420, and the view
/// menu "Review options". 40 high [34], padded 0 8 0 12, a hairline below.
struct ReviewSummaryBar: View {
    let model: InspectorModel
    let width: CGFloat
    let access: ReviewPrefsAccess
    let onNext: () -> Void
    let onShortcuts: @MainActor () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let cls = ReviewWidth.of(Double(width))
        HStack(spacing: Tokens.Space.sp6) {
            ReviewTrackButton(model: model, widthClass: cls, action: onNext)
            Spacer(minLength: Tokens.Space.sp4)
            if cls.wide {
                LowButton(A11y.keepAll, variant: .ghost, size: .small) { model.toggleKeepAll() }
                    .disabled(!model.connected)
                    .help(
                        !model.connected
                            ? ReviewWords.disconnected
                            : model.reviewDone ? "Unkeep every hunk" : "Keep every hunk")
            }
            ReviewOptionsMenu(model: model, access: access, onShortcuts: onShortcuts)
        }
        .padding(.leading, Tokens.Space.sp12 - Tokens.Space.sp6)
        .padding(.trailing, Tokens.Space.sp8)
        .frame(height: look.size.reviewSummary)
        .background(look.color(.background))
        .overlay(alignment: .bottom) { CardDivider() }
    }
}

/// The review track and its words, one button (1.3): "Next hunk to review", its value
/// the summary; hovered, the `hover` layer and an `arrow_down` after the words.
struct ReviewTrackButton: View {
    let model: InspectorModel
    let widthClass: ReviewWidth
    let action: () -> Void
    @Environment(\.look) private var look

    /// The button's descriptor (8.3): its value the summary and the drafts.
    @MainActor static func descriptor(_ model: InspectorModel) -> A11yDescriptor {
        var value = model.reviewShort
        let n = model.drafts.count
        if n > 0 { value += ", \(n) \(n == 1 ? "comment" : "comments")" }
        return A11yDescriptor(.button, A11y.nextHunkToReview, value: value)
    }

    /// The words at a width: the summary, or "2/6" in the narrowest class.
    @MainActor static func words(_ model: InspectorModel, _ cls: ReviewWidth) -> String {
        let t = model.reviewTotals
        if !cls.words, let n = t.hunks, n > 0 {
            return ReviewWords.fraction(kept: t.kept, hunks: n)
        }
        return model.reviewShort
    }

    var body: some View {
        Button(action: action) {
            Interactive { state in
                HStack(spacing: Tokens.Space.sp8) {
                    ReviewTrack(
                        files: model.reviewTrack, cursor: model.focusedHunk,
                        keys: model.files.mapValues { $0.hunks.map(\.key) },
                        maxWidth: widthClass.trackMax, done: model.reviewDone)
                    Text(ReviewTrackButton.words(model, widthClass))
                        .lowFont(.small, weight: .medium, tabular: true)
                        .foregroundStyle(look.color(state.isHovered ? .textStrong : .text))
                        .lineLimit(1)
                        .fixedSize()
                        .contentTransition(.numericText())
                    LowIcon(.arrowDown, size: .mini)
                        .foregroundStyle(look.color(.textMuted))
                        .opacity(state.isHovered || state.isFocused ? 1 : 0)
                }
                .padding(.horizontal, Tokens.Space.sp6)
                .frame(height: look.scaled(28))
                .paint(
                    RowLook.appearance(state: state, highContrast: look.palette.highContrast),
                    corner: Tokens.Radius.sm
                )
                .focusRing(state.isFocused, corner: Tokens.Radius.sm)
                .animation(look.animation(.fast), value: model.reviewShort)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .help("\(A11y.nextHunkToReview) (N)")
        .accessibility(ReviewTrackButton.descriptor(model))
    }
}

/// The review track (1.3): one static block per hunk, grouped by file, so it cannot read
/// as a spinner. 6 high, radius 2, `clamp((max − gaps) / n, 4, 12)` wide, 2 apart in a
/// file and 6 between files. Kept `text_muted`, not kept `border`, the cursor's hunk
/// `accent`; all kept, every block `success`. Past 28 hunks, one bar filled to the kept
/// share.
struct ReviewTrack: View {
    let files: [ReviewTrackFile]
    let cursor: HunkMark?
    /// The loaded files' hunk keys, to find the cursor's block.
    let keys: [String: [String]]
    let maxWidth: Double
    let done: Bool
    @Environment(\.look) private var look

    /// The blocks' width and the track's: n blocks in `files` groups.
    static func layout(counts: [Int], maxWidth: Double) -> (block: CGFloat, width: CGFloat) {
        let n = counts.reduce(0, +)
        guard n > 0 else { return (0, 0) }
        let groups = counts.filter { $0 > 0 }.count
        let gaps = Double(n - groups) * 2 + Double(max(groups - 1, 0)) * 6
        let block = min(max((maxWidth - gaps) / Double(n), 4), 12)
        return (CGFloat(block), CGFloat(block * Double(n) + gaps))
    }

    var body: some View {
        let counts = files.map(\.kept.count)
        let n = counts.reduce(0, +)
        let high = look.palette.highContrast
        let kept = look.color(high ? .text : .textMuted)
        let open = look.color(.border)
        let strong = look.color(.borderStrong)
        let accent = look.color(.accent)
        let success = look.color(.success)
        let height: CGFloat = 6
        if n == 0 {
            EmptyView()
        } else if n > Tokens.Limits.reviewTrackSegments {
            let share = Double(files.reduce(0) { $0 + $1.kept.filter { $0 }.count }) / Double(n)
            let w = CGFloat(maxWidth)
            ZStack(alignment: .leading) {
                RoundedRectangle(cornerRadius: 2).fill(open)
                RoundedRectangle(cornerRadius: 2).fill(done ? success : kept)
                    .frame(width: w * share)
            }
            .frame(width: w, height: height)
            .animation(look.animation(.fast), value: share)
            .accessibilityHidden(true)
        } else {
            let (block, width) = ReviewTrack.layout(counts: counts, maxWidth: maxWidth)
            let cursorAt: (Int, Int)? = cursor.flatMap { mark in
                guard let f = files.firstIndex(where: { $0.path == mark.path }),
                    let h = keys[mark.path]?.firstIndex(of: mark.key)
                else { return nil }
                return (f, h)
            }
            Canvas { ctx, _ in
                var x: CGFloat = 0
                for (f, file) in files.enumerated() where !file.kept.isEmpty {
                    for (h, isKept) in file.kept.enumerated() {
                        let rect = CGRect(x: x, y: 0, width: block, height: height)
                        let path = Path(roundedRect: rect, cornerRadius: 2)
                        let isCursor = cursorAt.map { $0 == (f, h) } ?? false
                        if done {
                            ctx.fill(path, with: .color(success))
                        } else if isCursor {
                            ctx.fill(path, with: .color(accent))
                        } else if isKept {
                            ctx.fill(path, with: .color(kept))
                        } else if high {
                            ctx.stroke(
                                Path(roundedRect: rect.insetBy(dx: 0.5, dy: 0.5), cornerRadius: 2),
                                with: .color(strong), lineWidth: 1)
                        } else {
                            ctx.fill(path, with: .color(open))
                        }
                        x += block + 2
                    }
                    x += 4
                }
            }
            .frame(width: width, height: height)
            .accessibilityHidden(true)
        }
    }
}

/// The view menu (1.3), an icon button `more` named "Review options".
struct ReviewOptionsMenu: View {
    let model: InspectorModel
    let access: ReviewPrefsAccess
    let onShortcuts: @MainActor () -> Void

    @MainActor static func entries(
        _ model: InspectorModel, _ access: ReviewPrefsAccess,
        onShortcuts: @escaping @MainActor () -> Void
    ) -> [MenuEntry] {
        let prefs = access.prefs
        func key(_ c: Character) -> MenuTrailing { .chord(KeyChord(.character(c))) }
        return [
            .item(
                MenuItem(
                    model.reviewDone ? "Unkeep all" : A11y.keepAll, isEnabled: model.connected,
                    reason: model.connected ? nil : ReviewWords.disconnected, id: "keep-all"
                ) {
                    model.toggleKeepAll()
                }),
            .separator,
            .item(
                MenuItem(A11y.wrapLongLines, isCurrent: prefs.wrap, trailing: key("w")) {
                    access.toggleWrap()
                }),
            .item(
                MenuItem(A11y.trimSharedIndentation, isCurrent: prefs.trim) {
                    var p = access.prefs
                    p.trim.toggle()
                    access.set(p)
                }),
            .separator,
            .item(MenuItem(A11y.foldKeptHunks) { model.foldKept() }),
            .item(MenuItem(A11y.expandAll) { model.expandAll() }),
            .separator,
            .item(
                MenuItem(A11y.goToTheFileList, trailing: key("f")) { model.showFileList() }),
            .item(
                MenuItem(
                    model.reviewMode ? A11y.backToChat : A11y.reviewMode, trailing: key("e")
                ) { model.setReviewMode(!model.reviewMode) }),
            .item(MenuItem(A11y.keyboardShortcuts, trailing: key("?"), action: onShortcuts)),
            .separator,
            .item(
                MenuItem(
                    "\(A11y.revertAll)\u{2026}", isEnabled: model.connected,
                    reason: model.connected ? nil : ReviewWords.disconnected, isDestructive: true
                ) {
                    model.askRevertAll()
                }),
        ]
    }

    var body: some View {
        IconButton(
            .more, name: A11y.reviewOptions, size: .small,
            menu: ReviewOptionsMenu.entries(model, access, onShortcuts: onShortcuts))
    }
}
