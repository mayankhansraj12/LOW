import Foundation
import LowProtocol

// The sub-agents' words (plan-parallel-agents 4.2 to 4.5, 4.13), as `low_view::agents`
// makes them for egui and the terminal: the header's chip, the status line, a sub-agent's
// rows. `tests/fixtures/ui/agents.json` holds the cases both sides meet
// (`AgentsWordsTests`); the words are `low_view::words`' (`words.json`).

/// The sub-agents' words, as `low_view::words` has them.
public enum AgentWordsText {
    public static let agents = "Agents"
    public static let show = "Show agents"
    public static let empty = "No sub-agents yet"
    public static let emptyLine = "When LOW hands part of a task to sub-agents, they appear here."
    public static let offModel = "Sub-agents are off for this model"
    public static let offModelLine =
        "A model on this computer answers one request at a time, so LOW does not offer it sub-agents."
    public static let off = "Sub-agents are turned off"
    public static let offLine = "Turn them on in Settings › Advanced › Sub-agents."
    public static let queued = "queued"
    public static let queuedLong = "queued · starts when one ends"
    public static let waiting = "waiting for approval"
    public static let retry = "waiting to retry"
    public static let retryLine = "Waiting to retry"
    public static let model = "Waiting for the model"
    public static let thinking = "Thinking"
    public static let writing = "Writing"
    public static let compacting = "Compacting"
    public static let bashTurn = "Waiting for a command to finish"
    public static let stopped = "stopped"
    public static let limitTurn = "stopped with the turn"
    public static let limitUsage = "the plan's usage limit"
    public static let logGone =
        "Its steps are not shown: this sub-agent's log was removed. Its report is in the chat."
    public static let task = "Task"
    public static let report = "Report"
    public static let soFar = "So far"
    public static let inAll = "In all"
    public static let factStatus = "Status"
    public static let factStoppedBy = "Stopped by"
    public static let factSteps = "Steps"
    public static let factInput = "Input tokens"
    public static let factOutput = "Output tokens"
    public static let factCost = "Cost"
    public static let factSubAgent = "Sub-agent"
    public static let factStep = "Step"
    public static let factResult = "Result"
    /// The "Stopped by" fact's words; `{n}` and `{money}` are filled in.
    public static let stoppedBySteps = "the step limit ({n})"
    public static let stoppedByTime = "the time limit ({n} s)"
    public static let stoppedByTokens = "the token limit ({n})"
    public static let stoppedByTurnTokens = "the turn's token limit ({n})"
    public static let stoppedByTurnTime = "the turn's time limit ({n})"
    public static let stoppedByTurnCost = "the turn's cost limit ({money})"
    public static let stoppedByUser = "you"
    public static let stoppedByTurn = "the turn's stop"
    /// The button under a "not offered" empty state.
    public static let openSettings = "Open Settings"
    public static let reviewInChat = "Review in chat"
    public static let stopAgent = "Stop this sub-agent"
    public static let showInChat = "Show in chat"
    public static let openLog = "Open log"
    public static let showInAgents = "Show in Agents"
    public static let copyReport = "Copy report"
    public static let nextRequest = "Next request"
    /// The accessible name of the chip and of the tree.
    public static let subAgents = "Sub-agents"

    /// "1 sub-agent", "3 sub-agents" (`SUB_AGENT_ONE`, `SUB_AGENT_MANY`).
    public static func count(_ n: Int) -> String { n == 1 ? "1 sub-agent" : "\(n) sub-agents" }
    /// "Sub-agent · Find the parser" (`SUB_AGENT_TITLE`).
    public static func title(_ task: String) -> String { "Sub-agent · \(task)" }
    /// "Sub-agent: Find the parser" (`SUB_AGENT_NAME`).
    public static func name(_ task: String) -> String { "Sub-agent: \(task)" }
    /// "1 sub-agent working", "3 sub-agents working" (`AGENTS_WORKING_ONE`, `_MANY`).
    public static func working(_ n: Int) -> String {
        n == 1 ? "1 sub-agent working" : "\(n) sub-agents working"
    }
    /// "Turn 6".
    public static func turn(_ n: Int) -> String { "Turn \(n)" }
    /// "5 sub-agents in 2 turns", "1 sub-agent in 1 turn" (`AGENTS_IN_TURNS`).
    public static func inTurns(_ n: Int, turns m: Int) -> String {
        "\(count(n)) in \(m == 1 ? "1 turn" : "\(m) turns")"
    }
    /// "Show 9 earlier steps", "Show 1 earlier step".
    public static func earlier(_ n: Int) -> String {
        n == 1 ? "Show 1 earlier step" : "Show \(n) earlier steps"
    }
    /// "12 steps · 48K tok", "1 step · 4K tok".
    public static func stepsTok(_ steps: Int, tokens: Int) -> String {
        let tok = AgentFormat.tokens(tokens)
        return steps == 1 ? "1 step · \(tok) tok" : "\(steps) steps · \(tok) tok"
    }
    /// "Needs approval · bash cargo test lexer".
    public static func needsApproval(_ title: String) -> String { "Needs approval · \(title)" }
    /// "Stopped Check the lexer tests." (announced after "Stop this sub-agent").
    public static func stoppedSaid(_ task: String) -> String { "Stopped \(task)." }
    /// "2 of 25".
    public static func nOfM(_ n: String, _ m: String) -> String { "\(n) of \(m)" }
}

