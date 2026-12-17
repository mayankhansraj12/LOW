import Foundation
import LowProtocol

// Tool rows and the folding of read-only steps (ui-spec 5.20), as `low-view`'s `group.rs`
// decides them for the egui app.

/// Settings › Appearance › "Tool steps" (5.20).
public enum ToolStepsMode: String, Hashable, Sendable, CaseIterable {
    /// Read-only steps fold into "explored" rows (the default).
    case grouped
    /// Each step on its own row.
    case separate
    /// Every step on its own row with its card open.
    case open
}

/// The result of a tool call, as its row marks it.
public enum ToolCallState: String, Hashable, Sendable, CaseIterable {
    /// The spinner, turning; the time so far.
    case running
    /// `diamond_filled` in `warning`; "waiting for approval".
    case waiting
    /// `check` in `success`.
    case done
    /// `cross` in `error`; the details in `error`.
    case failed
    /// `dash` in `text_muted`; "denied".
    case denied
    /// `dash` in `text_muted`; "stopped".
    case stopped

    /// The state of a tool cell. A tool waits for approval when its cell still streams and
    /// the session's first pending request is an approval.
    public init(streaming: Bool, summary: ToolSummary?, firstPending: PendingView?) {
        if streaming, case .approval = firstPending {
            self = .waiting
            return
        }
        self.init(streaming: streaming, summary: summary, waits: false)
    }

    /// The state of a tool cell among the requests that wait (plan-parallel-agents 4.7,
    /// `group::tool_state`): a sub-agent's `task` cell (`call`, its node's call) waits when a
    /// pending approval names its call, or is one of its node's requests (`requests`:
    /// sub-agents that ask the same wait on one request, which names the first of them), so
    /// two sub-agents waiting show two waiting rows and the others keep running; a cell
    /// without a call waits, as before, when the first pending request is an approval.
    public init(
        streaming: Bool, summary: ToolSummary?, pending: [PendingView], call: String?,
        requests: [RequestID] = []
    ) {
        var waits = false
        if streaming, let call {
            waits = pending.contains {
                guard case .approval(let a) = $0 else { return false }
                return a.call == call || requests.contains(a.id)
            }
        } else if streaming, case .approval? = pending.first {
            waits = true
        }
        self.init(streaming: streaming, summary: summary, waits: waits)
    }

    private init(streaming: Bool, summary: ToolSummary?, waits: Bool) {
        if streaming {
            self = waits ? .waiting : .running
            return
        }
        guard let summary else {
            // It never finished: the turn was stopped before it ended.
            self = .stopped
            return
        }
        if summary.ok {
            self = .done
        } else {
            switch summary.detail {
            case "denied": self = .denied
            case "interrupted": self = .stopped
            default: self = .failed
            }
        }
    }

    /// The word a screen reader says for the state.
    public var word: String {
        switch self {
        case .running: "running"
        case .waiting: "waiting for approval"
        case .done: "done"
        case .failed: "failed"
        case .denied: "denied"
        case .stopped: "stopped"
        }
    }
}

/// What a tool cell says about itself, for its row and for grouping.
public struct ToolStep: Hashable, Sendable {
    /// The first word of the title: `read`, `bash`.
    public var verb: String
    /// The rest of the title: `tests/parser.rs:1-150`, `cargo test`.
    public var argument: String
    public var streaming: Bool
    public var summary: ToolSummary?

    /// The verbs of steps that only read, which fold into a group.
    public static let readOnly: Set<String> = ["read", "glob", "grep", "fetch"]

    /// The verbs whose argument is a path: cut in the middle, and their card stays closed
    /// unless the user opens it (`edit`, `write`).
    public static let pathVerbs: Set<String> = ["read", "edit", "write", "glob"]

    public init(title: String, streaming: Bool, summary: ToolSummary?) {
        (verb, argument) = ToolStep.verbAndArgument(title)
        self.streaming = streaming
        self.summary = summary
    }

    /// The step of a tool cell, or nil for any other cell.
    public init?(_ cell: Cell) {
        guard cell.kind == .tool else { return nil }
        self.init(
            title: cell.title.isEmpty ? (cell.summary?.title ?? "") : cell.title,
            streaming: cell.streaming, summary: cell.summary)
    }

