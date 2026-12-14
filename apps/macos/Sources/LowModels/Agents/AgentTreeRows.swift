import Foundation
import LowProtocol

// The Agents tab's tree and detail (plan-parallel-agents 4.3), as `low_view::agents::tree`
// and `detail` make them. A row's key says what it is: `turn/6` a turn, `agent/<call>` a
// sub-agent (the parent's `task` call), `step/<call>/<step id>` one of its steps,
// `earlier/<call>` the row that shows its earlier steps; `procs` the background commands'
// section and `proc/b1` one of them (`ProcessWords.rows`, above the turns).

/// Where a sub-agent's steps come from.
public enum AgentTrace: Hashable, Sendable {
    /// It runs: its steps arrive as it takes them.
    case live
    /// Its steps were read (`session.agent`).
    case loaded
    /// It ended before this app saw its steps, and nobody asked for them yet.
    case notAsked
    /// `session.agent` is on its way.
    case asked
    /// Its log is gone.
    case missing
}

/// One sub-agent: its node, the steps known of it, and where they come from.
public struct AgentEntry: Hashable, Sendable, Identifiable {
    public var node: AgentView
    /// Its steps, oldest first.
    public var steps: [AgentStep] = []
    /// Steps before the first of `steps` that this app does not have.
    public var earlier = 0
    public var trace: AgentTrace
    /// The task's prompt, once `session.agent` said it.
    public var prompt: String?

    public var id: String { node.call }

    public init(_ node: AgentView) {
        self.node = node
        trace = node.status.isLive ? .live : .notAsked
    }

    /// Its steps can be shown: it has some here, or they can be read.
    public var hasSteps: Bool {
        !steps.isEmpty || earlier > 0
            || (!node.status.isLive && node.actions > 0 && (trace == .notAsked || trace == .asked))
    }
}

/// What a row of the Agents tab is.
public enum AgentRowKind: String, Hashable, Sendable {
    case turn
    case agent
    case step
    /// "Show 9 earlier steps".
    case earlier
    /// The "Background commands" section's title row (`ProcessWords.rows`), before the
    /// turns.
    case section
    /// A background command's row (`proc/b1`).
    case process
}

/// One row of the Agents tab's tree (`low_view::agents::TreeRow`).
public struct AgentTreeRow: Hashable, Sendable, Identifiable {
    /// `turn/6`, `agent/<call>`, `step/<call>/<id>`, `earlier/<call>`.
    public var key: String
    public var kind: AgentRowKind
    /// 0 a turn, 1 a sub-agent, 2 a step.
    public var depth: Int
    public var glyph: AgentGlyph?
    /// "Turn 6", the task, a step's title, "Show 9 earlier steps".
    public var title: String
    /// A sub-agent's second line; a step's details.
    public var doing: String
    /// At the right: a turn's "0:42" or "3 sub-agents · 1:12", a sub-agent's time.
    public var meta: String
    /// `nil`: it has nothing to open.
    public var open: Bool?
    /// The last of its siblings: its elbow is `└`.
    public var last: Bool
    /// For each level between the turn and the row, whether the line of the ancestor there
    /// goes on down past this row.
    public var rails: [Bool]
    /// The sub-agent's call, on its row and its steps' rows.
    public var call: String?
    /// The step's id, on a step's row.
    public var step: String?
    /// The accessible name: "Turn 6", "Sub-agent: Check the lexer tests", a step's title.
    public var name: String
    /// The accessible value: "3 sub-agents, 0:42"; a sub-agent's spoken words.
    public var value: String
    /// The background command's id (`b1`), on its row.
    public var proc: String?

    public var id: String { key }
}

/// The rows the user opened or closed, by key. A row not in it has its default: the
/// newest turn with sub-agents open, every other row closed.
public struct AgentOpenRows: Hashable, Sendable {
    public private(set) var keys: [String: Bool] = [:]

    public init(_ keys: [String: Bool] = [:]) { self.keys = keys }

    public func get(_ key: String) -> Bool? { keys[key] }
    public mutating func set(_ key: String, _ open: Bool) { keys[key] = open }
    public func isOpen(_ key: String, default value: Bool) -> Bool { keys[key] ?? value }
}