/// How the sub-agents' words write numbers and times.
public enum AgentFormat {
    /// "18.2K", "48K", "300K", "1M".
    public static func tokens(_ n: Int) -> String { UsageWords.compact(n) }

    /// "0:42", "15:00".
    public static func clock(ms: Int) -> String {
        TranscriptFormat.elapsed(Double(max(0, ms)) / 1000)
    }

    /// The turn's time limit: "30 min", "2 h", "90 s".
    public static func turnTime(_ secs: Int) -> String {
        if secs > 0, secs % 3600 == 0 { return "\(secs / 3600) h" }
        if secs > 0, secs % 60 == 0 { return "\(secs / 60) min" }
        return "\(secs) s"
    }

    /// "$2.00", "$0.006".
    public static func money(_ usd: Double) -> String { TranscriptFormat.money(usd) }
}

/// How many of a turn's sub-agents are in each state (`low_types::AgentCounts`). Each live
/// sub-agent is in exactly one of `working`, `waiting`, `queued` and `retrying`.
public struct AgentCounts: Codable, Hashable, Sendable {
    /// Running, and waiting for nothing.
    public var working = 0
    /// Waiting for the user.
    public var waiting = 0
    public var queued = 0
    /// Waiting to retry after a rate limit.
    public var retrying = 0
    public var done = 0
    public var failed = 0
    public var stopped = 0

    public init(
        working: Int = 0, waiting: Int = 0, queued: Int = 0, retrying: Int = 0, done: Int = 0,
        failed: Int = 0, stopped: Int = 0
    ) {
        self.working = working
        self.waiting = waiting
        self.queued = queued
        self.retrying = retrying
        self.done = done
        self.failed = failed
        self.stopped = stopped
    }

    /// The counts of some nodes.
    public static func of<S: Sequence>(_ nodes: S) -> AgentCounts where S.Element == AgentView {
        var c = AgentCounts()
        for n in nodes {
            switch n.status {
            case .running where n.phase == .retry: c.retrying += 1
            case .running: c.working += 1
            case .waiting: c.waiting += 1
            case .queued: c.queued += 1
            case .done: c.done += 1
            case .failed: c.failed += 1
            case .stopped: c.stopped += 1
            case .unknown: break
            }
        }
        return c
    }

    /// Working, retrying, waiting or queued.
    public var live: Int { working + retrying + waiting + queued }
    /// Every one the turn started, queued ones included.
    public var total: Int { live + done + failed + stopped }

    /// "3 sub-agents working" (working and retrying): the sidebar's words.
    public var workingWords: String? {
        let n = working + retrying
        return n > 0 ? AgentWordsText.working(n) : nil
    }
}

extension AgentStatus {
    /// Queued, running or waiting.
    public var isLive: Bool { self == .queued || self == .running || self == .waiting }
}

// MARK: - The chip (4.2)

/// The chip's state.
public enum AgentChipTone: String, Hashable, Sendable {
    /// Some are live and nobody waits: `accent`, `ring_dot`.
    case live
    /// At least one waits for the user: `warn`, `diamond_filled`.
    case waiting
    /// All ended well: `quiet`, `check`.
    case done
    /// All ended, at least one failed: `quiet`, `cross`.
    case failed
    /// All ended, none failed, at least one stopped: `quiet`, `dash`.
    case stopped
}

/// The header's chip: "3 sub-agents · 1 waiting".
public struct AgentChip: Hashable, Sendable {
    public var tone: AgentChipTone
    /// "3 sub-agents", "3 sub-agents · 1 waiting".
    public var label: String
    /// The label in a compact window: "3".
    public var compact: String
    /// As spoken: "2 working, 1 waiting for you".
    public var value: String

    public init(tone: AgentChipTone, label: String, compact: String, value: String) {
        self.tone = tone
        self.label = label
        self.compact = compact
        self.value = value
    }
}