    /// The verb and the argument of a title: its first word and the rest.
    public static func verbAndArgument(_ title: String) -> (verb: String, argument: String) {
        let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let space = title.firstIndex(where: \.isWhitespace) else { return (title, "") }
        let rest = title[space...].drop(while: \.isWhitespace)
        return (String(title[..<space]), String(rest))
    }

    /// The verb of a sub-agent's row (`task Find the parser`).
    public static let task = "task"

    /// The verb of an MCP tool's row (`mcp github:search_issues`).
    public static let mcp = "mcp"

    public var isReadOnly: Bool { ToolStep.readOnly.contains(verb) }

    /// A sub-agent's row: its output is its steps, then its report.
    public var isTask: Bool { verb == ToolStep.task }

    /// `edit` and `write` keep their card closed until the user opens it.
    public var staysClosed: Bool { verb == "edit" || verb == "write" }

    public func state(_ firstPending: PendingView?) -> ToolCallState {
        ToolCallState(streaming: streaming, summary: summary, firstPending: firstPending)
    }

    /// The state among the requests that wait; `call` is a `task` cell's node's call.
    public func state(
        pending: [PendingView], call: String?, requests: [RequestID] = []
    ) -> ToolCallState {
        ToolCallState(
            streaming: streaming, summary: summary, pending: pending, call: call,
            requests: requests)
    }

    /// A read-only step that finished well, so it folds.
    var folds: Bool { isReadOnly && !streaming && summary?.ok == true }
}

/// Two or more read-only steps in a row, drawn as one "explored" row.
public struct ToolGroup: Hashable, Sendable {
    /// The verb of a group row.
    public static let verb = "explored"

    /// The steps' cells, by session index.
    public var cells: Range<Int>
    /// Distinct paths read.
    public var files: Int
    /// `glob` and `grep` steps.
    public var searches: Int
    /// `fetch` steps.
    public var pages: Int
    /// Tokens the finished steps added to the context.
    public var tokens: Int
    /// The newest step still runs; it is the last of `cells`.
    public var running: Bool

    public init(
        cells: Range<Int>, files: Int, searches: Int, pages: Int, tokens: Int, running: Bool
    ) {
        self.cells = cells
        self.files = files
        self.searches = searches
        self.pages = pages
        self.tokens = tokens
        self.running = running
    }

    /// The group of `steps[range]` (indices into `steps`), the cells numbered from `first`.
    init(steps: [ToolStep?], range: Range<Int>, first: Int, running: Bool) {
        var paths: [String] = []
        var searches = 0
        var pages = 0
        var tokens = 0
        for step in steps[range.lowerBound..<(range.upperBound - (running ? 1 : 0))] {
            guard let step else { continue }
            switch step.verb {
            case "read":
                let path = ToolGroup.stripLines(step.argument)
                if !paths.contains(path) { paths.append(path) }
            case "glob", "grep": searches += 1
            default: pages += 1
            }
            tokens += step.summary?.tokens ?? 0
        }
        self.init(
            cells: (first + range.lowerBound)..<(first + range.upperBound), files: paths.count,
            searches: searches, pages: pages, tokens: tokens, running: running)
    }

    /// What was explored, zero counts left out: `4 files, 2 searches`. It is also the
    /// group row's accessible value.
    public var counts: String {
        let kinds = [
            (files, "file", "files"), (searches, "search", "searches"), (pages, "page", "pages"),
        ]
        return kinds.filter { $0.0 > 0 }.map { "\($0.0) \($0.0 == 1 ? $0.1 : $0.2)" }
            .joined(separator: ", ")
    }

    /// The row's argument: the counts, or while the newest step runs, its title.
    public func argument(newestTitle: String) -> String {
        running ? newestTitle : counts
    }

    /// The row's details: the steps' tokens and, for a local model whose reading speed is
    /// known, the time they take to read (`6.3K tok · 51 s to read`); while the newest step
    /// runs, its number (`step 3`).
    public func details(readTps: Double?) -> String {
        if running { return "step \(cells.count)" }
        guard tokens > 0 else { return "" }
        var s = "\(TranscriptFormat.tokens(tokens)) tok"
        if let tps = readTps, tps > 0 {
            s += " · \(TranscriptFormat.estimate(Double(tokens) / tps)) to read"
        }
        return s
    }

    /// `src/lib.rs:1-150` -> `src/lib.rs`.
    static func stripLines(_ arg: String) -> String {
        guard let colon = arg.lastIndex(of: ":") else { return arg }
        let lines = arg[arg.index(after: colon)...]
        guard !lines.isEmpty, lines.allSatisfy({ $0.isASCII && ($0.isNumber || $0 == "-") })
        else { return arg }
        return String(arg[..<colon])
    }
}

