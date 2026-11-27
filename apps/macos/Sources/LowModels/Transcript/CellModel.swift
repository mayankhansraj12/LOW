import Foundation
import LowProtocol
import Observation

/// One transcript cell. Each cell is its own observable object, so a streaming update
/// re-evaluates only the row that changed. (Package S3.)
@MainActor @Observable public final class CellModel: Identifiable {
    public let index: Int
    public private(set) var version: Int
    public private(set) var kind: CellKind
    public private(set) var level: Level?
    public private(set) var title: String
    public private(set) var text: String
    public private(set) var textLen: Int
    public private(set) var blocks: [Block]
    public private(set) var streaming: Bool
    public private(set) var item: ItemID?
    public private(set) var summary: ToolSummary?
    /// How long it streamed, once it stopped ("thought for 4 s").
    public private(set) var elapsedMs: Int?

    public nonisolated var id: Int { index }

    public init(_ cell: Cell) {
        index = cell.index
        version = cell.version
        kind = cell.kind
        level = cell.level
        title = cell.title
        text = cell.text
        textLen = cell.textLen
        blocks = cell.blocks
        streaming = cell.streaming
        item = cell.item
        summary = cell.summary
        elapsedMs = cell.elapsedMs
    }

    /// The cell as the wire has it.
    public var cell: Cell {
        Cell(
            index: index, version: version, kind: kind, level: level, title: title, text: text,
            textLen: textLen, blocks: blocks, streaming: streaming, item: item, summary: summary,
            elapsedMs: elapsedMs)
    }

    /// The full text was cut on the host (tool output keeps only its tail).
    public var isCut: Bool { textLen > text.utf8.count }

    public func put(_ cell: Cell) {
        version = cell.version
        kind = cell.kind
        level = cell.level
        title = cell.title
        text = cell.text
        textLen = cell.textLen
        blocks = cell.blocks
        streaming = cell.streaming
        item = cell.item
        summary = cell.summary
        elapsedMs = cell.elapsedMs
    }

    public func append(_ more: String, version: Int) {
        self.version = version
        textLen += more.utf8.count
        text = kind == .tool ? Self.tail(text + more, maxBytes: toolTextTail) : text + more
    }

    public func replaceBlocks(
        from: Int, with tail: [Block], textLen: Int, streaming: Bool, version: Int
    ) {
        self.version = version
        self.textLen = textLen
        self.streaming = streaming
        blocks = Array(blocks.prefix(from)) + tail
    }

    public func meta(streaming: Bool, summary: ToolSummary?, elapsedMs: Int?, version: Int) {
        self.version = version
        self.streaming = streaming
        if let summary { self.summary = summary }
        if let elapsedMs { self.elapsedMs = elapsedMs }
    }

    /// The last `maxBytes` bytes of `text`, cut forward to a character boundary: the rule
    /// the host follows for tool output.
    public static func tail(_ text: String, maxBytes: Int) -> String {
        let utf8 = text.utf8
        guard utf8.count > maxBytes else { return text }
        var start = utf8.index(utf8.endIndex, offsetBy: -maxBytes)
        while start != utf8.endIndex, UTF8.isContinuation(utf8[start]) {
            utf8.formIndex(after: &start)
        }
        return String(text[start...])
    }
}
