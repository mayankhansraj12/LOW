import Foundation
import LowClient
import LowProtocol
import Observation

// Frozen after P0: the contracts between the model packages. Change them only through the
// lead (see docs/bridge-protocol.md, "Rule for change").

/// One part of a session's model: transcript, composer, approvals, status, inspector or
/// terminal. `SessionModel` creates every part with the same initialiser and hands each the
/// state after an attach and every update after that, in `seq` order without gaps.
@MainActor public protocol SessionPart: AnyObject {
    init(session: SessionID, client: any LowClient, env: AppEnvironment)
    /// Start over from a full state (after `session.attach`).
    func reset(_ state: SessionState)
    /// Fold in one update.
    func apply(_ update: SessionUpdate)
}

/// One app-level model (sidebar, jobs, notifications, ...). `AppModel` creates every part
/// with the same initialiser and hands each every host event, in order.
@MainActor public protocol AppPart: AnyObject {
    init(client: any LowClient, env: AppEnvironment)
    func apply(_ event: HostEvent)
}

public enum ViewMode: String, Codable, Sendable, CaseIterable {
    /// The native transcript.
    case rich
    /// The terminal interface, drawn by the host.
    case terminal
}

public enum AttachState: Equatable, Sendable {
    case detached
    case attaching
    case attached
    case failed(String)
}

/// One open session: its parts, and the `seq` bookkeeping that keeps them in step with the
/// host. Updates that skip a `seq` make it attach again; stale ones are dropped.
@MainActor @Observable public final class SessionModel {
    public let id: SessionID
    public let transcript: TranscriptModel
    public let composer: ComposerModel
    public let approvals: ApprovalsModel
    public let status: StatusModel
    public let inspector: InspectorModel
    public let terminal: TerminalModel
    /// The session's sub-agents (plan-parallel-agents 4.3).
    public let agents: AgentsModel
    public var viewMode: ViewMode = .rich
    public internal(set) var title: String?
    public private(set) var cwd = ""
    public private(set) var attachState: AttachState = .detached
    /// Attached but parked (`session.visible` false): the host sends no update until it is
    /// shown again. Never set today, since `park` detaches.
    public private(set) var isParked = false

    /// The `seq` of the last update applied.
    @ObservationIgnored public private(set) var seq = 0
    @ObservationIgnored private var window: Int
    /// Updates that arrived while an attach was in flight.
    @ObservationIgnored private var early: [SessionUpdate] = []
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment
    /// Work started by one part for another (the rewind dialog's preview).
    @ObservationIgnored private var work: [Int: Task<Void, Never>] = [:]
    @ObservationIgnored private var nextWork = 0

    /// Set by the app: show the inspector on a tab (a changed file's diff, Compact…).
    @ObservationIgnored public var onOpenInspector: (@MainActor (InspectorTab) -> Void)?
    /// Set by the app: "Fork from here" on an item (`nil`: all of the log).
    @ObservationIgnored public var onFork: (@MainActor (ItemID?) -> Void)?
    /// A block to scroll to and open (`#6.3`), from a link or a reference chip, until the
    /// transcript has gone to it: once the session is attached.
    public internal(set) var revealing: String?
    /// Set by the app: a rewound message could not go into the composer, which holds a
    /// draft, so a toast offers it ("Insert the old message", 6.10).
    @ObservationIgnored public var onOldMessage: (@MainActor (String) -> Void)?
    /// Set by the app: a session key (⌃T, ⌃O, End, ⌥↑, ⌥↓, ⇧⌘C) for this session, which
    /// the app carries out as the palette's session actions. Without it the session does
    /// what it can itself.
    @ObservationIgnored public var onSessionRequest: (@MainActor (SessionRequest) -> Void)?
    /// Set by the app: a button of the problem's error block (6.11).
    @ObservationIgnored public var onProblem: (@MainActor (ProblemAction) -> Void)?

    /// Something was said in the session: a message or command sent from here, a turn, or
    /// one running. A new session is a draft until then.
    public var talked: Bool {
        composer.said || composer.hasTurns || status.busy
            || transcript.cells.contains { $0.kind == .user }
    }