/// One row of the transcript: a cell, a group of read-only steps, or a titled step.
public enum TranscriptRow: Hashable, Sendable, Identifiable {
    case cell(Int)
    case group(ToolGroup)
    case step(TraceStep)

    /// Where step rows' ids start: below every group's.
    static let stepIDs = -(1 << 40)

    /// Stable across updates: a cell's index; for a group minus its first index minus 1;
    /// for a step `stepIDs` minus the cell that names it (`TraceStep.key`).
    public var id: Int {
        switch self {
        case .cell(let index): index
        case .group(let group): -(group.cells.lowerBound + 1)
        case .step(let step): TranscriptRow.stepIDs - step.key
        }
    }

    /// The first cell of the row.
    public var firstIndex: Int {
        switch self {
        case .cell(let index): index
        case .group(let group): group.cells.lowerBound
        case .step(let step):
            if case .note(let note) = step.narration {
                min(note, step.cells.first ?? note)
            } else {
                step.cells.first ?? step.key
            }
        }
    }

    /// The last cell of the row.
    public var lastIndex: Int {
        switch self {
        case .cell(let index): index
        case .group(let group): group.cells.upperBound - 1
        case .step(let step): max(step.cells.last ?? step.key, step.key)
        }
    }

    public var isStep: Bool {
        if case .step = self { true } else { false }
    }
}

public enum TranscriptGrouping {
    /// The transcript's rows. With `.grouped`, a run of two or more tool cells in a row
    /// whose verbs are all `read`, `glob`, `grep` or `fetch`, each finished without error,
    /// is one group; so is such a run whose newest step still runs. A step that fails, is
    /// denied or waits for approval is not folded: it ends the group and gets its own row.
    /// `steps` has one entry per cell (nil for cells that are not tool calls), the first
    /// numbered `first`.
    public static func rows(
        _ steps: [ToolStep?], first: Int = 0, firstPending: PendingView?,
        mode: ToolStepsMode = .grouped
    ) -> [TranscriptRow] {
        rows(steps, first: first, pending: firstPending.map { [$0] } ?? [], mode: mode)
    }

    /// The rows among the requests that wait: a read-only step waits when the first is an
    /// approval.
    public static func rows(
        _ steps: [ToolStep?], first: Int = 0, pending: [PendingView],
        mode: ToolStepsMode = .grouped
    ) -> [TranscriptRow] {
        guard mode == .grouped else { return steps.indices.map { .cell(first + $0) } }
        var rows: [TranscriptRow] = []
        rows.reserveCapacity(steps.count)
        var i = 0
        while i < steps.count {
            var end = i
            while end < steps.count, steps[end]?.folds == true { end += 1 }
            var running = false
            if end > i, end < steps.count, let next = steps[end], next.isReadOnly,
                next.state(pending: pending, call: nil) == .running
            {
                running = true
                end += 1
            }
            if end - i >= 2 {
                rows.append(
                    .group(ToolGroup(steps: steps, range: i..<end, first: first, running: running)))
                i = end
            } else {
                rows.append(.cell(first + i))
                i += 1
            }
        }
        return rows
    }

    /// The rows of wire cells (tests and previews).
    public static func rows(
        cells: [Cell], firstPending: PendingView?, mode: ToolStepsMode = .grouped
    ) -> [TranscriptRow] {
        rows(
            cells.map(ToolStep.init), first: cells.first?.index ?? 0, firstPending: firstPending,
            mode: mode)
    }
}

/// The details of a tool row in a state (5.20): the time so far while it runs, the
/// state's word, else what its summary says. `edit` and `write` show their line counts
/// (`+18 −4`) when their output is a diff.
public enum ToolDetails {
    public static func text(
        _ step: ToolStep, state: ToolCallState, elapsedSecs: Double, output: String = "",
        outputIsCut: Bool = false
    ) -> String {
        switch state {
        case .running where step.isTask:
            let time = TranscriptFormat.elapsed(elapsedSecs)
            return taskStep(output).map { "\($0) · \(time)" } ?? time
        case .running: return TranscriptFormat.elapsed(elapsedSecs)
        case .waiting, .denied, .stopped: return state.word
        case .done where step.isTask, .failed where step.isTask:
            return step.summary.map(taskDetails) ?? ""
        case .done, .failed:
            if state == .done, step.staysClosed, !outputIsCut,
                let counts = diffCounts(output)
            {
                return counts.text
            }
            return step.summary.map(TranscriptFormat.toolDetails) ?? ""
        }
    }

