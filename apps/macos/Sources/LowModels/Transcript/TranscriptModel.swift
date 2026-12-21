import Foundation
import LowClient
import LowProtocol
import Observation

/// The cells the app holds: a contiguous run of indices ending at the newest cell, grown
/// backwards by paging. `cells` changes only on append, truncate and paging; streaming
/// changes one `CellModel`. (Package S3.)
///
/// It also holds what the transcript draws from them: the rows, with read-only tool steps
/// folded (ui-spec 5.20); whether the view follows the end, and what the "Jump to latest"
/// pill says (7.6, 5.25); which cards the user opened.
@MainActor @Observable public final class TranscriptModel: SessionPart {
    public private(set) var cells: [CellModel] = []
    /// Cells in the whole session.
    public private(set) var totalCells = 0
    /// The rows the transcript draws, oldest first.
    public private(set) var rows: [TranscriptRow] = []
    /// Settings › Appearance › "Tool steps".
    public var toolSteps: ToolStepsMode = .grouped {
        didSet {
            guard oldValue != toolSteps else { return }
            segments.markAll()
            regroup()
        }
    }
    /// Approvals and questions waiting, oldest first.
    public private(set) var pending: [PendingView] = []
    /// The session's sub-agents: each `task` cell's node, by the cell's index
    /// (plan-parallel-agents 4.4).
    public private(set) var agentNodes = AgentNodes()
    /// Whether the view keeps the end in view, and whether the pill shows. Replaced only
    /// when what it shows changes (`FollowState.outward`), so the samples of a scroll
    /// redraw nothing.
    public private(set) var follow = FollowState()
    /// The session's state has arrived; until then the transcript shows skeletons.
    public private(set) var isLoaded = false
    /// A page of earlier cells is on its way.
    public private(set) var isLoadingEarlier = false
    /// The project folder; relative paths are in it.
    public private(set) var cwd = ""
    /// Files the session changed whose diff has lines: their chips open the diff. A binary
    /// file's diff has none (a video, an image the session made), so it opens as a file.
    public private(set) var changedPaths: [String] = []
    /// A turn is running.
    public private(set) var busy = false
    /// The last finished turn, for the line under its reply.
    public private(set) var lastTurn: TurnStats?
    /// `provider/model`.
    public private(set) var modelName = ""
    /// The model runs on this computer.
    public private(set) var isLocal = false
    /// The local model's reading speed, when known.
    public private(set) var readTps: Double?
    /// The context window in tokens.
    public private(set) var contextWindow = 0
    /// The last cell of each finished turn's reply, which a "Copy reply" line follows.
    public private(set) var replyEnds: Set<Int> = []
    /// The reply of the latest finished turn, whose line also shows its cost.
    public private(set) var latestReplyEnd: Int?
    /// The newest user message held: reports before it are closed.
    public private(set) var lastUserIndex: Int?
    /// Groups of read-only steps the user opened, by their first cell.
    public private(set) var openGroups: Set<Int> = []
    /// Steps the user opened or folded, by the cell that names them (`TraceStep.key`); the
    /// others are open while live and folded once done (5.20).
    public private(set) var stepsOpened: [Int: Bool] = [:]
    /// Step rows whose row above, and whose row below, is a step too: the trace rail joins
    /// them (5.20). By row id.
    public private(set) var railFromAbove: Set<Int> = []
    public private(set) var railToBelow: Set<Int> = []
    /// Something for another part of the window to do (the rewind dialog, the inspector,
    /// the composer).
    /// A file reference's text, while its popover is open (plan-attachments 7.8).
    public internal(set) var filePeek: FilePeek?
    public internal(set) var request: TranscriptRequest? {
        didSet { if request != nil { onRequest?() } }
    }
    /// Told each time a request is made; `SessionModel` takes it at once. A guest serves its
    /// own (`serveAsGuest`).
    @ObservationIgnored public var onRequest: (@MainActor () -> Void)?
    /// Set by the app: a click, Enter or Space on a sub-agent's line opens it in the
    /// sub-agent sheet (ui-spec 5.27, 6.18).
    @ObservationIgnored public var onOpenAgent: (@MainActor (String) -> Void)?
    /// Set by the app: a toast, when a link's file is not there.
    @ObservationIgnored public var onToast: (@MainActor (String) -> Void)?
    /// Whether a file or folder is there to open; a missing one is said in a toast instead.
    /// Tests set it.
    @ObservationIgnored public var fileExists: @MainActor (URL) -> Bool = {
        FileManager.default.fileExists(atPath: $0.path)
    }
    /// Bumped when the view should scroll to the end (a jump, or a message sent).
    public private(set) var endRequests = 0
    /// Counts the updates that brought new content (a cell, or text of one). Not observed:
    /// the view reads it to tell content that arrived from rows it only laid out.
    @ObservationIgnored public private(set) var arrivals = 0
    /// The user message that just went out: its bubble rises from the composer once
    /// (1.7 #5). Not observed; the bubble takes it as it first appears.
    @ObservationIgnored private var freshUser: Int?
    /// A row the view should scroll to, its top at the top: a user message (⌥↑, ⌥↓), or
    /// the row that holds a cell the inspector shows (`reveal(cell:)`).
    public private(set) var cellRequest: CellRequest?
    /// The block that has the focus ring while the transcript has keyboard focus (6.1.3):
    /// Up and Down move it; `nil` until the first arrow.
    public private(set) var focus: TranscriptFocus?

    /// "Show reasoning" (Ctrl+T): whether reasoning rows start open.
    public var showThinking: Bool {
        get { env.info.showThinking }
        set { env.info.showThinking = newValue }
    }

    /// Redraws of streamed text a second (`stream_fps`, 20 in low-memory mode).
    public var streamFps: Int {
        get { throttle.fps }
        set { throttle.fps = newValue }
    }

    /// Cells a page asks for (`[limits] transcript_page`, 100 in low-memory mode).
    public var pageSize: Int {
        env.info.lowMemory ? TranscriptLimits.pageLowMemory : TranscriptLimits.page
    }

    /// Cells a page asks for while the top of the transcript is in view
    /// (`[limits] transcript_page_max`, the host's most).
    public var pageMax: Int { TranscriptLimits.pageMax }

    /// Earlier cells are fetched while the reader is this close to the first cell held
    /// (`[limits] transcript_runway`, 75 in low-memory mode).
    public var runway: Int {
        env.info.lowMemory ? TranscriptLimits.runwayLowMemory : TranscriptLimits.runway
    }

    /// Bumped when a page waits for the view to commit it (`commitStaged`), so the view can
    /// keep the place read as it goes in.
    public private(set) var staged = 0
    /// The mounted view commits staged pages itself, keeping the place read; without a
    /// view they are committed at once. Set back to false, it commits what waits.
    @ObservationIgnored public var commitsThroughView = false {
        didSet { if !commitsThroughView { commitStaged() } }
    }
    /// Cuts the assistant cells of a page into what they draw, off the main thread, before
    /// the page is put in: the results by cell index go to `CellModel.drawn`. Installed by
    /// the transcript view; without it the step is skipped.
    @ObservationIgnored public var prepare:
        (@Sendable ([Cell]) async -> [Int: any AnyObject & Sendable])?

