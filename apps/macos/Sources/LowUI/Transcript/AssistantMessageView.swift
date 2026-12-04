import AppKit
import LowModels
import LowProtocol
import SwiftUI

/// An assistant message (ui-spec 5.19): the full column, no bubble, no name; its markdown
/// in `body` and the `assistant` colour. While it streams, the ink edge reveals the newest
/// text (1.7 #6); in the reduced tier, where nothing glides, a still block ends its last
/// line instead.
struct AssistantMessageView: View {
    let model: TranscriptModel
    let cell: CellModel
    @Environment(\.look) private var look
    @Environment(\.transcriptProbe) private var probe

    var body: some View {
        // Read first: the view redraws when the throttle says the text grew.
        let _ = cell.displayVersion
        let _ = probe?.drew(cell.index)
        let edge = InkEdge.on(look)
        MarkdownView(
            model: model, cell: cell, blocks: cell.blocks, streaming: cell.streaming,
            caret: !edge
        )
        .modifier(InkEdge(streaming: cell.streaming && edge))
        .lowContextMenu(AssistantMessageView.menu(model, cell))
        .accessibility(
            TranscriptA11y.assistant(MarkdownText.plain(cell.blocks)), grouping: .contain)
    }

    /// Its context menu (7.5): Copy selection, Copy reply, then the block's reference items.
    static func menu(_ model: TranscriptModel, _ cell: CellModel) -> [MenuEntry] {
        BlockMenu.after(
            [
                .item(
                    MenuItem("Copy selection") {
                        NSApp.sendAction(#selector(NSText.copy(_:)), to: nil, from: nil)
                    }),
                .item(
                    MenuItem(TranscriptA11y.copyReply) {
                        Task { await model.copyReply(endingAt: cell.index) }
                    }),
            ], model, cell)
    }
}

/// A message's markdown, segment by segment (`MarkdownRenderer`).
struct MarkdownView: View {
    let model: TranscriptModel
    let cell: CellModel
    let blocks: [Block]
    let streaming: Bool
    /// While it streams, a still block ends the last line (the reduced tier).
    var caret = true
    @Environment(\.look) private var look
    @Environment(\.transcriptProbe) private var probe

    var body: some View {
        let renderer = MarkdownRenderer(look: look)
        let caret = streaming && self.caret
        let segments = segments(renderer)
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(segments.enumerated()), id: \.offset) { i, segment in
                SegmentView(
                    model: model, cell: cell, segment: segment,
                    caret: caret && i == segments.count - 1
                )
                .padding(.top, i == 0 ? 0 : renderer.gap(after: segments[i - 1], before: segment))
            }
            if caret && segments.isEmpty {
                StreamCaret.caret(look)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .textSelection(.enabled)
    }
}

extension MarkdownView {
    /// The message's segments: those made for this version of the cell in this look, else
    /// made now and kept with the cell.
    private func segments(_ renderer: MarkdownRenderer) -> [MarkdownSegment] {
        if let kept = cell.drawn as? DrawnMarkdown, kept.version == cell.version,
            kept.streaming == streaming, kept.blocks == blocks.count, kept.look == look
        {
            return kept.segments
        }
        probe?.rendered(cell.index, version: cell.version, in: ObjectIdentifier(model))
        let segments = renderer.segments(blocks, streaming: streaming)
        cell.drawn = DrawnMarkdown(
            version: cell.version, streaming: streaming, blocks: blocks.count, look: look,
            segments: segments)
        return segments
    }
}

/// A message's segments and what they were made from (`CellModel.drawn`). Made on the main
/// thread when a message is drawn, or off it for a fetched page (`prepare`).
final class DrawnMarkdown: Sendable {
    let version: Int
    let streaming: Bool
    let blocks: Int
    let look: Look
    let segments: [MarkdownSegment]

    init(version: Int, streaming: Bool, blocks: Int, look: Look, segments: [MarkdownSegment]) {
        self.version = version
        self.streaming = streaming
        self.blocks = blocks
        self.look = look
        self.segments = segments
    }

    /// What `MarkdownView` makes of a cell in `look`, with the same check it reads it by.
    convenience init(_ cell: Cell, look: Look, renderer: MarkdownRenderer) {
        self.init(
            version: cell.version, streaming: cell.streaming, blocks: cell.blocks.count,
            look: look, segments: renderer.segments(cell.blocks, streaming: cell.streaming))
    }

    /// The transcript model's `prepare` (plan 3.3): a fetched page's messages cut into
    /// segments on a detached task, so none is cut on the main thread when it is drawn. A
    /// look that changes before then fails `MarkdownView`'s check and is cut again.
    static func prepare(_ look: Look) -> @Sendable ([Cell]) async -> [Int: any AnyObject & Sendable]
    {
        { cells in
            await Task.detached(priority: .userInitiated) { cut(cells, look: look) }.value
        }
    }