    /// The newest step of a running `task` row: the last line of its output before the
    /// report, which is set off by an empty line. Lines that start with a space say how a
    /// step failed.
    public static func taskStep(_ output: String) -> String? {
        var newest: Substring?
        for line in output.split(separator: "\n", omittingEmptySubsequences: false) {
            if line.trimmingCharacters(in: .whitespaces).isEmpty { break }
            if !line.hasPrefix(" ") { newest = line }
        }
        return newest.map(String.init)
    }

    /// The details of a finished `task` row: what its summary says (`12 steps · 48K
    /// tokens`) and how long it took, without the tokens its report added.
    public static func taskDetails(_ summary: ToolSummary) -> String {
        var parts: [String] = []
        if let detail = summary.detail, !detail.isEmpty { parts.append(detail) }
        if summary.elapsedMs >= 1000 { parts.append(TranscriptFormat.took(summary.elapsedMs)) }
        if summary.spilled != nil { parts.append("capped") }
        if summary.allowedByMode { parts.append(TranscriptFormat.allowedByMode) }
        return parts.joined(separator: " · ")
    }

    /// The lines a diff in a tool's output adds and removes; nil when it has no hunk.
    public static func diffCounts(_ text: String) -> DiffCounts? {
        var counts = DiffCounts(added: 0, removed: 0)
        var hunks = 0
        for line in DiffText.lines(text) {
            switch line.kind {
            case .added: counts.added += 1
            case .removed: counts.removed += 1
            case .hunk: hunks += 1
            case .plain, .context, .note: break
            }
        }
        return hunks > 0 ? counts : nil
    }
}

/// The lines of a tool's output that may hold a unified diff, as `low-view`'s `diff_lines`
/// reads one: inside a hunk, as many lines as its header counts are the hunk's, whatever
/// they start with; everything else is plain text.
public enum DiffText {
    public enum Kind: Hashable, Sendable {
        /// Outside any hunk: the tool's own words, file headers.
        case plain
        /// `@@ -40,8 +40,10 @@`.
        case hunk
        case context
        case added
        case removed
        /// `\ No newline at end of file`.
        case note
    }

    public struct Line: Hashable, Sendable {
        public var kind: Kind
        /// The whole line, marker included.
        public var text: Substring
    }

    public static func lines(_ text: String) -> [Line] {
        var out: [Line] = []
        var oldLeft = 0
        var newLeft = 0
        var inHunk = false
        for line in text.split(separator: "\n", omittingEmptySubsequences: false) {
            if let counts = hunkCounts(line) {
                (oldLeft, newLeft) = counts
                inHunk = true
                out.append(Line(kind: .hunk, text: line))
                continue
            }
            if inHunk, line.hasPrefix("\\") {
                out.append(Line(kind: .note, text: line))
                continue
            }
            if inHunk, oldLeft == 0, newLeft == 0 { inHunk = false }
            guard inHunk else {
                out.append(Line(kind: .plain, text: line))
                continue
            }
            switch line.first {
            case "+":
                newLeft = max(0, newLeft - 1)
                out.append(Line(kind: .added, text: line))
            case "-":
                oldLeft = max(0, oldLeft - 1)
                out.append(Line(kind: .removed, text: line))
            case " ", nil:
                oldLeft = max(0, oldLeft - 1)
                newLeft = max(0, newLeft - 1)
                out.append(Line(kind: .context, text: line))
            default:
                inHunk = false
                out.append(Line(kind: .plain, text: line))
            }
        }
        return out
    }

    /// The old and new line counts of a hunk header `@@ -a[,b] +c[,d] @@`.
    static func hunkCounts(_ line: Substring) -> (old: Int, new: Int)? {
        guard line.hasPrefix("@@ -"), let end = line.range(of: " @@") else { return nil }
        let ranges = line[line.index(line.startIndex, offsetBy: 4)..<end.lowerBound]
        let parts = ranges.split(separator: " ")
        guard parts.count == 2, parts[1].hasPrefix("+") else { return nil }
        func count(_ range: Substring) -> Int? {
            let numbers = range.split(separator: ",")
            guard numbers.allSatisfy({ Int($0) != nil }) else { return nil }
            return numbers.count == 2 ? Int(numbers[1]) : numbers.count == 1 ? 1 : nil
        }
        guard let old = count(parts[0]), let new = count(parts[1].dropFirst()) else { return nil }
        return (old, new)
    }
}