    @ObservationIgnored let session: SessionID
    @ObservationIgnored let client: any LowClient
    @ObservationIgnored let env: AppEnvironment
    /// A sub-agent's transcript in the sub-agent sheet (ui-spec 6.18), read-only: its rows
    /// offer no rewind, fork, quote or reference (those calls do nothing), it draws no
    /// approval card and never the new-session state (`showsNewSession`), its requests wait
    /// for nobody (`firstPending` is nil), and its pages are fetched by the sub-agent's own
    /// session id. Of what its rows ask, it carries out a reference's link (to a block it
    /// holds) and a file chip (the file opens); the rest is the chat's.
    public let isGuest: Bool
    @ObservationIgnored private var throttle = StreamThrottle()
    /// Cells whose growth waits for the next redraw.
    @ObservationIgnored private var waiting: Set<Int> = []
    @ObservationIgnored private var flush: Task<Void, Never>?
    /// The first cells of the rows laid out now, which the view reports.
    @ObservationIgnored private var laidOut: Set<Int> = []
    /// The user message ⌥↑ or ⌥↓ went to last.
    @ObservationIgnored private var userCursor: Int?
    @ObservationIgnored private var cellSerial = 0
    /// The follow machine with its geometry; `follow` is its copy the views observe.
    @ObservationIgnored private var machine = FollowState()
    /// Whether the waiting card's bottom is below the view, as the view measured it; nil
    /// while it is not laid out, which counts as below.
    @ObservationIgnored private var cardBelow: Bool?
    @ObservationIgnored private let link: SessionLink
    /// The rows a turn at a time, grouped again only where something changed.
    @ObservationIgnored private var segments = TranscriptSegments()
    /// The sub-agents' nodes by their `task` cell (the last one for a cell, as the steps
    /// read them), by call, and the first one for a cell (`agent(at:)`).
    @ObservationIgnored private var nodesByCell: [Int: AgentView] = [:]
    @ObservationIgnored private var nodesByCall: [String: AgentView] = [:]
    @ObservationIgnored private var firstNodeByCell: [Int: AgentView] = [:]
    /// The page on its way, whoever asked for it: one at a time.
    @ObservationIgnored private var fetch: Task<Void, Never>?
    /// The page that waits for the view (`staged`).
    @ObservationIgnored private var page: [CellModel]?
    /// The top of the transcript came into view: the next page is `pageMax` and goes now.
    @ObservationIgnored private var topWanted = false
    /// Pages ⌥↑ or `reveal` asked for are on their way: the runway waits for them.
    @ObservationIgnored private var asked = 0
    /// The session is on screen: attached and not parked. Earlier cells are fetched by
    /// themselves only then.
    @ObservationIgnored private(set) var isShown = false
    /// The cut a session left at its end waits for (`left(window:)`).
    @ObservationIgnored private var cutting: Task<Void, Never>?
    /// How long after leaving the screen the cells are cut back.
    @ObservationIgnored var cutAfter: Duration = .milliseconds(500)
    /// The next page preloaded waits this long after the last one went in, so its layout
    /// is over and the reader's own work goes first.
    @ObservationIgnored public var preloadGap: Duration = .milliseconds(150)
    /// The first page preloaded waits this long after the session was shown, a turn ended or
    /// the view came back to the end: a switch and its first frames go first.
    @ObservationIgnored public var preloadDelay: Duration = .seconds(1)
    /// The wait before the next page preloaded (`preloadSoon`).
    @ObservationIgnored private var preloadWait: Task<Void, Never>?

    public convenience init(session: SessionID, client: any LowClient, env: AppEnvironment) {
        self.init(session: session, client: client, env: env, isGuest: false)
    }

    /// A transcript; `isGuest` for a sub-agent's in the sub-agent sheet.
    public init(session: SessionID, client: any LowClient, env: AppEnvironment, isGuest: Bool) {
        self.session = session
        self.client = client
        self.env = env
        self.isGuest = isGuest
        throttle.fps = env.info.lowMemory ? 20 : 30
        // A guest is no part of a session model: it takes no session's link.
        link = isGuest ? SessionLink() : SessionLink.of(session, env: env)
        link.transcript = self
        if isGuest { onRequest = { [weak self] in self?.serveAsGuest() } }
    }

    /// The session's own sandbox (`Status.sandbox`); `nil` from a host that does not say.
    public var sandbox: SessionSandbox? { link.status?.status?.sandbox }

    /// The mark on a tool cell's row in `state`: a command that ran outside the sandbox, in
    /// a session whose commands start inside it; never on a row that waits or was denied.
    public func outsideMark(_ cell: CellModel, state: ToolCallState) -> String? {
        guard state != .waiting, state != .denied else { return nil }
        return SessionSandboxWords.outsideMark(sandbox, outside: cell.outsideSandbox)
    }

    /// The sub-agent of a `task` cell, once the host has a node for it.
    public func agent(at index: Int) -> AgentView? {
        firstNodeByCell[index]
    }

    /// A sub-agent row's "Show in Agents": that sub-agent in the Agents tab.
    public func showAgent(_ call: String) {
        link.approvals?.onShowAgent?(call)
    }

    /// A sub-agent row's "Stop this sub-agent".
    public func stopAgent(_ call: String) {
        link.agents?.stop(call)
    }

    /// A click, Enter or Space on a sub-agent's line: its transcript in the sub-agent sheet.
    public func openAgent(_ call: String) {
        guard !isGuest else { return }
        onOpenAgent?(call)
    }

    /// The index of the first cell held (`totalCells` when none are).
    public var firstIndex: Int { cells.first?.index ?? totalCells }
    public var hasEarlier: Bool { firstIndex > 0 }
    /// The first approval or question waiting; none in a guest, whose requests are the
    /// chat's to answer.
    public var firstPending: PendingView? { isGuest ? nil : pending.first }
    /// The new-session block shows in place of the transcript: a session with no message
    /// held or before them. Never in a guest.
    public var showsNewSession: Bool { !isGuest && cells.isEmpty && !hasEarlier }
    /// What the "Jump to latest" pill says; nil while the view follows.
    public var pill: JumpPill? { follow.pill(firstPending: firstPending) }

    public func cell(at index: Int) -> CellModel? {
        let i = index - firstIndex
        return cells.indices.contains(i) ? cells[i] : nil
    }

    /// The time on the clock the cells' times were read from (a running tool's start).
    public func now() -> Date {
        env.clock.now()
    }

    // MARK: State and updates

    public func reset(_ state: SessionState) {
        let now = env.clock.now()
        cancelWaiting()
        page = nil
        topWanted = false
        isShown = true
        totalCells = state.totalCells
        adopt(state.cells, now: now)
        cwd = state.cwd
        set(\.pending, state.pending)
        updateWaiting()
        set(\.changedPaths, TranscriptModel.diffPaths(state.changes))
        status(state.status)
        set(\.agentNodes, AgentNodes(state.agents ?? []))
        nodesChanged()
        if !isLoaded { isLoaded = true }
        defer { preloadSoon() }
        segments.reset()
        regroup()
    }

