import Foundation
import LowProtocol

/// A user message as the bubble shows it (ui-spec 5.19): what the user typed, the files
/// its `@path` mentions attached, and the typed text cut into plain runs, `code` between
/// backticks and mentions.
///
/// The host sends the typed text and the attachments apart (`Cell.attachments`). A host
/// from before that appended each file to the text as `<file path="…">…</file>` after a
/// blank line; that form is read too. The bubble shows the files as chips, never their
/// content.
public struct UserText: Hashable, Sendable {
    /// The text as typed, without the attached files.
    public var typed: String
    /// The attached files as their chips name them: the path and, when only some of its
    /// lines were attached, their range (`src/lexer.rs:40-52`).
    public var attachments: [String]
    /// The attached files' paths.
    public var paths: [String]

    public init(_ text: String, attachments wire: [Attachment]? = nil) {
        let marker = "\n\n<file path=\""
        let start = text.range(of: marker)
        typed = start.map { String(text[..<$0.lowerBound]) } ?? text
        if let wire {
            attachments = wire.map(UserText.label)
            paths = wire.map(\.path)
            return
        }
        var paths: [String] = []
        var rest = start.map { text[$0.lowerBound...] } ?? ""
        while let open = rest.range(of: "<file path=\"") {
            let after = rest[open.upperBound...]
            guard let close = after.firstIndex(of: "\"") else { break }
            let path = String(after[..<close])
            if !path.isEmpty, !paths.contains(path) { paths.append(path) }
            guard let end = after.range(of: "</file>") else { break }
            rest = after[end.upperBound...]
        }
        attachments = paths
        self.paths = paths
    }

    /// A chip's name for an attachment: its path, with the range of lines when only those
    /// were attached.
    public static func label(_ attachment: Attachment) -> String {
        guard let range = attachment.range, range.count == 2 else { return attachment.path }
        return "\(attachment.path):\(range[0])-\(range[1])"
    }

    /// The typed text's lines.
    public var lines: [Substring] {
        typed.split(separator: "\n", omittingEmptySubsequences: false)
    }

    /// The first `count` lines of the typed text.
    public func head(_ count: Int) -> String {
        lines.prefix(count).joined(separator: "\n")
    }

    /// One run of the typed text.
    public enum Run: Hashable, Sendable {
        case plain(String)
        /// Text between backticks, without them.
        case code(String)
        /// `@path` or `@path:12-30`, without the `@`; `path` is the file without its range.
        case mention(text: String, path: String)
    }

    /// `text` cut into runs. A mention is a word that starts with `@`, less the punctuation
    /// that ends a sentence after it, as the engine reads mentions; with `attached` given,
    /// only mentions of those files count, the rest stay plain.
    public static func runs(_ text: String, attached: [String]? = nil) -> [Run] {
        var runs: [Run] = []
        var plain = ""
        func flush() {
            if !plain.isEmpty { runs.append(.plain(plain)) }
            plain = ""
        }
        var i = text.startIndex
        while i < text.endIndex {
            let c = text[i]
            if c == "`", let close = text[text.index(after: i)...].firstIndex(of: "`"),
                close > text.index(after: i)
            {
                flush()
                runs.append(.code(String(text[text.index(after: i)..<close])))
                i = text.index(after: close)
                continue
            }
            let startsWord = i == text.startIndex || text[text.index(before: i)].isWhitespace
            if c == "@", startsWord {
                let wordEnd = text[i...].firstIndex(where: \.isWhitespace) ?? text.endIndex
                var mention = text[text.index(after: i)..<wordEnd]
                while let last = mention.last, ",.;:!?)\"'".contains(last) {
                    mention = mention.dropLast()
                }
                let path = UserText.path(of: String(mention))
                if !mention.isEmpty, attached?.contains(path) ?? true {
                    flush()
                    runs.append(.mention(text: String(mention), path: path))
                    i = mention.endIndex
                    continue
                }
            }
            plain.append(c)
            i = text.index(after: i)
        }
        flush()
        return runs
    }

    /// The file of a mention: `src/lexer.rs:40-52` -> `src/lexer.rs`.
    public static func path(of mention: String) -> String {
        guard let colon = mention.lastIndex(of: ":") else { return mention }
        let range = mention[mention.index(after: colon)...]
        guard range.contains("-"), range.allSatisfy({ $0.isASCII && ($0.isNumber || $0 == "-") })
        else { return mention }
        return String(mention[..<colon])
    }
}