/// The lines a change adds and removes.
public struct DiffCounts: Hashable, Sendable {
    public var added: Int
    public var removed: Int

    public init(added: Int, removed: Int) {
        self.added = added
        self.removed = removed
    }

    /// `+18 −4`; a zero count is left out, unless both are zero (`+0`), as file rows show
    /// counts.
    public var text: String {
        var parts: [String] = []
        if added > 0 || removed == 0 { parts.append("+\(added)") }
        if removed > 0 { parts.append("\u{2212}\(removed)") }
        return parts.joined(separator: " ")
    }
}

// MARK: Titled steps

// The transcript as titled steps (ui-spec 5.20, plan-frontier 3.2), as `low-view`'s
// `group::steps` makes them; `tests/fixtures/ui/steps.json` holds the cases both apps meet.

/// What a step's narration is.
public enum Narration: Hashable, Sendable {
    /// A progress note: the step's line shows its first sentence and the note is not drawn
    /// again; opened, the step shows the whole note above its trace when it says more.
    case note(Int)
    /// Assistant text written before the calls of the same answer: it stays prose, a row
    /// of its own just above the step, whose title is its first sentence.
    case text(Int)

    /// The narrating cell.
    public var cell: Int {
        switch self {
        case .note(let i), .text(let i): i
        }
    }
}

/// How a step's node and line look (5.20, the trace rail).
public enum TraceStepState: String, Hashable, Sendable {
    /// Being worked on: the node filled in `accent`, the step open on its last
    /// `limits.trace_live_rows` trace rows, the meta "live".
    case live
    /// Live, and one of its calls waits for approval (the card is the loud thing).
    case waiting
    /// Finished: a ring, one line, folded.
    case done
    /// Finished, and its last call failed: a cross in `error_quiet`.
    case failed

    public var isLive: Bool { self == .live || self == .waiting }
}

/// A titled step: a narration and the tool calls up to the next narration, with the
/// reasoning among them (`low_view::group::Step`).
public struct TraceStep: Hashable, Sendable {
    public var narration: Narration?
    /// The trace, in order: tool cells and reasoning cells (never the narration).
    public var cells: [Int]
    /// A note's first sentence, else made from the calls (a step narrated by text too); a
    /// sub-agent's its description; at most `limits.step_title_chars` characters.
    public var title: String
    /// The tool calls among `cells`.
    public var actions: Int
    /// What its finished calls and its reasoning took.
    public var elapsedMs: Int
    public var state: TraceStepState
    /// A sub-agent's step: one `task` call, or a batch of adjacent ones.
    public var task: Bool
    /// The sub-agents of a sub-agent step (1 for a single one); 0 for other steps.
    public var agents: Int
    /// A finished sub-agent step's meta, from its nodes: "12 steps · 48K tok · 0:32", "1
    /// done · 1 failed · 1 stopped · 1:12" (4.4).
    public var agentsMeta: String?

    public init(
        narration: Narration?, cells: [Int], title: String, actions: Int, elapsedMs: Int,
        state: TraceStepState, task: Bool = false, agents: Int = 0, agentsMeta: String? = nil
    ) {
        self.narration = narration
        self.cells = cells
        self.title = title
        self.actions = actions
        self.elapsedMs = elapsedMs
        self.state = state
        self.task = task
        self.agents = agents
        self.agentsMeta = agentsMeta
    }

    /// The line's meta as it is spoken: "waiting" while one of its calls waits for the user
    /// (no plan count: the card is the loud thing), "live" while it runs, else "3 actions ·
    /// 0:08", "1 action"; the time left out under a second. `low_view::group::Step::meta`
    /// with no to-do. The line draws nothing for a waiting step (`StepLine.meta`).
    public func meta() -> String {
        if state == .waiting { return "waiting" }
        if state.isLive { return "live" }
        if let agentsMeta { return agentsMeta }
        var s = actions == 1 ? "1 action" : "\(actions) actions"
        if elapsedMs >= 1000 { s += " · " + TranscriptFormat.elapsed(Double(elapsedMs) / 1000) }
        return s
    }