    public func apply(_ update: SessionUpdate) {
        let now = env.clock.now()
        var structure = false
        var content = false
        var sent = false
        if let n = update.truncate {
            truncate(n)
            structure = true
        }
        var grown: [CellModel] = []
        var changed: [CellModel] = []
        for patch in update.cells {
            switch patch {
            case .put(let cell):
                if let model = self.cell(at: cell.index) {
                    let wasUser = model.kind == .user
                    model.put(cell, now: now)
                    segments.mark(cell: cell.index)
                    // A user message starts a segment: one that comes or goes moves them.
                    if wasUser != (cell.kind == .user) { segments.restructure() }
                    changed.append(model)
                    structure = true
                } else if cell.index == firstIndex + cells.count {
                    let model = CellModel(cell, now: now)
                    cells.append(model)
                    segments.appended(cell.index, kind: cell.kind)
                    changed.append(model)
                    structure = true
                    content = true
                    if cell.kind == .user {
                        sent = true
                        freshUser = cell.index
                    }
                }
                totalCells = max(totalCells, cell.index + 1)
            case .append(let index, let version, let text):
                guard let model = self.cell(at: index) else { continue }
                model.append(text, version: version)
                grown.append(model)
                content = true
                // A progress note titles its step as it streams.
                if model.kind == .note {
                    segments.mark(cell: index)
                    structure = true
                }
            case .blocks(let index, let version, let from, let blocks, let textLen, let streaming):
                guard let model = self.cell(at: index) else { continue }
                let wasStreaming = model.streaming
                model.replaceBlocks(
                    from: from, with: blocks, textLen: textLen, streaming: streaming,
                    version: version)
                if wasStreaming == streaming {
                    grown.append(model)
                } else {
                    // A narration that stops streaming ends its step's live state.
                    changed.append(model)
                    segments.mark(cell: index)
                    structure = true
                }
                content = true
            case .meta(let index, let version, let streaming, let summary, let elapsedMs, let lines):
                guard let model = self.cell(at: index) else { continue }
                model.meta(
                    streaming: streaming, summary: summary, elapsedMs: elapsedMs, lines: lines,
                    version: version)
                segments.mark(cell: index)
                changed.append(model)
                structure = true
            case .unknown:
                break
            }
        }
        if let pending = update.pending, pending != self.pending {
            self.pending = pending
            // The requests that wait decide only the states of tools that still run.
            segments.markStreaming()
            structure = true
            updateWaiting()
        }
        if let changes = update.changes { set(\.changedPaths, TranscriptModel.diffPaths(changes)) }
        var nodes = agentNodes
        if nodes.apply(update) {
            agentNodes = nodes
            nodesChanged()
            structure = true
        }
        if let status = update.status {
            let wasBusy = busy
            self.status(status)
            if wasBusy != busy {
                // Only the last turn reads `busy`.
                segments.markLast()
                structure = true
            }
        }
        if sent { messageSent() }
        if content {
            arrivals &+= 1
            handle(.contentArrived)
        }
        if structure { regroup() }
        redraw(changed: changed, grown: grown, now: now)
    }

    /// The cells of a full state. A cell held already keeps its model when the state has
    /// it unchanged, or takes the new content in place: going back to a session kept in
    /// memory redraws only what changed, and what the user opened stays open.
    private func adopt(_ new: [Cell], now: Date) {
        let held = Dictionary(cells.map { ($0.index, $0) }) { first, _ in first }
        var changed: [CellModel] = []
        let models = new.map { cell -> CellModel in
            guard let model = held[cell.index] else { return CellModel(cell, now: now) }
            if model.cell != cell {
                model.put(cell, now: now)
                changed.append(model)
            }
            return model
        }
        let same =
            models.count == cells.count
            && zip(models, cells).allSatisfy { $0 === $1 }
        if !same { cells = models }
        for model in changed { model.publish(now: now) }
    }

    private func truncate(_ n: Int) {
        if n <= firstIndex {
            cells.removeAll()
        } else if n - firstIndex < cells.count {
            cells.removeLast(cells.count - (n - firstIndex))
        }
        totalCells = min(totalCells, n)
        waiting = waiting.filter { $0 < n }
        openGroups = openGroups.filter { $0 < n }
        stepsOpened = stepsOpened.filter { $0.key < n }
        segments.truncated(to: n)
    }

    /// The sub-agents' nodes changed: the segments of the cells whose node changed are
    /// grouped again.
    private func nodesChanged() {
        let byCell = agentNodes.byCell
        for (cell, node) in byCell where nodesByCell[cell] != node { segments.mark(cell: cell) }
        for cell in nodesByCell.keys where byCell[cell] == nil { segments.mark(cell: cell) }
        nodesByCell = byCell
        nodesByCall = Dictionary(
            agentNodes.all.map { ($0.call, $0) }, uniquingKeysWith: { _, b in b })
        var first: [Int: AgentView] = [:]
        for node in agentNodes.all {
            if let cell = node.cell, first[cell] == nil { first[cell] = node }
        }
        firstNodeByCell = first
    }

    private func status(_ status: Status) {
        let wasBusy = busy
        set(\.busy, status.busy)
        // The turn ended: preloading resumes.
        if wasBusy, !busy { preloadSoon() }
        set(\.lastTurn, status.lastTurn)
        set(\.modelName, status.model)
        // A local model that has not loaded yet has no server, and is still local.
        set(\.isLocal, status.server != nil || ModelRef(status.model)?.provider == "local")
        let tps = status.server != nil && status.meter.readTps > 0 ? status.meter.readTps : nil
        set(\.readTps, tps)
        set(\.contextWindow, status.meter.window)
    }

    /// A message went out: the view follows again, and reports close (5.19).
    private func messageSent() {
        handle(.sent)
        endRequests &+= 1
        for cell in cells where cell.kind == .report && cell.isOpen != nil {
            cell.isOpen = nil
        }
    }

    // MARK: Redraws

    /// Changed cells redraw at once, and text that grew with them; text that only grew
    /// redraws at most `streamFps` times a second.
    private func redraw(changed: [CellModel], grown: [CellModel], now: Date) {
        for cell in grown { waiting.insert(cell.index) }
        if !changed.isEmpty {
            for cell in changed { cell.publish(now: now) }
            drawWaiting(now)
            return
        }
        guard !waiting.isEmpty else { return }
        switch throttle.decide(now) {
        case .now:
            drawWaiting(now)
        case .at(let date):
            guard flush == nil else { return }
            let delay = max(0, date.timeIntervalSince(now))
            flush = Task { @MainActor [weak self] in
                try? await Task.sleep(for: .seconds(delay))
                guard let self, !Task.isCancelled else { return }
                self.flush = nil
                self.drawWaiting(self.env.clock.now())
            }
        }
    }

    private func drawWaiting(_ now: Date) {
        let indices = waiting
        waiting.removeAll()
        for index in indices.sorted() { cell(at: index)?.publish(now: now) }
        throttle.drew(now)
    }

    private func cancelWaiting() {
        flush?.cancel()
        flush = nil
        waiting.removeAll()
    }

    // MARK: Rows