/// The detail of the selected row (4.3).
public struct AgentDetailWords: Hashable, Sendable {
    public var glyph: AgentGlyph
    /// The task, or a step's title.
    public var title: String
    /// The accessible name of the detail group: "Sub-agent: …", or the step's title.
    public var name: String
    /// It waits: the request and the strip's words, "Needs approval · bash cargo test".
    public var needs: Needs?
    /// The prompt.
    public var task: String?
    /// The report, once it ended.
    public var report: String?
    /// A step's result, in a sentence: "23 matches."
    public var result: String?
    /// "So far" while live, "In all" after.
    public var factsHead: String
    /// (label, value): "Status", "Working · 0:42"; "Steps", "2 of 25".
    public var facts: [Fact]
    /// "Failed: " and the error's first lines.
    public var failure: String?
    /// A sentence in place of the steps: its log is gone.
    public var notice: String?
    /// "Stop this sub-agent" is offered.
    public var canStop: Bool
    /// Its log, for "Open log".
    public var log: String?
    /// The sub-agent's call.
    public var call: String
    /// A step's id, when the detail is a step's.
    public var step: String?

    public struct Fact: Hashable, Sendable {
        public var label: String
        public var value: String

        public init(label: String, value: String) {
            self.label = label
            self.value = value
        }
    }

    /// The request a sub-agent waits on, and the waiting strip's words.
    public struct Needs: Hashable, Sendable {
        public var request: RequestID
        public var words: String

        public init(request: RequestID, words: String) {
            self.request = request
            self.words = words
        }
    }
}

/// How the tree's keys move (4.12): ↑ ↓, → opens or goes to the first child, ← closes or
/// goes to the parent, Home, End.
public enum AgentTreeMove: Hashable, Sendable {
    case up
    case down
    case left
    case right
    case home
    case end
}

public enum AgentTreeRows {
    /// Steps shown before "Show n earlier steps" (`limits.agent_steps_shown`).
    public static let stepsShown = 8
    /// Task lines before "Show all" (`limits.agent_task_lines`).
    public static let taskLines = 6
    /// Report lines before "Show all" (`limits.agent_report_lines`).
    public static let reportLines = 12

    /// The key of a turn's row, a sub-agent's, a step's, the earlier steps' row.
    public static func turnKey(_ turn: Int) -> String { "turn/\(turn)" }
    public static func agentKey(_ call: String) -> String { "agent/\(call)" }
    public static func stepKey(_ call: String, _ step: String) -> String { "step/\(call)/\(step)" }
    public static func earlierKey(_ call: String) -> String { "earlier/\(call)" }

    /// The sub-agent's call a key names (of its row, a step's or the earlier row).
    public static func call(of key: String) -> String? {
        let parts = key.split(separator: "/", maxSplits: 2, omittingEmptySubsequences: false)
        guard parts.count >= 2, ["agent", "step", "earlier"].contains(parts[0]) else {
            return nil
        }
        return String(parts[1])
    }

    /// The turns with sub-agents, newest first, each with its sub-agents in order.
    static func turns(_ entries: [AgentEntry]) -> [(turn: Int, entries: [AgentEntry])] {
        var order: [Int] = []
        var by: [Int: [AgentEntry]] = [:]
        for e in entries {
            if by[e.node.turn] == nil { order.append(e.node.turn) }
            by[e.node.turn, default: []].append(e)
        }
        return order.sorted(by: >).map { ($0, by[$0] ?? []) }
    }

    /// A turn row's meta: live, the batch's time "0:42"; ended, "3 sub-agents · 1:12".
    static func turnMeta(_ nodes: [AgentView], nowMs: Int) -> (meta: String, value: String) {
        let live = nodes.contains { $0.status.isLive }
        let start = nodes.compactMap(\.startedMs).min()
        let count = AgentWordsText.count(nodes.count)
        if live {
            let time = start.map { AgentFormat.clock(ms: nowMs - $0) } ?? ""
            return (time, [count, time].filter { !$0.isEmpty }.joined(separator: ", "))
        }
        let end = nodes.compactMap { $0.endedMs ?? $0.startedMs }.max()
        guard let start, let end else { return (count, count) }
        let time = AgentFormat.clock(ms: end - start)
        return ("\(count) · \(time)", "\(count), \(time)")
    }

