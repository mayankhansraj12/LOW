import Foundation

/// A session as `session.attach` returns it.
public struct SessionState: Codable, Hashable, Sendable {
    public var id: SessionID
    /// The `seq` of the last update folded in; the next update has `seq + 1`.
    public var seq: Int
    public var title: String?
    public var cwd: String
    /// Cells in the whole session; indices run `0..<totalCells`.
    public var totalCells: Int
    /// The last `window` cells, ascending by index.
    public var cells: [Cell]
    public var status: Status
    public var pending: [PendingView]
    public var todos: [Todo]
    public var changes: [ChangedFile]
    /// Proposed (UI spec 11.4, D7): the pinned notes, by number. `nil` when the host does
    /// not send them.
    public var pins: [Pin]?
    /// Proposed (UI spec 11.4, D9): messages waiting for the running turn, oldest first.
    /// `nil` when the host does not send them.
    public var queued: [QueuedMessage]?
    /// The user's own commands this session can run, for help and `/` completion beside
    /// `Hello.commands`. `nil` when there are none.
    public var commands: [CommandInfo]?
    /// Every sub-agent of the session, in order (9.10). `nil` when there are none.
    public var agents: [AgentView]?
    /// The session's background commands, running or ended, in the order they started
    /// (plan-windows-shell 2.3). `nil` when there are none.
    public var processes: [ProcessView]?

    public init(
        id: SessionID, seq: Int = 0, title: String? = nil, cwd: String, totalCells: Int,
        cells: [Cell], status: Status, pending: [PendingView] = [], todos: [Todo] = [],
        changes: [ChangedFile] = [], pins: [Pin]? = nil, queued: [QueuedMessage]? = nil,
        commands: [CommandInfo]? = nil, agents: [AgentView]? = nil,
        processes: [ProcessView]? = nil
    ) {
        self.id = id
        self.seq = seq
        self.title = title
        self.cwd = cwd
        self.totalCells = totalCells
        self.cells = cells
        self.status = status
        self.pending = pending
        self.todos = todos
        self.changes = changes
        self.pins = pins
        self.queued = queued
        self.commands = commands
        self.agents = agents
        self.processes = processes
    }

    enum CodingKeys: String, CodingKey {
        case id
        case seq
        case title
        case cwd
        case totalCells = "total_cells"
        case cells
        case status
        case pending
        case todos
        case changes
        case pins
        case queued
        case commands
        case agents
        case processes
    }
}

/// What changed in an attached session. Apply `truncate`, then `cells` in order, then
/// replace whichever of `status`, `pending`, `todos` and `changes` are present.
public struct SessionUpdate: Codable, Hashable, Sendable {
    public var id: SessionID
    /// One more than the previous update of this session.
    public var seq: Int
    /// Drop every cell whose index is this or more (a rewind).
    public var truncate: Int?
    public var cells: [CellPatch]
    public var status: Status?
    public var pending: [PendingView]?
    public var todos: [Todo]?
    public var changes: [ChangedFile]?
    /// Proposed (D7): the whole list of pins, when it changed.
    public var pins: [Pin]?
    /// Proposed (D9): the whole list of queued messages, when it changed.
    public var queued: [QueuedMessage]?
    /// The answer to `Op.rewindPreview` (protocol section 9.7), sent once per answer, even
    /// when it equals the last.
    public var rewindPreview: RewindPreview?
    /// The sub-agents' nodes that changed (not the whole list): each replaces the node with
    /// the same `call`, or is added at the end (9.10).
    public var agents: [AgentView]?
    /// Steps of the running turn's sub-agents that started or changed, each put by `id`.
    public var agentSteps: [AgentSteps]?
    /// The background commands that started or changed (not the whole list): each
    /// replaces the one with the same `id`, or is added at the end.
    public var processes: [ProcessView]?

    public init(
        id: SessionID, seq: Int, truncate: Int? = nil, cells: [CellPatch] = [],
        status: Status? = nil, pending: [PendingView]? = nil, todos: [Todo]? = nil,
        changes: [ChangedFile]? = nil, pins: [Pin]? = nil, queued: [QueuedMessage]? = nil,
        rewindPreview: RewindPreview? = nil, agents: [AgentView]? = nil,
        agentSteps: [AgentSteps]? = nil, processes: [ProcessView]? = nil
    ) {
        self.id = id
        self.seq = seq
        self.truncate = truncate
        self.cells = cells
        self.status = status
        self.pending = pending
        self.todos = todos
        self.changes = changes
        self.pins = pins
        self.queued = queued
        self.rewindPreview = rewindPreview
        self.agents = agents
        self.agentSteps = agentSteps
        self.processes = processes
    }

    enum CodingKeys: String, CodingKey {
        case id
        case seq
        case truncate
        case cells
        case status
        case pending
        case todos
        case changes
        case pins
        case queued
        case rewindPreview = "rewind_preview"
        case agents
        case agentSteps = "agent_steps"
        case processes
    }
}

/// The answer to `Op.rewindPreview` (protocol section 9.7): the files a rewind to `to` with
/// `files: true` would put back.
public struct RewindPreview: Codable, Hashable, Sendable {
    /// The user cell's item the preview is for.
    public var to: ItemID
    /// Counted from each file's content at that message to now; `created`: the rewind
    /// deletes the file. Empty when nothing would change, also when `to` is not a message
    /// to rewind to.
    public var files: [ChangedFile]
    /// What else the rewind does or cannot do, in sentences ("Also undoes what 2 commands
    /// changed (5 files)."); `nil` when there is nothing to say.
    public var notes: [String]?

    public init(to: ItemID, files: [ChangedFile] = [], notes: [String]? = nil) {
        self.to = to
        self.files = files
        self.notes = notes
    }
}

public enum CellKind: String, WireEnum {
    case user
    case assistant
    case thinking
    /// A progress note the model wrote between tool calls: narration, which titles the
    /// step of the calls after it. `text` is the note; it streams like a thinking cell.
    case note
    case tool
    case notice
    case report
    case divider
    case unknown
}

/// Tool cells keep only this many bytes of output (`Cell.text`).
public let toolTextTail = 4096

