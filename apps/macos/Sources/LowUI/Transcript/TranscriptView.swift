import LowModels
import LowProtocol
import SwiftUI

/// The transcript (ui-spec 6.1.3): the session's cells as blocks, oldest first, in a
/// column 760 wide with 16 above its first block and 16 below its last. A lazy stack lays
/// out only the rows near the view; the view starts at the end and follows it (7.6).
/// Skeletons stand in while the session attaches; a session with no messages shows the
/// new-session block.
public struct TranscriptView: View {
    let model: TranscriptModel
    /// The cards that wait (5.21): the one on show is the last block.
    let approvals: ApprovalsModel?
    @Environment(\.look) private var look

    public init(model: TranscriptModel, approvals: ApprovalsModel? = nil) {
        self.model = model
        self.approvals = approvals
    }

    public var body: some View {
        Group {
            if !model.isLoaded {
                TranscriptSkeleton()
            } else if model.cells.isEmpty && !model.hasEarlier && approvals?.current == nil {
                NewSessionView(model: model)
            } else {
                TranscriptScroll(model: model, approvals: approvals)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(look.color(.background))
        .environment(
            \.openURL,
            OpenURLAction { url in
                model.open(url)
                return .handled
            }
        )
        .onAppear { model.streamFps = look.streamFps }
        .onChange(of: look.streamFps) { _, fps in model.streamFps = fps }
        .accessibility(TranscriptA11y.conversation, grouping: .contain)
        // Another session is another scroll view, which starts at its end.
        .id(ObjectIdentifier(model))
    }
}

/// The content's frame and the viewport's height, for the samples the follow machine reads
/// (`ScrollSample`). Not observed: samples never redraw anything.
@MainActor final class ScrollTracker {
    var content: CGRect?
    var viewport: CGFloat?
    /// Scrolls to the end made since the view was last at its end. A lazy stack learns the
    /// height of rows below as it lays them out, so one scroll may stop short; each sample
    /// that finds the view short while it follows scrolls again, at most `maxPasses` times.
    var passes = 0

    static let maxPasses = 3

    /// The current sample, once both the content and the viewport were measured.
    var sample: ScrollSample? {
        guard let content, let viewport else { return nil }
        return ScrollSample(
            offset: Double(-content.minY), distanceFromEnd: Double(content.maxY - viewport),
            viewHeight: Double(viewport))
    }
}

/// The scrolling column and the "Jump to latest" pill over it. On macOS 15 and later the
/// end is the scroll view's bottom edge (`ScrollPosition`), which needs no row laid out; on
/// macOS 14 it is the last row, then the space under it once that row is laid out.
struct TranscriptScroll: View {
    let model: TranscriptModel
    var approvals: ApprovalsModel? = nil

    /// The id of the space under the last block: scrolling to it shows the end.
    static let endID = Int.min
    /// The id of the card that waits, the last block.
    static let cardID = Int.min + 1

    @Environment(\.transcriptScrollsByRow) private var byRow

    var body: some View {
        if #available(macOS 15, *), !byRow {
            EdgeScroll(model: model, approvals: approvals)
        } else {
            TranscriptScroller(model: model, approvals: approvals, position: EmptyModifier()) {
                proxy, jump in
                if jump, let last = model.rows.last?.id {
                    // The space under the last block is laid out only once that block is.
                    proxy.scrollTo(last, anchor: .bottom)
                    Task { @MainActor in proxy.scrollTo(TranscriptScroll.endID, anchor: .bottom) }
                } else {
                    proxy.scrollTo(TranscriptScroll.endID, anchor: .bottom)
                }
            }
        }
    }
}

private struct ScrollsByRowKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// Take macOS 14's way to the end on a newer system too; for the tests.
    var transcriptScrollsByRow: Bool {
        get { self[ScrollsByRowKey.self] }
        set { self[ScrollsByRowKey.self] = newValue }
    }
}

/// macOS 15 and later: a jump scrolls to the bottom edge; a pass after it, when the view
/// stopped short, scrolls to the space under the last block, which is laid out by then.
@available(macOS 15, *)
private struct EdgeScroll: View {
    let model: TranscriptModel
    let approvals: ApprovalsModel?
    @State private var position = ScrollPosition(idType: Int.self)

    var body: some View {
        TranscriptScroller(
            model: model, approvals: approvals, position: Positioned(position: $position)
        ) {
            proxy, jump in
            if jump {
                // The user's scrolling sets the position, so this is always a change.
                position.scrollTo(edge: .bottom)
            } else {
                proxy.scrollTo(TranscriptScroll.endID, anchor: .bottom)
            }
        }
    }

    private struct Positioned: ViewModifier {
        @Binding var position: ScrollPosition

        func body(content: Content) -> some View {
            content.scrollPosition($position)
        }
    }
}