    /// The tree's rows at `nowMs`: the turns with sub-agents, newest first; each open turn's
    /// sub-agents in order; each open sub-agent's steps (its newest `stepsShown`, after an
    /// "earlier" row when it has more, unless that row was opened).
    public static func rows(_ entries: [AgentEntry], open: AgentOpenRows, nowMs: Int)
        -> [AgentTreeRow]
    {
        var rows: [AgentTreeRow] = []
        let turns = turns(entries)
        let newest = turns.first?.turn
        for (t, turn) in turns.enumerated() {
            let key = turnKey(turn.turn)
            let isOpen = open.isOpen(key, default: turn.turn == newest)
            let (meta, value) = turnMeta(turn.entries.map(\.node), nowMs: nowMs)
            rows.append(
                AgentTreeRow(
                    key: key, kind: .turn, depth: 0, glyph: nil,
                    title: AgentWordsText.turn(turn.turn),
                    doing: "", meta: meta, open: isOpen, last: t == turns.count - 1, rails: [],
                    call: nil, step: nil, name: AgentWordsText.turn(turn.turn), value: value))
            guard isOpen else { continue }
            for (i, e) in turn.entries.enumerated() {
                let call = e.node.call
                let lastAgent = i == turn.entries.count - 1
                let words = AgentWords.node(e.node, nowMs: nowMs)
                let agentKey = agentKey(call)
                let agentOpen: Bool? =
                    e.hasSteps ? open.isOpen(agentKey, default: false) : nil
                rows.append(
                    AgentTreeRow(
                        key: agentKey, kind: .agent, depth: 1, glyph: words.glyph,
                        title: e.node.title, doing: words.doing, meta: words.time,
                        open: agentOpen, last: lastAgent, rails: [], call: call, step: nil,
                        name: AgentWordsText.name(e.node.title), value: words.value))
                guard agentOpen == true else { continue }
                let all = open.isOpen(earlierKey(call), default: false)
                let shown = all ? e.steps[...] : e.steps.suffix(stepsShown)
                let hidden = e.earlier + (e.steps.count - shown.count)
                if hidden > 0 {
                    let title = AgentWordsText.earlier(hidden)
                    rows.append(
                        AgentTreeRow(
                            key: earlierKey(call), kind: .earlier, depth: 2, glyph: nil,
                            title: title, doing: "", meta: "", open: nil, last: shown.isEmpty,
                            rails: [!lastAgent], call: call, step: nil, name: title, value: ""))
                }
                for (j, s) in shown.enumerated() {
                    let doing = stepDoing(s)
                    rows.append(
                        AgentTreeRow(
                            key: stepKey(call, s.id), kind: .step, depth: 2,
                            glyph: AgentWords.glyph(s.state), title: s.title, doing: doing,
                            meta: "", open: nil, last: j == shown.count - 1, rails: [!lastAgent],
                            call: call, step: s.id, name: s.title, value: doing))
                }
            }
        }
        return rows
    }

    /// A step's details: its detail, or "waiting for approval" while it waits.
    static func stepDoing(_ s: AgentStep) -> String {
        if let d = s.detail, !d.isEmpty { return d }
        return s.state == .waiting ? AgentWordsText.waiting : ""
    }

    /// The row a key moves to from `key` (4.12); `nil` when it stays. `→` on a closed row
    /// and `←` on an open one change what is open instead: `toggle` says which.
    public static func move(
        _ move: AgentTreeMove, from key: String?, in rows: [AgentTreeRow]
    ) -> (select: String?, toggle: String?) {
        guard !rows.isEmpty else { return (nil, nil) }
        guard let key, let at = rows.firstIndex(where: { $0.key == key }) else {
            return (move == .end || move == .up ? rows.last?.key : rows.first?.key, nil)
        }
        let row = rows[at]
        switch move {
        case .up: return (at > 0 ? rows[at - 1].key : nil, nil)
        case .down: return (at + 1 < rows.count ? rows[at + 1].key : nil, nil)
        case .home: return (rows.first?.key, nil)
        case .end: return (rows.last?.key, nil)
        case .right:
            switch row.open {
            case false?: return (nil, row.key)
            case true?:
                let child = at + 1 < rows.count && rows[at + 1].depth > row.depth
                return (child ? rows[at + 1].key : nil, nil)
            case nil: return (nil, nil)
            }
        case .left:
            if row.open == true { return (nil, row.key) }
            let parent = rows[..<at].lastIndex { $0.depth < row.depth }
            return (parent.map { rows[$0].key }, nil)
        }
    }