/// One entry of the transcript.
public struct Cell: Codable, Hashable, Sendable, Identifiable {
    /// Position in the session, from 0. Stable: only `truncate` removes cells.
    public var index: Int
    /// Changes with every change of the cell; renderers cache by it.
    public var version: Int
    public var kind: CellKind
    /// Notice cells only.
    public var level: Level?
    /// Tool title (`read src/lib.rs`) or report title; empty otherwise.
    public var title: String
    /// User, thinking, notice, report and divider cells: the text. Tool cells: the last
    /// 4096 bytes of output. Assistant cells: empty (see `blocks`).
    public var text: String
    /// Length in bytes of the full text on the host (assistant cells: the markdown).
    public var textLen: Int
    /// Assistant cells: the parsed markdown.
    public var blocks: [Block]
    public var streaming: Bool
    /// User cells: the transcript item to rewind to.
    public var item: ItemID?
    /// Tool cells, once the call finished.
    public var summary: ToolSummary?
    /// How long the cell streamed ("thought for 4 s"), once it stopped; `nil` when not
    /// known, e.g. for cells replayed from a session log.
    public var elapsedMs: Int?
    /// User cells: the files and lines the message's `@` mentions attached, for its file
    /// chips; `text` is the message as typed, without them. `nil` when there are none.
    public var attachments: [Attachment]?
    /// Tool cells: how many lines the whole output has ("212 lines · last 60 shown");
    /// `nil` when not known.
    public var lines: Int?
    /// Tool cells: what the call does in the model's words (`bash`'s `description`), the
    /// row's label and the approval's question, with `title` under it; `nil` when none.
    public var label: String?
    /// The cell's handle (`#6` for a turn's message and answer, `#6.3` for its third tool
    /// call): the gutter's label and what "Copy reference" copies; `nil` when none.
    public var handle: String?
    /// User cells: how many images the message carried; `nil` when none.
    public var images: Int?
    /// User cells: the user steered the running turn with it ("Send now", F5-05), so it
    /// sits after the step's tool results and says "Steered" above its bubble. Left out of
    /// the wire when false.
    public var steered: Bool
    /// Tool cells: a web search the provider ran itself (its row says "Searched the web"
    /// and opens to the results); `nil` for other cells. It comes with the `put`.
    public var search: WebSearch?
    /// Assistant cells: the pages the answer cited, once per URL in the order first cited
    /// (the "Sources" row under it); `nil` when none. It comes with the `put`.
    public var sources: [WebSource]?
    /// User cells: the files attached to the message, in order, for the group above its
    /// bubble (`images` counts only old inline images); `nil` when none.
    public var files: [FileCard]?
    /// Tool cells: the background command this `bash` call started (`b1`), for "Started in
    /// the background · b1" and Show output; `nil` for other cells.
    public var process: String?
    /// Tool cells: the tool call's id (`toolu_07`), what `Op.backgroundCall` names for
    /// "Keep running in the background"; `nil` for other cells.
    public var call: String?
    /// Tool cells: a `bash` call that ran outside the OS sandbox (asked to, not denied).
    /// Left out of the wire when false.
    public var outsideSandbox: Bool

    public var id: Int { index }

    public init(
        index: Int, version: Int, kind: CellKind, level: Level? = nil, title: String = "",
        text: String = "", textLen: Int? = nil, blocks: [Block] = [], streaming: Bool = false,
        item: ItemID? = nil, summary: ToolSummary? = nil, elapsedMs: Int? = nil,
        attachments: [Attachment]? = nil, lines: Int? = nil, label: String? = nil,
        handle: String? = nil, images: Int? = nil, steered: Bool = false,
        search: WebSearch? = nil, sources: [WebSource]? = nil, files: [FileCard]? = nil,
        process: String? = nil, call: String? = nil, outsideSandbox: Bool = false
    ) {
        self.index = index
        self.version = version
        self.kind = kind
        self.level = level
        self.title = title
        self.text = text
        self.textLen = textLen ?? text.utf8.count
        self.blocks = blocks
        self.streaming = streaming
        self.item = item
        self.summary = summary
        self.elapsedMs = elapsedMs
        self.attachments = attachments
        self.lines = lines
        self.label = label
        self.handle = handle
        self.images = images
        self.steered = steered
        self.search = search
        self.sources = sources
        self.files = files
        self.process = process
        self.call = call
        self.outsideSandbox = outsideSandbox
    }

    enum CodingKeys: String, CodingKey {
        case index
        case version
        case kind
        case level
        case title
        case text
        case textLen = "text_len"
        case blocks
        case streaming
        case item
        case summary
        case elapsedMs = "elapsed_ms"
        case attachments
        case lines
        case label
        case handle
        case images
        case steered
        case search
        case sources
        case files
        case process
        case call
        case outsideSandbox = "outside_sandbox"
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        index = try c.decode(Int.self, forKey: .index)
        version = try c.decode(Int.self, forKey: .version)
        kind = try c.decode(CellKind.self, forKey: .kind)
        level = try c.decodeIfPresent(Level.self, forKey: .level)
        title = try c.decode(String.self, forKey: .title)
        text = try c.decode(String.self, forKey: .text)
        textLen = try c.decode(Int.self, forKey: .textLen)
        blocks = try c.decode([Block].self, forKey: .blocks)
        streaming = try c.decode(Bool.self, forKey: .streaming)
        item = try c.decodeIfPresent(ItemID.self, forKey: .item)
        summary = try c.decodeIfPresent(ToolSummary.self, forKey: .summary)
        elapsedMs = try c.decodeIfPresent(Int.self, forKey: .elapsedMs)
        attachments = try c.decodeIfPresent([Attachment].self, forKey: .attachments)
        lines = try c.decodeIfPresent(Int.self, forKey: .lines)
        label = try c.decodeIfPresent(String.self, forKey: .label)
        handle = try c.decodeIfPresent(String.self, forKey: .handle)
        images = try c.decodeIfPresent(Int.self, forKey: .images)
        // A host from before F5-05 leaves it out.
        steered = try c.decodeIfPresent(Bool.self, forKey: .steered) ?? false
        // A host from before web searches leaves both out.
        search = try c.decodeIfPresent(WebSearch.self, forKey: .search)
        sources = try c.decodeIfPresent([WebSource].self, forKey: .sources)
        // A host from before attachments leaves it out.
        files = try c.decodeIfPresent([FileCard].self, forKey: .files)
        // A host from before background commands leaves it out.
        process = try c.decodeIfPresent(String.self, forKey: .process)
        // A host from before the call id leaves it out.
        call = try c.decodeIfPresent(String.self, forKey: .call)
        // Left out when false, and by a host from before session sandboxes.
        outsideSandbox = try c.decodeIfPresent(Bool.self, forKey: .outsideSandbox) ?? false
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(index, forKey: .index)
        try c.encode(version, forKey: .version)
        try c.encode(kind, forKey: .kind)
        try c.encodeIfPresent(level, forKey: .level)
        try c.encode(title, forKey: .title)
        try c.encode(text, forKey: .text)
        try c.encode(textLen, forKey: .textLen)
        try c.encode(blocks, forKey: .blocks)
        try c.encode(streaming, forKey: .streaming)
        try c.encodeIfPresent(item, forKey: .item)
        try c.encodeIfPresent(summary, forKey: .summary)
        try c.encodeIfPresent(elapsedMs, forKey: .elapsedMs)
        try c.encodeIfPresent(attachments, forKey: .attachments)
        try c.encodeIfPresent(lines, forKey: .lines)
        try c.encodeIfPresent(label, forKey: .label)
        try c.encodeIfPresent(handle, forKey: .handle)
        try c.encodeIfPresent(images, forKey: .images)
        if steered { try c.encode(true, forKey: .steered) }
        try c.encodeIfPresent(search, forKey: .search)
        try c.encodeIfPresent(sources, forKey: .sources)
        try c.encodeIfPresent(files, forKey: .files)
        try c.encodeIfPresent(process, forKey: .process)
        try c.encodeIfPresent(call, forKey: .call)
        if outsideSandbox { try c.encode(true, forKey: .outsideSandbox) }
    }
}

