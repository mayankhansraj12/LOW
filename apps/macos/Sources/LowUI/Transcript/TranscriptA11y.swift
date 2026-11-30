import Foundation
import LowModels
import LowProtocol

/// The roles, names, values and states of the transcript's elements (ui-spec 8.3), and its
/// outline: what assistive technology finds, one element per line. The views draw their
/// accessibility from these functions, and the tests read the outline.
public enum TranscriptA11y {
    // The names of controls that 8.3's table leaves out: the words of 5.19 to 5.22.

    public static let copyMessage = "Copy message"
    public static let rewindToHere = "Rewind to here"
    public static let copyReply = "Copy reply"
    public static let copyCode = "Copy code"
    public static let copied = "Copied"
    public static let copyDetails = "Copy details"
    public static let copyOutput = "Copy output"
    public static let copyPath = "Copy path"

    /// A block's handle in the gutter: "Copy reference #6.3" (8.3).
    public static func copyReference(_ handle: String) -> String {
        A11y.copyReferenceTemplate.replacingOccurrences(of: "{handle}", with: handle)
    }

    /// A reference chip in prose: "#6.3, reference", "src/x.rs:40, reference" (8.3).
    public static func reference(_ target: String) -> String {
        A11y.referenceTemplate.replacingOccurrences(of: "{target}", with: target)
    }

    /// The transcript: a list (a log) named "Conversation".
    public static let conversation = A11yDescriptor(.list, A11y.conversation)

    public static func user(_ text: String) -> A11yDescriptor {
        A11yDescriptor(.item, A11y.you, value: text)
    }

    public static func assistant(_ text: String) -> A11yDescriptor {
        A11yDescriptor(.item, A11y.low, value: text)
    }

    /// A reasoning row: "{n} words", expanded or collapsed.
    public static func reasoning(words: Int, isOpen: Bool) -> A11yDescriptor {
        A11yDescriptor(
            .button, A11y.reasoning, value: TranscriptFormat.words(words),
            state: isOpen ? .expanded : .collapsed)
    }

    /// A tool row: "{verb} {argument}", its value "{state}, {details}"; expandable when
    /// there is output to show.
    public static func tool(_ row: ToolRowInfo) -> A11yDescriptor {
        if let search = row.search { return webSearch(search, row) }
        var parts = [row.state.word]
        if !row.details.isEmpty && row.details != row.state.word { parts.append(row.details) }
        let state: A11yState = row.hasOutput ? (row.isOpen ? .expanded : .collapsed) : []
        return A11yDescriptor(
            .button, A11y.tool(row.verb, row.argument), value: parts.joined(separator: ", "),
            state: state)
    }

    /// A web search's row: "Web search: {query}", its value "5 results" or "failed,
    /// search limit reached"; expandable when it lists results.
    static func webSearch(_ search: WebSearch, _ row: ToolRowInfo) -> A11yDescriptor {
        let state: A11yState = row.hasOutput ? (row.isOpen ? .expanded : .collapsed) : []
        return A11yDescriptor(
            .button, A11y.webSearch(search.query.trimmingCharacters(in: .whitespaces)),
            value: row.state == .running ? row.state.word : WebSearchWords.spoken(search),
            state: state)
    }

    /// One of a search's results: a link (a button with the link trait) named "{title},
    /// {domain}".
    public static func webResult(_ page: WebSource) -> A11yDescriptor {
        A11yDescriptor(
            .button,
            A11y.webResult(WebSearchWords.title(page), domain: WebSearchWords.domain(page.url)))
    }

    /// The row of pages an answer cited: a group named "Sources".
    public static let sources = A11yDescriptor(.group, A11y.sources)

    /// One of an answer's sources: a link (a button with the link trait) named "Source
    /// {domain}".
    public static func source(_ domain: String) -> A11yDescriptor {
        A11yDescriptor(.button, A11y.source(domain))
    }

    /// A group row: "Explored", its value "4 files, 2 searches".
    public static func group(_ group: ToolGroup, isOpen: Bool) -> A11yDescriptor {
        A11yDescriptor(
            .button, A11y.explored, value: group.counts, state: isOpen ? .expanded : .collapsed)
    }

    /// A step's line (5.20): a button named by its title, its value the meta ("3 actions ·
    /// 0:08", "live"), expanded while its trace shows.
    public static func step(_ step: TraceStep, meta: String, isOpen: Bool) -> A11yDescriptor {
        A11yDescriptor(
            .button, step.title, value: meta, state: isOpen ? .expanded : .collapsed)
    }

    /// A notice: text; a warning or an error is an alert, as toasts and banners are.
    public static func notice(_ level: Level?, _ text: String) -> A11yDescriptor {
        A11yDescriptor(level == .warn || level == .error ? .alert : .text, text)
    }

    /// A divider's label: text.
    public static func divider(_ text: String) -> A11yDescriptor {
        A11yDescriptor(.text, text)
    }