    /// Group the marked segments again (`TranscriptSegments`), and put in the rows, the
    /// rails and the reply ends only where a segment changed: a streamed change regroups
    /// its own turn, and the rows before it are not compared or copied.
    private func regroup() {
        let changes = segments.regroup(cells, first: firstIndex, context: groupingContext)
        let held = segments.segments
        if let (from, row) = changes.rowsFrom {
            let tail = held[from...].flatMap(\.rows)
            if row == 0 {
                // A full state or a page: a full state that changed nothing assigns nothing.
                if rows != tail { rows = tail }
            } else if row <= rows.count {
                rows.replaceSubrange(row..., with: tail)
            } else {
                rows = held.flatMap(\.rows)
            }
        }
        if !changes.railsOut.above.isEmpty || !changes.railsIn.above.isEmpty {
            var above = railFromAbove
            above.subtract(changes.railsOut.above)
            above.formUnion(changes.railsIn.above)
            set(\.railFromAbove, above)
        }
        if !changes.railsOut.below.isEmpty || !changes.railsIn.below.isEmpty {
            var below = railToBelow
            below.subtract(changes.railsOut.below)
            below.formUnion(changes.railsIn.below)
            set(\.railToBelow, below)
        }
        if changes.ends {
            // A turn's reply ends at its last assistant cell once a user message follows,
            // and the newest turn's once the session is not busy.
            var ends: Set<Int> = []
            for (k, segment) in held.enumerated() {
                if let end = segment.lastAssistant, k < held.count - 1 || !busy {
                    ends.insert(end)
                }
            }
            set(\.replyEnds, ends)
            set(\.latestReplyEnd, busy ? nil : held.last?.lastAssistant)
        }
        let lastUser = held.last.flatMap { cell(at: $0.start)?.kind == .user ? $0.start : nil }
        set(\.lastUserIndex, lastUser)
    }

    private var groupingContext: TranscriptSegments.Context {
        TranscriptSegments.Context(
            calls: nodesByCell.mapValues(\.call), agents: nodesByCall, pending: pending,
            busy: busy, mode: toolSteps)
    }

    /// Segments grouped since the transcript was made (tests count them).
    var segmentsGrouped: Int { segments.grouped }

    /// The rows, rails and reply ends of every cell held grouped at once, which the
    /// segments always equal (tests compare them).
    var wholeGrouping: TranscriptSegments.Whole {
        TranscriptSegments.whole(cells, first: firstIndex, context: groupingContext)
    }

    /// The last assistant cell of each finished turn. A turn runs from a user message to
    /// the next; the newest one is finished once the session is not busy.
    static func replyEnds(_ kinds: [CellKind], first: Int, finishedLast: Bool)
        -> (all: Set<Int>, latest: Int?)
    {
        var all: Set<Int> = []
        var lastAssistant: Int?
        var latest: Int?
        for (i, kind) in kinds.enumerated() {
            switch kind {
            case .user:
                if let a = lastAssistant { all.insert(a) }
                lastAssistant = nil
            case .assistant:
                lastAssistant = first + i
            default:
                break
            }
        }
        if finishedLast, let a = lastAssistant {
            all.insert(a)
            latest = a
        }
        return (all, latest)
    }

    // MARK: Paging and full text

    // Earlier cells come by themselves (3.3): while a row within `runway` cells of the first
    // one held is laid out and the session is on screen, a page is fetched, one at a time,
    // and the runway is checked again after each. The page's pipeline: `session.cells`,
    // `prepare` (the markdown cut off the main thread), then staged for the view, which
    // commits it keeping the place read; with no view it goes in at once.

    /// ⌥↑ and `reveal(cell:)`: put in the page before the first cell held. A page on its
    /// way, or one waiting for the view, is that page; else up to `limit` cells are fetched
    /// through the page's pipeline and put in at once (the view goes to a cell, so there is
    /// no place to keep).
    public func loadEarlier(limit: Int? = nil) async throws {
        asked += 1
        defer {
            asked -= 1
            fetchIfNeeded()
        }
        let first = firstIndex
        if let fetch { await fetch.value }
        commitStaged()
        guard firstIndex == first, hasEarlier, fetch == nil else { return }
        let request = Task { try await self.fetchPage(limit: limit ?? pageSize) }
        fetch = Task { _ = try? await request.value }
        defer { fetch = nil }
        if let fetched = try await request.value { insert(fetched) }
    }

    /// Puts in the page that waits for the view, and returns how many cells went in.
    @discardableResult public func commitStaged() -> Int {
        commitStaged(atMost: .max)
    }

    /// Puts in at most `limit` cells of the page that waits for the view, those next to the
    /// cells held, and returns how many went in; the rest wait. The view puts a page in
    /// piece by piece, so that each piece moves what is read little enough for the rows
    /// read to stay laid out and say exactly how far they went.
    @discardableResult public func commitStaged(atMost limit: Int) -> Int {
        guard let waiting = page else { return 0 }
        let take = min(max(1, limit), waiting.count)
        let rest = waiting.dropLast(take)
        page = rest.isEmpty ? nil : Array(rest)
        let count = insert(Array(waiting.suffix(take)))
        // A page that no longer ends next to the cells held goes nowhere, nor does its rest.
        if count == 0 { page = nil }
        if page == nil {
            fetchIfNeeded()
            preloadSoon(starting: false)
        }
        return count
    }

    /// Cells of the page that waits for the view, not put in yet.
    public var stagedCells: Int { page?.count ?? 0 }

    /// The top of the transcript came into view while earlier cells exist: a page of
    /// `pageMax` cells goes now, or as soon as the one on its way is in.
    public func topReached() {
        guard isShown, hasEarlier else { return }
        topWanted = true
        fetchIfNeeded()
    }

    /// Wait until no page is on its way, and a cut on leaving is made. For tests.
    public func settle() async {
        while fetch != nil || cutting != nil {
            await fetch?.value
            await cutting?.value
        }
    }

    /// Fetch a page when the reader is within the runway, or the top was reached; nothing
    /// while the session is off screen, a page is on its way or waits for the view, or ⌥↑
    /// is fetching its own.
    private func fetchIfNeeded() {
        guard isShown, hasEarlier, fetch == nil, page == nil, asked == 0 else { return }
        let near = laidOut.min().map { $0 - firstIndex < runway } ?? false
        guard topWanted || near else { return }
        let limit = topWanted ? pageMax : pageSize
        topWanted = false
        fetch = Task { [weak self] in
            guard let self else { return }
            let fetched = try? await self.fetchPage(limit: limit)
            self.fetch = nil
            if let fetched { self.stage(fetched) }
        }
    }

    /// The most cells a shown session holds by itself (`HostInfo.preloadMax`).
    public var preloadMax: Int { env.info.preloadMax }

    /// Earlier cells are preloaded now: the session is on screen and loaded, the view follows
    /// its end, no turn runs, earlier cells exist and fewer than `preloadMax` are held, and
    /// no page is on its way or waits. Scrolled up, the runway fetches as the reader goes;
    /// while a turn streams, nothing competes with it.
    var preloads: Bool {
        preloadMax > 0 && isShown && isLoaded && machine.following && !busy && hasEarlier
            && cells.count < preloadMax && fetch == nil && page == nil && asked == 0
    }