    /// The trace rows a live step shows: its last `limits.trace_live_rows`.
    public var liveRows: ArraySlice<Int> {
        cells.suffix(TranscriptSteps.liveRows)
    }

    /// The cell that names the step for good: its narration, else its first trace cell.
    public var key: Int { narration?.cell ?? cells.first ?? 0 }
}

/// One row of the transcript in the Steps view: a cell drawn as itself, or a step.
public enum StepRow: Hashable, Sendable {
    case cell(Int)
    case step(TraceStep)
}

/// What `TranscriptSteps.steps` reads of a cell.
public struct StepCell: Hashable, Sendable {
    public var kind: CellKind
    /// A note's text, or an assistant message's text (its blocks as plain text).
    public var text: String
    /// A tool's title (`edit src/lexer.rs`).
    public var title: String
    /// A command's label (`bash`'s `description`).
    public var label: String?
    public var streaming: Bool
    /// How long reasoning took.
    public var elapsedMs: Int?
    public var summary: ToolSummary?
    /// A `task` cell: its sub-agent's node's call (the bridge gives each node its cell).
    public var call: String?

    public init(
        kind: CellKind, text: String = "", title: String = "", label: String? = nil,
        streaming: Bool = false, elapsedMs: Int? = nil, summary: ToolSummary? = nil,
        call: String? = nil
    ) {
        self.call = call
        self.kind = kind
        self.text = text
        self.title = title
        self.label = label
        self.streaming = streaming
        self.elapsedMs = elapsedMs
        self.summary = summary
    }
}

public enum TranscriptSteps {
    /// The trace rows a live step shows (`limits.trace_live_rows`; a UI test keeps it equal).
    public static let liveRows = 3
    /// The longest step title (`limits.step_title_chars`).
    public static let titleChars = 80

    /// A narration's first sentence as a step's title: its first line up to the first `.`,
    /// `!` or `?` followed by a space or the end, without backticks and `**`, a closing `.`
    /// or `:` dropped, then cut (`cutTitle`).
    public static func stepTitle(_ text: String) -> String {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let first = trimmed.split(separator: "\n", omittingEmptySubsequences: false).first ?? ""
        let line = first.trimmingCharacters(in: .whitespaces)
            .replacingOccurrences(of: "**", with: "")
            .replacingOccurrences(of: "`", with: "")
        let chars = Array(line)
        var end = chars.count
        for (i, c) in chars.enumerated() where c == "." || c == "!" || c == "?" {
            if i + 1 == chars.count || chars[i + 1].isWhitespace {
                end = i + 1
                break
            }
        }
        var sentence = String(chars[..<end])
        while sentence.last?.isWhitespace == true { sentence.removeLast() }
        if sentence.hasSuffix(".") || sentence.hasSuffix(":") { sentence.removeLast() }
        while sentence.last?.isWhitespace == true { sentence.removeLast() }
        return cutTitle(sentence)
    }

    /// At most `limits.step_title_chars` characters: a longer title is cut at the last
    /// space in its second half, or else at the limit, and ends in `…`.
    public static func cutTitle(_ s: String) -> String {
        let max = Swift.max(titleChars, 2)
        guard s.count > max else { return s }
        var head = String(s.prefix(max - 1))
        if let i = head.lastIndex(where: \.isWhitespace), head[..<i].count > max / 2 {
            head = String(head[..<i])
        }
        while let last = head.last, [",", ";", ":", " "].contains(last) { head.removeLast() }
        return head + "…"
    }

