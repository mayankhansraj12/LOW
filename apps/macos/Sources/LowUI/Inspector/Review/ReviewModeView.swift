import AppKit
import LowModels
import LowProtocol
import SwiftUI

/// Review mode (ui-spec 4.5 and 6.1.5, plan-design-pass 1.13): the Review tab in place of
/// the chat, which `SessionScreen` hosts while `InspectorModel.reviewMode` is on. The
/// inspector is closed meanwhile and the transcript stays in the tree, hidden; the chat's
/// status line stays below.
///
/// - Its header band (44): "‹ Chat", "Review", the review track and its words, the
///   "Unified | Split" control, "Keep all" and the view menu.
/// - The file rail at the left from a 720 pt area (240 wide, 200 to 320 with its grip; a
///   double click resets it), grouped by top-level folder from 13 files; F hides it.
/// - The diff pane: side by side from 880 (`ReviewLayout.split`) or as chosen, a one-sided
///   hunk as one full-width column, each side wrapped on its own.
///
/// "‹ Chat" and Esc return.
public struct ReviewModeView: View {
    let model: InspectorModel
    @State private var width: CGFloat = 1000
    @State private var rail = CGFloat(ReviewMeasure.rail)
    @State private var railHidden = false
    @State private var shortcutsShown = false
    @Environment(WindowModel.self) private var window: WindowModel?
    @Environment(\.look) private var look

    public init(model: InspectorModel) {
        self.model = model
    }

    private var access: ReviewPrefsAccess { ReviewPrefsAccess(window: window, model: model) }

    /// The rail shows: the area is wide enough and F has not hidden it.
    static func showsRail(area: CGFloat, hidden: Bool) -> Bool {
        !hidden && ReviewLayout.rail(at: Double(area))
    }

    public var body: some View {
        let showsRail = ReviewModeView.showsRail(area: width, hidden: railHidden)
        let pane = max(width - (showsRail ? rail + Tokens.Stroke.hairline : 0), 200)
        VStack(spacing: 0) {
            band(pane: pane)
            HStack(spacing: 0) {
                if showsRail {
                    ReviewRail(model: model, width: rail)
                        .frame(width: rail)
                        .overlay(alignment: .trailing) {
                            RailGrip(width: $rail)
                        }
                    Rectangle().fill(look.color(.borderSubtle))
                        .frame(width: Tokens.Stroke.hairline)
                        .accessibilityHidden(true)
                }
                ChangesPanel(model: model, width: pane, isReviewMode: true)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            }
            .animation(look.animation(.base), value: showsRail)
        }
        .background(look.color(.background))
        .onGeometryChange(for: CGFloat.self) {
            $0.size.width
        } action: {
            width = $0
        }
        .onChange(of: model.scrollRequest) { _, request in
            if request?.target == .index { railHidden.toggle() }
        }
        .onExitCommand { model.setReviewMode(false) }
        // The inspector, which loads the diffs, is closed while this shows.
        .onAppear { model.appeared() }
        .onDisappear { model.disappeared() }
    }

    /// The header band: back, the title, the track, the layout, "Keep all" and the menu.
    private func band(pane: CGFloat) -> some View {
        let prefs = access.prefs
        let split = ReviewLayout.split(at: Double(pane), prefs.split)
        return HStack(spacing: Tokens.Space.sp8) {
            LowButton("Chat", variant: .ghost, size: .small, icon: .chevronLeft) {
                model.setReviewMode(false)
            }
            .help("\(A11y.backToChat) (Esc)")
            .accessibilityLabel(Text(A11y.backToChat))
            Text(A11y.review)
                .lowFont(.uiStrong)
                .foregroundStyle(look.color(.textStrong))
                .accessibilityAddTraits(.isHeader)
            ReviewTrackButton(model: model, widthClass: .l) { model.nextHunkToReview() }
            Spacer(minLength: Tokens.Space.sp8)
            Segmented(
                A11y.diffLayout,
                selection: Binding(
                    get: { split ? ReviewSplit.split : .unified },
                    set: { choice in
                        var p = access.prefs
                        // The automatic choice is kept while it agrees with the pick.
                        let auto = ReviewLayout.split(at: Double(pane), .auto)
                        p.split = (choice == .split) == auto ? .auto : choice
                        access.set(p)
                    }),
                segments: [
                    Segment(ReviewSplit.unified, A11y.unified),
                    Segment(ReviewSplit.split, A11y.split),
                ]
            )
            .fixedSize()
            LowButton(
                model.reviewDone ? "Unkeep all" : A11y.keepAll, variant: .ghost, size: .small
            ) { model.toggleKeepAll() }
            .disabled(!model.connected)
            .help(model.connected ? "" : ReviewWords.disconnected)
            ReviewOptionsMenu(model: model, access: access) { shortcutsShown = true }
                .lowPopover(isPresented: $shortcutsShown) { ReviewShortcuts() }
        }
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(height: look.size.header)
        .overlay(alignment: .bottom) { CardDivider() }
    }
}

