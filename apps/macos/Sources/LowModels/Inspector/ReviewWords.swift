import Foundation

// The Review tab's words (plan-frontier 5.2, ui-spec 6.1.5 and 6.9), the Swift twin of
// `low_view::app::review`: the one message "Send n comments to LOW" sends, the key of a
// hunk's kept mark, the summary line and the send button's words. Both match
// `tests/fixtures/ui/review-message.json`.

/// Which side of the diff a comment's lines are on.
public enum ReviewSide: String, Codable, Hashable, Sendable {
    /// The file as it is now: added and context lines, by their new numbers.
    case new
    /// Lines the session removed, by their old numbers: "(removed)" in the message.
    case old
}

/// A line comment, kept as a draft until the user sends them all.
public struct ReviewComment: Codable, Hashable, Sendable, Identifiable {
    /// As the Review tab shows it: relative to the session's folder, or absolute.
    public var path: String
    /// The first line it is on, numbered on its `side`.
    public var line: Int
    /// The last line, when it is on more than one (C with lines selected).
    public var end: Int?
    public var side: ReviewSide
    /// The text of the first line, quoted in the message.
    public var code: String
    /// What the user wrote.
    public var text: String

    public init(
        path: String, line: Int, end: Int? = nil, side: ReviewSide = .new, code: String = "",
        text: String = ""
    ) {
        self.path = path
        self.line = line
        self.end = end
        self.side = side
        self.code = code
        self.text = text
    }

    /// One comment a place: a path, a first line and a side.
    public var id: String { "\(path):\(line):\(side.rawValue)" }

    /// Where it is, as the message names it: `src/lexer.rs:43`, `src/lexer.rs:40-47`,
    /// `src/lexer.rs:43 (removed)`.
    public var place: String {
        let lines: String
        if let end, end > line { lines = "\(line)-\(end)" } else { lines = "\(line)" }
        return "\(path):\(lines)\(side == .old ? " (removed)" : "")"
    }

    /// The lines it covers, on its side.
    public var lines: ClosedRange<Int> { line...max(line, end ?? line) }
}

/// The words of the Review tab (`low_view::app::review`).
public enum ReviewWords {
    /// The first line of the message.
    public static let messageHead = "Review comments:"
    /// A quoted line is cut to this many characters, with "…".
    public static let quoteChars = 80

    /// The one message "Send n comments to LOW" sends, from the drafts in the order given
    /// (file order, then by line). Empty when there are none. A quote that holds a backtick
    /// is fenced with two; a line with no text is not quoted; a comment of several lines
    /// continues each, indented by two spaces; blank comments are left out.
    public static func message(_ comments: [ReviewComment]) -> String {
        var out = ""
        for c in comments {
            let text = c.text.trimmingCharacters(in: .whitespacesAndNewlines)
            if text.isEmpty { continue }
            if out.isEmpty { out = messageHead }
            out += "\n- " + c.place
            let code = quote(c.code)
            if !code.isEmpty { out += " " + code }
            out += ": "
            let lines = text.split(separator: "\n", omittingEmptySubsequences: false).map {
                trimEnd(String($0))
            }
            out += lines.first ?? ""
            for line in lines.dropFirst() {
                out += "\n"
                if !line.isEmpty { out += "  " + line }
            }
        }
        return out
    }

    /// A line of code as the message quotes it: trimmed, cut at 80 characters with "…", in
    /// backticks; empty for a blank line.
    public static func quote(_ code: String) -> String {
        let code = code.trimmingCharacters(in: .whitespacesAndNewlines)
        if code.isEmpty { return "" }
        let scalars = code.unicodeScalars
        var cut = code
        if scalars.count > quoteChars {
            var head = String(String.UnicodeScalarView(scalars.prefix(quoteChars - 1)))
            head = trimEnd(head)
            cut = head + "\u{2026}"
        }
        return cut.contains("`") ? "`` \(cut) ``" : "`\(cut)`"
    }

    /// A hunk's key for its kept mark: FNV-1a (64 bits) over its body, each line with its
    /// prefix (`+`, `-` or a space) and a newline, the `@@` header left out, so reverting
    /// another hunk (which moves the numbers in the headers) keeps it, and a change to its
    /// text clears it. 16 lowercase hex digits.
    public static func hunkKey<S: Sequence>(_ body: S) -> String where S.Element == String {
        var h: UInt64 = 0xcbf2_9ce4_8422_2325
        let prime: UInt64 = 0x0000_0100_0000_01b3
        for line in body {
            for b in line.utf8 {
                h ^= UInt64(b)
                h = h &* prime
            }
            h ^= UInt64(UInt8(ascii: "\n"))
            h = h &* prime
        }
        let hex = String(h, radix: 16)
        return String(repeating: "0", count: max(0, 16 - hex.count)) + hex
    }

    /// The tab's summary line: "2 of 5 hunks kept · 1 comment", "No hunks kept", "All 5
    /// hunks kept", "1 hunk kept"; only the comments when there are no hunks.
    public static func summary(kept: Int, hunks: Int, comments: Int) -> String {
        var hunksPart = ""
        if hunks > 0 {
            if kept == 0 {
                hunksPart = "No hunks kept"
            } else if hunks == 1 {
                hunksPart = "1 hunk kept"
            } else if kept >= hunks {
                hunksPart = "All \(hunks) hunks kept"
            } else {
                hunksPart = "\(kept) of \(hunks) hunks kept"
            }
        }
        let commentsPart =
            comments == 0 ? "" : "\(comments) \(comments == 1 ? "comment" : "comments")"
        if hunksPart.isEmpty { return commentsPart }
        if commentsPart.isEmpty { return hunksPart }
        return "\(hunksPart) · \(commentsPart)"
    }

    /// The send button's words: "Send 1 comment to LOW". Its accessible name stays "Send
    /// comments to LOW" (8.3).
    public static func sendLabel(_ comments: Int) -> String {
        "Send \(comments) \(comments == 1 ? "comment" : "comments") to LOW"
    }

    /// The text with the white space at its end taken off.
    static func trimEnd(_ s: String) -> String {
        var scalars = Substring(s).unicodeScalars
        while let last = scalars.last, CharacterSet.whitespacesAndNewlines.contains(last) {
            scalars.removeLast()
        }
        return String(scalars)
    }
}