    /// The error block at the end of the transcript, when the session's problem has one
    /// (6.11).
    public var problemBlock: ProblemBlock? { status.status?.problem?.block }

    public init(id: SessionID, client: any LowClient, env: AppEnvironment) {
        self.id = id
        self.client = client
        self.env = env
        window = env.info.window
        transcript = TranscriptModel(session: id, client: client, env: env)
        composer = ComposerModel(session: id, client: client, env: env)
        approvals = ApprovalsModel(session: id, client: client, env: env)
        status = StatusModel(session: id, client: client, env: env)
        inspector = InspectorModel(session: id, client: client, env: env)
        terminal = TerminalModel(session: id, client: client, env: env)
        agents = AgentsModel(session: id, client: client, env: env)
        connectParts()
    }

    /// Every part, in the order updates reach them.
    public var parts: [any SessionPart] {
        [transcript, composer, approvals, status, inspector, terminal, agents]
    }

    /// `session.attach`, then reset every part from the state it returns. The window
    /// defaults to what `hello` says (200 cells, 100 in low-memory mode).
    public func attach(window: Int? = nil) async throws {
        self.window = window ?? env.info.window
        attachState = .attaching
        isParked = false
        early = []
        do {
            reset(try await client.attach(id, window: self.window))
        } catch {
            attachState = .failed("\(error)")
            throw error
        }
    }

    /// `session.detach`: updates stop, the session keeps running in the host.
    public func detach() async {
        attachState = .detached
        isParked = false
        early = []
        try? await client.detach(id)
    }

    /// The session left the screen and the app keeps it. Today it is detached, as leaving
    /// always did.
    public func park() async {
        await detach()
    }

    /// The parked session is shown again: `session.visible` true, and one update with what
    /// changed while it was parked follows. A session that is not parked is left as it is.
    public func unpark() async throws {
        guard isParked else { return }
        try await client.visible(id, true)
        isParked = false
    }

    public func reset(_ state: SessionState) {
        seq = state.seq
        title = state.title
        cwd = state.cwd
        for part in parts { part.reset(state) }
        attachState = .attached
        let waiting = early.filter { $0.seq > state.seq }.sorted { $0.seq < $1.seq }
        early = []
        for update in waiting { apply(update) }
        if revealing != nil { goToRevealing() }
    }

    public func apply(_ update: SessionUpdate) {
        switch attachState {
        case .attaching:
            early.append(update)
            return
        case .detached, .failed:
            return
        case .attached:
            break
        }
        guard update.seq > seq else { return }
        let unknownPatch = update.cells.contains {
            if case .unknown = $0 { return true }
            return false
        }
        guard update.seq == seq + 1, !unknownPatch else {
            resync()
            return
        }
        seq = update.seq
        for part in parts { part.apply(update) }
    }

    public func apply(_ frame: TermFrame) {
        terminal.apply(frame)
    }

    // MARK: How the parts reach each other

    private func connectParts() {
        transcript.onRequest = { [weak self] in self?.serveTranscript() }
        composer.onSent = { [weak transcript] in transcript?.didSend() }
        // The terminal program's `/settings` and `/models`: the app's pages, as from the
        // composer.
        terminal.onLink = { [weak composer] in composer?.openLink($0) }
        // "Comment to the agent": the reference, then the user's words.
        inspector.onComment = { [weak composer] in composer?.insertText($0 + " ") }
        inspector.onRewound = { [weak self] in self?.restore($0) }
        inspector.onReveal = { [weak self] in self?.reveal(handle: $0) }
        inspector.onAttachAgain = { [weak composer] card in
            composer?.attachAgain(blob: card.blob, name: card.name)
        }
        // A Plan row's "Show in the conversation": the transcript scrolls to the cell.
        inspector.onShowCell = { [weak self] cell in
            self?.run { [weak self] in await self?.transcript.reveal(cell: cell) }
        }
    }

    /// After a rewind the message goes back into an empty composer; over a draft the app
    /// offers it instead.
    private func restore(_ message: String) {
        if !composer.fillIfEmpty(message) { onOldMessage?(message) }
    }