    /// The next page of earlier cells, `pageSize` (at most up to `preloadMax` held): a page
    /// that size goes in within a frame. It waits `preloadDelay` when the preload starts or
    /// resumes, `preloadGap` after the page before, and goes only if the session still
    /// preloads then. It goes in whole while the view follows (the end is held); one that
    /// lands after the view scrolled up goes in as the runway's do. Each page in asks for
    /// the next.
    func preloadSoon(starting: Bool = true) {
        guard preloadWait == nil, preloads else { return }
        let gap = starting ? preloadDelay : preloadGap
        preloadWait = Task { [weak self] in
            try? await Task.sleep(for: gap)
            guard let self, !Task.isCancelled else { return }
            self.preloadWait = nil
            guard self.preloads else { return }
            let limit = min(self.pageSize, self.preloadMax - self.cells.count)
            self.fetch = Task { [weak self] in
                guard let self else { return }
                let fetched = try? await self.fetchPage(limit: limit)
                self.fetch = nil
                if let fetched { self.stage(fetched) }
            }
        }
    }

    /// `session.cells` before the first cell held, then `prepare`: the page's models, or nil
    /// when none came or the cells held changed meanwhile.
    private func fetchPage(limit: Int) async throws -> [CellModel]? {
        isLoadingEarlier = true
        defer { isLoadingEarlier = false }
        let first = firstIndex
        let older = try await client.cells(session, before: first, limit: limit)
            .filter { $0.index < first }
            .sorted { $0.index < $1.index }
        guard first == firstIndex, !older.isEmpty else { return nil }
        let drawn = await prepare?(older) ?? [:]
        guard first == firstIndex else { return nil }
        let now = env.clock.now()
        return older.map { cell in
            let model = CellModel(cell, now: now)
            model.drawn = drawn[cell.index]
            return model
        }
    }

    /// A page the runway fetched: it waits for the view, or goes in at once without one.
    /// One that comes back after the session left the screen is dropped.
    private func stage(_ waiting: [CellModel]) {
        guard isShown else { return }
        if commitsThroughView {
            page = waiting
            staged &+= 1
        } else {
            insert(waiting)
            fetchIfNeeded()
            preloadSoon(starting: false)
        }
    }

    /// Put a page in before the first cell held; how many went in. A page that no longer
    /// ends just before it (a rewind or a full state came meanwhile) goes nowhere.
    @discardableResult private func insert(_ waiting: [CellModel]) -> Int {
        let first = firstIndex
        let fits = waiting.filter { $0.index < first }
        guard let head = fits.first, let tail = fits.last, tail.index + 1 == first,
            tail.index - head.index + 1 == fits.count
        else { return 0 }
        cells.insert(contentsOf: fits, at: 0)
        segments.restructure()
        regroup()
        return fits.count
    }

    // MARK: On and off screen

    /// The session left the screen (parked or detached). Left at its end, following, its
    /// cells are cut back to the attach window (or, preloading, to `preloadMax`: what the
    /// preload fetched stays, else every return would fetch it again and show a view whose
    /// content shrank under it) `cutAfter` later, so the switch's own frame does not pay
    /// for it and a quick return keeps them; the host is not told, and fetching them again
    /// holds them again. Left scrolled up, it keeps all it holds, so it comes back where it
    /// was read. Nothing is dropped while it is on screen.
    func left(window: Int) {
        offScreen()
        let keep = max(window, preloadMax)
        guard machine.following, cells.count > keep else { return }
        let after = cutAfter
        cutting = Task { [weak self] in
            try? await Task.sleep(for: after)
            guard let self, !Task.isCancelled else { return }
            self.cutting = nil
            guard !self.isShown, self.machine.following else { return }
            self.cut(keeping: keep)
        }
    }

    /// Drop the cells before the last `window`.
    func cut(keeping window: Int) {
        guard cells.count > window else { return }
        cells.removeFirst(cells.count - window)
        let first = firstIndex
        laidOut = laidOut.filter { $0 >= first }
        waiting = waiting.filter { $0 >= first }
        if let cursor = userCursor, cursor < first { userCursor = nil }
        segments.cut(before: first)
        regroup()
    }

    /// Off screen: no page is fetched for it, and a page that waits is dropped.
    func offScreen() {
        isShown = false
        topWanted = false
        page = nil
        preloadWait?.cancel()
        preloadWait = nil
    }

    /// On screen again (shown after being parked): a cut not made yet is not made.
    func onScreen() {
        cutting?.cancel()
        cutting = nil
        isShown = true
        fetchIfNeeded()
        preloadSoon()
    }

    /// The full text of a cell (tool output, an assistant's markdown).
    public func fullText(of index: Int) async throws -> String {
        try await client.cellText(session, index: index)
    }

    /// Fetch a tool cell's whole output, once, when only its tail is here.
    public func loadFullText(_ cell: CellModel) async {
        guard cell.isCut, !cell.streaming else { return }
        switch cell.fullTextState {
        case .loading, .loaded: return
        case .none, .failed: break
        }
        cell.loadingFullText()
        do {
            cell.loadedFullText(.success(try await fullText(of: cell.index)))
        } catch {
            cell.loadedFullText(.failure(error))
        }
    }

    // MARK: Open and closed

    /// The step and state of a tool cell.
    public func toolState(_ cell: CellModel) -> ToolCallState? {
        let node = agent(at: cell.index)
        return cell.step?.state(
            pending: pending, call: node?.call, requests: node?.pending ?? [])
    }

    /// Whether a cell's card or disclosure is open: what the user chose, else its default.
    /// Reasoning starts open with "Show reasoning"; a report is open until the next user
    /// message; a tool card opens by itself while its tool prints output, and stays open
    /// when it fails, except for `edit` and `write`; with "Tool steps: Open" every card
    /// with output is open.
    public func isOpen(_ cell: CellModel) -> Bool {
        if let open = cell.isOpen { return open }
        switch cell.kind {
        case .thinking: return showThinking
        case .report: return lastUserIndex.map { cell.index > $0 } ?? true
        case .tool:
            guard let step = cell.step, cell.textLen > 0 else { return false }
            if toolSteps == .open { return true }
            if step.staysClosed { return false }
            switch toolState(cell) ?? .running {
            case .running: return true
            // The failure rule (5.20): a failed call the turn went on from is a log line;
            // it opens by itself only as the last action of a turn that ended in failure,
            // or when it is the user's own `!command`.
            case .failed: return cell.summary?.byUser == true || endsFailedTurn(cell)
            case .waiting, .done, .denied, .stopped: return false
            }
        default: return false
        }
    }

    /// Whether a tool cell is the last action of a turn that ended in failure: nothing the
    /// agent did follows it before the turn's error.
    func endsFailedTurn(_ cell: CellModel) -> Bool {
        var i = cell.index + 1
        while let next = self.cell(at: i) {
            switch next.kind {
            case .notice where next.level == .error: return true
            case .notice, .divider, .report: i += 1
            default: return false
            }
        }
        return false
    }

    /// The user opens or closes a cell's card. Opening a tool card whose output was cut
    /// fetches all of it.
    public func setOpen(_ cell: CellModel, _ open: Bool) {
        cell.isOpen = open
        if open, cell.kind == .tool, cell.isCut {
            Task { await loadFullText(cell) }
        }
    }

    public func toggle(_ cell: CellModel) {
        setOpen(cell, !isOpen(cell))
    }

    public func isOpen(group first: Int) -> Bool {
        openGroups.contains(first)
    }

    public func toggle(group first: Int) {
        if openGroups.contains(first) {
            openGroups.remove(first)
        } else {
            openGroups.insert(first)
        }
    }