/// A page: one of a search's results, or a source an answer cited.
public struct WebSource: Codable, Hashable, Sendable {
    public var url: String
    /// The page's title; empty when the provider gave none (left out of the wire then).
    public var title: String

    public init(url: String, title: String = "") {
        self.url = url
        self.title = title
    }

    enum CodingKeys: String, CodingKey {
        case url
        case title
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        url = try c.decode(String.self, forKey: .url)
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(url, forKey: .url)
        if !title.isEmpty { try c.encode(title, forKey: .title) }
    }
}

/// What a provider's web call did (`low_types::WebAction`): a search, or the ChatGPT
/// plan's opening of a page or looking for text in one.
public enum WebAction: String, Codable, Hashable, Sendable {
    case search
    case openPage = "open_page"
    case findInPage = "find_in_page"
}

/// A web search the provider ran itself (Anthropic's `web_search` server tool, the
/// ChatGPT plan's built-in `web_search`), for display only. While the provider runs it, its
/// cell streams and has no summary: the row is live.
public struct WebSearch: Codable, Hashable, Sendable {
    /// The provider's id of the call (`srvtoolu_…`, `ws_…`).
    public var id: String
    /// What was searched for; for the plan's other actions, the page or the pattern. Empty
    /// when the provider did not say (yet).
    public var query: String
    /// What the call did; a search when the host leaves it out.
    public var action: WebAction
    /// The page opened or looked in; empty otherwise.
    public var url: String
    /// The text looked for in the page; empty otherwise.
    public var pattern: String
    /// The results, in the provider's order; `nil` when the provider did not list them.
    public var results: [WebSource]?
    /// Why it failed (`search limit reached`), `""` when no reason was given; `nil` when it
    /// worked.
    public var error: String?

    public init(
        id: String, query: String = "", action: WebAction = .search, url: String = "",
        pattern: String = "", results: [WebSource]? = nil, error: String? = nil
    ) {
        self.id = id
        self.query = query
        self.action = action
        self.url = url
        self.pattern = pattern
        self.results = results
        self.error = error
    }

    /// The search failed.
    public var failed: Bool { error != nil }

    enum CodingKeys: String, CodingKey {
        case id
        case query
        case action
        case url
        case pattern
        case results
        case error
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decodeIfPresent(String.self, forKey: .id) ?? ""
        query = try c.decodeIfPresent(String.self, forKey: .query) ?? ""
        // An action this app does not know reads as a search.
        action =
            (try? c.decodeIfPresent(String.self, forKey: .action)).flatMap {
                $0.flatMap(WebAction.init(rawValue:))
            } ?? .search
        url = try c.decodeIfPresent(String.self, forKey: .url) ?? ""
        pattern = try c.decodeIfPresent(String.self, forKey: .pattern) ?? ""
        results = try c.decodeIfPresent([WebSource].self, forKey: .results)
        error = try c.decodeIfPresent(String.self, forKey: .error)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        if !query.isEmpty { try c.encode(query, forKey: .query) }
        if action != .search { try c.encode(action, forKey: .action) }
        if !url.isEmpty { try c.encode(url, forKey: .url) }
        if !pattern.isEmpty { try c.encode(pattern, forKey: .pattern) }
        try c.encodeIfPresent(results, forKey: .results)
        try c.encodeIfPresent(error, forKey: .error)
    }
}

/// A file, or some of its lines, that an `@` mention attached to a user message: a file
/// chip, `src/lexer.rs:40-52`.
public struct Attachment: Codable, Hashable, Sendable {
    /// As mentioned: relative to the project (`src/lib.rs`), or absolute.
    public var path: String
    /// The first and last line attached, when they are not the whole file (`[40, 52]`).
    public var range: [Int]?
    /// How many lines were attached.
    public var lines: Int

    public init(path: String, range: [Int]? = nil, lines: Int) {
        self.path = path
        self.range = range
        self.lines = lines
    }
}

/// A change to one cell. Every patch carries the cell's new version.
public enum CellPatch: Codable, Hashable, Sendable {
    /// A new cell (index = the current count) or a replacement of one.
    case put(Cell)
    /// Append to `text` (thinking, tool output). Tool cells then keep only the last
    /// `toolTextTail` bytes, cut forward to a character boundary. `textLen` grows by the
    /// length of `text`.
    case append(index: Int, version: Int, text: String)
    /// Replace `blocks[from...]` (streaming markdown re-parses only the tail).
    case blocks(
        index: Int, version: Int, from: Int, blocks: [Block], textLen: Int, streaming: Bool)
    /// The cell stopped streaming, or a tool call finished. `summary`, `elapsedMs` and
    /// `lines` replace the cell's when present and leave them as they are when `nil`.
    case meta(
        index: Int, version: Int, streaming: Bool, summary: ToolSummary? = nil,
        elapsedMs: Int? = nil, lines: Int? = nil)
    /// A patch this client does not know: re-attach to recover.
    case unknown(op: String)

    /// The cell the patch changes, if known.
    public var index: Int? {
        switch self {
        case .put(let cell): cell.index
        case .append(let index, _, _), .blocks(let index, _, _, _, _, _),
            .meta(let index, _, _, _, _, _):
            index
        case .unknown: nil
        }
    }

