import Foundation
import LowClient
import LowProtocol
import Observation

/// The sub-agent sheet (ui-spec 6.18; the plan for seamless history, 5.4): one sub-agent
/// of a session, its transcript as a guest `TranscriptModel` made for the sub-agent's own
/// session id (`session.agent_attach`), the calls of its turn for ‹ ›, and where it is.
/// `AppModel.agentSheet` holds the one that is open.
///
/// It keeps its view in step as `SessionModel` does: an update that arrives before the
/// attach's answer is applied after it, a skipped `seq` attaches again, stale ones are
/// dropped. `SessionStore` hands it the updates for its sub-agent's id; the parent's
/// `AgentsModel` tells it when the nodes change (a queued one starts, it ends, a rewind
/// drops it). Its view is detached once, when it closes or moves to another sub-agent.
@MainActor @Observable public final class AgentSheetModel {
    /// Where the sheet is (6.18's states).
    public enum Phase: Equatable, Sendable {
        /// Asked for; the head shows the node, the body its skeleton after 150 ms.
        case opening
        /// Waiting for a slot: it attaches by itself when the node starts.
        case queued
        /// It was never started.
        case notStarted
        /// Its engine runs: its updates stream into `transcript`.
        case live
        /// It ended, while open or before: its whole conversation.
        case ended
        /// Its log is gone.
        case missing
    }

    /// The session whose sub-agent it shows.
    public let parent: SessionID
    /// The sub-agent: the parent's `task` call.
    public private(set) var call: String
    /// The calls of the sub-agents of its turn, in order ("2 of 3", `[` and `]`).
    public private(set) var calls: [String] = []
    public private(set) var phase: Phase = .opening
    /// Its transcript, a guest (`TranscriptModel.isGuest`), once it has a session.
    public private(set) var transcript: TranscriptModel?
    /// The sub-agent's own session id, once the node or the host said it.
    public private(set) var session: SessionID?
    /// What is said once when the sub-agent ends while the sheet is open ("Sub-agent
    /// finished", `agents::sheet_ended`); `nil` until then, and again for another sub-agent.
    public private(set) var announcement: String?
    /// Open until `close`; a closed sheet does nothing more.
    public private(set) var isOpen = true
    /// Why the last attach failed.
    public private(set) var lastError: String?

    /// Called once when it closes, by whatever closed it: `AppModel` lets it go.
    @ObservationIgnored public var onClose: (@MainActor () -> Void)?

    @ObservationIgnored let client: any LowClient
    @ObservationIgnored let env: AppEnvironment
    /// The parent's parts: its nodes, its transcript and its approvals.
    @ObservationIgnored private let link: SessionLink
    /// The `seq` of the last update applied to `transcript`.
    @ObservationIgnored private(set) var seq = 0
    /// An attach is on its way: updates wait in `early`.
    @ObservationIgnored private(set) var attaching = false
    /// Updates that arrived while an attach was on its way.
    @ObservationIgnored private var early: [SessionUpdate] = []
    /// The session whose view the host holds for this sheet, once an answer said so.
    @ObservationIgnored private var view: SessionID?
    /// Bumped by every attach, switch and close: an answer of an older one is stale.
    @ObservationIgnored private var serial = 0
    /// The serial at which each sub-agent's view was last detached, so a stale answer
    /// detaches only a view no detach came after.
    @ObservationIgnored private var detachedAt: [SessionID: Int] = [:]
    @ObservationIgnored private var work: [Int: Task<Void, Never>] = [:]
    @ObservationIgnored private var nextWork = 0
    /// The host's calls go one after another, so it sees them in the order they were
    /// made: an attach after the detach of the view left, two quick `]` in turn.
    @ObservationIgnored private var lastCall: Task<Void, Never>?

    public init(parent: SessionID, call: String, client: any LowClient, env: AppEnvironment) {
        self.parent = parent
        self.call = call
        self.client = client
        self.env = env
        link = SessionLink.of(parent, env: env)
    }

    // MARK: What it shows

