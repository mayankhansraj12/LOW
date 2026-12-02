import Foundation
import LowProtocol

// The composer's completion popup (ui-spec 5.17): `/` at the start completes a command,
// `@` at the start or after a space completes a file, `#` at the start or after a space a
// turn or a tool result by its handle (F5-06). Offsets are UTF-16 offsets into the draft,
// as the text view reports its caret.

/// What the popup completes.
public enum ComposerCompletionKind: Hashable, Sendable {
    /// Slash commands from `Hello.commands` and the session's own (`SessionState.commands`),
    /// matched here as the user types.
    case commands
    /// Files and folders of the project, from `complete.files`.
    case files
    /// Turns and tool results of the session by their handles, from `complete.refs`.
    case refs

    /// The one disabled item when nothing matches.
    public var emptyText: String {
        switch self {
        case .commands: ComposerCommands.noMatch
        case .files: "No files match"
        case .refs: "No turns or results match"
        }
    }
}

/// The word being completed: its first character (`/` or `@`) and what follows it.
public struct ComposerTrigger: Hashable, Sendable {
    public var kind: ComposerCompletionKind
    /// Where the word starts: the offset of its `/` or `@`.
    public var start: Int
    /// Where the word ends: the next white space after the caret, or the end.
    public var end: Int
    /// What is typed between the `/` or `@` and the caret.
    public var query: String

    public init(kind: ComposerCompletionKind, start: Int, end: Int, query: String) {
        self.kind = kind
        self.start = start
        self.end = end
        self.query = query
    }

    /// The word the caret is in, when it is one to complete: `/` at the very start of the
    /// text (and not `//`, which the host does not read as a command), or `@` or `#` at the
    /// start or after white space. The caret must be after the first character. `# ` with
    /// a space stays a note for LOW.md: the space ends the word.
    public static func find(in text: String, caret: Int) -> ComposerTrigger? {
        let units = Array(text.utf16)
        let caret = min(max(caret, 0), units.count)
        var start = caret
        while start > 0 && !isSpace(units[start - 1]) { start -= 1 }
        guard caret > start else { return nil }
        var end = caret
        while end < units.count && !isSpace(units[end]) { end += 1 }
        let query = String(decoding: units[(start + 1)..<caret], as: UTF16.self)
        switch units[start] {
        case Self.slash where start == 0:
            if query.hasPrefix("/") { return nil }
            return ComposerTrigger(kind: .commands, start: start, end: end, query: query)
        case Self.at:
            return ComposerTrigger(kind: .files, start: start, end: end, query: query)
        case Self.hash:
            // `##` is a heading, not a handle.
            if query.hasPrefix("#") { return nil }
            return ComposerTrigger(kind: .refs, start: start, end: end, query: query)
        default:
            return nil
        }
    }

    static let slash = UInt16(UInt8(ascii: "/"))
    static let at = UInt16(UInt8(ascii: "@"))
    static let hash = UInt16(UInt8(ascii: "#"))

    /// Space, tab and line breaks end a word.
    static func isSpace(_ unit: UInt16) -> Bool {
        unit == 0x20 || unit == 0x09 || unit == 0x0A || unit == 0x0D
    }
}

/// One item of the popup.
public struct ComposerCompletionItem: Hashable, Sendable, Identifiable {
    public enum Content: Hashable, Sendable {
        case command(CommandInfo)
        case file(FileItem)
        case ref(RefItem)
    }

    public var content: Content

    public init(_ content: Content) {
        self.content = content
    }

    /// What replaces the word: `/mode`, `@src/parse.rs`, `@src/parser/`.
    public var insert: String {
        switch content {
        case .command(let c): c.name
        case .file(let f): "@" + f.path
        case .ref(let r): r.handle
        }
    }

    public var id: String { insert }
}

/// The popup while it is open.
public struct ComposerCompletion: Hashable, Sendable {
    public var trigger: ComposerTrigger
    /// The items, best first. Empty: nothing matches.
    public var items: [ComposerCompletionItem]
    /// The current item, an index into `items`.
    public var selected: Int
    /// A file query has gone to the host and not come back.
    public var isLoading: Bool
    /// The popup is drawn: commands at once, files once the first answer arrived.
    public var isVisible: Bool

    public init(
        trigger: ComposerTrigger, items: [ComposerCompletionItem], selected: Int = 0,
        isLoading: Bool = false, isVisible: Bool = true
    ) {
        self.trigger = trigger
        self.items = items
        self.selected = selected
        self.isLoading = isLoading
        self.isVisible = isVisible
    }

    public var kind: ComposerCompletionKind { trigger.kind }

    /// The current item, if anything matches.
    public var current: ComposerCompletionItem? {
        items.indices.contains(selected) ? items[selected] : nil
    }