    /// The assistant messages among `cells`, cut, by cell index.
    nonisolated static func cut(_ cells: [Cell], look: Look) -> [Int: any AnyObject & Sendable] {
        let renderer = MarkdownRenderer(look: look)
        var out: [Int: any AnyObject & Sendable] = [:]
        for cell in cells where cell.kind == .assistant {
            out[cell.index] = DrawnMarkdown(cell, look: look, renderer: renderer)
        }
        return out
    }
}

/// One segment of a message.
struct SegmentView: View {
    let model: TranscriptModel
    let cell: CellModel
    let segment: MarkdownSegment
    /// The message streams and this is its last segment: the caret ends it.
    let caret: Bool
    @Environment(\.look) private var look

    var body: some View {
        switch segment {
        case .prose(let prose):
            (caret ? StreamCaret.after(prose.text, look) : Text(prose.text))
                .lowFont(.body)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.vertical, MarkdownRenderer.halfLeading(look))
        case .list(let items):
            VStack(alignment: .leading, spacing: MarkdownRenderer.itemGap) {
                ForEach(Array(items.enumerated()), id: \.offset) { i, item in
                    ListItemView(item: item, caret: caret && i == items.count - 1)
                }
            }
        case .quote(let text):
            (caret ? StreamCaret.after(text, look) : Text(text))
                .lowFont(.body)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.vertical, MarkdownRenderer.halfLeading(look))
                .padding(.leading, MarkdownRenderer.quotePad + Tokens.Stroke.focus)
                .overlay(alignment: .leading) {
                    Rectangle().fill(look.color(.borderStrong)).frame(width: Tokens.Stroke.focus)
                }
        case .code(let code):
            CodeBlockView(model: model, cell: cell, code: code, caret: caret)
        case .table(let table):
            TableView(table: table)
        case .rule:
            Rectangle().fill(look.color(.borderSubtle)).frame(height: Tokens.Stroke.hairline)
                .accessibilityHidden(true)
        }
    }
}

/// The ink edge (ui-spec 5.19, 3.8; plan-frontier 1.7 #6): while a reply streams, a veil
/// `veil` (48) high over its newest text, fading from clear into the background, with the
/// background below it. Text is laid out at most 30 times a second; between layouts the
/// veil glides to the new end on `snappy`, so new lines are revealed rather than popping
/// in. It fades out over `stream_reveal_ms` once the stream ends, then leaves the view
/// tree, so nothing is left to draw. Off in the reduced tier.
struct InkEdge: ViewModifier {
    let streaming: Bool
    @State private var edge: CGFloat = 0
    @State private var shown = false
    @State private var opacity: Double = 1
    @Environment(\.look) private var look

    /// Whether the tier draws it.
    static func on(_ look: Look) -> Bool { !look.reducesMotion }

    /// How far below the edge the veil reaches: past what one layout can add.
    static let below: CGFloat = 480
    /// The veil turns solid this far past the text's end, below its last line's descent.
    static let past: CGFloat = 6

    func body(content: Content) -> some View {
        content
            .onGeometryChange(for: CGFloat.self) {
                $0.size.height
            } action: { height in
                guard shown, height != edge else {
                    edge = height
                    return
                }
                withAnimation(look.spring(.snappy)) { edge = height }
            }
            .overlay(alignment: .top) {
                if shown {
                    veil
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                        .clipped()
                        .opacity(opacity)
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
            }
            .onAppear { if streaming { start() } }
            .onChange(of: streaming) { _, now in
                if now { start() } else { end() }
            }
    }

    private var veil: some View {
        let background = look.color(.background)
        let height = CGFloat(Tokens.Motion.veil)
        return VStack(spacing: 0) {
            // Soft over the newest line, solid just past the text's end.
            LinearGradient(
                stops: [
                    .init(color: background.opacity(0), location: 0),
                    .init(color: background.opacity(0.2), location: 0.55),
                    .init(color: background, location: 1),
                ], startPoint: .top, endPoint: .bottom
            )
            .frame(height: height)
            background.frame(height: InkEdge.below)
        }
        .offset(y: edge + InkEdge.past - height)
    }

    private func start() {
        opacity = 1
        shown = true
    }

    /// Gone `stream_reveal_ms` after the stream ends.
    private func end() {
        guard shown else { return }
        let fade = Double(Tokens.Motion.streamRevealMs) / 1000
        withAnimation(.linear(duration: fade), completionCriteria: .logicallyComplete) {
            opacity = 0
        } completion: {
            if !streaming { shown = false }
        }
    }
}

/// A list item: its marker in `text_muted` before the text, which starts 20 in per level
/// and wraps under itself.
struct ListItemView: View {
    let item: MarkdownListItem
    let caret: Bool
    @Environment(\.look) private var look

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 0) {
            Text(item.marker)
                .lowFont(.body)
                .foregroundStyle(look.color(.textMuted))
                .fixedSize()
                .padding(.trailing, Tokens.Space.sp6)
                .frame(width: MarkdownRenderer.listIndent, alignment: .trailing)
            (caret ? StreamCaret.after(item.text, look) : Text(item.text))
                .lowFont(.body)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.vertical, MarkdownRenderer.halfLeading(look))
        .padding(.leading, MarkdownRenderer.listIndent * CGFloat(item.depth))
    }
}

