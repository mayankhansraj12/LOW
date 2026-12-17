import Foundation
import LowClient
import LowProtocol
import Testing

@testable import LowModels

/// Holds a scripted answer until the test lets it go.
final class AttachGate: @unchecked Sendable {
    private let lock = NSLock()
    private var shut = true

    func open() { lock.withLock { shut = false } }

    func wait() async {
        while lock.withLock({ shut }) { try? await Task.sleep(for: .milliseconds(1)) }
    }
}

/// The sub-agent sheet on the Mac (ui-spec 6.18; the plan for seamless history, 5.4), on
/// `tests/fixtures/bridge/agents.jsonl`: a batch of four in turn 6, `toolu_02` live,
/// `toolu_01` finished and read from its log, `toolu_03`'s log removed, `toolu_04` queued.
@MainActor
@Suite("The sub-agent sheet: its view, its phases, closing, its keys and its words")
struct AgentSheetModelTests {
    static let parent: SessionID = AgentsModelTests.id
    /// `toolu_02`'s own session: live.
    static let live: SessionID = "20261202-1412-k3f9aq"
    static let project: ProjectID = "5c1e0a9f3b7d"

    /// The answers of `session.agent_attach` in the fixture, by call (the first for each).
    static func answers() throws -> [String: AgentAttached] {
        let fixture = try Fixture.named("agents")
        var asked: [Int: String] = [:]
        var out: [String: AgentAttached] = [:]
        for line in fixture.lines {
            if line.isRequest, line.method == "session.agent_attach", let id = line.id {
                asked[id] = line.message["params"]?["call"]?.stringValue
            } else if line.isReply, let id = line.id, let call = asked[id],
                let result = line.message["result"], out[call] == nil
            {
                out[call] = try result.decode(AgentAttached.self)
            }
        }
        return out
    }

    /// The app on a fake host with the fixture's session attached (not selected): its
    /// sub-agents answer `session.agent_attach` as the fixture does, after `gate` when one
    /// is given.
    @MainActor struct Harness {
        let host: FakeHost
        let app: AppModel
        let session: SessionModel
        let script: AgentsModelTests.Script

        /// Open the sheet on `call` of the fixture's session.
        func open(_ call: String) throws -> AgentSheetModel {
            try #require(app.openAgentSheet(call, in: AgentSheetModelTests.parent))
        }

        /// The fixture's parent updates with `seq` up to `last`, through the app.
        func parentUpdates(through last: Int) {
            app.apply(script.updates.filter { $0.seq <= last }.map { .session($0) })
        }

        var attaches: [String] {
            host.params(of: "session.agent_attach").compactMap { $0["call"]?.stringValue }
        }

        /// The views detached, the parent's own left out (a restart detaches it).
        var detaches: [String] {
            host.params(of: "session.detach").compactMap { $0["id"]?.stringValue }
                .filter { $0 != AgentSheetModelTests.parent.rawValue }
        }
    }

    static func harness(
        gate: AttachGate? = nil, host: FakeHost = FakeHost(), env: AppEnvironment? = nil
    ) async throws -> Harness {
        let script = try AgentsModelTests.script()
        let answers = try answers()
        host.reply(RPC.SessionAttach.self, with: script.state)
        host.reply(RPC.SessionDetach.self, with: Empty())
        host.reply(RPC.SessionOp.self, with: Empty())
        host.on(RPC.SessionAgentAttach.self) { params in
            await gate?.wait()
            guard let answer = answers[params.call] else {
                throw RPCError(.badParams, "\(params.call) is no sub-agent of this session")
            }
            return answer
        }
        let app = AppModel(client: host, env: env ?? .testing(now: AgentsModelTests.now))
        app.sessions.markOpened(parent)
        let session = try await app.sessions.show(parent, project: project)
        return Harness(host: host, app: app, session: session, script: script)
    }

    /// An assistant cell saying `words`.
    static func said(_ index: Int, _ words: String) -> Cell {
        Cell(
            index: index, version: index + 1, kind: .assistant, textLen: words.count,
            blocks: [Block(.paragraph, [Span(words)])])
    }

    // MARK: Opening