    enum Keys: String, CodingKey {
        case op
        case cell
        case index
        case version
        case text
        case from
        case blocks
        case textLen = "text_len"
        case streaming
        case summary
        case elapsedMs = "elapsed_ms"
        case lines
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        let op = try c.decode(String.self, forKey: .op)
        switch op {
        case "put":
            self = .put(try c.decode(Cell.self, forKey: .cell))
        case "append":
            self = .append(
                index: try c.decode(Int.self, forKey: .index),
                version: try c.decode(Int.self, forKey: .version),
                text: try c.decode(String.self, forKey: .text))
        case "blocks":
            self = .blocks(
                index: try c.decode(Int.self, forKey: .index),
                version: try c.decode(Int.self, forKey: .version),
                from: try c.decode(Int.self, forKey: .from),
                blocks: try c.decode([Block].self, forKey: .blocks),
                textLen: try c.decode(Int.self, forKey: .textLen),
                streaming: try c.decode(Bool.self, forKey: .streaming))
        case "meta":
            self = .meta(
                index: try c.decode(Int.self, forKey: .index),
                version: try c.decode(Int.self, forKey: .version),
                streaming: try c.decode(Bool.self, forKey: .streaming),
                summary: try c.decodeIfPresent(ToolSummary.self, forKey: .summary),
                elapsedMs: try c.decodeIfPresent(Int.self, forKey: .elapsedMs),
                lines: try c.decodeIfPresent(Int.self, forKey: .lines))
        default:
            self = .unknown(op: op)
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: Keys.self)
        switch self {
        case .put(let cell):
            try c.encode("put", forKey: .op)
            try c.encode(cell, forKey: .cell)
        case .append(let index, let version, let text):
            try c.encode("append", forKey: .op)
            try c.encode(index, forKey: .index)
            try c.encode(version, forKey: .version)
            try c.encode(text, forKey: .text)
        case .blocks(let index, let version, let from, let blocks, let textLen, let streaming):
            try c.encode("blocks", forKey: .op)
            try c.encode(index, forKey: .index)
            try c.encode(version, forKey: .version)
            try c.encode(from, forKey: .from)
            try c.encode(blocks, forKey: .blocks)
            try c.encode(textLen, forKey: .textLen)
            try c.encode(streaming, forKey: .streaming)
        case .meta(let index, let version, let streaming, let summary, let elapsedMs, let lines):
            try c.encode("meta", forKey: .op)
            try c.encode(index, forKey: .index)
            try c.encode(version, forKey: .version)
            try c.encode(streaming, forKey: .streaming)
            try c.encodeIfPresent(summary, forKey: .summary)
            try c.encodeIfPresent(elapsedMs, forKey: .elapsedMs)
            try c.encodeIfPresent(lines, forKey: .lines)
        case .unknown(let op):
            try c.encode(op, forKey: .op)
        }
    }
}

/// A block of markdown: `{"kind":"p","spans":[...]}`, `{"kind":"code","lang":"rust",...}`.
public struct Block: Codable, Hashable, Sendable {
    public var kind: BlockKind
    /// Inline text. Code blocks: the code, lines separated by `\n`. Rules and rows: empty.
    public var spans: [Span]

    public init(_ kind: BlockKind, _ spans: [Span] = []) {
        self.kind = kind
        self.spans = spans
    }

    /// The block's text without styles.
    public var plainText: String { spans.map(\.t).joined() }

    enum Keys: String, CodingKey {
        case kind
        case level
        case lang
        case depth
        case marker
        case header
        case cells
        case spans
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        let kind = try c.decode(String.self, forKey: .kind)
        switch kind {
        case "p": self.kind = .paragraph
        case "h": self.kind = .heading(level: try c.decode(Int.self, forKey: .level))
        case "code": self.kind = .code(lang: try c.decode(String.self, forKey: .lang))
        case "item":
            self.kind = .item(
                depth: try c.decode(Int.self, forKey: .depth),
                marker: try c.decode(String.self, forKey: .marker))
        case "quote": self.kind = .quote
        case "rule": self.kind = .rule
        case "row":
            self.kind = .row(
                header: try c.decode(Bool.self, forKey: .header),
                cells: try c.decode([[Span]].self, forKey: .cells))
        default: self.kind = .unknown(kind)
        }
        spans = try c.decode([Span].self, forKey: .spans)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: Keys.self)
        switch kind {
        case .paragraph:
            try c.encode("p", forKey: .kind)
        case .heading(let level):
            try c.encode("h", forKey: .kind)
            try c.encode(level, forKey: .level)
        case .code(let lang):
            try c.encode("code", forKey: .kind)
            try c.encode(lang, forKey: .lang)
        case .item(let depth, let marker):
            try c.encode("item", forKey: .kind)
            try c.encode(depth, forKey: .depth)
            try c.encode(marker, forKey: .marker)
        case .quote:
            try c.encode("quote", forKey: .kind)
        case .rule:
            try c.encode("rule", forKey: .kind)
        case .row(let header, let cells):
            try c.encode("row", forKey: .kind)
            try c.encode(header, forKey: .header)
            try c.encode(cells, forKey: .cells)
        case .unknown(let kind):
            try c.encode(kind, forKey: .kind)
        }
        try c.encode(spans, forKey: .spans)
    }
}

public enum BlockKind: Hashable, Sendable {
    case paragraph
    /// 1 to 6.
    case heading(level: Int)
    /// The fence's language, or empty.
    case code(lang: String)
    /// A list item; `marker` is `•` or `3.`.
    case item(depth: Int, marker: String)
    case quote
    case rule
    /// A table row, one list of spans per column.
    case row(header: Bool, cells: [[Span]])
    /// A block this client does not know; render its spans as a paragraph.
    case unknown(String)
}

/// A run of text with one style. Short keys: there are many of these.
public struct Span: Codable, Hashable, Sendable {
    public var t: String
    /// Left out on the wire when empty.
    public var s: SpanStyle
    /// Syntax class in highlighted code.
    public var c: Tok?
    /// Link target.
    public var href: String?

    public init(_ t: String, _ s: SpanStyle = [], c: Tok? = nil, href: String? = nil) {
        self.t = t
        self.s = s
        self.c = c
        self.href = href
    }

    enum Keys: String, CodingKey {
        case t
        case s
        case c
        case href
    }

    public init(from decoder: any Decoder) throws {
        let k = try decoder.container(keyedBy: Keys.self)
        t = try k.decode(String.self, forKey: .t)
        s = SpanStyle(rawValue: try k.decodeIfPresent(Int.self, forKey: .s) ?? 0)
        c = try k.decodeIfPresent(Tok.self, forKey: .c)
        href = try k.decodeIfPresent(String.self, forKey: .href)
    }

    public func encode(to encoder: any Encoder) throws {
        var k = encoder.container(keyedBy: Keys.self)
        try k.encode(t, forKey: .t)
        if s.rawValue != 0 { try k.encode(s.rawValue, forKey: .s) }
        try k.encodeIfPresent(c, forKey: .c)
        try k.encodeIfPresent(href, forKey: .href)
    }
}

public struct SpanStyle: OptionSet, Hashable, Sendable {
    public let rawValue: Int
    public init(rawValue: Int) { self.rawValue = rawValue }