    /// The sub-agent's node, as the parent's updates bring it; `nil` when the parent has
    /// none for the call.
    public var node: AgentView? { link.agents?.entry(call)?.node }

    /// Its model as the status line names it: its own session's once attached, else the
    /// parent's; `nil` when neither is known.
    public var model: String? {
        let name = [transcript?.modelName, link.transcript?.modelName]
            .compactMap { $0 }.first { !$0.isEmpty }
        return name.map(RowText.modelName)
    }

    /// Now, on the environment's clock, in Unix ms.
    public var nowMs: Int { Int((env.clock.now().timeIntervalSince1970 * 1000).rounded()) }

    /// The head and the foot's words at `nowMs` (`agents::sheet`); `nil` without a node.
    public func head(nowMs: Int? = nil) -> AgentSheetHead? {
        node.map { AgentSheetWords.head($0, model: model, nowMs: nowMs ?? self.nowMs) }
    }

    /// What the body says in place of a transcript (`agents::sheet_notice`): queued, never
    /// started, or its log gone; `nil` while it shows the transcript or opens.
    public var notice: AgentSheetNotice? {
        let fallback: AgentSheetNotice
        switch phase {
        case .opening, .live, .ended:
            return nil
        case .queued:
            fallback = AgentSheetNotice(
                glyph: .queued, title: AgentSheetText.queued, line: AgentSheetText.queuedLine)
        case .notStarted:
            fallback = AgentSheetNotice(glyph: nil, title: AgentSheetText.notStarted, line: "")
        case .missing:
            fallback = AgentSheetNotice(glyph: nil, title: AgentSheetText.logGone, line: "")
        }
        return node.flatMap { AgentSheetWords.notice($0, missing: phase == .missing) } ?? fallback
    }

    /// Where it is among its turn's sub-agents, from 1; `nil` when the turn has one.
    public var position: Int? {
        guard calls.count > 1, let i = calls.firstIndex(of: call) else { return nil }
        return i + 1
    }

    /// "2 of 3", beside ‹ ›; `nil` when the turn has one sub-agent.
    public var positionWords: String? {
        position.map { AgentWordsText.nOfM("\($0)", "\(calls.count)") }
    }

    public var hasPrevious: Bool { (position ?? 1) > 1 }
    public var hasNext: Bool { position.map { $0 < calls.count } ?? false }

    /// "Stop this sub-agent" is offered: it is queued, running or waiting.
    public var canStop: Bool { node?.status.isLive ?? false }

    /// Its log, for "Open log"; `nil` when it has none or it is gone.
    public var log: String? { phase == .missing ? nil : node?.log }

    /// The strip while it waits (`warning_soft`): the request and "Needs approval · bash
    /// cargo test lexer". The sheet never answers it: "Review in chat" takes the user there.
    public var needs: AgentDetailWords.Needs? {
        guard let node, node.status == .waiting, let agents = link.agents else { return nil }
        for p in agents.pending {
            if case .approval(let a) = p, a.call == call || node.pending.contains(a.id) {
                return .init(request: a.id, words: AgentWordsText.needsApproval(a.title))
            }
        }
        return nil
    }

    // MARK: What the user does

    /// Open on `call`: attach to its view, or show that it waits or never started. The
    /// app opens it once, after setting `onClose`.
    public func open() {
        guard isOpen else { return }
        link.agents?.sheet = self
        begin()
    }

    /// Another sub-agent in the same sheet (‹ ›, or "Open transcript" on another one of
    /// the same session): the old view is detached and the new one attached.
    public func show(_ call: String) {
        guard isOpen, call != self.call else { return }
        leaveView()
        self.call = call
        begin()
    }

    /// `[`: the turn's previous sub-agent.
    public func previous() {
        guard let i = calls.firstIndex(of: call), i > 0 else { return }
        show(calls[i - 1])
    }

    /// `]`: the turn's next sub-agent.
    public func next() {
        guard let i = calls.firstIndex(of: call), i + 1 < calls.count else { return }
        show(calls[i + 1])
    }