    @Test("opening attaches with the window and resets a guest transcript of the sub-agent's id")
    func opens() async throws {
        let h = try await Self.harness()
        h.app.openPalette { _ in }
        let sheet = try h.open("toolu_02")
        #expect(h.app.palette == nil, "one modal at a time")
        #expect(h.app.agentSheet === sheet)
        #expect(sheet.phase == .opening)
        #expect(sheet.session == Self.live, "the node names it before the host answers")
        #expect(sheet.head()?.title == "Check the lexer tests")
        await sheet.settle()

        let asked = h.host.params(of: "session.agent_attach")
        #expect(asked.count == 1)
        #expect(asked.first?["id"]?.stringValue == Self.parent.rawValue)
        #expect(asked.first?["call"]?.stringValue == "toolu_02")
        #expect(asked.first?["window"]?.intValue == 200)
        #expect(sheet.phase == .live)
        let t = try #require(sheet.transcript)
        #expect(t.isGuest)
        #expect(t.session == Self.live)
        #expect(t.isLoaded)
        #expect(t.cells.map(\.index) == [0, 1, 2, 3, 4])
        #expect(t.cells.first?.kind == .user, "its task is the first user cell")
        #expect(t !== h.session.transcript)
        #expect(sheet.notice == nil)
        // The head: the node from the parent's updates, the model from its own status.
        let head = try #require(sheet.head())
        #expect(head.chip == .live)
        #expect(head.line().hasPrefix("Sub-agent · Turn 6 · claude-sonnet · "))
        #expect(head.name == "Sub-agent: Check the lexer tests")
        #expect(sheet.canStop)
        #expect(sheet.log?.hasSuffix("20261202-1412-k3f9aq.jsonl") == true)
    }

    @Test("updates for the sub-agent's id reach its transcript, and no session model")
    func routesUpdates() async throws {
        let h = try await Self.harness()
        let sheet = try h.open("toolu_02")
        await sheet.settle()
        let t = try #require(sheet.transcript)
        h.app.apply([
            .session(SessionUpdate(id: Self.live, seq: 1, cells: [.put(Self.said(5, "Running."))]))
        ])
        #expect(t.cells.map(\.index) == [0, 1, 2, 3, 4, 5])
        #expect(sheet.seq == 1)
        #expect(h.app.sessions.model(for: Self.live) == nil)
        #expect(h.session.seq == 40)
        #expect(h.session.transcript.cells.count == 5)
        // The parent's own updates still reach the parent.
        h.parentUpdates(through: 41)
        #expect(h.session.seq == 41)
        #expect(t.cells.count == 6)
    }

    @Test("an update that arrives before the attach's answer is applied after it")
    func earlyUpdate() async throws {
        let gate = AttachGate()
        let h = try await Self.harness(gate: gate)
        let sheet = try h.open("toolu_02")
        try await Task.sleep(for: .milliseconds(20))
        #expect(sheet.attaching)
        h.app.apply([
            .session(SessionUpdate(id: Self.live, seq: 1, cells: [.put(Self.said(5, "Running."))])),
            // Older than the state the answer brings: dropped.
            .session(SessionUpdate(id: Self.live, seq: 0, cells: [.put(Self.said(9, "Stale."))])),
        ])
        #expect(sheet.transcript == nil)
        gate.open()
        await sheet.settle()
        let t = try #require(sheet.transcript)
        #expect(t.cells.map(\.index) == [0, 1, 2, 3, 4, 5])
        #expect(sheet.seq == 1)
        #expect(h.session.seq == 40)
    }

    @Test("a skipped seq attaches again; the transcript keeps its model and what it holds")
    func gap() async throws {
        let h = try await Self.harness()
        let sheet = try h.open("toolu_02")
        await sheet.settle()
        let t = try #require(sheet.transcript)
        let task = try #require(t.cells.first)
        h.app.apply([
            .session(SessionUpdate(id: Self.live, seq: 2, cells: [.put(Self.said(5, "Skipped."))]))
        ])
        await sheet.settle()
        #expect(h.attaches == ["toolu_02", "toolu_02"])
        #expect(h.host.params(of: "session.agent_attach").last?["window"]?.intValue == 200)
        #expect(sheet.transcript === t)
        #expect(t.cells.first === task, "a cell held keeps its model")
        #expect(t.cells.map(\.index) == [0, 1, 2, 3, 4])
        #expect(sheet.seq == 0)
        #expect(sheet.phase == .live)
        #expect(h.detaches.isEmpty, "attaching again replaces the view")
    }

