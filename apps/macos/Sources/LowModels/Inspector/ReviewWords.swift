import Foundation
import LowProtocol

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

// The design pass (plan-design-pass section 1, ui-spec 6.1.5): the summary bar's words, the
// index rows, the file kinds and the hunk labels, as `low_view::app::review` gives them.
// `review-message.json` (`summaries_short`, `fractions`) and `review-labels.json` pin them.

/// What a changed file is, for its kind word, its body and its revert.
public enum FileKind: String, Hashable, Sendable {
    case modified
    /// The session made it: plain numbered lines, "Delete…".
    case created
    /// The session removed it: folded to "86 lines deleted", "Restore…".
    case deleted
    /// Not sent by the engine yet (renames are a created and a deleted file).
    case renamed
    /// "Binary file changed".
    case binary

    /// From the host's summary: deleted before binary before created.
    public static func of(_ f: ChangedFile) -> FileKind {
        f.deleted ? .deleted : f.binary ? .binary : f.created ? .created : .modified
    }

    /// The kind word of an index row and a file header; "" for a modified file.
    public var word: String {
        switch self {
        case .modified: ""
        case .created: "new"
        case .deleted: "deleted"
        case .renamed: "renamed"
        case .binary: "binary"
        }
    }

    /// The first word of the file's value for assistive technology.
    public var spoken: String {
        switch self {
        case .modified: "changed"
        case .created: "created"
        case .deleted: "deleted"
        case .renamed: "renamed"
        case .binary: "binary, changed"
        }
    }
}

extension ReviewWords {
    /// The summary bar's words: "2 of 6 kept", "All 6 kept" ("1 of 1 kept" for one); before
    /// any hunk is counted, the files: "4 files"; "" with neither.
    public static func summaryShort(kept: Int, hunks: Int?, files: Int) -> String {
        if let n = hunks, n > 0 {
            return n > 1 && kept >= n ? "All \(n) kept" : "\(min(kept, n)) of \(n) kept"
        }
        return files > 0 ? "\(files) \(files == 1 ? "file" : "files")" : ""
    }

    /// The short count of the narrowest summary bar and of a file header: "2/6".
    public static func fraction(kept: Int, hunks: Int) -> String { "\(min(kept, hunks))/\(hunks)" }

    /// The file menu's revert: "Revert this file…", "Delete this file…", "Restore this
    /// file…".
    public static func revertLabel(_ f: ChangedFile) -> String {
        f.deleted ? "Restore this file…" : f.created ? "Delete this file…" : "Revert this file…"
    }

    /// An index row's name, then its folder with a trailing `/` ("" at the top).
    public static func indexRow(_ path: String) -> (name: String, folder: String) {
        var trimmed = Substring(path)
        while trimmed.hasSuffix("/") { trimmed = trimmed.dropLast() }
        guard let slash = trimmed.lastIndex(of: "/") else { return (String(trimmed), "") }
        return (String(trimmed[trimmed.index(after: slash)...]), String(trimmed[...slash]))
    }

    /// An index row's value: "changed, 21 added, 6 removed, 1 of 3 hunks kept, 1 comment".
    public static func indexValue(
        _ kind: FileKind, added: Int, removed: Int, kept: Int, hunks: Int?, comments: Int
    ) -> String {
        var s = "\(kind.spoken), \(added) added, \(removed) removed"
        if let n = hunks, n > 0 { s += ", \(kept) of \(n) \(n == 1 ? "hunk" : "hunks") kept" }
        if comments > 0 { s += ", \(comments) \(comments == 1 ? "comment" : "comments")" }
        return s
    }

    /// A hunk's header label: the header's section as an item's short name, then the
    /// function the change is in when that is another ("impl Lexer · next"); else "line
    /// 40". `body` is the hunk's lines with their `+`, `-` or space.
    public static func hunkLabel<S: Sequence>(context: String, body: S, line: Int) -> String
    where S.Element == String {
        let c = context.trimmingCharacters(in: .whitespacesAndNewlines)
        let section = item(c) ?? trimEnd(String(c.reversed().drop { $0 == "{" }.reversed()))
        var inner: String?
        for l in body {
            let mark = l.unicodeScalars.first
            let code = String(l.unicodeScalars.dropFirst())
                .trimmingCharacters(in: .whitespacesAndNewlines)
            if mark == " " || mark == "+" || mark == "-", let name = item(code) { inner = name }
            if mark == "+" || mark == "-" { break }
        }
        switch (section.isEmpty, inner) {
        case (true, nil): return "line \(line)"
        case (true, let f?): return f
        case (false, let f?) where f != section: return "\(section) · \(f)"
        default: return section
        }
    }