    /// Esc, the scrim, the close button; leaving the session, the palette, a disconnect, a
    /// rewind that drops the sub-agent. Its view is detached once, and its transcript
    /// fetches nothing more.
    public func close() {
        guard isOpen else { return }
        isOpen = false
        leaveView()
        if link.agents?.sheet === self { link.agents?.sheet = nil }
        onClose?()
    }

    /// `S`, "Stop this sub-agent": no confirmation; the node says "stopped" when the host
    /// answers.
    public func stop() {
        link.agents?.stop(call)
    }

    /// `C`, "Show in chat": the sheet closes and the chat scrolls to its row.
    public func showInChat() {
        let call = self.call
        let agents = link.agents
        close()
        agents?.showInChat(call)
    }

    /// The strip's "Review in chat": the sheet closes and the request goes to the front of
    /// the card. The sheet never answers it.
    public func reviewInChat() {
        guard let request = needs?.request else { return }
        let agents = link.agents
        close()
        agents?.reviewInChat(request)
    }

    // MARK: The view

    /// Whether an update for `id` is this sheet's: its sub-agent's own session id, or,
    /// while an attach whose id is not known yet is on its way, any id that is neither the
    /// parent's nor `known` (a session model's).
    public func takes(_ id: SessionID, known: Bool = false) -> Bool {
        guard isOpen, id != parent else { return false }
        if id == session || id == view { return true }
        return attaching && session == nil && !known
    }

    /// An update for the sub-agent's session: after the attach's answer when one is on its
    /// way, in `seq` order; a gap attaches again.
    public func apply(_ update: SessionUpdate) {
        guard isOpen else { return }
        if attaching {
            early.append(update)
            return
        }
        guard let transcript, let view, update.id == view, update.seq > seq else { return }
        let unknown = update.cells.contains {
            if case .unknown = $0 { return true }
            return false
        }
        guard update.seq == seq + 1, !unknown else {
            let held = max(env.info.window, transcript.cells.count)
            attach(window: min(held, SessionStore.attachMost))
            return
        }
        seq = update.seq
        transcript.apply(update)
        if let status = update.status, !status.busy, phase == .live, node?.status.isLive != true {
            end()
        }
    }

    /// The parent's nodes changed (`AgentsModel`, after an update or a full state): a
    /// queued one that started attaches, a live one that ended says so, and one a rewind
    /// dropped closes the sheet.
    func parentChanged() {
        guard isOpen, let agents = link.agents else { return }
        guard let node = agents.entry(call)?.node else {
            close()
            return
        }
        let turn = agents.entries.map(\.node).filter { $0.turn == node.turn }.map(\.call)
        if turn != calls { calls = turn }
        if session == nil, let id = node.session { session = id }
        switch phase {
        case .queued where node.status != .queued:
            if Self.started(node) {
                phase = .opening
                attach(window: env.info.window)
            } else {
                phase = .notStarted
            }
        case .live where !node.status.isLive:
            end()
        default:
            break
        }
    }

    /// Wait for the attaches and detaches started so far, and the transcript's pages. For
    /// tests.
    public func settle() async {
        while let (id, task) = work.first {
            await task.value
            work[id] = nil
        }
        await transcript?.settle()
    }

    /// It started: it has a session, or a start time.
    private static func started(_ node: AgentView) -> Bool {
        node.session != nil || node.startedMs != nil
    }

    /// Show `call` from the start: queued and never-started nodes wait without a view;
    /// the rest attach.
    private func begin() {
        phase = .opening
        transcript = nil
        announcement = nil
        lastError = nil
        seq = 0
        session = nil
        if let agents = link.agents, let node = agents.entry(call)?.node {
            calls = agents.entries.map(\.node).filter { $0.turn == node.turn }.map(\.call)
            session = node.session
            if node.status == .queued {
                phase = .queued
                return
            }
            if !node.status.isLive && !Self.started(node) {
                phase = .notStarted
                return
            }
        } else {
            calls = [call]
        }
        attach(window: env.info.window)
    }

    /// It ended while shown live: the phase, and the words said once.
    private func end() {
        phase = .ended
        announcement =
            node.flatMap { AgentSheetWords.ended($0.status) } ?? AgentSheetText.finishedSaid
    }