    /// The detail of the row `key` at `nowMs`; `nil` for a turn, the earlier row, or a key
    /// that is no row. `pending` gives the strip's request; `report` the task cell's text;
    /// `billing` the cost's words when it has no price.
    public static func detail(
        _ key: String, entries: [AgentEntry], pending: [PendingView], report: String?,
        billing: Billing?, nowMs: Int
    ) -> AgentDetailWords? {
        guard let call = call(of: key), let e = entries.first(where: { $0.node.call == call })
        else { return nil }
        let n = e.node
        let live = n.status.isLive
        let approval: PendingView.Approval? = pending.lazy.compactMap { p in
            if case .approval(let a) = p, a.call == call || n.pending.contains(a.id) {
                return a
            }
            return nil
        }.first
        if key.hasPrefix("step/") {
            let id = String(key.dropFirst("step/\(call)/".count))
            guard let at = e.steps.firstIndex(where: { $0.id == id }) else { return nil }
            let s = e.steps[at]
            var place = AgentWordsText.nOfM("\(e.earlier + at + 1)", "\(e.earlier + e.steps.count)")
            if let ms = s.elapsedMs { place += " · " + TranscriptFormat.took(ms) }
            var result: String?
            if let d = s.detail, !d.isEmpty {
                let sentence = d.prefix(1).uppercased() + d.dropFirst()
                result = sentence.hasSuffix(".") ? sentence : sentence + "."
                if s.state == .failed { result! += " The sub-agent went on." }
            }
            return AgentDetailWords(
                glyph: AgentWords.glyph(s.state), title: s.title, name: s.title,
                needs: s.state == .waiting
                    ? approval.map {
                        .init(request: $0.id, words: AgentWordsText.needsApproval($0.title))
                    } : nil,
                task: nil, report: nil, result: result, factsHead: "",
                facts: [
                    .init(label: AgentWordsText.factSubAgent, value: n.title),
                    .init(label: AgentWordsText.factStep, value: place),
                ],
                failure: nil, notice: nil, canStop: live, log: e.trace == .missing ? nil : n.log,
                call: call, step: id)
        }
        let run = AgentWords.runMs(n, nowMs: nowMs)
        let time = run.map { AgentFormat.clock(ms: $0) }
        func with(_ word: String) -> String {
            [word, time].compactMap { $0 }.joined(separator: " · ")
        }
        let status: String
        switch n.status {
        case .queued: status = "Queued"
        case .running where n.phase == .retry:
            status =
                AgentWordsText.retryLine
                + (n.retryAtMs.map { " · " + AgentFormat.clock(ms: $0 - nowMs) } ?? "")
        case .running, .unknown: status = with("Working")
        case .waiting:
            let since = e.steps.last { $0.state == .waiting }?.atMs ?? n.startedMs
            status =
                "Waiting for your approval"
                + (since.map { " · " + StatusFormat.waited(Double(nowMs - $0) / 1000) } ?? "")
        case .done: status = with("Done")
        case .failed: status = with("Failed")
        case .stopped: status = n.startedMs == nil ? "Not started" : with("Stopped")
        }
        var facts: [AgentDetailWords.Fact] = [
            .init(label: AgentWordsText.factStatus, value: status)
        ]
        if n.status == .stopped, let limit = n.limit {
            facts.append(
                .init(label: AgentWordsText.factStoppedBy, value: AgentWords.stoppedBy(limit)))
        }
        facts.append(
            .init(
                label: AgentWordsText.factSteps,
                value: n.maxSteps.map { AgentWordsText.nOfM("\(n.steps)", "\($0)") } ?? "\(n.steps)"
            ))
        let tokensIn = AgentFormat.tokens(n.tokensIn)
        facts.append(
            .init(
                label: AgentWordsText.factInput,
                value: n.maxTokens.map { AgentWordsText.nOfM(tokensIn, AgentFormat.tokens($0)) }
                    ?? tokensIn))
        facts.append(
            .init(label: AgentWordsText.factOutput, value: AgentFormat.tokens(n.tokensOut)))
        let cost: String
        switch (billing, n.costUsd) {
        case (.plan?, _): cost = UsageWords.planShort
        case (.local?, _): cost = "—"
        case (_, let usd?): cost = TranscriptFormat.money(usd) + (n.unpriced ? " +" : "")
        default: cost = "no price"
        }
        facts.append(.init(label: AgentWordsText.factCost, value: cost))
        let failure =
            n.status == .failed
            ? "Failed: " + ((n.error ?? "").isEmpty ? "the sub-agent failed" : n.error!) : nil
        return AgentDetailWords(
            glyph: AgentWords.glyph(n.status), title: n.title, name: AgentWordsText.name(n.title),
            needs: approval.map {
                .init(request: $0.id, words: AgentWordsText.needsApproval($0.title))
            },
            task: e.prompt, report: live ? nil : report, result: nil,
            factsHead: live ? AgentWordsText.soFar : AgentWordsText.inAll, facts: facts,
            failure: failure, notice: e.trace == .missing ? AgentWordsText.logGone : nil,
            canStop: live, log: e.trace == .missing ? nil : n.log, call: call, step: nil)
    }
}