    /// A hunk's value: "Hunk 2 of 3, impl Lexer next, lines 58 to 68, 5 added, 3 removed".
    public static func hunkValue(
        _ n: Int, of: Int, label: String, span: String, added: Int, removed: Int
    ) -> String {
        let span = span.replacingOccurrences(of: "\u{2013}", with: " to ")
        let label = label.replacingOccurrences(of: " · ", with: " ")
        return "Hunk \(n) of \(of), \(label), \(span), \(added) added, \(removed) removed"
    }

    static let modifiers: Set<String> = [
        "pub", "export", "default", "async", "static", "unsafe", "const", "extern", "public",
        "private", "protected", "internal", "open", "final", "override", "abstract",
    ]
    static let functions: Set<String> = ["fn", "func", "def", "function"]
    static let types: Set<String> = [
        "struct", "enum", "trait", "class", "mod", "interface", "protocol", "extension", "union",
        "module",
    ]

    /// The short name of the item a line of code begins (`low_view::app::review`'s `item`).
    static func item(_ line: String) -> String? {
        func isWord(_ c: Unicode.Scalar) -> Bool {
            c.properties.isAlphabetic || c.properties.numericType != nil || c == "_"
        }
        func trimStart(_ s: Substring.UnicodeScalarView) -> Substring.UnicodeScalarView {
            s.drop { $0.properties.isWhitespace }
        }
        func name(_ s: Substring.UnicodeScalarView) -> String? {
            let n = trimStart(s).prefix { isWord($0) || $0 == "$" }
            return n.isEmpty ? nil : String(String.UnicodeScalarView(n))
        }
        var rest = Substring(line).unicodeScalars
        while true {
            let word = String(String.UnicodeScalarView(rest.prefix(while: isWord)))
            var after = rest.dropFirst(word.unicodeScalars.count)
            let spaced = after.first == " " || after.first == "\t"
            if modifiers.contains(word) {
                // `pub(crate)`, `extern "C"`.
                if after.first == "(" {
                    let close = after.firstIndex(of: ")")
                    after = after[(close.map { after.index(after: $0) } ?? after.endIndex)...]
                }
                let a = trimStart(after)
                if a.first == "\"" {
                    let q = a.dropFirst()
                    let close = q.firstIndex(of: "\"")
                    after = q[(close.map { q.index(after: $0) } ?? q.endIndex)...]
                } else {
                    after = a
                }
                rest = trimStart(after)
                if rest.isEmpty { return nil }
                continue
            }
            if functions.contains(word), spaced { return name(after) }
            if types.contains(word), spaced { return name(after).map { "\(word) \($0)" } }
            if word == "impl", spaced || after.first == "<" {
                var t = trimStart(after)
                if t.first == "<" {
                    var depth = 0
                    var cut = t.endIndex
                    for i in t.indices {
                        if t[i] == "<" { depth += 1 }
                        if t[i] == ">" {
                            depth -= 1
                            if depth == 0 {
                                cut = t.index(after: i)
                                break
                            }
                        }
                    }
                    t = trimStart(t[cut...])
                }
                var s = String(String.UnicodeScalarView(t))
                if let w = s.range(of: " where") { s = String(s[..<w.lowerBound]) }
                while s.hasSuffix("{") { s.removeLast() }
                let words = s.split(whereSeparator: { $0.isWhitespace })
                return words.isEmpty ? nil : "impl " + words.joined(separator: " ")
            }
            return nil
        }
    }
}

extension ReviewWords {
    /// The row at the top of a file whose shown diff changed (D2-18), gone after
    /// `InspectorModel.changedSinceSeconds`.
    public static let changedSince = "Changed since you opened it. Showing the new diff."

    /// The changes pill at the panel's foot while the reader is scrolled away (D2-18):
    /// "1 file changed · Show".
    public static func changesPill(_ files: Int) -> String {
        "\(files) \(files == 1 ? "file" : "files") changed \u{00b7} Show"
    }

    /// Why Keep, Revert and Send are disabled while the engine is not connected: their
    /// tooltips say it (D2-18).
    public static let disconnected = "Not connected to the engine. LOW reconnects on its own."
}