    /// `session.agent_attach` with `window` cells: a first attach, or one again after a
    /// gap (the transcript keeps what it holds).
    private func attach(window: Int) {
        serial &+= 1
        let mine = serial
        attaching = true
        early = []
        let call = self.call
        run { [weak self, client, parent] in
            // Moved on before its turn came: it never goes out, so no view needs undoing.
            guard let self, self.serial == mine, self.isOpen else { return }
            let answer: Result<AgentAttached, any Error>
            do {
                answer = .success(try await client.attachAgent(parent, call: call, window: window))
            } catch {
                answer = .failure(error)
            }
            self.attached(answer, serial: mine)
        }
    }

    /// The attach's answer: the transcript from its state, then the updates that waited.
    private func attached(_ answer: Result<AgentAttached, any Error>, serial mine: Int) {
        guard mine == serial, isOpen else {
            // The sheet closed or moved on meanwhile: a view no detach came after goes.
            if case .success(let a) = answer, let id = a.session, a.state != nil,
                (detachedAt[id] ?? .min) < mine, id != view
            {
                detach(id)
            }
            return
        }
        attaching = false
        let waiting = early
        early = []
        let reply: AgentAttached
        switch answer {
        case .failure(let error):
            lastError = "\(error)"
            return
        case .success(let a):
            reply = a
        }
        if let id = reply.session { session = id }
        if reply.missing {
            phase = .missing
            return
        }
        guard let id = reply.session, let state = reply.state else {
            phase = node?.status == .queued ? .queued : .notStarted
            return
        }
        view = id
        let model: TranscriptModel
        if let held = transcript, held.session == id {
            model = held
        } else {
            transcript?.offScreen()
            model = TranscriptModel(session: id, client: client, env: env, isGuest: true)
            model.toolSteps = link.transcript?.toolSteps ?? .grouped
            model.onToast = link.transcript?.onToast
            transcript = model
        }
        seq = state.seq
        model.reset(state)
        let live = reply.live && node?.status.isLive != false
        switch phase {
        case .live where !live: end()
        case .opening, .queued: phase = live ? .live : .ended
        default: break
        }
        for update in waiting.filter({ $0.id == id && $0.seq > state.seq })
            .sorted(by: { $0.seq < $1.seq })
        {
            apply(update)
        }
    }

    /// Leave the sub-agent shown: an answer on its way is stale, the transcript fetches
    /// nothing more, and its view is detached.
    private func leaveView() {
        serial &+= 1
        attaching = false
        early = []
        transcript?.offScreen()
        if let id = view {
            view = nil
            detach(id)
        }
    }

    private func detach(_ id: SessionID) {
        detachedAt[id] = serial
        run { [client] in try? await client.detach(id) }
    }

    private func run(_ body: @escaping @MainActor () async -> Void) {
        nextWork += 1
        let id = nextWork
        let before = lastCall
        let task = Task { [weak self] in
            await before?.value
            await body()
            self?.work[id] = nil
        }
        lastCall = task
        work[id] = task
    }
}

// MARK: - The sheet's words (ui-spec 6.18)

/// The sub-agent sheet's words, as `low_view::words` has them (`words.json`).
public enum AgentSheetText {
    public static let openTranscript = "Open transcript"
    public static let showReport = "Show report"
    public static let live = "Live"
    public static let queued = "Queued"
    public static let needsApproval = "Needs approval"
    public static let done = "Done"
    public static let failed = "Failed"
    public static let stopped = "Stopped"
    public static let step = "1 step"
    public static let loading = "Loading"
    public static let queuedLine = "It starts when another sub-agent finishes."
    public static let notStarted = "This sub-agent was not started"
    public static let logGone =
        "Its conversation is not shown: this sub-agent's log was removed. Its report is in the chat."
    public static let finishedSaid = "Sub-agent finished"
    public static let failedSaid = "Sub-agent failed"
    public static let stoppedSaid = "Sub-agent stopped"
    public static let conversation = "Sub-agent conversation"
    public static let previous = "Previous sub-agent"
    public static let next = "Next sub-agent"
    public static let close = "Close sub-agent transcript"