/// A table (5.19): a 1 pt `border_subtle` grid; the header row in `body_strong` on
/// `surface`; cells padded 6 x 10. Wider than the column, it scrolls sideways.
struct TableView: View {
    let table: MarkdownTable
    @Environment(\.look) private var look

    /// Cells are padded 6 x 10 (5.19).
    static let cellPadding: CGFloat = 10

    var body: some View {
        SidewaysScroll {
            Grid(
                alignment: .leading, horizontalSpacing: Tokens.Stroke.hairline,
                verticalSpacing: Tokens.Stroke.hairline
            ) {
                ForEach(Array(table.rows.enumerated()), id: \.offset) { _, row in
                    GridRow {
                        ForEach(Array(row.cells.enumerated()), id: \.offset) { _, cell in
                            Text(cell)
                                .lowFont(row.header ? .bodyStrong : .body)
                                .fixedSize()
                                .padding(.vertical, Tokens.Space.sp6)
                                .padding(.horizontal, TableView.cellPadding)
                                .frame(
                                    maxWidth: .infinity, maxHeight: .infinity, alignment: .leading
                                )
                                .background(look.color(row.header ? .surface : .background))
                        }
                    }
                }
            }
            // As wide as its columns, each as wide as its widest cell, which the others
            // fill.
            .fixedSize()
            .padding(Tokens.Stroke.hairline)
            .background(look.color(.borderSubtle))
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// The still block that ends a streaming reply's last line (3.8): 7 x 15, `accent` at 70 %.
/// It does not blink.
@MainActor enum StreamCaret {
    /// Its size at a text scale.
    static func size(_ look: Look) -> CGSize {
        CGSize(width: look.scaled(7), height: look.scaled(15))
    }

    /// The caret, as text that can end a line.
    static func caret(_ look: Look) -> Text {
        Text(Image(nsImage: image(size(look))))
            .foregroundStyle(look.color(.accent).opacity(0.7))
            .baselineOffset(-look.scaled(3))
    }

    /// `text`, then the caret.
    static func after(_ text: AttributedString, _ look: Look) -> Text {
        Text(text) + caret(look)
    }

    /// Images by their width and height in points.
    private static var images: [[CGFloat]: NSImage] = [:]

    /// A template image of a filled rectangle, so the text's colour fills it.
    static func image(_ size: CGSize) -> NSImage {
        let key = [size.width, size.height]
        if let image = images[key] { return image }
        let image = NSImage(size: size, flipped: false) { rect in
            NSColor.black.setFill()
            rect.fill()
            return true
        }
        image.isTemplate = true
        images[key] = image
        return image
    }
}

/// The line under the last block of a finished turn (5.19): 24 high, a small `copy`
/// button ("Copy reply") and, for the latest turn, what it cost. For earlier turns the
/// button shows on hover or focus; the line keeps its height either way.
struct ReplyLine: View {
    let model: TranscriptModel
    let end: Int
    let latest: Bool
    @State private var hovering = false
    @FocusState private var focused: Bool
    @Environment(\.look) private var look

    /// The latest turn's foot: `0:42 · input 8.1K · output 412 · 97 % cached · $0.042`
    /// (`low_view::format::turn_foot`).
    static func stats(_ turn: TurnStats?) -> String? {
        turn.map(StatusFormat.turnFoot)
    }

    var body: some View {
        HStack(spacing: Tokens.Space.sp8) {
            IconButton(.copy, name: TranscriptA11y.copyReply, size: .small) {
                Task { await model.copyReply(endingAt: end) }
            }
            .focused($focused)
            .opacity(latest || hovering || focused ? 1 : 0)
            if latest, let stats = ReplyLine.stats(model.lastTurn) {
                Text(stats)
                    .lowFont(.small, tabular: true)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            Spacer(minLength: 0)
        }
        .frame(height: look.scaled(24))
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
    }
}
