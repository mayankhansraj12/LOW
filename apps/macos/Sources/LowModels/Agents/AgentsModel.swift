import Foundation
import LowClient
import LowProtocol
import Observation

/// A session's sub-agents as the bridge sends them (9.10): every node in the order the host
/// first told of each, put by `call`, and dropped by a `truncate` at or before its cell.
/// The parts that draw from the nodes (the transcript, the Agents tab) each keep one.
public struct AgentNodes: Hashable, Sendable {
    public private(set) var all: [AgentView] = []
    private var index: [String: Int] = [:]

    public init(_ nodes: [AgentView] = []) { reset(nodes) }

    public mutating func reset(_ nodes: [AgentView]) {
        all = []
        index = [:]
        for n in nodes { put(n) }
    }

    /// A node's newest state: it replaces the one with the same call, or is added.
    public mutating func put(_ node: AgentView) {
        if let i = index[node.call] {
            all[i] = node
        } else {
            index[node.call] = all.count
            all.append(node)
        }
    }

    /// Drop the nodes whose `task` cell is at or past `cell` (a rewind).
    public mutating func truncate(_ cell: Int) {
        let kept = all.filter { ($0.cell ?? -1) < cell }
        if kept.count != all.count { reset(kept) }
    }

    /// Fold an update in; whether anything changed.
    @discardableResult
    public mutating func apply(_ update: SessionUpdate) -> Bool {
        let before = all
        if let cut = update.truncate { truncate(cut) }
        for n in update.agents ?? [] { put(n) }
        return all != before
    }

    public subscript(call: String) -> AgentView? { index[call].map { all[$0] } }

    /// The node of each `task` cell, by the cell's index.
    public var byCell: [Int: AgentView] {
        var out: [Int: AgentView] = [:]
        for n in all { if let c = n.cell { out[c] = n } }
        return out
    }

    public var isEmpty: Bool { all.isEmpty }
}

/// A session's sub-agents (plan-parallel-agents 3.5, 4.3): their nodes by `task` call, the
/// steps known of each, what the user opened and selected in the Agents tab, and
/// `session.agent` for one whose steps or prompt are not here. It follows `agents` and
/// `agent_steps` from the session's updates; the chip, the status line and the tab read the
/// running turn's counts from it.
@MainActor @Observable public final class AgentsModel: SessionPart {
    /// Every sub-agent of the session, in order.
    public private(set) var entries: [AgentEntry] = []
    /// The rows of the Agents tab the user opened or closed.
    public private(set) var open = AgentOpenRows()
    /// The selected row's key (`agent/<call>`, `step/<call>/<id>`, `turn/<n>`).
    public private(set) var selected: String?
    /// A turn runs.
    public private(set) var busy = false
    /// The user asked for the tab (the chord, the palette, `/agents`): it is there even in
    /// a session without a sub-agent, with its empty state.
    public private(set) var asked = false
    /// Who pays for the session's model, for the Cost fact.
    public private(set) var billing: Billing?
    /// Why the session's model is not offered sub-agents (the host's `agents_off`): the
    /// empty state says so. `nil` when it is offered, or the host does not say.
    public private(set) var off: AgentsOff?
    /// The approvals and questions waiting: a sub-agent's request names its call.
    public private(set) var pending: [PendingView] = []
    /// The session's title, for the Agents tab's head ("" until it has one).
    public private(set) var title = ""
    /// Bumped by "Stop this sub-agent": the app announces "Stopped" (4.12).
    public private(set) var stops = 0
    public private(set) var lastError: String?

    /// Set by the app: "Open transcript", a double-click on a sub-agent's row and `T` open
    /// that sub-agent in the sub-agent sheet (ui-spec 6.18).
    @ObservationIgnored public var onOpenTranscript: (@MainActor (String) -> Void)?
    /// The sub-agent sheet open on one of this session's sub-agents: told when the nodes
    /// change, after the other parts have the update.
    @ObservationIgnored weak var sheet: AgentSheetModel?