    public static let bold = SpanStyle(rawValue: 1)
    public static let italic = SpanStyle(rawValue: 2)
    public static let code = SpanStyle(rawValue: 4)
    public static let link = SpanStyle(rawValue: 8)
    public static let strike = SpanStyle(rawValue: 16)
    /// A reference in prose (`path:line`, `#6.3`), drawn as a chip; `href` is `low:#6.3` or
    /// `low:file:src/x.rs:40`.
    public static let ref = SpanStyle(rawValue: 32)
}

/// Syntax classes of highlighted code; the app maps them to theme colours.
public enum Tok: String, WireEnum {
    case keyword
    case string
    case comment
    case number
    case type
    case `func`
    case punct
    case unknown
}

/// The status bar, the context meter and the model, sent whole when any of it changes.
public struct Status: Codable, Hashable, Sendable {
    /// A turn is running; messages sent now wait for it.
    public var busy: Bool
    public var phase: Phase
    /// `tool`: the tool's title.
    public var phaseLabel: String?
    /// Unix milliseconds when the phase began. Count the elapsed time from it.
    public var phaseSinceMs: Int
    /// A local model reading the prompt.
    public var reading: ReadProgressInfo?
    public var mode: PermissionMode
    /// `provider/model`.
    public var model: String
    /// `nil`: the provider's default.
    public var reasoning: ReasoningLevel?
    /// What the effort picker offers (D6); `nil` when the host does not say: offer all.
    public var reasoningControl: ReasoningControl?
    public var meter: ContextMeter
    public var stats: SessionStats
    public var lastTurn: TurnStats?
    /// The local server behind this session.
    public var server: ServerStatus?
    /// The session's local model is loading: what it needs of the memory LOW may use.
    public var loading: LoadingInfo?
    /// The model sums up the conversation for a new epoch: the status line says
    /// "Compacting", whatever `phase` says. Left out on the wire when false.
    public var compacting: Bool
    /// What keeps the session from going on as it is, for its banner (ui-spec.md 6.11).
    public var problem: SessionProblem?
    /// Whether this session offers auto mode; `nil` when the host does not say (then
    /// `Hello.autoAllowed`).
    public var autoAllowed: Bool?
    /// The modes this session offers, in ladder order; empty from an older host (then
    /// plan, ask, accept edits, and auto by `autoAllowed`).
    public var modes: [PermissionMode]
    /// Who pays for the session's model; `nil` from an older host (show cost as before).
    public var billing: Billing?
    /// The price its requests are costed at, when one applies.
    public var price: Rate?
    /// The session's profile; `nil` for the built-in, or from an engine that does not say.
    public var profile: String?
    /// Whether the model reads images; `nil` when not known (offer none).
    public var vision: Bool?
    /// Whether the model reads a PDF itself; `nil` when not known.
    public var pdf: Bool?
    /// What the model takes of attached files, for planning a tray; `nil` from a host that
    /// does not say.
    public var inputs: InputLimits?
    /// Why the session's model is not offered sub-agents, for the Agents tab's empty state;
    /// `nil` when it is, or from a host that does not say.
    public var agentsOff: AgentsOff?
    /// The session's background commands that run now, for the status line ("1 background
    /// command running"). Left out of the wire when 0.
    public var processes: Int
    /// How the session runs its commands: the sandbox it was opened with, never the one
    /// Settings has now; `nil` from a host that does not say (then say nothing
    /// session-specific).
    public var sandbox: SessionSandbox?

    public init(
        busy: Bool = false, phase: Phase = .idle, phaseLabel: String? = nil,
        phaseSinceMs: Int = 0, reading: ReadProgressInfo? = nil, mode: PermissionMode = .ask,
        model: String, reasoning: ReasoningLevel? = nil, meter: ContextMeter = ContextMeter(),
        stats: SessionStats = SessionStats(), lastTurn: TurnStats? = nil,
        server: ServerStatus? = nil, reasoningControl: ReasoningControl? = nil,
        loading: LoadingInfo? = nil, compacting: Bool = false, problem: SessionProblem? = nil,
        autoAllowed: Bool? = nil, modes: [PermissionMode] = [], billing: Billing? = nil,
        price: Rate? = nil, profile: String? = nil, vision: Bool? = nil, pdf: Bool? = nil,
        inputs: InputLimits? = nil, agentsOff: AgentsOff? = nil, processes: Int = 0,
        sandbox: SessionSandbox? = nil
    ) {
        self.busy = busy
        self.phase = phase
        self.phaseLabel = phaseLabel
        self.phaseSinceMs = phaseSinceMs
        self.reading = reading
        self.mode = mode
        self.model = model
        self.reasoning = reasoning
        self.meter = meter
        self.stats = stats
        self.lastTurn = lastTurn
        self.server = server
        self.reasoningControl = reasoningControl
        self.loading = loading
        self.compacting = compacting
        self.problem = problem
        self.autoAllowed = autoAllowed
        self.modes = modes
        self.billing = billing
        self.price = price
        self.profile = profile
        self.vision = vision
        self.pdf = pdf
        self.inputs = inputs
        self.agentsOff = agentsOff
        self.processes = processes
        self.sandbox = sandbox
    }

