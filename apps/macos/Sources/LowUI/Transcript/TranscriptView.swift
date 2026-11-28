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
    @Environment(\.look) private var look

    public init(model: TranscriptModel) {
        self.model = model
    }

    public var body: some View {
        Group {
            if !model.isLoaded {
                TranscriptSkeleton()
            } else if model.cells.isEmpty && !model.hasEarlier {
                NewSessionView(model: model)
            } else {
                TranscriptScroll(model: model)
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

/// Where the content was in the last sample, to tell the user's scrolling from the scroll
/// view's own adjustments (`ScrollSample`). Not observed: samples never redraw anything.
@MainActor final class ScrollTracker {
    var content: CGRect?
    var viewport: CGFloat?
    var last: ScrollSample?
    var scrollPending = false

    /// The current sample, once both the content and the viewport were measured.
    var sample: ScrollSample? {
        guard let content, let viewport else { return nil }
        return ScrollSample(
            offset: Double(-content.minY), distanceFromEnd: Double(content.maxY - viewport))
    }
}

/// The scrolling column and the "Jump to latest" pill over it.
struct TranscriptScroll: View {
    let model: TranscriptModel
    @State private var tracker = ScrollTracker()

    /// The id of the space under the last block: scrolling to it shows the end.
    static let endID = Int.min

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                TranscriptColumn(model: model)
                    .onGeometryChange(for: CGRect.self) { geometry in
                        geometry.frame(in: .scrollView)
                    } action: { frame in
                        tracker.content = frame
                        measured(proxy)
                    }
            }
            .defaultScrollAnchor(.bottom)
            .onGeometryChange(for: CGFloat.self) { geometry in
                geometry.size.height
            } action: { height in
                tracker.viewport = height
                measured(proxy)
            }
            .overlay(alignment: .bottom) {
                PillOverlay(model: model) {
                    model.jumpToLatest()
                    scrollToEnd(proxy)
                }
            }
            .onChange(of: model.endRequests) { scrollToEnd(proxy) }
            .onKeyPress(.end) {
                model.jumpToLatest()
                scrollToEnd(proxy)
                return .handled
            }
            // A new scroll view starts at its end (`defaultScrollAnchor`); macOS 14 has no
            // way to put back where an earlier one was, so it follows from there.
            .onAppear { if !model.follow.following { model.jumpToLatest() } }
        }
    }

    /// A new sample: tell the model about the user's scrolling, and while it follows, keep
    /// the end in view.
    private func measured(_ proxy: ScrollViewProxy) {
        guard let sample = tracker.sample else { return }
        if let last = tracker.last, let scroll = sample.scroll(since: last) {
            model.userScrolled(scroll, distanceFromEnd: sample.distanceFromEnd)
        }
        tracker.last = sample
        if model.follow.following && sample.distanceFromEnd > 0.5 { scrollToEnd(proxy) }
    }

    /// Scroll to the end, at once. The scroll changes the geometry, which may ask again
    /// while it runs: that asks nothing more.
    private func scrollToEnd(_ proxy: ScrollViewProxy) {
        guard !tracker.scrollPending else { return }
        tracker.scrollPending = true
        proxy.scrollTo(TranscriptScroll.endID, anchor: .bottom)
        tracker.scrollPending = false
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
            .padding(.top, isFirst ? 0 : gap)
            .onAppear { probe?.appeared(row.id) }
            .onDisappear { probe?.disappeared(row.id) }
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