    @ObservationIgnored private let session: SessionID
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment
    @ObservationIgnored private let link: SessionLink
    /// The newest user message's cell: the running turn's sub-agents' cells are after it.
    @ObservationIgnored private var lastUser = -1
    /// The sub-agents `session.agent` has answered for.
    @ObservationIgnored private var answered: Set<String> = []
    @ObservationIgnored private var work: [Int: Task<Void, Never>] = [:]
    @ObservationIgnored private var nextWork = 0

    public init(session: SessionID, client: any LowClient, env: AppEnvironment) {
        self.session = session
        self.client = client
        self.env = env
        link = SessionLink.of(session, env: env)
        link.agents = self
    }

    // MARK: What it shows

    /// The session has had a sub-agent: its inspector has the Agents tab.
    public var hasAgents: Bool { !entries.isEmpty }

    /// The tab is there: the session has had a sub-agent, or the user asked for it.
    public var hasTab: Bool { hasAgents || asked }

    /// The empty state's title and line (4.9): none yet, or why the model is not offered
    /// sub-agents, as `low_view::agents::empty_words` says it.
    public var emptyWords: (title: String, line: String) {
        switch off {
        case .model: (AgentWordsText.offModel, AgentWordsText.offModelLine)
        case .off: (AgentWordsText.off, AgentWordsText.offLine)
        case .unknown, nil: (AgentWordsText.empty, AgentWordsText.emptyLine)
        }
    }

    /// "Open Settings" of a "not offered" empty state: Settings › Advanced, at the row that
    /// turns sub-agents on for this model.
    public func openSettings() {
        guard let off, off != .unknown else { return }
        link.composer?.onIntent?(.openSettings(off == .off ? "agents.enabled" : "agents.local"))
    }

    /// The nodes, in order.
    public var nodes: [AgentView] { entries.map(\.node) }

    public func entry(_ call: String) -> AgentEntry? { entries.first { $0.node.call == call } }

    /// The running turn's sub-agents: the newest turn's, while a turn runs and their cells
    /// come after the newest message. Empty when no turn runs.
    public var turnNodes: [AgentView] {
        guard busy, let turn = entries.map(\.node.turn).max() else { return [] }
        return entries.map(\.node).filter {
            $0.turn == turn && ($0.cell.map { $0 > lastUser } ?? true)
        }
    }

    /// How many of the running turn's sub-agents are in each state.
    public var counts: AgentCounts { AgentCounts.of(turnNodes) }

    /// A sub-agent is live: the tab's dot.
    public var isLive: Bool { entries.contains { $0.node.status.isLive } }

    /// The header's chip; `nil` when no turn runs or it has no sub-agent.
    public var chip: AgentChip? { AgentWords.chip(counts, busy: busy) }

    /// The newest step of the one sub-agent working, for the status line.
    public var workingStep: String? {
        let working = turnNodes.filter { $0.status == .running && $0.phase != .retry }
        return working.count == 1 ? working[0].step : nil
    }

    /// When the running turn's first sub-agent started: the batch's clock.
    public var batchStartMs: Int? { turnNodes.compactMap(\.startedMs).min() }

    /// The Agents tab's head: live "2 working · 1 waiting · 1 queued", idle "5 sub-agents
    /// in 2 turns".
    public var headSummary: String {
        let c = counts
        if busy, c.live > 0 {
            let parts = [
                (c.working + c.retrying, "working"), (c.waiting, "waiting"), (c.queued, "queued"),
            ]
            return parts.filter { $0.0 > 0 }.map { "\($0.0) \($0.1)" }.joined(separator: " · ")
        }
        guard hasAgents else { return "" }
        let turns = Set(entries.map(\.node.turn)).count
        return AgentWordsText.inTurns(entries.count, turns: turns)
    }

    /// Now, on the environment's clock, in Unix ms.
    public var nowMs: Int { Int((env.clock.now().timeIntervalSince1970 * 1000).rounded()) }

    /// The tree's rows at `nowMs`.
    public func rows(nowMs: Int? = nil) -> [AgentTreeRow] {
        AgentTreeRows.rows(entries, open: open, nowMs: nowMs ?? self.nowMs)
    }

