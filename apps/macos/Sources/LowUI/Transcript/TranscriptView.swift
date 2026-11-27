import LowModels
import LowProtocol
import SwiftUI

/// The transcript: one row per cell, newest at the bottom. (Package S3 replaces the simple
/// rendering here with `MarkdownRenderer`, tool cards, reasoning rows and paging.)
public struct TranscriptView: View {
    let model: TranscriptModel

    public init(model: TranscriptModel) {
        self.model = model
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
                if model.hasEarlier {
                    Button("Show earlier") {
                        Task { try? await model.loadEarlier() }
                    }
                    .buttonStyle(.link)
                }
                ForEach(model.cells) { cell in
                    if cell.kind != .thinking || model.showThinking {
                        CellRow(cell: cell)
                    }
                }
            }
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .defaultScrollAnchor(.bottom)
    }
}

struct CellRow: View {
    let cell: CellModel

    var body: some View {
        switch cell.kind {
        case .user:
            Text(cell.text)
                .textSelection(.enabled)
                .padding(10)
                .background(.quaternary, in: RoundedRectangle(cornerRadius: 8))
        case .assistant:
            VStack(alignment: .leading, spacing: 8) {
                ForEach(Array(cell.blocks.enumerated()), id: \.offset) { _, block in
                    BlockView(block: block)
                }
            }
            .textSelection(.enabled)
        case .thinking:
            Text(cell.text).italic().foregroundStyle(.secondary)
        case .tool:
            VStack(alignment: .leading, spacing: 4) {
                Label(cell.summary?.title ?? cell.title, systemImage: "wrench.and.screwdriver")
                    .font(.callout.monospaced())
                if !cell.text.isEmpty {
                    Text(lastLines(cell.text, 6))
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                }
            }
        case .notice:
            Label(
                cell.text,
                systemImage: cell.level == .info ? "info.circle" : "exclamationmark.triangle"
            )
            .foregroundStyle(.secondary)
        case .report:
            VStack(alignment: .leading, spacing: 4) {
                Text(cell.title).bold()
                Text(cell.text).font(.callout.monospaced()).textSelection(.enabled)
            }
        case .divider:
            HStack {
                VStack { Divider() }
                Text(cell.text).font(.caption).foregroundStyle(.secondary)
                VStack { Divider() }
            }
        case .unknown:
            EmptyView()
        }
    }

    private func lastLines(_ text: String, _ n: Int) -> String {
        text.split(separator: "\n", omittingEmptySubsequences: false).suffix(n)
            .joined(separator: "\n")
    }
}

struct BlockView: View {
    let block: Block

    var body: some View {
        switch block.kind {
        case .heading(let level):
            Text(styled(block.spans)).font(level <= 2 ? .title2 : .headline)
        case .code:
            Text(block.plainText)
                .font(.callout.monospaced())
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(.quinary, in: RoundedRectangle(cornerRadius: 6))
        case .item(let depth, let marker):
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text(marker).foregroundStyle(.secondary)
                Text(styled(block.spans))
            }
            .padding(.leading, CGFloat(depth) * 16)
        case .quote:
            Text(styled(block.spans))
                .foregroundStyle(.secondary)
                .padding(.leading, 10)
                .overlay(alignment: .leading) { Rectangle().fill(.tertiary).frame(width: 3) }
        case .rule:
            Divider()
        case .row(let header, let cells):
            HStack {
                ForEach(Array(cells.enumerated()), id: \.offset) { _, spans in
                    Text(styled(spans)).bold(header).frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        case .paragraph, .unknown:
            Text(styled(block.spans))
        }
    }

    private func styled(_ spans: [Span]) -> AttributedString {
        var out = AttributedString()
        for span in spans {
            var part = AttributedString(span.t)
            var intents: InlinePresentationIntent = []
            if span.s.contains(.bold) { intents.insert(.stronglyEmphasized) }
            if span.s.contains(.italic) { intents.insert(.emphasized) }
            if span.s.contains(.code) { intents.insert(.code) }
            if span.s.contains(.strike) { intents.insert(.strikethrough) }
            part.inlinePresentationIntent = intents
            if let href = span.href, let url = URL(string: href) { part.link = url }
            out += part
        }
        return out
    }
}