/// Review mode's file rail (1.13): the index rows, grouped by top-level folder with a 24
/// pt head in `micro` from 13 files.
struct ReviewRail: View {
    let model: InspectorModel
    let width: CGFloat
    @State private var anchor: String?
    @Environment(\.look) private var look

    /// The rail's groups: by top-level folder from `review_rail_group_from` files, else one.
    static func groups(_ files: [ChangedFile]) -> [(String, [ChangedFile])] {
        guard files.count >= Tokens.Limits.reviewRailGroupFrom else { return [("", files)] }
        var order: [String] = []
        var by: [String: [ChangedFile]] = [:]
        for file in files {
            let top =
                file.path.split(separator: "/").count > 1
                ? String(file.path.split(separator: "/")[0]) + "/" : ""
            if by[top] == nil { order.append(top) }
            by[top, default: []].append(file)
        }
        return order.map { ($0, by[$0] ?? []) }
    }

    var body: some View {
        let largest = model.changes.map { $0.added + $0.removed }.max() ?? 0
        ScrollView(.vertical) {
            LazyVStack(alignment: .leading, spacing: 0) {
                ForEach(ReviewRail.groups(model.changes), id: \.0) { head, files in
                    if !head.isEmpty {
                        Text(head)
                            .lowFont(.micro)
                            .foregroundStyle(look.color(.textMuted))
                            .padding(.leading, Tokens.Space.sp12)
                            .frame(height: look.scaled(24), alignment: .bottomLeading)
                    }
                    ForEach(files) { file in
                        ReviewIndexRow(
                            model: model, file: file, width: width, largest: largest,
                            onRevert: {
                                anchor = file.path
                                model.askRevert(file.path)
                            })
                    }
                }
            }
            .padding(.vertical, Tokens.Space.sp6)
        }
        .scrollBounceBehavior(.basedOnSize)
        .background(look.color(.background))
        .accessibility(A11yDescriptor(.list, A11y.files), grouping: .contain)
    }
}

/// The rail's grip (1.14): 6 pt at its trailing edge; after a 150 ms dwell an `accent`
/// line and the resize cursor; dragged, 200 to 320; a double click puts it back at 240;
/// let go within 8 pt of 240, it glides there.
struct RailGrip: View {
    @Binding var width: CGFloat
    @State private var lit = false
    @State private var start: CGFloat?
    @State private var dwell: Task<Void, Never>?
    @Environment(\.look) private var look

    var body: some View {
        let range = CGFloat(ReviewMeasure.railMin)...CGFloat(ReviewMeasure.railMax)
        let home = CGFloat(ReviewMeasure.rail)
        Rectangle()
            .fill(Color.clear)
            .frame(width: 6)
            .overlay(alignment: .trailing) {
                Rectangle().fill(look.color(.accent)).frame(width: 2)
                    .opacity(lit || start != nil ? 1 : 0)
                    .offset(x: 1)
            }
            .contentShape(Rectangle())
            .onHover { inside in
                dwell?.cancel()
                if inside {
                    NSCursor.resizeLeftRight.push()
                    dwell = Task {
                        try? await Task.sleep(for: .milliseconds(Tokens.Motion.gripDwellMs))
                        if !Task.isCancelled { lit = true }
                    }
                } else {
                    NSCursor.pop()
                    lit = false
                }
            }
            .gesture(
                DragGesture(minimumDistance: 1, coordinateSpace: .global)
                    .onChanged { drag in
                        let from = start ?? width
                        if start == nil { start = width }
                        width = min(
                            max(from + drag.translation.width, range.lowerBound), range.upperBound)
                    }
                    .onEnded { _ in
                        start = nil
                        if abs(width - home) <= CGFloat(Tokens.Layout.gripSnap) {
                            withAnimation(look.spring(.smooth)) { width = home }
                        }
                    }
            )
            .onTapGesture(count: 2) {
                withAnimation(look.spring(.smooth)) { width = home }
            }
            .help("Drag to resize the file list; double-click to reset it")
            .accessibilityHidden(true)
    }
}