    enum CodingKeys: String, CodingKey {
        case busy
        case phase
        case phaseLabel = "phase_label"
        case phaseSinceMs = "phase_since_ms"
        case reading
        case mode
        case model
        case reasoning
        case reasoningControl = "reasoning_control"
        case meter
        case stats
        case lastTurn = "last_turn"
        case server
        case loading
        case compacting
        case problem
        case autoAllowed = "auto_allowed"
        case modes
        case billing
        case price
        case profile
        case vision
        case pdf
        case inputs
        case agentsOff = "agents_off"
        case processes
        case sandbox
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        busy = try c.decode(Bool.self, forKey: .busy)
        phase = try c.decode(Phase.self, forKey: .phase)
        phaseLabel = try c.decodeIfPresent(String.self, forKey: .phaseLabel)
        phaseSinceMs = try c.decode(Int.self, forKey: .phaseSinceMs)
        reading = try c.decodeIfPresent(ReadProgressInfo.self, forKey: .reading)
        mode = try c.decode(PermissionMode.self, forKey: .mode)
        model = try c.decode(String.self, forKey: .model)
        reasoning = try c.decodeIfPresent(ReasoningLevel.self, forKey: .reasoning)
        reasoningControl = try c.decodeIfPresent(
            ReasoningControl.self, forKey: .reasoningControl)
        meter = try c.decode(ContextMeter.self, forKey: .meter)
        stats = try c.decode(SessionStats.self, forKey: .stats)
        lastTurn = try c.decodeIfPresent(TurnStats.self, forKey: .lastTurn)
        server = try c.decodeIfPresent(ServerStatus.self, forKey: .server)
        loading = try c.decodeIfPresent(LoadingInfo.self, forKey: .loading)
        compacting = try c.decodeIfPresent(Bool.self, forKey: .compacting) ?? false
        problem = try c.decodeIfPresent(SessionProblem.self, forKey: .problem)
        autoAllowed = try c.decodeIfPresent(Bool.self, forKey: .autoAllowed)
        modes = try c.decodeIfPresent([PermissionMode].self, forKey: .modes) ?? []
        billing = try c.decodeIfPresent(Billing.self, forKey: .billing)
        price = try c.decodeIfPresent(Rate.self, forKey: .price)
        profile = try c.decodeIfPresent(String.self, forKey: .profile)
        vision = try c.decodeIfPresent(Bool.self, forKey: .vision)
        pdf = try c.decodeIfPresent(Bool.self, forKey: .pdf)
        inputs = try c.decodeIfPresent(InputLimits.self, forKey: .inputs)
        agentsOff = try c.decodeIfPresent(AgentsOff.self, forKey: .agentsOff)
        processes = try c.decodeIfPresent(Int.self, forKey: .processes) ?? 0
        sandbox = try c.decodeIfPresent(SessionSandbox.self, forKey: .sandbox)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(busy, forKey: .busy)
        try c.encode(phase, forKey: .phase)
        try c.encodeIfPresent(phaseLabel, forKey: .phaseLabel)
        try c.encode(phaseSinceMs, forKey: .phaseSinceMs)
        try c.encodeIfPresent(reading, forKey: .reading)
        try c.encode(mode, forKey: .mode)
        try c.encode(model, forKey: .model)
        try c.encodeIfPresent(reasoning, forKey: .reasoning)
        try c.encodeIfPresent(reasoningControl, forKey: .reasoningControl)
        try c.encode(meter, forKey: .meter)
        try c.encode(stats, forKey: .stats)
        try c.encodeIfPresent(lastTurn, forKey: .lastTurn)
        try c.encodeIfPresent(server, forKey: .server)
        try c.encodeIfPresent(loading, forKey: .loading)
        if compacting { try c.encode(true, forKey: .compacting) }
        try c.encodeIfPresent(problem, forKey: .problem)
        try c.encodeIfPresent(autoAllowed, forKey: .autoAllowed)
        if !modes.isEmpty { try c.encode(modes, forKey: .modes) }
        try c.encodeIfPresent(billing, forKey: .billing)
        try c.encodeIfPresent(price, forKey: .price)
        try c.encodeIfPresent(profile, forKey: .profile)
        try c.encodeIfPresent(vision, forKey: .vision)
        try c.encodeIfPresent(pdf, forKey: .pdf)
        try c.encodeIfPresent(inputs, forKey: .inputs)
        try c.encodeIfPresent(agentsOff, forKey: .agentsOff)
        if processes != 0 { try c.encode(processes, forKey: .processes) }
        try c.encodeIfPresent(sandbox, forKey: .sandbox)
    }
}

/// A local model loading for a session: "Loading granite-4.2-3b · needs 2.9 of 4.4 GB".
public struct LoadingInfo: Codable, Hashable, Sendable {
    /// The local model id.
    public var model: String
    /// What the server projects it needs, in MB, once its log says.
    public var neededMb: Int?
    /// The memory a local model may use, in MB.
    public var budgetMb: Int?
    /// The stage the load has reached.
    public var stage: LoadStage?
    /// The share of the load done, 0 to 1, against the last recorded load; `nil` without one.
    public var progress: Double?
    /// The time left against the same record.
    public var etaMs: Int?

    public init(
        model: String, neededMb: Int? = nil, budgetMb: Int? = nil, stage: LoadStage? = nil,
        progress: Double? = nil, etaMs: Int? = nil
    ) {
        self.model = model
        self.neededMb = neededMb
        self.budgetMb = budgetMb
        self.stage = stage
        self.progress = progress
        self.etaMs = etaMs
    }

    enum CodingKeys: String, CodingKey {
        case model
        case neededMb = "needed_mb"
        case budgetMb = "budget_mb"
        case stage
        case progress
        case etaMs = "eta_ms"
    }
}

public enum Phase: String, WireEnum {
    case idle
    /// Reading the prompt (local models report progress in `Status.reading`).
    case reading
    case thinking
    case writing
    /// A tool runs; `Status.phaseLabel` says which.
    case tool
    /// Waiting for the user: an approval or a question.
    case waiting
    case unknown
}

/// An approval or a question waiting for the user, oldest first.
public enum PendingView: Codable, Hashable, Sendable, Identifiable {
    case approval(Approval)
    case ask(Ask)
    /// Something this client cannot show; it cannot answer it either.
    case unknown(type: String)

    public struct Approval: Codable, Hashable, Sendable {
        /// Answer with `Op.approval(request: id, ...)`.
        public var id: RequestID
        /// e.g. `edit src/lib.rs`, `bash cargo test`.
        public var title: String
        /// What the call does in the model's words ("Run the parser tests", from `bash`'s
        /// `description`): the card asks "{label}?". `nil` when the call has none.
        public var label: String?
        public var kind: ToolKind
        public var previewKind: PreviewKind
        /// A diff for edits; the command or text as `ctx` lines otherwise.
        public var preview: [DiffLine]
        public var risk: [String]
        /// The rule "always allow" would add, e.g. `bash(cargo test*)`: the first of `rules`.
        public var suggestedRule: String?
        /// The choices the card offers, in order; empty from an older host (and for plan
        /// approvals): once, session and project as before.
        public var scopes: [ApprovalScope]
        /// The rules `rule` and `project` grant, one per part of a compound command.
        public var rules: [String]
        /// Why only `once` is offered ("Asked every time: runs as administrator").
        public var why: String?
        /// The sub-agent that asks, by its task's description; `nil` for the session's own.
        public var agent: String?
        /// The `task` call of the sub-agent that asks, so the right row waits; `nil` for the
        /// session's own.
        public var call: String?

        public init(
            id: RequestID, title: String, kind: ToolKind, previewKind: PreviewKind,
            preview: [DiffLine] = [], risk: [String] = [], suggestedRule: String? = nil,
            scopes: [ApprovalScope] = [], rules: [String] = [], why: String? = nil,
            agent: String? = nil, label: String? = nil, call: String? = nil
        ) {
            self.id = id
            self.title = title
            self.label = label
            self.kind = kind
            self.previewKind = previewKind
            self.preview = preview
            self.risk = risk
            self.suggestedRule = suggestedRule
            self.scopes = scopes
            self.rules = rules
            self.why = why
            self.agent = agent
            self.call = call
        }