// What commands changed (plan-windows-shell 2.4): the rows' quiet tag, the line of a file
// too large to keep, and the rewind dialog's lines, as `low_view::app::review` gives them
// (`command_tag`, `kind_words`, `unkept_line`, `rewind_notes`). `review-labels.json`
// (`commands`, `rewind_notes`) pins them; the words are `low_view::words`'.
extension ReviewWords {
    public static let byACommand = "by a command"
    /// Not in `low_view::words` yet: `low_view::app::review::BY_N_COMMANDS`.
    static let byNCommands = "by {n} commands"
    static let editsOne = "1 edit"
    static let editsN = "{n} edits"
    static let commandsOne = "1 command"
    static let commandsN = "{n} commands"
    static let tooLargeToKeep =
        "Changed by a command; too large to keep ({size}), so it cannot be reverted."
    static let rewindStopsOne = "Stops 1 background command started after this message."
    static let rewindStopsMany = "Stops {n} background commands started after this message."

    static func fill(_ template: String, _ n: Int) -> String {
        template.replacingOccurrences(of: "{n}", with: "\(n)")
    }

    /// A changed file's quiet tag for what commands did to it, from `edits` (every tool
    /// call, commands among them) and `commands`: "by a command", "by 3 commands" when
    /// only commands changed it, "2 edits · 1 command" when edits did too; nil when no
    /// command did.
    public static func commandTag(edits: Int, commands: Int) -> String? {
        let others = max(edits - commands, 0)
        func count(_ n: Int, _ one: String, _ many: String) -> String {
            n == 1 ? one : fill(many, n)
        }
        switch (commands, others) {
        case (let n, _) where n <= 0: return nil
        case (1, 0): return byACommand
        case (let n, 0): return fill(byNCommands, n)
        case (let n, let e):
            return "\(count(e, editsOne, editsN)) \u{b7} \(count(n, commandsOne, commandsN))"
        }
    }

    /// The words after a row's name: its kind word, then its command tag, joined by " · "
    /// ("new · by a command"); "" for a modified file no command changed.
    public static func kindWords(_ f: ChangedFile) -> String {
        let word = FileKind.of(f).word
        guard let tag = commandTag(edits: f.edits, commands: f.commands) else { return word }
        return word.isEmpty ? tag : "\(word) \u{b7} \(tag)"
    }

    /// A row's value with its command tag after it: "changed, 0 added, 0 removed, by a
    /// command".
    public static func taggedValue(_ value: String, _ f: ChangedFile) -> String {
        guard let tag = commandTag(edits: f.edits, commands: f.commands) else { return value }
        return "\(value), \(tag.replacingOccurrences(of: " \u{b7} ", with: ", "))"
    }

    /// What Review shows instead of the lines of a file a command changed while it was too
    /// large to keep: "Changed by a command; too large to keep (14 MB), so it cannot be
    /// reverted." nil for a file whose content was kept.
    public static func unkeptLine(_ unkept: Int?) -> String? {
        unkept.map { tooLargeToKeep.replacingOccurrences(of: "{size}", with: fileSize($0)) }
    }

    /// Whether Review offers to revert the file: not when it was too large to keep.
    public static func canRevert(_ f: ChangedFile) -> Bool { f.unkept == nil }

    /// A file's size in units of 1,024, as `low_view::attach::size` writes it: `412 KB`
    /// below a megabyte, `4.2 MB` below ten, `48 MB` from there.
    public static func fileSize(_ bytes: Int) -> String {
        let kib = 1024
        let mib = 1024 * 1024
        let n = max(bytes, 0)
        if n < mib {
            let kb = max((n + kib - 1) / kib, n > 0 ? 1 : 0)
            if kb < 1024 { return "\(kb) KB" }
        }
        let tenths = (n * 10 + mib / 2) / mib
        if tenths < 100 { return "\(tenths / 10).\(tenths % 10) MB" }
        return "\((n + mib / 2) / mib) MB"
    }

    /// Whether a rewind preview's note is about the background commands it stops, which it
    /// does whatever it puts back.
    static func isStopsNote(_ note: String) -> Bool {
        if note == rewindStopsOne { return true }
        let parts = rewindStopsMany.components(separatedBy: "{n}")
        guard parts.count == 2, note.count > parts[0].count + parts[1].count,
            note.hasPrefix(parts[0]), note.hasSuffix(parts[1])
        else { return false }
        let middle = note.dropFirst(parts[0].count).dropLast(parts[1].count)
        return middle.allSatisfy { $0.isASCII && $0.isNumber }
    }

    /// The rewind dialog's lines from the preview's notes, for the choice made: with the
    /// files every note; without them only the background commands' line.
    public static func rewindNotes(_ notes: [String], files: Bool) -> [String] {
        notes.filter { files || isStopsNote($0) }
    }
}