    /// "Sub-agent · Turn 6" (`SHEET_TURN`).
    public static func turn(_ n: Int) -> String { "Sub-agent · Turn \(n)" }
    /// "12 steps" (`SHEET_STEPS`).
    public static func steps(_ n: Int) -> String { "\(n) steps" }
    /// "12 of 25 steps" (`SHEET_STEPS_OF`).
    public static func steps(_ n: Int, of m: Int) -> String { "\(n) of \(m) steps" }
    /// "48K tok" (`SHEET_TOKENS`).
    public static func tokens(_ tokens: String) -> String { "\(tokens) tok" }
    /// "18.2K of 300K tok" (`SHEET_TOKENS_OF`).
    public static func tokens(_ tokens: String, of m: String) -> String { "\(tokens) of \(m) tok" }
}

/// The sheet's chip: where the sub-agent is, in words as well as colour.
public enum AgentSheetChip: String, Hashable, Sendable {
    /// Running: `accent`, `ring_dot`.
    case live
    /// `quiet`, `clock`.
    case queued
    /// One of its requests waits for the user: `warn`, `diamond_filled`.
    case needsApproval = "needs_approval"
    /// `quiet`, `check`.
    case done
    /// `quiet`, `cross`.
    case failed
    /// `quiet`, `dash`.
    case stopped

    /// The chip of a sub-agent in `status`.
    public static func of(_ status: AgentStatus) -> AgentSheetChip {
        switch status {
        case .queued: .queued
        case .running: .live
        case .waiting: .needsApproval
        case .done: .done
        case .failed: .failed
        case .stopped, .unknown: .stopped
        }
    }

    /// Its word: "Live", "Needs approval".
    public var label: String {
        switch self {
        case .live: AgentSheetText.live
        case .queued: AgentSheetText.queued
        case .needsApproval: AgentSheetText.needsApproval
        case .done: AgentSheetText.done
        case .failed: AgentSheetText.failed
        case .stopped: AgentSheetText.stopped
        }
    }
}

/// What one part of the head's second line says.
public enum AgentSheetFact: String, Hashable, Sendable {
    /// "Sub-agent · Turn 6".
    case turn
    /// Its model: "fable-5.2".
    case model
    /// How long it ran: "0:42", once a second only while it is live.
    case time
    /// "12 of 25 steps", "12 steps".
    case steps
    /// "18.2K of 300K tok", "48K tok".
    case tokens
    /// What stopped it, or kept it from starting: "step limit of 25".
    case reason

    /// Kept below 640 wide (`layout.breakpoint_compact`): the model and the time.
    public var narrow: Bool { self == .model || self == .time }
}

/// The sheet's head and its foot's words (`low_view::agents::SheetHead`).
public struct AgentSheetHead: Hashable, Sendable {
    /// One part of the second line.
    public struct Fact: Hashable, Sendable {
        public var kind: AgentSheetFact
        public var text: String

        public init(_ kind: AgentSheetFact, _ text: String) {
            self.kind = kind
            self.text = text
        }
    }

    /// The status glyph at 12, as the Agents tab draws it.
    public var glyph: AgentGlyph
    /// The task, on one line with an ellipsis; its tooltip is the whole of it.
    public var title: String
    public var chip: AgentSheetChip
    /// The second line's parts in order, in `small` `text_muted`, tabular.
    public var facts: [Fact]
    /// The foot's left: while it is live, `AgentNodeWords.doing` beside the working
    /// indicator; once it ended, `AgentNodeWords.rowDetails` beside its glyph.
    public var foot: String
    /// As spoken: the dialog's value.
    public var value: String

    /// The second line, its parts joined by " · "; `narrow` (below 640 wide) keeps the
    /// model and the time.
    public func line(narrow: Bool = false) -> String {
        facts.filter { !narrow || $0.kind.narrow }.map(\.text).joined(separator: " · ")
    }