    /// The selected row's detail at `nowMs`.
    public func detail(nowMs: Int? = nil) -> AgentDetailWords? {
        guard let key = selected else { return nil }
        let call = AgentTreeRows.call(of: key)
        let report = call.flatMap { c -> String? in
            guard let at = entry(c)?.node.cell, let cell = link.transcript?.cell(at: at)
            else { return nil }
            return AgentWords.report(cell.text, streaming: cell.streaming)
        }
        return AgentTreeRows.detail(
            key, entries: entries, pending: pending, report: report, billing: billing,
            nowMs: nowMs ?? self.nowMs)
    }

    // MARK: What the user does

    /// The tab was asked for (`/agents`, the chord, the palette).
    public func ask() { asked = true }

    /// Select a row; a sub-agent's or a step's asks for its steps and prompt when they are
    /// not here.
    public func select(_ key: String?) {
        selected = key
        if let call = key.flatMap(AgentTreeRows.call(of:)) { load(call) }
    }

    /// Open or close a row; opening a sub-agent asks for its steps.
    public func setOpen(_ key: String, _ isOpen: Bool) {
        open.set(key, isOpen)
        if isOpen, key.hasPrefix("agent/"), let call = AgentTreeRows.call(of: key) { load(call) }
    }

    /// Enter or Space on a row: open or close it; the earlier row shows every step.
    public func toggle(_ key: String) {
        guard let row = rows().first(where: { $0.key == key }) else { return }
        if row.kind == .earlier {
            setOpen(key, true)
        } else if let isOpen = row.open {
            setOpen(key, !isOpen)
        }
    }

    /// An arrow, Home or End in the tree (4.12).
    public func move(_ move: AgentTreeMove) {
        let (to, toggle) = AgentTreeRows.move(move, from: selected, in: rows())
        if let toggle { self.toggle(toggle) }
        if let to { select(to) }
    }

    /// Show a sub-agent in the tab ("Show in Agents", the approval's from-line): its turn
    /// open, its row selected.
    public func reveal(call: String) {
        guard let e = entry(call) else { return }
        asked = true
        open.set(AgentTreeRows.turnKey(e.node.turn), true)
        select(AgentTreeRows.agentKey(call))
    }

    /// "Stop this sub-agent": `Op::StopAgent`. No confirmation; the row says "stopped" when
    /// the host answers, and the app announces "Stopped".
    public func stop(_ call: String) {
        guard let e = entry(call), e.node.status.isLive else { return }
        stops += 1
        run { [self] in
            do {
                try await client.op(session, .stopAgent(call: call))
            } catch {
                lastError = "\(error)"
            }
        }
    }

    /// "Open transcript", a double-click on a sub-agent's row, or `T` with one selected:
    /// that sub-agent in the sub-agent sheet. Without a call, the selected row's (a
    /// sub-agent's or one of its steps'); nothing when no sub-agent is selected.
    public func openTranscript(_ call: String? = nil) {
        guard let call = call ?? selected.flatMap(AgentTreeRows.call(of:)), entry(call) != nil
        else { return }
        onOpenTranscript?(call)
    }

    /// "Show in chat": the transcript scrolls to the sub-agent's `task` row.
    public func showInChat(_ call: String) {
        guard let cell = entry(call)?.node.cell, let transcript = link.transcript else { return }
        run { await transcript.reveal(cell: cell) }
    }

    /// "Review in chat": the request goes to the front of the card and the transcript to
    /// the card.
    public func reviewInChat(_ request: RequestID) {
        link.approvals?.show(request)
        link.transcript?.jumpToLatest()
    }