    // MARK: Phases

    @Test("a queued sub-agent shows the queued phase, and attaches when it starts")
    func queued() async throws {
        let h = try await Self.harness()
        let sheet = try h.open("toolu_04")
        await sheet.settle()
        #expect(sheet.phase == .queued)
        #expect(h.attaches.isEmpty)
        #expect(sheet.notice?.title == "Queued")
        #expect(sheet.notice?.line == "It starts when another sub-agent finishes.")
        #expect(sheet.notice?.glyph == .queued)

        let own: SessionID = "20261202-1412-q4r7tn"
        h.host.on(RPC.SessionAgentAttach.self) { params in
            AgentAttached(
                call: params.call, session: own, live: true,
                state: SessionState(
                    id: own, cwd: "/p", totalCells: 1,
                    cells: [
                        Cell(
                            index: 0, version: 1, kind: .user, text: "Summarise the open issues.",
                            textLen: 26, item: 1)
                    ],
                    status: Status(busy: true, model: "anthropic/claude-sonnet")))
        }
        var node = try #require(h.session.agents.entry("toolu_04")?.node)
        node.status = .running
        node.session = own
        node.startedMs = 1_796_217_160_000
        h.app.apply([.session(SessionUpdate(id: Self.parent, seq: 41, agents: [node]))])
        #expect(sheet.phase == .opening)
        await sheet.settle()
        #expect(h.attaches == ["toolu_04"])
        #expect(sheet.phase == .live)
        #expect(sheet.transcript?.session == own)
        #expect(sheet.transcript?.cells.count == 1)
        #expect(sheet.notice == nil)
    }

    @Test("a log that is gone and a sub-agent never started show their phases")
    func missingAndNotStarted() async throws {
        let h = try await Self.harness()
        let sheet = try h.open("toolu_03")
        await sheet.settle()
        #expect(sheet.phase == .missing)
        #expect(sheet.transcript == nil)
        #expect(sheet.log == nil)
        #expect(
            sheet.notice?.title
                == "Its conversation is not shown: this sub-agent's log was removed. Its report is in the chat."
        )