    /// The dialog's accessible name: "Sub-agent: Find where tokens are made".
    public var name: String { AgentWordsText.name(title) }
}

/// What the sheet's body says in place of a transcript (6.18's states).
public struct AgentSheetNotice: Hashable, Sendable {
    /// The glyph above the words, at 20 in `text_disabled`: `clock` while queued.
    public var glyph: AgentGlyph?
    public var title: String
    /// The sentence under it; empty when there is none.
    public var line: String

    public init(glyph: AgentGlyph?, title: String, line: String) {
        self.glyph = glyph
        self.title = title
        self.line = line
    }
}

/// The sheet's words from a node, as `low_view::agents::sheet`, `sheet_notice` and
/// `sheet_ended` make them (`tests/fixtures/ui/agents.json`'s `sheets`).
public enum AgentSheetWords {
    /// The head for `node` at `nowMs` (Unix ms). `model` is the sub-agent's model as the
    /// status line names it; `nil` leaves it out.
    public static func head(_ node: AgentView, model: String?, nowMs: Int) -> AgentSheetHead {
        let w = AgentWords.node(node, nowMs: nowMs)
        var facts = [AgentSheetHead.Fact(.turn, AgentSheetText.turn(node.turn))]
        if let model, !model.isEmpty { facts.append(.init(.model, model)) }
        if node.startedMs != nil {
            if !w.time.isEmpty { facts.append(.init(.time, w.time)) }
            let steps: String =
                if let m = node.maxSteps, m > 0 {
                    AgentSheetText.steps(node.steps, of: m)
                } else if node.steps == 1 {
                    AgentSheetText.step
                } else {
                    AgentSheetText.steps(node.steps)
                }
            facts.append(.init(.steps, steps))
            let tokens = AgentFormat.tokens(node.tokensIn)
            let said: String =
                if let m = node.maxTokens, m > 0 {
                    AgentSheetText.tokens(tokens, of: AgentFormat.tokens(m))
                } else {
                    AgentSheetText.tokens(tokens)
                }
            facts.append(.init(.tokens, said))
        }
        if node.status == .stopped, let limit = node.limit, let why = AgentWords.limit(limit) {
            facts.append(.init(.reason, why))
        }
        return AgentSheetHead(
            glyph: w.glyph, title: w.title, chip: .of(node.status), facts: facts,
            foot: node.status.isLive ? w.doing : w.rowDetails, value: w.value)
    }

    /// The body for `node` when it shows no transcript: queued, never started, or
    /// `missing` (its log is gone, as `session.agent_attach` answered). `nil`: the
    /// transcript.
    public static func notice(_ node: AgentView, missing: Bool) -> AgentSheetNotice? {
        if node.status == .queued {
            return AgentSheetNotice(
                glyph: .queued, title: AgentSheetText.queued, line: AgentSheetText.queuedLine)
        }
        if !node.status.isLive && node.startedMs == nil && node.session == nil {
            let error = AgentWords.firstLine(node.error ?? "")
            let why = error.isEmpty ? node.limit.flatMap(AgentWords.limit) : error
            return AgentSheetNotice(
                glyph: nil, title: AgentSheetText.notStarted, line: why.map(sentence) ?? "")
        }
        return missing ? AgentSheetNotice(glyph: nil, title: AgentSheetText.logGone, line: "") : nil
    }

    /// What is said once when the sub-agent of an open sheet ends; `nil` while it is live.
    public static func ended(_ status: AgentStatus) -> String? {
        switch status {
        case .done: AgentSheetText.finishedSaid
        case .failed: AgentSheetText.failedSaid
        case .stopped: AgentSheetText.stoppedSaid
        case .queued, .running, .waiting, .unknown: nil
        }
    }

    /// Words as a sentence: "The turn's token limit of 1M."
    static func sentence(_ s: String) -> String {
        var t = s.trimmingCharacters(in: .whitespacesAndNewlines)
        while t.hasSuffix(".") { t.removeLast() }
        guard let first = t.first else { return "" }
        return first.uppercased() + t.dropFirst() + "."
    }
}
