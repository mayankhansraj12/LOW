import Foundation
import LowProtocol
import Observation

/// One transcript cell. Each cell is its own observable object, so a streaming update
/// re-evaluates only the row that changed. (Package S3.)
///
/// What grows while a cell streams (`text`, `blocks`) is always current here, but views
/// learn of it through `displayVersion`, which `TranscriptModel` bumps at most
/// `stream_fps` times a second. Everything else is observed directly and changes at once.
@MainActor @Observable public final class CellModel: Identifiable {
    public let index: Int
    @ObservationIgnored public private(set) var version: Int
    public private(set) var kind: CellKind
    public private(set) var level: Level?
    public private(set) var title: String
    /// Read `displayVersion` in a view before this, so the view redraws as it grows.
    @ObservationIgnored public private(set) var text: String
    @ObservationIgnored public private(set) var textLen: Int
    /// Read `displayVersion` in a view before this, so the view redraws as it grows.
    @ObservationIgnored public private(set) var blocks: [Block]
    public private(set) var streaming: Bool
    public private(set) var item: ItemID?
    public private(set) var summary: ToolSummary?
    /// How long it streamed, once it stopped ("thought for 4 s").
    public private(set) var elapsedMs: Int?
    /// User cells: the files and lines its `@` mentions attached, drawn as file chips.
    public private(set) var attachments: [Attachment]?
    /// Tool cells: how many lines the whole output has, when the host says ("212 lines ·
    /// the last 60 shown").
    public private(set) var lines: Int?
    /// Tool cells: what a command does in a few words (`bash`'s `description`), the row's
    /// label and the step's title when it is the only command.
    public private(set) var label: String?
    /// The block's handle (`#6`, `#6.3`), for the gutter and "Copy reference" (F5-06).
    public private(set) var handle: String?
    /// User cells: how many images the message carried.
    public private(set) var images: Int?
    /// User cells: the files attached to the message (plan-attachments 7.8).
    public private(set) var files: [FileCard]?
    /// User cells: sent with "Send now" while a turn ran ("Steered" above the bubble).
    public private(set) var steered: Bool
    /// Tool cells: the web search the provider ran, for the search's row and its links.
    public private(set) var search: WebSearch?
    /// Assistant cells: the pages the answer cited, for its "Sources" row.
    public private(set) var sources: [WebSource]?
    /// Tool cells: the tool call's id, for "Keep running in the background"
    /// (`Op.backgroundCall`); `nil` for other cells and from older hosts.
    public private(set) var call: String?
    /// Tool cells: a `bash` call that ran outside the OS sandbox (asked to, not denied).
    public private(set) var outsideSandbox: Bool

    /// Bumped whenever the views should draw the cell again.
    public private(set) var displayVersion = 0
    /// The words of a reasoning cell as its row's label says them: they change at most 4
    /// times a second while it streams (ui-spec 5.19).
    public private(set) var shownWords = 0

    // Presentation: what the user opened, kept while the session is in memory.

    /// Open or closed by the user; nil while the cell follows its default (5.19, 5.20).
    public var isOpen: Bool?
    /// A long user message shows all its lines.
    public var showsAllLines = false
    /// The code blocks (by block index) that show all their lines.
    public var expandedCode: Set<Int> = []
    /// The full text from `session.cell_text` (tool output beyond the last 4096 bytes).
    public private(set) var fullText: String?
    public private(set) var fullTextState: FullTextState = .none
    /// When the app first saw the cell streaming: a running tool's time counts from it.
    public private(set) var startedAt: Date?
    /// What a view made of the cell to draw it (a message's markdown cut into segments),
    /// kept with the model so drawing it again, after a switch back to the session too,
    /// does not make it again. The view checks what it was made from.
    @ObservationIgnored public var drawn: AnyObject?

    public enum FullTextState: Hashable, Sendable {
        case none
        case loading
        case loaded
        case failed(String)
    }

    @ObservationIgnored private var words = 0
    @ObservationIgnored private var endsInWord = false
    @ObservationIgnored private var wordsShownAt: Date?
    /// `step`, until the title, streaming or summary change.
    @ObservationIgnored private var cachedStep: ToolStep??
    /// Changed since the last `publish`.
    @ObservationIgnored private(set) var dirty = false

    public nonisolated var id: Int { index }

    public init(_ cell: Cell, now: Date? = nil) {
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
        attachments = cell.attachments
        lines = cell.lines
        label = cell.label
        handle = cell.handle
        images = cell.images
        files = cell.files
        steered = cell.steered
        search = cell.search
        sources = cell.sources
        call = cell.call
        outsideSandbox = cell.outsideSandbox
        if cell.streaming { startedAt = now }
        recountWords()
        shownWords = words
    }

    /// The cell as the wire has it.
    public var cell: Cell {
        Cell(
            index: index, version: version, kind: kind, level: level, title: title, text: text,
            textLen: textLen, blocks: blocks, streaming: streaming, item: item, summary: summary,
            elapsedMs: elapsedMs, attachments: attachments, lines: lines, label: label,
            handle: handle, images: images, steered: steered, search: search, sources: sources,
            files: files, call: call, outsideSandbox: outsideSandbox)
    }

