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
    /// The still spinner; the time so far.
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
        if streaming {
            if case .approval = firstPending {
                self = .waiting
            } else {
                self = .running
            }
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

/// One row of the transcript: a cell, or a group of read-only steps.
public enum TranscriptRow: Hashable, Sendable, Identifiable {
    case cell(Int)
    case group(ToolGroup)

    /// Stable across updates: a cell's index, or for a group minus its first index minus 1.
    public var id: Int {
        switch self {
        case .cell(let index): index
        case .group(let group): -(group.cells.lowerBound + 1)
        }
    }

    /// The first cell of the row.
    public var firstIndex: Int {
        switch self {
        case .cell(let index): index
        case .group(let group): group.cells.lowerBound
        }
    }

    /// The last cell of the row.
    public var lastIndex: Int {
        switch self {
        case .cell(let index): index
        case .group(let group): group.cells.upperBound - 1
        }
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
        guard mode == .grouped else { return steps.indices.map { .cell(first + $0) } }
        var rows: [TranscriptRow] = []
        rows.reserveCapacity(steps.count)
        var i = 0
        while i < steps.count {
            var end = i
            while end < steps.count, steps[end]?.folds == true { end += 1 }
            var running = false
            if end > i, end < steps.count, let next = steps[end], next.isReadOnly,
                next.state(firstPending) == .running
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