    /// Ask the host for one sub-agent in full, once: a live one's steps so far and its
    /// prompt, or a finished one's from its log.
    public func load(_ call: String) {
        guard let i = entries.firstIndex(where: { $0.node.call == call }) else { return }
        let e = entries[i]
        switch e.trace {
        case .asked, .loaded, .missing: return
        case .live where answered.contains(call): return
        case .live, .notAsked: break
        }
        let wasLive = e.trace == .live
        if !wasLive { entries[i].trace = .asked }
        run { [self] in
            let answer: AgentDetail
            do {
                answer = try await client.call(
                    RPC.SessionAgent.self, AgentQuery(id: session, call: call))
            } catch {
                if let j = entries.firstIndex(where: { $0.node.call == call }),
                    entries[j].trace == .asked
                {
                    entries[j].trace = .notAsked
                }
                lastError = "\(error)"
                return
            }
            loaded(answer)
        }
    }

    /// `session.agent`'s answer: its steps under those that arrived since (put by id).
    public func loaded(_ answer: AgentDetail) {
        guard let i = entries.firstIndex(where: { $0.node.call == answer.call }) else { return }
        answered.insert(answer.call)
        var e = entries[i]
        if let prompt = answer.prompt { e.prompt = prompt }
        if answer.missing {
            e.trace = .missing
            e.steps = []
            e.earlier = 0
        } else {
            var steps = answer.steps
            for s in e.steps {
                if let j = steps.firstIndex(where: { $0.id == s.id }) {
                    steps[j] = s
                } else {
                    steps.append(s)
                }
            }
            e.steps = steps
            e.earlier = answer.earlier
            e.trace = e.node.status.isLive ? .live : .loaded
        }
        entries[i] = e
    }

    // MARK: SessionPart

    public func reset(_ state: SessionState) {
        title = state.title ?? ""
        busy = state.status.busy
        billing = state.status.billing
        off = state.status.agentsOff
        pending = state.pending
        lastUser = state.cells.last { $0.kind == .user && !$0.steered }?.index ?? -1
        let old = Dictionary(entries.map { ($0.node.call, $0) }, uniquingKeysWith: { a, _ in a })
        entries = (state.agents ?? []).map { node in
            guard var e = old[node.call] else { return AgentEntry(node) }
            e.node = node
            return e
        }
        if let key = selected, let call = AgentTreeRows.call(of: key), entry(call) == nil {
            selected = nil
        }
        sheet?.parentChanged()
    }

    public func apply(_ update: SessionUpdate) {
        if let status = update.status {
            busy = status.busy
            billing = status.billing
            off = status.agentsOff
        }
        if let pending = update.pending { self.pending = pending }
        for patch in update.cells {
            if case .put(let cell) = patch, cell.kind == .user, !cell.steered {
                lastUser = max(lastUser, cell.index)
            }
        }
        if let cut = update.truncate {
            entries.removeAll { ($0.node.cell ?? -1) >= cut }
            if lastUser >= cut { lastUser = -1 }
            if let key = selected, let call = AgentTreeRows.call(of: key), entry(call) == nil {
                selected = nil
            }
        }
        for node in update.agents ?? [] {
            if let i = entries.firstIndex(where: { $0.node.call == node.call }) {
                entries[i].node = node
                // It ended before any of its steps reached this app: they can be read.
                if !node.status.isLive, entries[i].trace == .live, entries[i].steps.isEmpty {
                    entries[i].trace = .notAsked
                }
            } else {
                entries.append(AgentEntry(node))
            }
        }
        for patch in update.agentSteps ?? [] {
            guard let i = entries.firstIndex(where: { $0.node.call == patch.call }) else {
                continue
            }
            if entries[i].trace != .missing { entries[i].trace = .live }
            for s in patch.steps {
                if let j = entries[i].steps.firstIndex(where: { $0.id == s.id }) {
                    entries[i].steps[j] = s
                } else {
                    entries[i].steps.append(s)
                }
            }
        }
        if update.truncate != nil || update.agents != nil { sheet?.parentChanged() }
    }

    // MARK: Work

    /// Wait for the calls and ops started so far. For tests.
    public func settle() async {
        while let (id, task) = work.first {
            await task.value
            work[id] = nil
        }
    }

    private func run(_ body: @escaping @MainActor () async -> Void) {
        nextWork += 1
        let id = nextWork
        work[id] = Task { [weak self] in
            await body()
            self?.work[id] = nil
        }
    }
}