    /// Carry out what the transcript asks of another part, once: the rewind dialog, a
    /// changed file's diff in the inspector, a mention or a suggestion in the composer.
    public func serveTranscript() {
        guard let request = transcript.takeRequest() else { return }
        switch request {
        case .rewind(let item, let firstLine):
            // The whole message, for the composer after the rewind; the dialog shows its
            // first line.
            let cell = transcript.cells.first { $0.kind == .user && $0.item == item }
            let message = cell?.userText.typed ?? firstLine
            run { [inspector] in await inspector.beginRewind(to: item, message: message) }
        case .showDiff(let path):
            inspector.show(.changes)
            inspector.select(path)
            onOpenInspector?(.changes)
        case .mention(let path):
            composer.mention([path])
        case .compose(let text, let plan):
            if !composer.fillIfEmpty(text) { composer.insertText(text) }
            if plan { composer.setMode(.plan) }
        case .fork(let item):
            onFork?(item)
        case .quote(let text):
            composer.insertText(SessionModel.quoted(text))
        case .copyReference(let handle):
            env.clipboard.copy(handle)
        case .reveal(let handle):
            reveal(handle: handle)
        case .attachAgain(let blob, let name):
            composer.attachAgain(blob: blob, name: name)
        }
    }

    /// A block to scroll to and open, by its handle (`#6.3`); a handle that does not read
    /// is ignored. A session not attached yet goes there once its state arrives.
    public func reveal(handle: String) {
        revealing = Handle(handle)?.description
        if attachState == .attached { goToRevealing() }
    }

    private func goToRevealing() {
        guard let handle = revealing else { return }
        run { [weak self] in
            guard let self else { return }
            await self.transcript.reveal(handle: handle)
            if self.revealing == handle { self.revealing = nil }
        }
    }

    /// Text as a quote for the composer: each line after "> ", then an empty line.
    public nonisolated static func quoted(_ text: String) -> String {
        text.split(separator: "\n", omittingEmptySubsequences: false)
            .map { "> " + $0 }
            .joined(separator: "\n") + "\n\n"
    }

    /// Session › Rewind Last Turn… and `/rewind n`: the rewind dialog for the user's
    /// message `turns` back from the end, among the cells held.
    public func rewindLast(turns: Int = 1) {
        let messages = transcript.cells.filter { $0.kind == .user && $0.item != nil }
        guard turns >= 1, turns <= messages.count else { return }
        transcript.rewind(to: messages[messages.count - turns])
    }

    /// A session key pressed in the rich view.
    public func perform(_ request: SessionRequest) {
        if let onSessionRequest {
            onSessionRequest(request)
            return
        }
        switch request {
        case .toggleReasoning: transcript.toggleThinking()
        case .toggleLastTool: transcript.toggleLastTool()
        case .latest: transcript.jumpToLatest()
        case .previousUserMessage: Task { await transcript.previousUserMessage() }
        case .nextUserMessage: transcript.nextUserMessage()
        case .compact: askCompact()
        case .rewindLastTurn: rewindLast()
        case .sendQueuedNow: composer.sendFirstNow()
        case .goToFiles: composer.focusTray()
        case .chooseModel, .chooseEffort, .copyReply, .allowOnce, .allowAlways, .deny,
            .attachFiles:
            break
        }
    }

    /// Session › Compact…: the Context tab's popover, which asks first.
    public func askCompact() {
        inspector.show(.context)
        inspector.ask(.compact)
        onOpenInspector?(.context)
    }

    /// Wait for the work the parts started for each other, and for theirs. For tests.
    public func settle() async {
        while let (id, task) = work.first {
            await task.value
            work[id] = nil
        }
        await inspector.settle()
        await composer.settle()
    }

    private func run(_ body: @escaping @MainActor () async -> Void) {
        nextWork += 1
        let id = nextWork
        work[id] = Task { [weak self] in
            await body()
            self?.work[id] = nil
        }
    }

    /// A `seq` was skipped or a patch is unknown: attach again for the full state.
    private func resync() {
        guard attachState == .attached else { return }
        attachState = .attaching
        Task { try? await self.attach() }
    }
}