/// The scroll view, its samples and the pill; `toEnd` scrolls to the end, for a jump
/// (`true`) or for another pass after one (`false`).
private struct TranscriptScroller<Position: ViewModifier>: View {
    let model: TranscriptModel
    let approvals: ApprovalsModel?
    let position: Position
    let toEnd: @MainActor (ScrollViewProxy, _ jump: Bool) -> Void
    @State private var tracker = ScrollTracker()
    /// F6 onto the transcript (7.2): the scroll view takes focus, so the arrow keys and
    /// Page Up and Down scroll it.
    @FocusState private var focused: Bool
    @Environment(WindowModel.self) private var window: WindowModel?

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                TranscriptColumn(model: model, approvals: approvals)
                    .onGeometryChange(for: CGRect.self) { geometry in
                        geometry.frame(in: .scrollView)
                    } action: { frame in
                        tracker.content = frame
                        measured(proxy)
                    }
            }
            .modifier(position)
            .defaultScrollAnchor(.bottom)
            .onGeometryChange(for: CGFloat.self) { geometry in
                geometry.size.height
            } action: { height in
                tracker.viewport = height
                measured(proxy)
            }
            .overlay(alignment: .bottom) {
                PillOverlay(model: model) { model.jumpToLatest() }
            }
            // The pill, End, ⌘↓ and a message sent all ask the model, which asks here.
            .onChange(of: model.endRequests) {
                tracker.passes = 0
                toEnd(proxy, true)
                // Already at the end: nothing will move, so the glide is over.
                if let sample = tracker.sample, sample.distanceFromEnd <= ScrollSample.epsilon {
                    model.glideEnded()
                }
            }
            // ⌥↑ and ⌥↓: a message of the user's at the top of the view.
            .onChange(of: model.cellRequest) { _, request in
                guard let request else { return }
                proxy.scrollTo(request.index, anchor: .top)
            }
            .onKeyPress(.end) {
                model.jumpToLatest()
                return .handled
            }
            // Up and Down move between blocks, Enter and Space run the focused one's main
            // action, Mod+C copies a focused code block (6.1.3, 5.22).
            .onKeyPress(keys: [.upArrow, .downArrow, .return, .space], phases: .down) { press in
                guard focused, press.modifiers.isDisjoint(with: [.command, .option, .control])
                else { return .ignored }
                switch press.key {
                case .upArrow: model.moveFocus(down: false)
                case .downArrow: model.moveFocus(down: true)
                default: return model.activateFocus() ? .handled : .ignored
                }
                return .handled
            }
            .onCopyCommand(perform: copyFocused)
            .onChange(of: model.focus) { _, focus in
                guard let focus else { return }
                if focus.code != nil {
                    proxy.scrollTo(focus)
                } else {
                    proxy.scrollTo(focus.row)
                }
            }
            .onChange(of: focused) { _, now in
                if !now { model.clearFocus() }
            }
            // A click does not take focus from the composer; F6 does.
            .focusable(interactions: .activate)
            .focusEffectDisabled()
            .focused($focused)
            .onChange(of: window?.focusRequest?.serial) {
                if window?.focusRequest?.pane == .transcript { focused = true }
            }
            // A new scroll view starts at its end (`defaultScrollAnchor`); macOS 14 has no
            // way to put back where an earlier one was, so it follows from there.
            .onAppear { if !model.follow.following { model.jumpToLatest() } }
        }
    }

    /// Mod+C with a code block focused and nothing selected: all of it. `nil` (the menu's
    /// Copy disabled) otherwise.
    private var copyFocused: (() -> [NSItemProvider])? {
        guard focused, let text = model.focusedCopy else { return nil }
        return { [NSItemProvider(object: text as NSString)] }
    }

    /// A new sample: the model tells the user's scrolling from the scroll view's own, and
    /// while it follows, the end is kept in view. A jump's glide ends at the end, or when
    /// the passes run out.
    private func measured(_ proxy: ScrollViewProxy) {
        guard let sample = tracker.sample else { return }
        model.sampled(sample)
        if sample.distanceFromEnd <= ScrollSample.epsilon {
            tracker.passes = 0
            if model.follow.gliding { model.glideEnded() }
        } else if model.follow.following && tracker.passes < ScrollTracker.maxPasses {
            tracker.passes += 1
            toEnd(proxy, false)
        } else if model.follow.gliding {
            model.glideEnded()
        }
    }
}

/// The pill, 12 above the transcript's bottom edge while the view is away from the end.
private struct PillOverlay: View {
    let model: TranscriptModel
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Group {
            if let pill = model.pill {
                JumpPillButton(pill: pill, action: action)
                    .padding(.bottom, Tokens.Space.sp12)
                    .transition(.opacity)
            }
        }
        .animation(look.animation(.base), value: model.pill)
    }
}

/// The rows in the column: "Show earlier" first, then each row with the gap above it, and
/// 16 of space at the end.
struct TranscriptColumn: View {
    let model: TranscriptModel
    var approvals: ApprovalsModel? = nil
    @Environment(\.look) private var look

    /// The space above the first block and below the last (6.1.3).
    static let edge: CGFloat = Tokens.Space.sp16