// MARK: - A sub-agent's rows (4.3, 4.4)

/// A row's still glyph.
public enum AgentGlyph: String, Hashable, Sendable {
    /// `clock`, `text_muted`.
    case queued
    /// `ring_dot`, `accent`; the Mac app turns the spinner in its place unless the user
    /// asked for reduced motion.
    case running
    /// `diamond_filled`, `warning`.
    case waiting
    /// `check`, `success_quiet`.
    case done
    /// `cross`, `error_quiet`.
    case failed
    /// `dash`, `text_muted`: stopped, denied.
    case stopped
    /// `spinner`, `accent`: a running step, a running sub-agent's transcript line. It
    /// turns unless the user asked for reduced motion.
    case spinner
}

/// What a sub-agent's rows say (`low_view::agents::NodeWords`).
public struct AgentNodeWords: Hashable, Sendable {
    /// The tree's glyph (a transcript line draws `.spinner` for `.running`).
    public var glyph: AgentGlyph
    /// The task.
    public var title: String
    /// The tree row's second line: "grep Token:: src · 18.2K tok".
    public var doing: String
    /// At the right of the tree row: "0:42"; empty while it has not started.
    public var time: String
    /// The transcript line's details: "grep Token:: src · 0:42".
    public var rowDetails: String
    /// As spoken: "waiting for approval, 12.4K tokens, 0:40".
    public var value: String
}

public enum AgentWords {
    /// The chip for the running turn's sub-agents; `nil` when no turn runs or it has none.
    public static func chip(_ c: AgentCounts, busy: Bool) -> AgentChip? {
        let total = c.total
        guard busy, total > 0 else { return nil }
        let tone: AgentChipTone
        var label = AgentWordsText.count(total)
        if c.waiting > 0 {
            tone = .waiting
            label += " · \(c.waiting) waiting"
        } else if c.live > 0 {
            tone = .live
        } else if c.failed > 0 {
            tone = .failed
            label += " · \(c.failed) failed"
        } else if c.stopped > 0 {
            tone = .stopped
            label += " · \(c.stopped) stopped"
        } else {
            tone = .done
        }
        let parts: [(Int, String)] = [
            (c.working, "working"), (c.waiting, "waiting for you"), (c.queued, "queued"),
            (c.retrying, "waiting to retry"), (c.done, "done"), (c.failed, "failed"),
            (c.stopped, "stopped"),
        ]
        let value = parts.filter { $0.0 > 0 }.map { "\($0.0) \($0.1)" }.joined(separator: ", ")
        return AgentChip(tone: tone, label: label, compact: "\(total)", value: value)
    }

    /// The status line's words while the turn's sub-agents are live (4.5): the text and what
    /// follows it, without the separator before it or the time after it. `step` is the
    /// newest step of the one working. `nil` when none works, retries or waits.
    public static func status(_ c: AgentCounts, step: String?) -> (text: String, detail: String)? {
        guard c.working > 0 || c.retrying > 0 || c.waiting > 0 else { return nil }
        let text: String
        var inText: Set<String> = []
        if c.working > 0 {
            text = AgentWordsText.working(c.working)
        } else if c.retrying > 0 {
            text =
                c.retrying == 1
                ? "1 sub-agent waiting to retry" : "\(c.retrying) sub-agents waiting to retry"
            inText.insert("retry")
        } else if c.waiting == 1 && c.live == 1 {
            return ("Waiting for your approval", "")
        } else {
            text =
                c.waiting == 1
                ? "1 sub-agent waiting for you" : "\(c.waiting) sub-agents waiting for you"
            inText.insert("waiting")
        }
        if c.working == 1 && c.live == 1 {
            return (text, step ?? "")
        }
        var parts: [String] = []
        if c.waiting > 0 && !inText.contains("waiting") {
            parts.append("\(c.waiting) waiting for you")
        }
        if c.queued > 0 { parts.append("\(c.queued) queued") }
        if c.retrying > 0 && !inText.contains("retry") {
            parts.append("\(c.retrying) waiting to retry")
        }
        return (text, parts.joined(separator: " · "))
    }

    /// Why a sub-agent stopped, in the words of its row: "step limit of 25", "the turn's
    /// token limit of 1M"; `nil` for the user and the turn, which have words of their own.
    public static func limit(_ limit: AgentLimit) -> String? {
        switch limit {
        case .steps(let n): "step limit of \(n)"
        case .time(let n): "time limit of \(n) s"
        case .tokens(let n): "token limit of \(AgentFormat.tokens(n))"
        case .turnTokens(let n): "the turn's token limit of \(AgentFormat.tokens(n))"
        case .turnTime(let n): "the turn's time limit of \(AgentFormat.turnTime(n))"
        case .turnCost(let usd): "the turn's cost limit of \(AgentFormat.money(usd))"
        case .usageLimit: AgentWordsText.limitUsage
        case .tooMany(let n): "more than \(n) in one step"
        case .user, .turn, .unknown: nil
        }
    }