    /// A report's header: a disclosure named by its title.
    public static func report(_ title: String, isOpen: Bool) -> A11yDescriptor {
        A11yDescriptor(.button, title, state: isOpen ? .expanded : .collapsed)
    }

    /// "Show 100 earlier messages", its value "1,240 in all".
    public static func earlier(count: Int, total: Int) -> A11yDescriptor {
        A11yDescriptor(.button, EarlierButton.title(count), value: EarlierButton.total(total))
    }

    /// The "Jump to latest" pill.
    public static func pill(_ pill: JumpPill) -> A11yDescriptor {
        A11yDescriptor(.button, pill.label)
    }

    /// The transcript as assistive technology finds it: the list, then one line per block,
    /// indented, with the steps of an open group under it. Values keep their line breaks
    /// as `\n`. `now` is when a running tool's time is read.
    @MainActor public static func outline(_ model: TranscriptModel, now: Date) -> [String] {
        var lines = [conversation.description]
        func add(_ d: A11yDescriptor, depth: Int) {
            let text = d.description.replacingOccurrences(of: "\n", with: "\\n")
            lines.append(String(repeating: "  ", count: depth) + text)
        }
        if model.hasEarlier {
            add(earlier(count: EarlierButton.count(model), total: model.totalCells), depth: 1)
        }
        for row in model.rows {
            switch row {
            case .cell(let index):
                guard let cell = model.cell(at: index), let d = descriptor(model, cell, now)
                else { continue }
                add(d, depth: 1)
            case .group(let group):
                add(
                    TranscriptA11y.group(
                        group, isOpen: model.isOpen(group: group.cells.lowerBound)), depth: 1)
                guard model.isOpen(group: group.cells.lowerBound) else { continue }
                for index in group.cells {
                    guard let cell = model.cell(at: index), let d = descriptor(model, cell, now)
                    else { continue }
                    add(d, depth: 2)
                }
            case .step(let s):
                let open = model.isOpen(step: s)
                add(step(s, meta: model.meta(s), isOpen: open), depth: 1)
                // The trace rows are the step's siblings, as the parity outlines list them.
                for index in model.shownTrace(s) {
                    guard let cell = model.cell(at: index), let d = descriptor(model, cell, now)
                    else { continue }
                    add(d, depth: 1)
                }
            }
        }
        if let pill = model.pill { add(TranscriptA11y.pill(pill), depth: 1) }
        return lines
    }

    /// The element a cell is.
    @MainActor static func descriptor(_ model: TranscriptModel, _ cell: CellModel, _ now: Date)
        -> A11yDescriptor?
    {
        switch cell.kind {
        case .user: user(cell.userText.typed)
        case .assistant: assistant(MarkdownText.plain(cell.blocks))
        case .thinking: reasoning(words: cell.shownWords, isOpen: model.isOpen(cell))
        case .tool: ToolRowInfo(model, cell, now: now).map(tool)
        case .notice, .note: notice(cell.level, cell.text)
        case .report: report(cell.title, isOpen: model.isOpen(cell))
        case .divider: divider(cell.text)
        case .unknown: nil
        }
    }
}

/// What a tool row shows (5.20): the verb and argument of its title, its state, and its
/// details in that state.
public struct ToolRowInfo: Hashable, Sendable {
    public var verb: String
    public var argument: String
    public var state: ToolCallState
    public var details: String
    /// Line counts for `edit` and `write`, drawn in the diff colours.
    public var counts: DiffCounts?
    public var hasOutput: Bool
    public var isOpen: Bool
    /// A web search's row: its name ("Searched the web") in place of the verb, the query
    /// as the argument, and opened, its results as links.
    public var search: WebSearch?

    /// The row of a tool cell, its running time read at `now`.
    @MainActor public init?(_ model: TranscriptModel, _ cell: CellModel, now: Date) {
        guard let step = cell.step, let state = model.toolState(cell) else { return nil }
        if let search = cell.search {
            // While the provider runs it: "Searching the web · query…" (`low_view::search`).
            let live = state == .running
            let w = WebSearchWords.words(search, live: live)
            verb = w.phrase ? "\(w.name) \(w.argument)" : w.name
            argument = w.phrase ? "" : w.argument
            self.state = state
            details = w.details
            hasOutput = !live && !(search.results ?? []).isEmpty
            isOpen = hasOutput && model.isOpen(cell)
            self.search = search
            return
        }
        verb = step.verb
        argument = step.argument
        self.state = state
        let elapsed = cell.startedAt.map { now.timeIntervalSince($0) } ?? 0
        details = ToolDetails.text(
            step, state: state, elapsedSecs: elapsed, output: cell.text, outputIsCut: cell.isCut)
        counts =
            state == .done && step.staysClosed && !cell.isCut
            ? ToolDetails.diffCounts(cell.text) : nil
        hasOutput = cell.textLen > 0
        isOpen = model.isOpen(cell)
    }
}