    var body: some View {
        let firstID = model.rows.first?.id
        LazyVStack(alignment: .leading, spacing: 0) {
            if model.hasEarlier {
                EarlierButton(model: model)
                    .padding(.bottom, look.size.blockGap)
            }
            ForEach(model.rows) { row in
                TranscriptRowView(model: model, row: row, isFirst: row.id == firstID)
            }
            if let approvals, approvals.current != nil {
                // The card that waits, always the last block (5.21).
                ApprovalsView(model: approvals, windowKeys: false)
                    .padding(.top, firstID == nil ? 0 : look.size.blockGap)
                    // Whether it waits below the view, for the pill (4.2).
                    .onGeometryChange(for: Double.self) { geometry in
                        Double(geometry.frame(in: .scrollView).maxY)
                    } action: { bottom in
                        model.cardMoved(bottom: bottom)
                    }
                    .onDisappear { model.cardMoved(bottom: nil) }
                    .id(TranscriptScroll.cardID)
            }
            Color.clear
                .frame(height: TranscriptColumn.edge)
                .id(TranscriptScroll.endID)
        }
        .padding(.top, TranscriptColumn.edge)
        .modifier(ColumnWidth())
    }
}

/// Centres the column: at most `layout.column` wide, with `column_pad` at each side, or
/// `column_pad_min` in a chat area narrower than `column_pad_narrow_below`.
struct ColumnWidth: ViewModifier {
    func body(content: Content) -> some View {
        ColumnLayout { content }
    }
}

struct ColumnLayout: Layout {
    static func pad(for width: CGFloat) -> CGFloat {
        width < Tokens.Layout.columnPadNarrowBelow
            ? Tokens.Layout.columnPadMin : Tokens.Layout.columnPad
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let child = subviews.first else { return .zero }
        let width = proposal.width ?? Tokens.Layout.column + 2 * Tokens.Layout.columnPad
        let inner = min(Tokens.Layout.column, max(0, width - 2 * Self.pad(for: width)))
        let size = child.sizeThatFits(ProposedViewSize(width: inner, height: proposal.height))
        return CGSize(width: width, height: size.height)
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        guard let child = subviews.first else { return }
        let inner = min(
            Tokens.Layout.column, max(0, bounds.width - 2 * Self.pad(for: bounds.width)))
        child.place(
            at: CGPoint(x: bounds.midX - inner / 2, y: bounds.minY),
            proposal: ProposedViewSize(width: inner, height: bounds.height))
    }
}

/// One row: `turn_gap` above a user message, `block_gap` above anything else.
struct TranscriptRowView: View {
    let model: TranscriptModel
    let row: TranscriptRow
    let isFirst: Bool
    @Environment(\.look) private var look
    @Environment(\.transcriptProbe) private var probe

    var body: some View {
        content
            .focusRing(model.focus == TranscriptFocus(row: row.id), corner: Tokens.Radius.md)
            .padding(.top, isFirst ? 0 : gap)
            .onAppear {
                probe?.appeared(row.id)
                model.rowAppeared(row.firstIndex)
            }
            .onDisappear {
                probe?.disappeared(row.id)
                model.rowDisappeared(row.firstIndex)
            }
    }

    private var gap: CGFloat {
        model.cell(at: row.firstIndex)?.kind == .user ? look.size.turnGap : look.size.blockGap
    }

    @ViewBuilder private var content: some View {
        switch row {
        case .cell(let index):
            if let cell = model.cell(at: index) {
                CellView(model: model, cell: cell)
            }
        case .group(let group):
            ToolGroupView(model: model, group: group)
        }
    }
}

/// A cell as the block of its kind (5.19 to 5.21).
struct CellView: View {
    let model: TranscriptModel
    let cell: CellModel

    var body: some View {
        switch cell.kind {
        case .user:
            UserMessageView(model: model, cell: cell)
        case .assistant:
            VStack(alignment: .leading, spacing: 0) {
                AssistantMessageView(model: model, cell: cell)
                if model.replyEnds.contains(cell.index) {
                    ReplyLine(
                        model: model, end: cell.index, latest: model.latestReplyEnd == cell.index)
                }
            }
        case .thinking:
            ReasoningRow(model: model, cell: cell)
        case .tool:
            ToolCellView(model: model, cell: cell)
        case .notice:
            NoticeView(model: model, cell: cell)
        case .report:
            ReportCard(model: model, cell: cell)
        case .divider:
            DividerView(text: cell.text)
        case .unknown:
            EmptyView()
        }
    }
}

/// Three skeleton blocks while the session attaches (6.1.3); the skeleton itself waits
/// 150 ms before it shows.
struct TranscriptSkeleton: View {
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: look.size.blockGap) {
            ForEach(0..<3, id: \.self) { _ in Skeleton() }
        }
        .padding(.vertical, TranscriptColumn.edge)
        .modifier(ColumnWidth())
        .frame(maxHeight: .infinity, alignment: .bottom)
    }
}