    /// The "Stopped by" fact: "the step limit (25)", "you", "the turn's stop".
    public static func stoppedBy(_ limit: AgentLimit) -> String {
        func fill(_ template: String, _ n: String) -> String {
            template.replacingOccurrences(of: "{n}", with: n)
        }
        return switch limit {
        case .steps(let n): fill(AgentWordsText.stoppedBySteps, "\(n)")
        case .time(let n): fill(AgentWordsText.stoppedByTime, "\(n)")
        case .tokens(let n): fill(AgentWordsText.stoppedByTokens, AgentFormat.tokens(n))
        case .turnTokens(let n): fill(AgentWordsText.stoppedByTurnTokens, AgentFormat.tokens(n))
        case .turnTime(let n): fill(AgentWordsText.stoppedByTurnTime, AgentFormat.turnTime(n))
        case .turnCost(let usd):
            AgentWordsText.stoppedByTurnCost.replacingOccurrences(
                of: "{money}", with: AgentFormat.money(usd))
        case .user: AgentWordsText.stoppedByUser
        case .turn: AgentWordsText.stoppedByTurn
        case .usageLimit: AgentWordsText.limitUsage
        case .tooMany(let n): "more than \(n) in one step"
        case .unknown(let what): what
        }
    }

    /// The glyph of a sub-agent in the tree.
    public static func glyph(_ status: AgentStatus) -> AgentGlyph {
        switch status {
        case .queued: .queued
        case .running: .running
        case .waiting: .waiting
        case .done: .done
        case .failed: .failed
        case .stopped, .unknown: .stopped
        }
    }

    /// The glyph of a sub-agent's step.
    public static func glyph(_ state: AgentStepState) -> AgentGlyph {
        switch state {
        case .running: .spinner
        case .waiting: .waiting
        case .done: .done
        case .failed: .failed
        case .denied, .stopped, .unknown: .stopped
        }
    }

    /// What a running sub-agent does, by its phase: its newest step, "Thinking", "Waiting
    /// for the model".
    static func phaseWords(_ node: AgentView) -> String {
        switch node.phase {
        case .tool?: node.step ?? AgentWordsText.model
        case .thinking?: AgentWordsText.thinking
        case .writing?: AgentWordsText.writing
        case .compacting?: AgentWordsText.compacting
        case .turn?: AgentWordsText.bashTurn
        case .retry?: AgentWordsText.retryLine
        case .model?, .unknown?, nil: AgentWordsText.model
        }
    }

    /// The time it has run, at `nowMs`: from its start to its end, or to now while live;
    /// `nil` before it started.
    public static func runMs(_ node: AgentView, nowMs: Int) -> Int? {
        guard let started = node.startedMs else { return nil }
        return max(0, (node.endedMs ?? nowMs) - started)
    }

    /// A stopped or failed sub-agent's words: "stopped · step limit of 25", "not started ·
    /// more than 16 in one step", "failed · the provider limited requests".
    static func ended(_ node: AgentView) -> String {
        if node.status == .failed {
            let why = firstLine(node.error ?? "")
            return why.isEmpty ? "failed" : "failed · \(why)"
        }
        switch node.limit {
        case .user?, nil, .unknown?: return AgentWordsText.stopped
        case .turn?: return AgentWordsText.limitTurn
        case let limit?:
            let why = AgentWords.limit(limit) ?? ""
            return node.startedMs == nil ? "not started · \(why)" : "stopped · \(why)"
        }
    }

    /// The first line of an error.
    static func firstLine(_ s: String) -> String {
        String(s.split(separator: "\n", maxSplits: 1, omittingEmptySubsequences: true).first ?? "")
            .trimmingCharacters(in: .whitespaces)
    }