    /// Up and Down move the selection, wrapping.
    public mutating func move(by step: Int) {
        guard !items.isEmpty else { return }
        selected = ((selected + step) % items.count + items.count) % items.count
    }

    /// Commands that match what is typed after the `/`: by prefix first, then by
    /// subsequence, each in the order the host lists them. Only commands whose name starts
    /// with `/` take part (`# <note>` is not one).
    public static func commands(_ all: [CommandInfo], matching query: String)
        -> [CommandInfo]
    {
        let slashed = all.filter { $0.name.hasPrefix("/") }
        let q = query.lowercased()
        guard !q.isEmpty else { return slashed }
        let names = slashed.map { $0.name.dropFirst().lowercased() }
        let prefix = slashed.indices.filter { names[$0].hasPrefix(q) }
        let rest = slashed.indices.filter {
            !names[$0].hasPrefix(q) && isSubsequence(q, of: names[$0])
        }
        return (prefix + rest).map { slashed[$0] }
    }

    /// `needle`'s characters appear in `haystack` in order.
    static func isSubsequence(_ needle: String, of haystack: String) -> Bool {
        var rest = haystack[...]
        for c in needle {
            guard let i = rest.firstIndex(of: c) else { return false }
            rest = rest[rest.index(after: i)...]
        }
        return true
    }
}

// MARK: - The command menu's words and checks

/// What the composer knows of the command its text starts with, as the terminal and the
/// egui app know it (`low_view::slash`; `tests/fixtures/ui/slash.json` holds the vectors all
/// three pass).
public enum ComposerCommandValidity: Hashable, Sendable {
    /// A built-in command, an alias of one, or one of the user's: drawn in `accent`.
    case known
    /// Still being typed: the popup lists the commands it may become.
    case partial
    /// No command has this name: drawn in `warning`, the status line says so, Tab lists
    /// every command and Enter keeps the text.
    case unknown
}

public enum ComposerCommands {
    /// The popup's one disabled row when no command matches.
    public static let noMatch = "No commands match"
    /// The popup's foot.
    public static let keys = "↑↓ move · Enter or Tab inserts · Esc closes"

    /// The status line while the text's command is unknown.
    public static func unknownHint(_ name: String) -> String {
        "No command \(name) · Tab to see them"
    }

    /// The status line after Enter on an unknown command; the text stays in the box.
    public static func unknownNote(_ name: String) -> String {
        "No command \(name) · Tab to see them, or start with // to send it as text"
    }

    /// Every name the host reads as a built-in command, aliases included. `Hello.commands`
    /// lists the commands, not their aliases (`/ask`, `/new`, `/exit`, …).
    public static let builtin = [
        "/help", "/?", "/quit", "/exit", "/q", "/plan", "/ask", "/edits", "/auto", "/mode",
        "/model", "/effort", "/reasoning", "/context", "/ctx", "/compact", "/clear", "/new",
        "/stats", "/agents", "/usage", "/pin", "/unpin", "/memory", "/skills", "/settings",
        "/config",
        "/models", "/fork", "/attach", "/detach", "/files", "/theme", "/thinking", "/mouse",
        "/rewind", "/undo", "/app", "/gui", "/tui",
    ]

    /// The text's first word, after any leading white space.
    public static func firstWord(_ text: String) -> String {
        let trimmed = text.drop { $0.isWhitespace }
        return String(trimmed.prefix { !$0.isWhitespace })
    }

    /// The command a line starts with: not `//`, `# note` or `!command`.
    public static func commandName(_ line: String) -> String? {
        let word = firstWord(line)
        guard word.hasPrefix("/"), !word.hasPrefix("//") else { return nil }
        return word
    }

    /// Whether `name` is a command: built in, an alias, or among `names` (the host's
    /// commands and the user's own).
    public static func isKnown(_ name: String, names: [String]) -> Bool {
        builtin.contains(name) || names.contains(name)
    }

    /// Enter in the popup runs the command when its name is typed in full; otherwise it
    /// puts the chosen command in.
    public static func runsOnEnter(typed: String, name: String) -> Bool {
        typed == name
    }

    /// What is known of the command `line` starts with; `nil` when it starts with none.
    /// `commands` are the commands the popup offers (the host's, then the user's).
    public static func validity(_ line: String, commands: [CommandInfo])
        -> ComposerCommandValidity?
    {
        guard let name = commandName(line) else { return nil }
        if isKnown(name, names: commands.map(\.name)) { return .known }
        let trimmed = line.drop { $0.isWhitespace }
        let typing = trimmed.count == name.count
        let query = String(name.dropFirst())
        if typing, !ComposerCompletion.commands(commands, matching: query).isEmpty {
            return .partial
        }
        return .unknown
    }
}