    /// Whether a step shows its trace: as the user chose, else while it is live.
    public func isOpen(step: TraceStep) -> Bool {
        stepsOpened[step.key] ?? step.state.isLive
    }

    /// The trace rows a step shows: none while folded; all of them once the user opened
    /// it; while it is live, its last `limits.trace_live_rows`.
    /// A batch of sub-agents shows a line for each while live (plan-parallel-agents 4.4).
    public func shownTrace(_ step: TraceStep) -> [Int] {
        guard isOpen(step: step) else { return [] }
        if stepsOpened[step.key] == true || step.agents > 1 { return step.cells }
        return Array(step.liveRows)
    }

    /// A click or Enter on a step's line: open it whole, or fold it.
    public func toggle(step: TraceStep) {
        stepsOpened[step.key] = !isOpen(step: step)
    }

    /// The meta of a step's line as it is spoken: "waiting", "live" or "3 actions · 0:08",
    /// with no plan count (the composer's shelf says where the plan is).
    public func meta(_ step: TraceStep) -> String {
        step.meta()
    }

    /// Whether the bubble of user message `index` should rise in: it just went out, and
    /// it is the first time it appears. True once.
    public func takeFresh(_ index: Int) -> Bool {
        guard freshUser == index else { return false }
        freshUser = nil
        return true
    }

    /// Whether user message `index` just went out and has not risen in yet.
    public func isFresh(_ index: Int) -> Bool { freshUser == index }

    /// Ctrl+T: show or hide reasoning, for every reasoning row.
    public func toggleThinking() {
        showThinking.toggle()
        for cell in cells where cell.kind == .thinking && cell.isOpen != nil {
            cell.isOpen = nil
        }
    }

    /// Ctrl+O: open or close the most recent tool.
    public func toggleLastTool() {
        guard let cell = cells.last(where: { $0.kind == .tool }) else { return }
        toggle(cell)
    }

    // MARK: Following

    /// The user scrolled the transcript.
    public func userScrolled(_ scroll: FollowState.Scroll, distanceFromEnd: Double) {
        handle(.scrolled(scroll, distanceFromEnd: distanceFromEnd))
    }

    /// The view was measured with no upward scroll: near the end, it follows again.
    public func settled(distanceFromEnd: Double) {
        handle(.settled(distanceFromEnd: distanceFromEnd))
    }

    /// The view measured where the content is: the machine tells the user's scrolling from
    /// the scroll view's own adjustments and counts new content (4.2). `placed`: the view
    /// is where the app had just put it, so nothing in it is the user's scrolling.
    /// `rebased`: the view kept the place read across cells put in or taken out above it;
    /// the sample replaces the geometry and is neither a scroll nor growth.
    public func sampled(_ sample: ScrollSample, placed: Bool = false, rebased: Bool = false) {
        if rebased {
            handle(.rebased(sample))
        } else {
            handle(placed ? .placed(sample) : .sampled(sample))
        }
    }

    /// The glide to the end that a jump started landed, or was given up.
    public func glideEnded() {
        handle(.glideEnded)
    }

    /// Where the waiting card's bottom edge is, in the viewport (0 at its top); nil when it
    /// left the layout.
    public func cardMoved(bottom: Double?) {
        cardBelow = bottom.map { $0 > machine.viewHeight + ScrollSample.epsilon }
        updateWaiting()
    }

    private func updateWaiting() {
        let waiting = !isGuest && !pending.isEmpty && (cardBelow ?? true)
        if waiting != machine.waiting { handle(.waiting(waiting)) }
    }

    /// The pill, End, or Session › Jump to Latest (⌘↓): back to the end, following.
    public func jumpToLatest() {
        handle(.jumped)
        endRequests &+= 1
    }

    /// The user sent a message (the transcript also notices the new message arriving).
    public func didSend() {
        handle(.sent)
        userCursor = nil
        endRequests &+= 1
    }

    // MARK: Moving between the user's messages

    /// The view laid out a row (`firstIndex`: its first cell) or let it go. A row within
    /// `runway` cells of the first one held fetches the page before it.
    public func rowAppeared(_ firstIndex: Int) {
        laidOut.insert(firstIndex)
        if firstIndex - self.firstIndex < runway { fetchIfNeeded() }
    }

    public func rowDisappeared(_ firstIndex: Int) { laidOut.remove(firstIndex) }

    /// Where ⌥↑ and ⌥↓ count from: the message they went to last while it is still in
    /// view; else the end while following; else the first row laid out.
    private var userReference: Int {
        if let userCursor, laidOut.contains(userCursor) { return userCursor }
        if follow.following { return Int.max }
        return laidOut.min() ?? Int.max
    }

    private var userIndices: [Int] { cells.filter { $0.kind == .user }.map(\.index) }

    /// ⌥↑: the user's message before the one in view, its top at the view's top. From the
    /// end, the latest. Before the first held, earlier cells are fetched first.
    public func previousUserMessage() async {
        let from = userReference
        if let target = userIndices.last(where: { $0 < from }) {
            scroll(toUser: target)
            return
        }
        guard hasEarlier else { return }
        try? await loadEarlier()
        if let target = userIndices.last(where: { $0 < from }) { scroll(toUser: target) }
    }

    /// ⌥↓: the user's message after the one in view; after the last, the end.
    public func nextUserMessage() {
        let from = userReference
        guard from != Int.max, let target = userIndices.first(where: { $0 > from }) else {
            userCursor = nil
            jumpToLatest()
            return
        }
        scroll(toUser: target)
    }

    private func scroll(toUser index: Int) {
        userCursor = index
        handle(.leftEnd)
        cellSerial &+= 1
        cellRequest = CellRequest(index: index, serial: cellSerial)
    }

    /// The inspector's "Show in the conversation" (a Plan row, plan-frontier 5.2): the row
    /// that holds cell `index` at the view's top, its step or group opened so the cell is
    /// drawn. Before the first cell held, earlier cells are fetched first; a cell the
    /// transcript does not have moves nothing.
    public func reveal(cell index: Int) async {
        while row(holding: index) == nil, index < firstIndex, hasEarlier {
            let before = firstIndex
            try? await loadEarlier()
            if firstIndex == before { break }
        }
        guard let row = row(holding: index) else { return }
        switch row {
        case .cell: break
        case .group(let group): openGroups.insert(group.cells.lowerBound)
        case .step(let step):
            if step.cells.contains(index) { stepsOpened[step.key] = true }
        }
        userCursor = nil
        handle(.leftEnd)
        cellSerial &+= 1
        cellRequest = CellRequest(index: index, row: row.id, serial: cellSerial)
    }

    /// The row that draws cell `index`: its own, its group's or its step's. Its turn is
    /// found first, by binary search.
    func row(holding index: Int) -> TranscriptRow? {
        segments.row(holding: index)
    }

    private func handle(_ event: FollowState.Event) {
        let wasFollowing = machine.following
        machine.handle(event)
        if machine.outward != follow.outward { follow = machine }
        // Back on the end: preloading resumes.
        if !wasFollowing, machine.following { preloadSoon() }
    }

    // MARK: Actions

    public func copy(_ text: String) {
        env.clipboard.copy(text)
    }

    /// "Manage usage" on a notice about ChatGPT plan usage: its settings in the browser.
    public func openUsage() {
        env.urls.open(SignIn.usageURL)
    }