    /// A step's title from its calls, in the order each kind was first done: "Explored 2
    /// files, 1 search", "searched the web" ("searched the web 3 times"), "edited
    /// src/lexer.rs", "ran cargo test" (a command's label when it is the only one), "updated
    /// the plan", "used 2 tools", joined by commas, then cut.
    public static func callsTitle(_ cells: [StepCell], calls: [Int]) -> String {
        enum Part { case explored, searched, edited, ran, used }
        var order: [Part] = []
        var paths: [String] = []
        var searches = 0
        var searched = 0
        var pages = 0
        var edited: [String] = []
        var ran: [StepCell] = []
        var used: [String] = []
        for i in calls {
            let c = cells[i]
            let (verb, arg) = ToolStep.verbAndArgument(c.title)
            let part: Part
            switch verb {
            case "read":
                let path = ToolGroup.stripLines(arg)
                if !paths.contains(path) { paths.append(path) }
                part = .explored
            case "glob", "grep":
                searches += 1
                part = .explored
            case "fetch":
                pages += 1
                part = .explored
            case WebSearchWords.verb:
                searched += 1
                part = .searched
            case "edit", "write":
                if !edited.contains(arg) { edited.append(arg) }
                part = .edited
            case "bash":
                ran.append(c)
                part = .ran
            default:
                let v = verb == "todo" ? "the plan" : verb == "ask" ? "a question" : verb
                if !used.contains(v) { used.append(v) }
                part = .used
            }
            if !order.contains(part) { order.append(part) }
        }
        let explored = ToolGroup(
            cells: 0..<0, files: paths.count, searches: searches, pages: pages, tokens: 0,
            running: false)
        let words: [String] = order.map { part in
            switch part {
            case .explored:
                return "Explored \(explored.counts)"
            case .searched:
                let words = WebSearchWords.searched
                return searched == 1 ? words : "\(words) \(searched) times"
            case .edited:
                return edited.count == 1 ? "Edited \(edited[0])" : "Edited \(edited.count) files"
            case .ran:
                guard ran.count == 1 else { return "Ran \(ran.count) commands" }
                let label = ran[0].label?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                return label.isEmpty
                    ? "Ran \(ToolStep.verbAndArgument(ran[0].title).argument)" : label
            case .used:
                switch used {
                case ["the plan"]: return "Updated the plan"
                case ["a question"]: return "Asked a question"
                case let one where one.count == 1: return "Used \(one[0])"
                default: return "Used \(used.count) tools"
                }
            }
        }
        var title = ""
        for (n, w) in words.enumerated() {
            if n > 0, let first = w.first {
                title += ", " + first.lowercased() + w.dropFirst()
            } else {
                title += w
            }
        }
        return cutTitle(title)
    }

    /// The next cell after `i` that is not reasoning (nor of a kind this app does not
    /// know).
    private static func next(_ cells: [StepCell], after i: Int) -> StepCell? {
        cells[(i + 1)...].first { $0.kind != .thinking && $0.kind != .unknown }
    }

    /// Assistant text narrates when a tool call follows it in the same answer.
    private static func narrates(_ cells: [StepCell], _ i: Int) -> Bool {
        next(cells, after: i)?.kind == .tool
    }

    /// Reasoning belongs to the step of the calls after it: the next cell that is not
    /// reasoning is a tool cell, or there is none yet (it streams).
    private static func reasonsForCalls(_ cells: [StepCell], _ i: Int) -> Bool {
        next(cells, after: i).map { $0.kind == .tool } ?? true
    }

    private struct Gathering {
        var narration: Narration?
        var cells: [Int]
        var task = false
    }

    /// The transcript as steps (Settings › Tool steps › Steps, the default), the rule of
    /// `low_view::group::steps`. Indices are into `cells`.
    public static func steps(_ cells: [StepCell], firstPending: PendingView?, busy: Bool)
        -> [StepRow]
    {
        steps(cells, pending: firstPending.map { [$0] } ?? [], agents: [:], busy: busy)
    }