        // Stopped while queued: never started, so there is nothing to attach to.
        h.parentUpdates(through: 44)
        sheet.show("toolu_04")
        await sheet.settle()
        #expect(sheet.phase == .notStarted)
        #expect(h.attaches == ["toolu_03"])
        #expect(sheet.notice?.title == "This sub-agent was not started")
        #expect(sheet.notice?.line == "")
        // Neither had a view, so closing detaches nothing.
        h.app.closeAgentSheet()
        await sheet.settle()
        #expect(h.detaches.isEmpty)
    }

    @Test("a finished sub-agent is read from its log, whole and at rest")
    func finished() async throws {
        let h = try await Self.harness()
        let sheet = try h.open("toolu_01")
        await sheet.settle()
        #expect(sheet.phase == .ended, "the host says it is not live")
        #expect(sheet.transcript?.cells.map(\.index) == [18, 19, 20, 21])
        #expect(sheet.transcript?.totalCells == 22)
        #expect(sheet.announcement == nil, "it ended before the sheet opened")
    }

    @Test("it ends while open: the phase changes and the words are said once")
    func endsWhileOpen() async throws {
        let h = try await Self.harness()
        let sheet = try h.open("toolu_02")
        await sheet.settle()
        h.parentUpdates(through: 41)
        #expect(sheet.phase == .live)
        #expect(sheet.head()?.chip == .needsApproval)
        #expect(sheet.needs?.request == 7)
        #expect(sheet.needs?.words == "Needs approval · bash cargo test lexer")
        #expect(sheet.transcript?.firstPending == nil, "the sheet answers no request")
        h.parentUpdates(through: 46)
        #expect(sheet.phase == .ended)
        #expect(sheet.announcement == "Sub-agent failed")
        #expect(!sheet.canStop)
        #expect(sheet.needs == nil)
        #expect(sheet.head()?.foot == "failed · the provider limited requests")
        // Its own last update, and the others' nodes, say nothing more.
        h.app.apply([.session(SessionUpdate(id: Self.live, seq: 1, status: Status(model: "m")))])
        h.parentUpdates(through: 47)
        #expect(sheet.phase == .ended)
        #expect(sheet.announcement == "Sub-agent failed")
        #expect(sheet.isOpen)
    }

    // MARK: Closing

    enum Close: String, CaseIterable, Sendable {
        case close, select, palette, disconnect, reconnect, truncate, closed
    }

    @Test(
        "closing, leaving the session, the palette, a disconnect and a rewind past it detach once",
        arguments: Close.allCases)
    func closes(_ how: Close) async throws {
        let h = try await Self.harness()
        let sheet = try h.open("toolu_02")
        await sheet.settle()
        let t = try #require(sheet.transcript)
        switch how {
        case .close: h.app.closeAgentSheet()
        case .select: await h.app.select(nil)
        case .palette: h.app.openPalette { _ in }
        case .disconnect: h.app.apply([.disconnected(reason: "gone", stderrTail: [])])
        case .reconnect: h.app.apply([.reconnected])
        case .truncate:
            h.app.apply([.session(SessionUpdate(id: Self.parent, seq: 41, truncate: 2))])
        case .closed: h.app.apply([.app(.sessionClosed(id: Self.parent))])
        }
        await sheet.settle()
        #expect(h.app.agentSheet == nil, "\(how)")
        #expect(!sheet.isOpen)
        #expect(h.detaches == [Self.live.rawValue], "\(how)")
        #expect(!t.isShown && !t.preloads, "its transcript fetches nothing more")
        // Once: closing again, or another update for it, sends nothing and changes nothing.
        sheet.close()
        h.app.closeAgentSheet()
        h.app.apply([
            .session(SessionUpdate(id: Self.live, seq: 1, cells: [.put(Self.said(5, "Late."))]))
        ])
        await sheet.settle()
        #expect(h.detaches == [Self.live.rawValue])
        #expect(t.cells.count == 5)
    }

    @Test("a rewind that keeps its cell leaves the sheet open")
    func rewindAfterIt() async throws {
        let h = try await Self.harness()
        let sheet = try h.open("toolu_02")
        await sheet.settle()
        h.app.apply([.session(SessionUpdate(id: Self.parent, seq: 41, truncate: 3))])
        await sheet.settle()
        #expect(h.app.agentSheet === sheet)
        #expect(sheet.calls == ["toolu_01", "toolu_02"])
        #expect(h.detaches.isEmpty)
    }

    @Test("closed while its attach is on its way: the view goes once the host answers")
    func closedWhileAttaching() async throws {
        let gate = AttachGate()
        let h = try await Self.harness(gate: gate)
        let sheet = try h.open("toolu_02")
        await eventually { !h.attaches.isEmpty }
        h.app.closeAgentSheet()
        try await Task.sleep(for: .milliseconds(20))
        #expect(h.detaches.isEmpty)
        gate.open()
        await sheet.settle()
        #expect(h.detaches == [Self.live.rawValue])
        #expect(sheet.transcript == nil)

        // Closed before its attach went out: nothing goes, so nothing needs undoing.
        let other = try h.open("toolu_01")
        h.app.closeAgentSheet()
        await other.settle()
        #expect(h.attaches == ["toolu_02"])
        #expect(h.detaches == [Self.live.rawValue])
    }

    @Test("Show in chat and Review in chat close the sheet and go to the chat; Stop stops it")
    func footActions() async throws {
        let h = try await Self.harness()
        var sheet = try h.open("toolu_02")
        await sheet.settle()
        sheet.stop()
        await h.session.agents.settle()
        #expect(h.host.params(of: "session.op").last?["op"]?["data"]?["call"] == "toolu_02")
        #expect(h.app.agentSheet === sheet, "stopping keeps it open")

        sheet.showInChat()
        await sheet.settle()
        await eventually { h.session.transcript.cellRequest != nil }
        #expect(h.app.agentSheet == nil)
        #expect(h.session.transcript.cellRequest?.index == 2)
        #expect(h.detaches == [Self.live.rawValue])

        h.parentUpdates(through: 41)
        sheet = try h.open("toolu_02")
        await sheet.settle()
        sheet.reviewInChat()
        await sheet.settle()
        #expect(h.app.agentSheet == nil)
        #expect(h.session.approvals.current?.id == 7)
        #expect(h.detaches == [Self.live.rawValue, Self.live.rawValue])
    }

    // MARK: Moving

    @Test("[ and ] walk the turn's sub-agents, and the view left is detached")
    func walks() async throws {
        let h = try await Self.harness()
        let sheet = try h.open("toolu_02")
        await sheet.settle()
        let first = try #require(sheet.transcript)
        #expect(sheet.calls == ["toolu_01", "toolu_02", "toolu_03", "toolu_04"])
        #expect(sheet.position == 2)
        #expect(sheet.positionWords == "2 of 4")
        #expect(sheet.hasPrevious && sheet.hasNext)

        sheet.next()
        await sheet.settle()
        #expect(sheet.call == "toolu_03")
        #expect(sheet.phase == .missing)
        #expect(sheet.transcript == nil)
        #expect(!first.isShown)
        #expect(h.detaches == [Self.live.rawValue])

        sheet.next()
        await sheet.settle()
        #expect(sheet.call == "toolu_04")
        #expect(sheet.phase == .queued)
        #expect(!sheet.hasNext)
        sheet.next()
        #expect(sheet.call == "toolu_04")

        sheet.previous()
        sheet.previous()
        await sheet.settle()
        #expect(sheet.call == "toolu_02")
        #expect(sheet.phase == .live)
        #expect(sheet.transcript !== first, "another sub-agent shown is a transcript reset")

        sheet.previous()
        await sheet.settle()
        #expect(sheet.call == "toolu_01")
        #expect(sheet.phase == .ended)
        #expect(sheet.position == 1 && !sheet.hasPrevious)
        sheet.previous()
        await sheet.settle()
        #expect(sheet.call == "toolu_01")
        // The first of two quick steps never went out.
        #expect(h.attaches == ["toolu_02", "toolu_03", "toolu_02", "toolu_01"])
        #expect(h.detaches == [Self.live.rawValue, Self.live.rawValue])
    }

    @Test("a sub-agent's line in the chat and Open transcript in the tab open the sheet")
    func openers() async throws {
        let h = try await Self.harness()
        h.session.transcript.openAgent("toolu_02")
        let sheet = try #require(h.app.agentSheet)
        #expect(sheet.call == "toolu_02")
        await sheet.settle()
        // Another one of the same session: the same sheet moves to it.
        h.session.agents.select(AgentTreeRows.agentKey("toolu_01"))
        h.session.agents.openTranscript()
        #expect(h.app.agentSheet === sheet)
        #expect(sheet.call == "toolu_01")
        await sheet.settle()
        #expect(h.detaches == [Self.live.rawValue])
        // A guest's own lines open nothing.
        sheet.transcript?.openAgent("toolu_02")
        #expect(sheet.call == "toolu_01")
    }

    // MARK: The guest

    @Test("its runway pages by the sub-agent's id; once closed it fetches nothing")
    func runway() async throws {
        let paging = PagingHost(id: "20261202-1412-r5k0aa", total: 1_000)
        let h = try await Self.harness(
            host: paging.fake, env: .testing(now: AgentsModelTests.now, preloads: true))
        let state = paging.state()
        paging.fake.on(RPC.SessionAgentAttach.self) { params in
            AgentAttached(call: params.call, session: state.id, live: true, state: state)
        }
        let sheet = try h.open("toolu_02")
        await sheet.settle()
        let t = try #require(sheet.transcript)
        #expect(t.firstIndex == 800)
        #expect(t.preloads, "while open it may preload")
        t.rowAppeared(820)
        await t.settle()
        let asked = paging.fake.params(of: "session.cells").map { $0["id"]?.stringValue }
        #expect(!asked.isEmpty && asked.allSatisfy { $0 == paging.id.rawValue })
        #expect(t.firstIndex <= 600)

        h.app.closeAgentSheet()
        let atClose = paging.pages.count
        #expect(!t.preloads)
        t.rowAppeared(t.firstIndex)
        t.topReached()
        // Past the wait of the preload the attach scheduled: it was called off.
        try await Task.sleep(for: .milliseconds(1_200))
        await t.settle()
        #expect(paging.pages.count == atClose)
    }

    @Test("a guest offers no rewind, fork, quote or reference, and never the new-session state")
    func guest() async throws {
        let env = AppEnvironment.testing()
        let script = try AgentsModelTests.script()
        let t = TranscriptModel(session: "sub", client: FakeHost(), env: env, isGuest: true)
        let host = TranscriptModel(session: "chat", client: FakeHost(), env: env)
        #expect(!t.showsNewSession && host.showsNewSession)
        let cells = [
            Cell(
                index: 0, version: 1, kind: .user, text: "Find the tokens.", textLen: 16,
                item: 1, handle: "#1"),
            Self.said(1, "Found."),
        ]
        var state = SessionState(
            id: "sub", cwd: "/p", totalCells: 2, cells: cells, status: Status(model: "m"),
            pending: script.updates[0].pending ?? [],
            changes: [ChangedFile(path: "src/lexer.rs", added: 2, removed: 1)])
        t.reset(state)
        state.id = "chat"
        host.reset(state)
        let user = try #require(t.cells.first)
        t.rewind(to: user)
        t.fork(at: user)
        t.quote(user)
        t.copyReference("#1")
        t.copyLink("#1")
        t.suggest("Try this")
        t.mention("src/lexer.rs")
        #expect(t.request == nil)
        #expect((env.clipboard as? MemoryClipboard)?.contents == nil)
        #expect(!t.showsNewSession)
        // Its requests are the chat's to answer.
        #expect(t.pending.count == 1)
        #expect(t.firstPending == nil && host.firstPending != nil)
        #expect(!t.follow.waiting)
        // A file it changed opens the file; a reference goes to its block here.
        t.fileExists = { _ in true }
        t.openFile("src/lexer.rs")
        #expect((env.urls as? RecordingURLOpener)?.opened.map(\.path) == ["/p/src/lexer.rs"])
        t.open(try #require(URL(string: "low:#1")))
        await eventually { t.cellRequest != nil }
        #expect(t.cellRequest?.index == 0)
        #expect(t.request == nil)
        // The same calls on the chat's own transcript ask the session for them.
        host.rewind(to: try #require(host.cells.first))
        #expect(host.request != nil)
    }

    // MARK: The demo's host

    @Test("FakeHost answers the demo's batch with a finished sub-agent of a dozen cells")
    func demo() async throws {
        let now = AgentsModelTests.now
        let end = Int(now.timeIntervalSince1970 * 1000) - 60_000
        let nodes = [
            AgentView(
                call: "self-test-agent-1", turn: 900, title: "Find where tokens are made",
                status: .done, steps: 12, actions: 11, tokensIn: 48_000, startedMs: end - 32_000,
                endedMs: end),
            AgentView(
                call: "self-test-agent-2", turn: 900, title: "Check the lexer tests",
                status: .failed, steps: 4, startedMs: end - 48_000, endedMs: end - 2_000,
                error: "the provider limited requests"),
        ]
        let fake = FakeHost()
        fake.replyAgentAttach(nodes)
        let answer = try await fake.attachAgent("p", call: "self-test-agent-1", window: 200)
        #expect(!answer.live && !answer.missing)
        #expect(answer.session == FakeHost.agentSession(nodes[0]))
        let state = try #require(answer.state)
        #expect(state.cells.count == 12 && state.totalCells == 12)
        #expect(state.cells.first?.kind == .user)
        #expect(state.cells.first?.text.hasPrefix("Find where tokens are made.") == true)
        #expect(Set(state.cells.map(\.kind)) == [.user, .assistant, .tool, .thinking])
        let four = try await fake.attachAgent("p", call: "self-test-agent-2", window: 4)
        #expect(four.state?.cells.map(\.index) == [8, 9, 10, 11])
        await #expect(throws: LowError.self) {
            _ = try await fake.attachAgent("p", call: "toolu_99", window: 200)
        }
        try await fake.detach(FakeHost.agentSession(nodes[0]))
        await #expect(throws: LowError.self) { try await fake.detach("another") }

        // Through the sheet, over a session that has the batch.
        let h = try await Self.harness()
        h.host.replyAgentAttach(nodes)
        h.session.agents.apply(SessionUpdate(id: Self.parent, seq: 0, agents: nodes))
        let sheet = try h.open("self-test-agent-1")
        await sheet.settle()
        #expect(sheet.phase == .ended)
        #expect(sheet.transcript?.cells.count == 12)
        #expect(sheet.calls == ["self-test-agent-1", "self-test-agent-2"])
        #expect(sheet.head()?.chip == .done)
    }

    // MARK: Words

    @Test("the head, the body's notice and what is said, as agents.json has them")
    func sheetWords() throws {
        let fixture = try AgentsWordsTests.ui("agents.json")
        let now = try #require(fixture["now_ms"] as? Int)
        let cases = try #require(fixture["sheets"] as? [[String: Any]])
        #expect(cases.count >= 10)
        for c in cases {
            let node = try AgentsWordsTests.decode(AgentView.self, c["node"]!)
            let h = AgentSheetWords.head(node, model: c["model"] as? String, nowMs: now)
            let notice: Any =
                AgentSheetWords.notice(node, missing: c["missing"] as? Bool ?? false).map {
                    n -> [String: Any] in
                    [
                        "glyph": n.glyph.map { $0.rawValue as Any } ?? NSNull(), "title": n.title,
                        "line": n.line,
                    ]
                } ?? NSNull()
            let got: [String: Any] = [
                "glyph": h.glyph.rawValue, "title": h.title, "chip": h.chip.rawValue,
                "chip_label": h.chip.label, "facts": h.facts.map { [$0.kind.rawValue, $0.text] },
                "line": h.line(), "narrow": h.line(narrow: true), "foot": h.foot,
                "value": h.value, "notice": notice,
                "ended": AgentSheetWords.ended(node.status).map { $0 as Any } ?? NSNull(),
            ]
            #expect(try AgentsWordsTests.same(got, c["words"]!), "\(c["name"] ?? "?"): \(got)")
        }
    }

    @Test("the sheet's words are low_view's")
    func words() throws {
        let words = try #require(
            try AgentsWordsTests.ui("words.json")["words"] as? [String: String])
        let pairs: [(String, String)] = [
            ("OPEN_TRANSCRIPT", AgentSheetText.openTranscript),
            ("SHOW_REPORT", AgentSheetText.showReport), ("SHEET_LIVE", AgentSheetText.live),
            ("SHEET_QUEUED", AgentSheetText.queued),
            ("SHEET_NEEDS_APPROVAL", AgentSheetText.needsApproval),
            ("SHEET_DONE", AgentSheetText.done), ("SHEET_FAILED", AgentSheetText.failed),
            ("SHEET_STOPPED", AgentSheetText.stopped), ("SHEET_TURN", AgentSheetText.turn(-9)),
            ("SHEET_STEP", AgentSheetText.step), ("SHEET_STEPS", AgentSheetText.steps(-9)),
            ("SHEET_STEPS_OF", AgentSheetText.steps(-9, of: -8)),
            ("SHEET_TOKENS", AgentSheetText.tokens("{tokens}")),
            ("SHEET_TOKENS_OF", AgentSheetText.tokens("{tokens}", of: "{m}")),
            ("SHEET_LOADING", AgentSheetText.loading),
            ("SHEET_QUEUED_LINE", AgentSheetText.queuedLine),
            ("SHEET_NOT_STARTED", AgentSheetText.notStarted),
            ("SHEET_LOG_GONE", AgentSheetText.logGone),
            ("SHEET_FINISHED_SAID", AgentSheetText.finishedSaid),
            ("SHEET_FAILED_SAID", AgentSheetText.failedSaid),
            ("SHEET_STOPPED_SAID", AgentSheetText.stoppedSaid),
            ("SHEET_CONVERSATION", AgentSheetText.conversation),
            ("PREVIOUS_AGENT", AgentSheetText.previous), ("NEXT_AGENT", AgentSheetText.next),
            ("CLOSE_AGENT_SHEET", AgentSheetText.close),
        ]
        for (key, swift) in pairs {
            let rust = try #require(words[key], "\(key) is not in words.json")
            let filled = rust.replacingOccurrences(of: "{n}", with: "-9")
                .replacingOccurrences(of: "{m}", with: key == "SHEET_STEPS_OF" ? "-8" : "{m}")
            #expect(filled == swift, "\(key)")
        }
    }
}
