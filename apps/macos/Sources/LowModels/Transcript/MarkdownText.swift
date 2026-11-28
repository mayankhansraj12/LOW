import Foundation
import LowProtocol

/// A message's markdown blocks as plain text: what a screen reader reads as the message's
/// value, and what "Copy reply" copies when the markdown source cannot be fetched. List
/// items keep their markers and indent, table rows their columns.
public enum MarkdownText {
    public static func plain(_ blocks: [Block]) -> String {
        blocks.map(line).joined(separator: "\n")
    }

    static func line(_ block: Block) -> String {
        switch block.kind {
        case .item(let depth, let marker):
            String(repeating: "  ", count: max(0, depth)) + marker + " " + block.plainText
        case .row(_, let cells):
            cells.map { $0.map(\.t).joined() }.joined(separator: " | ")
        case .rule:
            "—"
        case .paragraph, .heading, .code, .quote, .unknown:
            block.plainText
        }
    }
}