        enum CodingKeys: String, CodingKey {
            case id
            case title
            case label
            case kind
            case previewKind = "preview_kind"
            case preview
            case risk
            case suggestedRule = "suggested_rule"
            case scopes
            case rules
            case why
            case agent
            case call
        }

        public init(from decoder: any Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            id = try c.decode(RequestID.self, forKey: .id)
            title = try c.decode(String.self, forKey: .title)
            label = try c.decodeIfPresent(String.self, forKey: .label)
            kind = try c.decode(ToolKind.self, forKey: .kind)
            previewKind = try c.decode(PreviewKind.self, forKey: .previewKind)
            preview = try c.decode([DiffLine].self, forKey: .preview)
            risk = try c.decode([String].self, forKey: .risk)
            suggestedRule = try c.decodeIfPresent(String.self, forKey: .suggestedRule)
            scopes = try c.decodeIfPresent([ApprovalScope].self, forKey: .scopes) ?? []
            rules = try c.decodeIfPresent([String].self, forKey: .rules) ?? []
            why = try c.decodeIfPresent(String.self, forKey: .why)
            agent = try c.decodeIfPresent(String.self, forKey: .agent)
            call = try c.decodeIfPresent(String.self, forKey: .call)
        }

        public func encode(to encoder: any Encoder) throws {
            var c = encoder.container(keyedBy: CodingKeys.self)
            try c.encode(id, forKey: .id)
            try c.encode(title, forKey: .title)
            try c.encodeIfPresent(label, forKey: .label)
            try c.encode(kind, forKey: .kind)
            try c.encode(previewKind, forKey: .previewKind)
            try c.encode(preview, forKey: .preview)
            try c.encode(risk, forKey: .risk)
            try c.encodeIfPresent(suggestedRule, forKey: .suggestedRule)
            if !scopes.isEmpty { try c.encode(scopes, forKey: .scopes) }
            if !rules.isEmpty { try c.encode(rules, forKey: .rules) }
            try c.encodeIfPresent(why, forKey: .why)
            try c.encodeIfPresent(agent, forKey: .agent)
            try c.encodeIfPresent(call, forKey: .call)
        }
    }

    public struct Ask: Codable, Hashable, Sendable {
        /// Answer with `Op.askAnswer(request: id, ...)`.
        public var id: RequestID
        public var question: String
        /// Suggested answers; the user may type another.
        public var options: [String]

        public init(id: RequestID, question: String, options: [String] = []) {
            self.id = id
            self.question = question
            self.options = options
        }
    }

    /// The request id (`-1` for an unknown entry).
    public var id: Int {
        switch self {
        case .approval(let a): a.id.rawValue
        case .ask(let a): a.id.rawValue
        case .unknown: -1
        }
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: AnyKey.self)
        let type = try c.decode(String.self, forKey: AnyKey("type"))
        switch type {
        case "approval": self = .approval(try Approval(from: decoder))
        case "ask": self = .ask(try Ask(from: decoder))
        default: self = .unknown(type: type)
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: AnyKey.self)
        switch self {
        case .approval(let a):
            try c.encode("approval", forKey: AnyKey("type"))
            try a.encode(to: encoder)
        case .ask(let a):
            try c.encode("ask", forKey: AnyKey("type"))
            try a.encode(to: encoder)
        case .unknown(let type):
            try c.encode(type, forKey: AnyKey("type"))
        }
    }
}

/// One line of a diff or preview.
public struct DiffLine: Codable, Hashable, Sendable {
    public var k: DiffKind
    /// The line without its `+`, `-` or ` ` prefix.
    public var t: String
    /// Line number in the old file.
    public var o: Int?
    /// Line number in the new file.
    public var n: Int?
    /// Syntax classes as runs over the UTF-8 bytes of `t`, covering the whole line; `nil`
    /// when the language is not known, for `hunk` and `meta` lines, and in low-memory mode.
    public var c: [DiffRun]?

    public init(_ k: DiffKind, _ t: String, o: Int? = nil, n: Int? = nil, c: [DiffRun]? = nil) {
        self.k = k
        self.t = t
        self.o = o
        self.n = n
        self.c = c
    }
}

/// One run of `DiffLine.c`: `[len, class]` on the wire, the class `null` for plain text.
public struct DiffRun: Codable, Hashable, Sendable {
    /// UTF-8 bytes of the line this run covers.
    public var len: Int
    public var tok: Tok?

    public init(_ len: Int, _ tok: Tok? = nil) {
        self.len = len
        self.tok = tok
    }

    public init(from decoder: any Decoder) throws {
        var c = try decoder.unkeyedContainer()
        len = try c.decode(Int.self)
        tok = try c.decodeNil() ? nil : c.decode(Tok.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.unkeyedContainer()
        try c.encode(len)
        if let tok { try c.encode(tok) } else { try c.encodeNil() }
    }
}

public enum DiffKind: String, WireEnum {
    case ctx
    case add
    case del
    /// `@@ -12,7 +12,9 @@`, the whole header as text.
    case hunk
    /// File headers and notes such as `\ No newline at end of file`.
    case meta
    case unknown
}

/// A file the session changed, measured from before its first change.
public struct ChangedFile: Codable, Hashable, Sendable, Identifiable {
    /// Relative to the project when inside it, else absolute.
    public var path: String
    /// It did not exist before, so reverting deletes it.
    public var created: Bool
    public var added: Int
    public var removed: Int
    /// Tool calls that changed it.
    public var edits: Int
    /// Its `@@` hunks from before the first change to now (0 for a binary file); nil from a
    /// host that does not count them, when the Review tab counts the diffs it has loaded.
    public var hunks: Int?
    /// It existed before and is gone now, so reverting it restores it.
    public var deleted: Bool
    /// It is binary before or now: its diff has no lines.
    public var binary: Bool
    /// How many `bash` commands changed it (of `edits`), as the command checkpoints found:
    /// Review's "by a command". 0 when none (left out of the wire).
    public var commands: Int
    /// A command changed it and its content then was too large to keep: its size in bytes.
    /// It cannot be reverted. `nil` when everything was kept.
    public var unkept: Int?

    public var id: String { path }

    public init(
        path: String, created: Bool = false, added: Int, removed: Int, edits: Int = 1,
        hunks: Int? = nil, deleted: Bool = false, binary: Bool = false, commands: Int = 0,
        unkept: Int? = nil
    ) {
        self.path = path
        self.created = created
        self.added = added
        self.removed = removed
        self.edits = edits
        self.hunks = hunks
        self.deleted = deleted
        self.binary = binary
        self.commands = commands
        self.unkept = unkept
    }