    /// A sub-agent's words at `nowMs` (Unix ms), as `low_view::agents::node_words`.
    public static func node(_ node: AgentView, nowMs: Int) -> AgentNodeWords {
        let run = runMs(node, nowMs: nowMs)
        let time = run.map { AgentFormat.clock(ms: $0) } ?? ""
        let tok = AgentFormat.tokens(node.tokensIn)
        let doing: String
        let details: String
        var spoken: [String]
        switch node.status {
        case .queued:
            doing = AgentWordsText.queuedLong
            details = AgentWordsText.queued
            spoken = [AgentWordsText.queued]
        case .running where node.phase == .retry:
            let left = node.retryAtMs.map { AgentFormat.clock(ms: $0 - nowMs) }
            doing = [AgentWordsText.retryLine, left].compactMap { $0 }.joined(separator: " · ")
            details = [AgentWordsText.retry, left].compactMap { $0 }.joined(separator: " · ")
            spoken = [AgentWordsText.retry, "\(tok) tokens"]
        case .running, .unknown:
            let what = phaseWords(node)
            doing = "\(what) · \(tok) tok"
            details = time.isEmpty ? what : "\(what) · \(time)"
            spoken = [what, "\(tok) tokens"]
        case .waiting:
            doing = AgentWordsText.waiting
            details = AgentWordsText.waiting
            spoken = [AgentWordsText.waiting, "\(tok) tokens"]
        case .done:
            doing = AgentWordsText.stepsTok(node.steps, tokens: node.tokensIn)
            details = [doing, run.map { TranscriptFormat.took($0) }].compactMap { $0 }
                .joined(separator: " · ")
            let steps = node.steps == 1 ? "1 step" : "\(node.steps) steps"
            spoken = ["done", steps, "\(tok) tokens"]
        case .failed, .stopped:
            doing = ended(node)
            details = doing
            spoken = [doing.replacingOccurrences(of: " · ", with: ", ")]
        }
        if !time.isEmpty { spoken.append(time) }
        return AgentNodeWords(
            glyph: glyph(node.status), title: node.title, doing: doing, time: time,
            rowDetails: details, value: spoken.joined(separator: ", "))
    }

    /// A finished sub-agent step's meta in the transcript (4.4): "12 steps · 48K tok ·
    /// 0:32"; "failed · 0:48"; "stopped · step limit of 25 · 1:12"; for a batch, its steps
    /// and tokens together and its own wall time, or with failures and stops "1 done · 1
    /// failed · 1 stopped · 1:12". `nil` while one is live or without nodes.
    public static func stepMeta(_ nodes: [AgentView]) -> String? {
        guard !nodes.isEmpty, !nodes.contains(where: { $0.status.isLive }) else { return nil }
        let starts = nodes.compactMap(\.startedMs)
        let ends = nodes.compactMap { $0.endedMs ?? $0.startedMs }
        let wall: String? =
            if let s = starts.min(), let e = ends.max() {
                AgentFormat.clock(ms: e - s)
            } else {
                nil
            }
        let c = AgentCounts.of(nodes)
        var head: String
        if nodes.count == 1, let n = nodes.first {
            switch n.status {
            case .failed: head = "failed"
            case .stopped:
                if case .user? = n.limit {
                    head = AgentWordsText.stopped
                } else {
                    head = ended(n).replacingOccurrences(of: "not started", with: "stopped")
                }
            default: head = AgentWordsText.stepsTok(n.steps, tokens: n.tokensIn)
            }
        } else if c.failed > 0 || c.stopped > 0 {
            head = [(c.done, "done"), (c.failed, "failed"), (c.stopped, "stopped")]
                .filter { $0.0 > 0 }.map { "\($0.0) \($0.1)" }.joined(separator: " · ")
        } else {
            head = AgentWordsText.stepsTok(
                nodes.reduce(0) { $0 + $1.steps }, tokens: nodes.reduce(0) { $0 + $1.tokensIn })
        }
        if let wall { head += " · \(wall)" }
        return head
    }

    /// A finished `task` cell's report: its output after the steps, which an empty line sets
    /// off, without the `sub-agent log: <path>` line that ends it (`group::task_report`). A
    /// cell read back from the session's log (resumed) holds the result alone, all report.
    public static func report(_ text: String, streaming: Bool = false) -> String? {
        let streamed = text.contains("\nsub-agent log: ") || text.hasPrefix("sub-agent log: ")
        var rest: Substring
        if text.hasPrefix("\n") {
            // A sub-agent that took no step starts with the empty line.
            rest = text.dropFirst()
        } else if !streamed && !streaming {
            rest = text[...]
        } else {
            guard let split = text.range(of: "\n\n") else { return nil }
            rest = text[split.upperBound...]
        }
        if let log = rest.range(of: "\nsub-agent log: ", options: .backwards) {
            rest = rest[..<log.lowerBound]
        } else if rest.hasPrefix("sub-agent log: ") {
            rest = ""
        }
        let report = rest.trimmingCharacters(in: .whitespacesAndNewlines)
        return report.isEmpty ? nil : report
    }
}