    /// The steps among the requests that wait, with the sub-agents' nodes by call: adjacent
    /// `task` calls are one step ("3 sub-agents"), titled "Sub-agent · task" when alone; a
    /// row waits when a request names its call (plan-parallel-agents 4.4, 4.7).
    public static func steps(
        _ cells: [StepCell], pending: [PendingView], agents: [String: AgentView], busy: Bool
    ) -> [StepRow] {
        var rows: [StepRow] = []
        var open: Gathering?
        var loose: [Int] = []
        // A note that got no call is a row of its own, with the reasoning it gathered, in
        // cell order; at the end of a busy session it is still a live step.
        func close(end: Bool = false) {
            defer { open = nil }
            guard let g = open else { return }
            let called = g.cells.contains { cells[$0].kind == .tool }
            if case .note(let n) = g.narration, !called, !(end && busy) {
                rows += (g.cells + [n]).sorted().map(StepRow.cell)
            } else if let step = finish(cells, g, pending, agents) {
                rows.append(.step(step))
            }
        }
        func flush() {
            rows += loose.map(StepRow.cell)
            loose.removeAll()
        }
        func take() -> [Int] {
            defer { loose.removeAll() }
            return loose
        }
        for (i, c) in cells.enumerated() {
            switch c.kind {
            case .note:
                close()
                open = Gathering(narration: .note(i), cells: take())
            case .assistant where narrates(cells, i):
                close()
                rows.append(.cell(i))
                open = Gathering(narration: .text(i), cells: take())
            case .thinking:
                // A batch of sub-agents ends at anything but another `task` call.
                if open?.task == true { close() }
                if open != nil, reasonsForCalls(cells, i) {
                    open?.cells.append(i)
                } else {
                    loose.append(i)
                }
            case .tool where ToolStep.verbAndArgument(c.title).verb == ToolStep.task:
                if open?.task == true, let last = open?.cells.last, last == i - 1 {
                    open?.cells.append(i)
                } else {
                    close()
                    open = Gathering(narration: nil, cells: take() + [i], task: true)
                }
            case .tool:
                if open?.task == true { close() }
                if open != nil {
                    open?.cells.append(i)
                } else {
                    open = Gathering(narration: nil, cells: take() + [i])
                }
            case .user, .assistant, .notice, .report, .divider:
                close()
                flush()
                rows.append(.cell(i))
            case .unknown:
                break
            }
        }
        close(end: true)
        flush()
        if busy, case .step(var step) = rows.last, step.state != .waiting {
            step.state = .live
            rows[rows.count - 1] = .step(step)
        }
        return rows
    }

    /// A gathered step with its title, counts and state; nil for text that got no call.
    private static func finish(
        _ cells: [StepCell], _ g: Gathering, _ pending: [PendingView],
        _ agents: [String: AgentView]
    ) -> TraceStep? {
        let calls = g.cells.filter { cells[$0].kind == .tool }
        if calls.isEmpty {
            switch g.narration {
            case .text, nil: return nil
            case .note: break
            }
        }
        let title: String
        if case .note(let n) = g.narration {
            title = stepTitle(cells[n].text)
        } else if case .text = g.narration {
            // The prose above already says its first sentence.
            title = callsTitle(cells, calls: calls)
        } else if g.task, calls.count > 1 {
            title = AgentWordsText.count(calls.count)
        } else if g.task {
            let arg = ToolStep.verbAndArgument(cells[calls[0]].title).argument
            title = cutTitle(arg.isEmpty ? "Sub-agent" : AgentWordsText.title(arg))
        } else {
            title = callsTitle(cells, calls: calls)
        }
        // A batch's sub-agents run at once: its time is the longest of theirs.
        let elapsed =
            g.task
            ? calls.map { cells[$0].summary?.elapsedMs ?? 0 }.max() ?? 0
            : g.cells.reduce(0) { sum, i in
                let c = cells[i]
                return sum + (c.kind == .tool ? (c.summary?.elapsedMs ?? 0) : (c.elapsedMs ?? 0))
            }
        let states = calls.map {
            ToolCallState(
                streaming: cells[$0].streaming, summary: cells[$0].summary, pending: pending,
                call: cells[$0].call,
                requests: cells[$0].call.flatMap { agents[$0]?.pending } ?? [])
        }
        let nodes = g.task ? calls.compactMap { cells[$0].call.flatMap { agents[$0] } } : []
        let allNodes = g.task && nodes.count == calls.count
        let streaming = ([g.narration?.cell].compactMap { $0 } + g.cells).contains {
            cells[$0].streaming
        }
        let state: TraceStepState =
            if states.contains(.waiting) {
                .waiting
            } else if streaming {
                .live
            } else if allNodes {
                nodes.contains { $0.status == .failed } ? .failed : .done
            } else if states.last == .failed {
                .failed
            } else {
                .done
            }
        var meta: String?
        if allNodes {
            meta = AgentWords.stepMeta(nodes)
        } else if g.task, calls.count == 1, let summary = cells[calls[0]].summary {
            // A session from before sub-agents had nodes: its summary's words and time.
            var parts: [String] = []
            if let d = summary.detail, !d.isEmpty { parts.append(d) }
            if summary.elapsedMs >= 1000 {
                parts.append(TranscriptFormat.elapsed(Double(summary.elapsedMs) / 1000))
            }
            meta = parts.isEmpty ? nil : parts.joined(separator: " · ")
        }
        return TraceStep(
            narration: g.narration, cells: g.cells, title: title, actions: calls.count,
            elapsedMs: elapsed, state: state, task: g.task, agents: g.task ? calls.count : 0,
            agentsMeta: meta)
    }
}