    enum CodingKeys: String, CodingKey {
        case path, created, added, removed, edits, hunks, deleted, binary, commands, unkept
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        path = try c.decode(String.self, forKey: .path)
        created = try c.decode(Bool.self, forKey: .created)
        added = try c.decode(Int.self, forKey: .added)
        removed = try c.decode(Int.self, forKey: .removed)
        edits = try c.decode(Int.self, forKey: .edits)
        hunks = try c.decodeIfPresent(Int.self, forKey: .hunks)
        deleted = try c.decodeIfPresent(Bool.self, forKey: .deleted) ?? false
        binary = try c.decodeIfPresent(Bool.self, forKey: .binary) ?? false
        commands = try c.decodeIfPresent(Int.self, forKey: .commands) ?? 0
        unkept = try c.decodeIfPresent(Int.self, forKey: .unkept)
    }

    /// The later fields are left out at their defaults, as the host leaves them out.
    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(path, forKey: .path)
        try c.encode(created, forKey: .created)
        try c.encode(added, forKey: .added)
        try c.encode(removed, forKey: .removed)
        try c.encode(edits, forKey: .edits)
        try c.encodeIfPresent(hunks, forKey: .hunks)
        if deleted { try c.encode(deleted, forKey: .deleted) }
        if binary { try c.encode(binary, forKey: .binary) }
        if commands != 0 { try c.encode(commands, forKey: .commands) }
        try c.encodeIfPresent(unkept, forKey: .unkept)
    }
}

// MARK: Background commands (plan-windows-shell 2.3)

/// Where a background command is.
public enum ProcessState: String, WireEnum {
    case running
    /// It ended with exit code 0.
    case exited
    /// It ended with another exit code, or by a signal.
    case failed
    /// LOW stopped it; `why` says who.
    case stopped
    case unknown
}

/// Why a background command was stopped.
public enum ProcessStop: String, WireEnum {
    /// The user's Stop (`Op.stopProcess`).
    case user
    /// The model's `bash_kill`.
    case model
    /// The session closed, or LOW quit or handed over.
    case closed
    /// A rewind to a message before it started.
    case rewind
    /// It outlived a crash of LOW and was stopped when the session opened again.
    case crashed
    case unknown
}

/// A background command of the session: the engine's `ProcessNode`, flat, and `cell`, the
/// index of the `bash` cell that started it. Its identity is `id` (`b1`), never reused.
public struct ProcessView: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    /// The `bash` call that started it.
    public var call: String
    public var command: String
    /// The call's label ("Start the dev server"); `nil` when it had none.
    public var label: String?
    public var state: ProcessState
    /// Who stopped it, when `stopped`.
    public var why: ProcessStop?
    /// Its exit code, once it ended with one.
    public var exit: Int?
    /// Unix ms.
    public var startedMs: Int
    public var endedMs: Int?
    /// What it printed so far.
    public var lines: Int
    public var bytes: Int
    /// The file that holds all it printed, for Open log.
    public var log: String?
    /// The shell's process id, while it runs.
    public var pid: Int?
    /// It runs in the OS sandbox. Left out of the wire when false.
    public var sandboxed: Bool
    /// The `bash` cell that started it: "Show in chat" goes there. `nil` when the host has
    /// no cell for it.
    public var cell: Int?

    public init(
        id: String, call: String, command: String, label: String? = nil,
        state: ProcessState = .running, why: ProcessStop? = nil, exit: Int? = nil,
        startedMs: Int = 0, endedMs: Int? = nil, lines: Int = 0, bytes: Int = 0,
        log: String? = nil, pid: Int? = nil, sandboxed: Bool = false, cell: Int? = nil
    ) {
        self.id = id
        self.call = call
        self.command = command
        self.label = label
        self.state = state
        self.why = why
        self.exit = exit
        self.startedMs = startedMs
        self.endedMs = endedMs
        self.lines = lines
        self.bytes = bytes
        self.log = log
        self.pid = pid
        self.sandboxed = sandboxed
        self.cell = cell
    }

    /// It still runs.
    public var running: Bool { state == .running }

    enum CodingKeys: String, CodingKey {
        case id
        case call
        case command
        case label
        case state
        case why
        case exit
        case startedMs = "started_ms"
        case endedMs = "ended_ms"
        case lines
        case bytes
        case log
        case pid
        case sandboxed
        case cell
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        call = try c.decode(String.self, forKey: .call)
        command = try c.decode(String.self, forKey: .command)
        label = try c.decodeIfPresent(String.self, forKey: .label)
        state = try c.decode(ProcessState.self, forKey: .state)
        why = try c.decodeIfPresent(ProcessStop.self, forKey: .why)
        exit = try c.decodeIfPresent(Int.self, forKey: .exit)
        startedMs = try c.decodeIfPresent(Int.self, forKey: .startedMs) ?? 0
        endedMs = try c.decodeIfPresent(Int.self, forKey: .endedMs)
        lines = try c.decodeIfPresent(Int.self, forKey: .lines) ?? 0
        bytes = try c.decodeIfPresent(Int.self, forKey: .bytes) ?? 0
        log = try c.decodeIfPresent(String.self, forKey: .log)
        pid = try c.decodeIfPresent(Int.self, forKey: .pid)
        sandboxed = try c.decodeIfPresent(Bool.self, forKey: .sandboxed) ?? false
        cell = try c.decodeIfPresent(Int.self, forKey: .cell)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(call, forKey: .call)
        try c.encode(command, forKey: .command)
        try c.encodeIfPresent(label, forKey: .label)
        try c.encode(state, forKey: .state)
        try c.encodeIfPresent(why, forKey: .why)
        try c.encodeIfPresent(exit, forKey: .exit)
        try c.encode(startedMs, forKey: .startedMs)
        try c.encodeIfPresent(endedMs, forKey: .endedMs)
        try c.encode(lines, forKey: .lines)
        try c.encode(bytes, forKey: .bytes)
        try c.encodeIfPresent(log, forKey: .log)
        try c.encodeIfPresent(pid, forKey: .pid)
        if sandboxed { try c.encode(true, forKey: .sandboxed) }
        try c.encodeIfPresent(cell, forKey: .cell)
    }
}

/// `session.process_output`: bytes `start..<end` of a background command's log, of
/// `total`. `start` is a line's beginning unless that would leave nothing.
public struct ProcessOutput: Codable, Hashable, Sendable {
    public var text: String
    public var start: Int
    public var end: Int
    public var total: Int

    public init(text: String, start: Int, end: Int, total: Int) {
        self.text = text
        self.start = start
        self.end = end
        self.total = total
    }
}