    /// "Copy reply": the markdown of the assistant cells of the turn whose reply ends at
    /// `index`.
    public func copyReply(endingAt index: Int) async {
        var parts: [String] = []
        var i = index
        while let cell = cell(at: i), cell.kind != .user {
            if cell.kind == .assistant {
                let markdown = (try? await fullText(of: i)) ?? MarkdownText.plain(cell.blocks)
                parts.append(markdown)
            }
            i -= 1
        }
        copy(parts.reversed().joined(separator: "\n\n"))
    }

    /// A link in a message. A reference chip's `low:` link stays in the window: a handle
    /// scrolls to its block, a file's handle (`#6.f1:p3`) shows what the model was given
    /// of it, a `path:line` opens the file as a file chip does (F5-06). A link to a file
    /// (`low:file:`, `file:`, or a path with no scheme) opens the file the same way; any
    /// other goes to the system (a web page in the browser, `mailto:` in Mail).
    public func open(_ url: URL) {
        switch TranscriptRef.of(url) {
        case .handle(let handle)? where Handle(handle)?.file != nil: peek(handle)
        case .handle(let handle)?: request = .reveal(handle: handle)
        case .file(let path, _, _)?: openFile(path)
        case nil:
            if let path = TranscriptModel.filePath(of: url) {
                openFile(path)
            } else if url.scheme != nil {
                env.urls.open(url)
            }
        }
    }

    /// The path a link to a file names, percent-decoded once: a link with no scheme
    /// (`out/clip.mp4`, `/Users/me/clip.mp4`, `~/clip.mp4`, `out/my%20clip.mp4`) or a
    /// `file:` URL. `nil` for any other link, and for an anchor in the page (`#usage`).
    public nonisolated static func filePath(of url: URL) -> String? {
        switch url.scheme?.lowercased() {
        case nil:
            let text = url.absoluteString
            guard !text.isEmpty, !text.hasPrefix("#") else { return nil }
            return text.removingPercentEncoding ?? text
        case "file":
            let path = url.path
            return path.isEmpty ? nil : path
        default:
            return nil
        }
    }

    // MARK: References (F5-06)

    /// The handle of a row: its cell's, or for a group or a step its first tool's, so the
    /// gutter and "Copy reference" name what the row starts with.
    public func handle(of row: TranscriptRow) -> String? {
        switch row {
        case .cell(let i): return cell(at: i)?.handle
        case .group(let group):
            return group.cells.lazy.compactMap { self.cell(at: $0)?.handle }.first
        case .step(let step):
            return step.cells.lazy.compactMap { self.cell(at: $0)?.handle }.first
                ?? step.narration.flatMap { self.cell(at: $0.cell)?.handle }
        }
    }

    /// The cell a row's block menu acts on: its own, or a group's or step's last, so "Fork
    /// from here" takes the whole block.
    public func cell(of row: TranscriptRow) -> CellModel? {
        switch row {
        case .cell(let i): return cell(at: i)
        case .group(let group): return group.cells.reversed().lazy.compactMap(cell(at:)).first
        case .step(let step): return step.cells.reversed().lazy.compactMap(cell(at:)).first
        }
    }

    /// "Copy reference", or a click on a block's handle: `#6.3` on the clipboard.
    public func copyReference(_ handle: String) {
        guard !isGuest else { return }
        request = .copyReference(handle)
    }

    /// "Copy link": `low://session/{id}#6.3`, which opens the window on the block.
    public func copyLink(_ handle: String) {
        guard !isGuest else { return }
        copy(TranscriptRef.link(session: session, handle: handle))
    }

    /// "Quote in reply": the handle and the block's first line as a quote in the composer.
    public func quote(_ cell: CellModel) {
        guard !isGuest else { return }
        request = .quote(text: TranscriptRef.quote(handle: cell.handle, line: firstLine(of: cell)))
    }

    /// "Fork from here": a new session from this one's log up to and including the block's
    /// item (all of it when the block has none yet).
    public func fork(at cell: CellModel) {
        guard !isGuest else { return }
        request = .fork(item: cell.item ?? self.cells.last(where: { $0.item != nil })?.item)
    }

    /// The block's first line, for a quote: the message's, the reply's, the tool's title.
    func firstLine(of cell: CellModel) -> String {
        switch cell.kind {
        case .user: return cell.userText.lines.first.map(String.init) ?? ""
        case .assistant: return cell.blocks.first.map(MarkdownText.line) ?? ""
        case .tool:
            return cell.label ?? (cell.title.isEmpty ? (cell.summary?.title ?? "") : cell.title)
        default:
            return cell.text.split(separator: "\n").first.map(String.init) ?? cell.title
        }
    }

    /// The block with a handle (`#6`: the turn's message; `#6.3`: its third call): scroll to
    /// it and open it. A block before the cells held is found through `complete.refs`.
    public func reveal(handle text: String) async {
        guard let handle = Handle(text)?.description else { return }
        let held = cells.first { $0.handle == handle }
        var index = held?.index
        if index == nil, !isGuest {
            let found = try? await client.completeRefs(session, query: handle, limit: 1)
            index = found?.first { $0.handle == handle }?.cell
        }
        guard let index else { return }
        await reveal(cell: index)
        if let cell = cell(at: index), cell.kind == .tool, cell.textLen > 0 {
            setOpen(cell, true)
        }
    }

    /// The file a chip or a link names: relative to the session's folder unless absolute;
    /// `~/` is the home folder.
    public func url(of path: String) -> URL {
        var path = path
        if path == "~" || path.hasPrefix("~/") {
            path = FileManager.default.homeDirectoryForCurrentUser.path + path.dropFirst()
        }
        if path.hasPrefix("/") { return URL(fileURLWithPath: path).standardizedFileURL }
        let base = URL(fileURLWithPath: cwd.isEmpty ? "/" : cwd, isDirectory: true)
        return base.appendingPathComponent(path).standardizedFileURL
    }

    /// A file chip or a link to a file: the file's diff in the inspector when the session
    /// changed it and the diff has lines, else the file itself (`openOnDisk`) (5.22).
    public func openFile(_ path: String) {
        if let changed = changedPath(path) {
            request = .showDiff(path: changed)
        } else {
            openOnDisk(path)
        }
    }

    /// The file in the system's default application, a folder in the file manager. A file
    /// no application opens, or a program that would run, is shown selected in the file
    /// manager; one that is not there is said in a toast.
    func openOnDisk(_ path: String) {
        let url = url(of: path)
        guard fileExists(url) else {
            onToast?(TranscriptModel.openFailed(path))
            return
        }
        if env.urls.canOpen(url) {
            env.urls.openFile(url)
        } else {
            env.urls.reveal(url)
        }
    }

    /// The toast when a link's file is not there: "Could not open out/clip.mp4: it is not
    /// there".
    public nonisolated static func openFailed(_ path: String) -> String {
        "Could not open \(path): it is not there"
    }

    /// The paths of `changes` whose diff the inspector shows lines of: not the binary ones.
    nonisolated static func diffPaths(_ changes: [ChangedFile]) -> [String] {
        changes.filter { !$0.binary }.map(\.path)
    }

    /// The path as the session's changes name it, when the session changed the file.
    private func changedPath(_ path: String) -> String? {
        if changedPaths.contains(path) { return path }
        guard !changedPaths.isEmpty else { return nil }
        let full = url(of: path).path
        return changedPaths.first { url(of: $0).path == full }
    }