    /// What the transcript's steps read of the cell (5.20): an assistant message gives only
    /// its first block, since a step's title is the first sentence of its first line.
    public var stepCell: StepCell {
        let text: String =
            switch kind {
            case .assistant: blocks.first.map(MarkdownText.line) ?? text
            case .note: text
            default: ""
            }
        return StepCell(
            kind: kind, text: text, title: title.isEmpty ? (summary?.title ?? "") : title,
            label: label, streaming: streaming, elapsedMs: elapsedMs, summary: summary)
    }

    /// A user cell's message as its bubble shows it.
    public var userText: UserText {
        UserText(text, attachments: attachments)
    }

    /// The full text was cut on the host (tool output keeps only its tail).
    public var isCut: Bool { textLen > text.utf8.count }

    /// A tool cell's step: its verb, argument, streaming and summary.
    public var step: ToolStep? {
        if let cached = cachedStep { return cached }
        let step: ToolStep? =
            kind == .tool
            ? ToolStep(
                title: title.isEmpty ? (summary?.title ?? "") : title, streaming: streaming,
                summary: summary) : nil
        cachedStep = .some(step)
        return step
    }

    /// The words of the text so far (reasoning cells; 0 for the others).
    public var wordCount: Int { words }

    public func put(_ cell: Cell, now: Date? = nil) {
        version = cell.version
        set(\.kind, cell.kind)
        set(\.level, cell.level)
        set(\.title, cell.title)
        text = cell.text
        textLen = cell.textLen
        blocks = cell.blocks
        if cell.streaming && !streaming && startedAt == nil { startedAt = now }
        set(\.streaming, cell.streaming)
        set(\.item, cell.item)
        set(\.summary, cell.summary)
        set(\.elapsedMs, cell.elapsedMs)
        set(\.attachments, cell.attachments)
        set(\.lines, cell.lines)
        set(\.label, cell.label)
        set(\.handle, cell.handle)
        set(\.images, cell.images)
        set(\.files, cell.files)
        set(\.steered, cell.steered)
        set(\.search, cell.search)
        set(\.sources, cell.sources)
        set(\.call, cell.call)
        set(\.outsideSandbox, cell.outsideSandbox)
        if fullText != nil {
            fullText = nil
            fullTextState = .none
        }
        recountWords()
        dirty = true
    }

    public func append(_ more: String, version: Int) {
        self.version = version
        textLen += more.utf8.count
        if kind == .tool {
            text = Self.tail(text + more, maxBytes: toolTextTail)
            // The whole output grows by the lines that came.
            if let lines { set(\.lines, lines + more.utf8.count { $0 == UInt8(ascii: "\n") }) }
        } else if kind == .thinking {
            text += more
            let counted = Self.countWords(more, continuing: endsInWord)
            words += counted.words
            endsInWord = counted.endsInWord
        } else {
            text += more
        }
        dirty = true
    }

    public func replaceBlocks(
        from: Int, with tail: [Block], textLen: Int, streaming: Bool, version: Int
    ) {
        self.version = version
        self.textLen = textLen
        set(\.streaming, streaming)
        blocks = Array(blocks.prefix(from)) + tail
        dirty = true
    }

    public func meta(
        streaming: Bool, summary: ToolSummary?, elapsedMs: Int?, lines: Int? = nil, version: Int
    ) {
        self.version = version
        set(\.streaming, streaming)
        if let summary { set(\.summary, summary) }
        if let elapsedMs { set(\.elapsedMs, elapsedMs) }
        if let lines { set(\.lines, lines) }
        dirty = true
    }

    /// Tell the views about what changed since the last time. A reasoning cell's word
    /// count follows at most every 250 ms while it streams.
    public func publish(now: Date) {
        if dirty {
            dirty = false
            displayVersion &+= 1
        }
        guard kind == .thinking, shownWords != words else { return }
        if !streaming || wordsShownAt.map({ now.timeIntervalSince($0) >= 0.25 }) ?? true {
            shownWords = words
            wordsShownAt = now
        }
    }

    func loadingFullText() {
        fullTextState = .loading
    }

    func loadedFullText(_ result: Result<String, any Error>) {
        switch result {
        case .success(let text):
            fullText = text
            fullTextState = .loaded
        case .failure(let error):
            fullTextState = .failed("\(error)")
        }
    }

    /// Sets an observed property only when its value changes, so observers are not told
    /// about writes that change nothing.
    private func set<T: Equatable>(_ key: ReferenceWritableKeyPath<CellModel, T>, _ value: T) {
        guard self[keyPath: key] != value else { return }
        self[keyPath: key] = value
        cachedStep = nil
    }

    /// Only reasoning shows its words; a long reply or output is not counted for nothing.
    private func recountWords() {
        guard kind == .thinking else {
            words = 0
            endsInWord = false
            return
        }
        let counted = Self.countWords(text, continuing: false)
        words = counted.words
        endsInWord = counted.endsInWord
    }

    /// The words in `text`; `continuing`: the text before it ended inside a word, which a
    /// first word without a space before it carries on.
    static func countWords(_ text: some StringProtocol, continuing: Bool)
        -> (words: Int, endsInWord: Bool)
    {
        var count = 0
        var inWord = continuing
        let spaces = CharacterSet.whitespacesAndNewlines
        for ch in text.unicodeScalars {
            let space = spaces.contains(ch)
            if !space && !inWord { count += 1 }
            inWord = !space
        }
        return (count, inWord)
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