    /// "Show in the file manager": the folder the file is in.
    public func showInFolder(_ path: String) {
        env.urls.open(url(of: path).deletingLastPathComponent())
    }

    /// "Mention in the composer".
    public func mention(_ path: String) {
        guard !isGuest else { return }
        request = .mention(path: path)
    }

    /// "Rewind to here": the rewind dialog for a user message (6.10).
    public func rewind(to cell: CellModel) {
        guard !isGuest, cell.kind == .user, let item = cell.item else { return }
        let first = cell.userText.lines.first.map(String.init) ?? ""
        request = .rewind(item: item, firstLine: first)
    }

    /// A new session's suggestion: into the composer, not sent (6.12).
    public func suggest(_ text: String, plan: Bool = false) {
        guard !isGuest else { return }
        request = .compose(text: text, plan: plan)
    }

    /// Take the request, once.
    @discardableResult
    public func takeRequest() -> TranscriptRequest? {
        defer { request = nil }
        return request
    }

    /// A guest's request, carried out here: a reference's link goes to its block, a file
    /// chip opens the file (there is no Review tab of its own); the composer's, the
    /// inspector's, a rewind's and a fork's are the chat's, and are dropped.
    private func serveAsGuest() {
        guard let request = takeRequest() else { return }
        switch request {
        case .reveal(let handle):
            Task { await reveal(handle: handle) }
        case .showDiff(let path):
            openOnDisk(path)
        case .rewind, .mention, .compose, .fork, .quote, .copyReference, .attachAgain:
            break
        }
    }

    /// Sets an observed property only when its value changes.
    private func set<T: Equatable>(_ key: ReferenceWritableKeyPath<TranscriptModel, T>, _ value: T)
    {
        if self[keyPath: key] != value { self[keyPath: key] = value }
    }
}

/// The token file's `[limits]` and `[low_memory]` that paging reads (LowUI's
/// `Tokens.Limits`, which this package cannot see; `TranscriptPagingTests` keeps them equal
/// to docs/design/tokens.toml).
public enum TranscriptLimits {
    /// `transcript_page`: earlier cells fetched at a time.
    public static let page = 200
    public static let pageLowMemory = 100
    /// `transcript_page_max`: a page while the top of the transcript is in view.
    public static let pageMax = 500
    /// `transcript_runway`: fetch while the reader is this near the first cell held.
    public static let runway = 150
    public static let runwayLowMemory = 75
    /// `transcript_preload_max`: the cells a shown session holds by itself while it follows
    /// its end and no turn runs; none in low-memory mode.
    public static let preloadMax = 10_000
    public static let preloadMaxLowMemory = 0
}

/// A cell the transcript view scrolls to; `serial` tells two asks for the same cell apart.
public struct CellRequest: Hashable, Sendable {
    /// The cell asked for.
    public let index: Int
    /// The id of the row that draws it (`TranscriptRow.id`), which the view scrolls to:
    /// the cell's own row, or the group or step that holds it.
    public let row: Int
    public let serial: Int

    public init(index: Int, row: Int? = nil, serial: Int) {
        self.index = index
        self.row = row ?? index
        self.serial = serial
    }
}

/// What the transcript asks another part of the window to do.
public enum TranscriptRequest: Hashable, Sendable {
    /// "Rewind to here": the rewind dialog for the message with this item (6.10).
    case rewind(item: ItemID, firstLine: String)
    /// A file chip of a file the session changed: its diff in the inspector (5.22).
    case showDiff(path: String)
    /// "Mention in the composer" (5.22).
    case mention(path: String)
    /// A new session's suggestion: this text in the composer, not sent; `plan` also
    /// switches to Plan mode (6.12).
    case compose(text: String, plan: Bool)
    /// "Fork from here": a new session from this one's log up to and including the item
    /// (`nil`: all of it) (F5-08).
    case fork(item: ItemID?)
    /// "Quote in reply": the text as a quote in the composer (F5-06).
    case quote(text: String)
    /// "Copy reference", or a click on a block's handle: the handle on the clipboard.
    case copyReference(String)
    /// A reference chip or a link's `#6.3`: scroll to the block and open it.
    case reveal(handle: String)
    /// "Attach again" on a sent file's card: the stored file, in the tray.
    case attachAgain(blob: String, name: String)
}

/// A focus stop in the transcript (6.1.3): a row, or a code block inside an assistant
/// message, which Mod+C copies whole (5.22).
public struct TranscriptFocus: Hashable, Sendable {
    /// `TranscriptRow.id`.
    public var row: Int
    /// The code block's index in the message's blocks; `nil`: the row itself.
    public var code: Int?

    public init(row: Int, code: Int? = nil) {
        self.row = row
        self.code = code
    }
}

// MARK: Moving between blocks

extension TranscriptModel {
    /// Every focus stop, in reading order: each row, and after an assistant message its
    /// code blocks.
    public var focusStops: [TranscriptFocus] {
        var out: [TranscriptFocus] = []
        for row in rows {
            out.append(TranscriptFocus(row: row.id))
            guard case .cell(let index) = row, let cell = cell(at: index),
                cell.kind == .assistant
            else { continue }
            for (i, block) in cell.blocks.enumerated() {
                if case .code = block.kind { out.append(TranscriptFocus(row: row.id, code: i)) }
            }
        }
        return out
    }

    /// Up (`down` false) or Down with the transcript focused. The first arrow starts at the
    /// end while the view follows, else at the first block laid out.
    public func moveFocus(down: Bool) {
        let stops = focusStops
        guard !stops.isEmpty else { return }
        if let focus, let i = stops.firstIndex(of: focus) {
            self.focus = stops[down ? min(i + 1, stops.count - 1) : max(i - 1, 0)]
            return
        }
        if follow.following {
            focus = stops.last
        } else if let first = rows.first(where: { laidOut.contains($0.firstIndex) }) {
            focus = TranscriptFocus(row: first.id)
        } else {
            focus = stops.first
        }
    }

    /// The transcript lost keyboard focus: no ring.
    public func clearFocus() {
        focus = nil
    }

    /// Enter or Space on the focused block: open or close a tool, a group, reasoning or a
    /// report; a code block is copied. Whether there was something to do.
    @discardableResult public func activateFocus() -> Bool {
        guard let focus else { return false }
        if focus.code != nil, let text = focusedCopy {
            copy(text)
            return true
        }
        guard let row = rows.first(where: { $0.id == focus.row }) else { return false }
        switch row {
        case .group(let group):
            toggle(group: group.cells.lowerBound)
            return true
        case .step(let step):
            toggle(step: step)
            return true
        case .cell(let index):
            guard let cell = cell(at: index) else { return false }
            switch cell.kind {
            case .tool, .thinking, .report:
                toggle(cell)
                return true
            default:
                return false
            }
        }
    }

    /// What Mod+C copies with the transcript focused and nothing selected: all of the
    /// focused code block (5.22). `nil` when no code block has the focus.
    public var focusedCopy: String? {
        guard let focus, let block = focus.code, let cell = cell(at: focus.row),
            cell.blocks.indices.contains(block)
        else { return nil }
        return cell.blocks[block].plainText
    }
}
