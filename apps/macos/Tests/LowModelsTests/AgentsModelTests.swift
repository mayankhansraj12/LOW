import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// A session's sub-agents on the Mac (plan-parallel-agents 3.5, 4.2 to 4.7), replayed from
/// `tests/fixtures/bridge/agents.jsonl`: a batch of four, two of which ask, one stopped, one
/// whose log was removed.
@MainActor
@Suite("Sub-agents: the model of the Agents tab, the chip, the rows that wait, the queue")
struct AgentsModelTests {
    static let id: SessionID = "20261202-1405-p2m8xd"
    /// A few seconds after the fixture's batch started.
    static let now = Date(timeIntervalSince1970: 1_796_217_165)

    /// The fixture's attach state, its updates in order, and `session.agent`'s answers by
    /// call.
    struct Script {
        var state: SessionState
        var updates: [SessionUpdate]
        var details: [String: AgentDetail]
    }

    static func script() throws -> Script {
        let fixture = try Fixture.named("agents")
        var state: SessionState?
        var updates: [SessionUpdate] = []
        var asked: [Int: String] = [:]
        var details: [String: AgentDetail] = [:]
        for line in fixture.lines {
            if line.isRequest, line.method == "session.agent", let id = line.id {
                asked[id] = line.message["params"]?["call"]?.stringValue
            } else if line.isNotification, line.method == "session.update" {
                updates.append(try #require(line.message["params"]).decode(SessionUpdate.self))
            } else if line.isReply, let id = line.id, let result = line.message["result"] {
                if id == 1 { state = try result.decode(SessionState.self) }
                if let call = asked[id] { details[call] = try result.decode(AgentDetail.self) }
            }
        }
        return Script(state: try #require(state), updates: updates, details: details)
    }

    /// The session's parts that meet in the sub-agents, on one host and environment.
    @MainActor struct Parts {
        let host: FakeHost
        let agents: AgentsModel
        let approvals: ApprovalsModel
        let status: StatusModel
        let transcript: TranscriptModel

        func apply(_ update: SessionUpdate) {
            transcript.apply(update)
            approvals.apply(update)
            status.apply(update)
            agents.apply(update)
        }
    }

    static func parts(_ script: Script, env: AppEnvironment = .testing(now: now)) -> Parts {
        let host = FakeHost()
        host.reply(RPC.SessionOp.self, with: Empty())
        let details = script.details
        host.on(RPC.SessionAgent.self) { query in
            guard let d = details[query.call] else {
                throw LowError.rpc(RPCError(.badParams, "no sub-agent"))
            }
            return d
        }
        let parts = Parts(
            host: host,
            agents: AgentsModel(session: id, client: host, env: env),
            approvals: ApprovalsModel(session: id, client: host, env: env),
            status: StatusModel(session: id, client: host, env: env),
            transcript: TranscriptModel(session: id, client: host, env: env))
        parts.transcript.reset(script.state)
        parts.approvals.reset(script.state)
        parts.status.reset(script.state)
        parts.agents.reset(script.state)
        return parts
    }

    @Test("attached during a batch: four nodes, the chip, the head, the status line, the tab")
    func attached() throws {
        let p = Self.parts(try Self.script())
        #expect(p.agents.nodes.map(\.call) == ["toolu_01", "toolu_02", "toolu_03", "toolu_04"])
        #expect(p.agents.hasAgents && p.agents.hasTab && p.agents.isLive)
        #expect(p.agents.counts == AgentCounts(working: 3, queued: 1))
        let chip = try #require(p.agents.chip)
        #expect(chip.tone == .live && chip.label == "4 sub-agents" && chip.compact == "4")
        #expect(chip.value == "3 working, 1 queued")
        #expect(p.agents.headSummary == "3 working · 1 queued")
        let line = try #require(p.status.line())
        #expect(line.glyph == .spinner && line.text == "3 sub-agents working" && line.stops)
        #expect(line.detail.hasPrefix(" · 1 queued · "))
        // One step for the batch, live, its four calls.
        guard case .step(let step)? = p.transcript.rows.last else {
            Issue.record("no step")
            return
        }
        #expect(step.title == "4 sub-agents" && step.agents == 4 && step.state == .live)
        // The tree: the turn open, its four sub-agents, none opened.
        let rows = p.agents.rows()
        #expect(rows.map(\.key).first == "turn/6")
        #expect(rows.count == 5 && rows.last?.last == true)
    }

    @Test("a sub-agent asks: only its row waits, the chip and the line say so")
    func oneWaits() throws {
        let s = try Self.script()
        let p = Self.parts(s)
        p.apply(s.updates[0])
        let cell1 = try #require(p.transcript.cell(at: 1))
        let cell2 = try #require(p.transcript.cell(at: 2))
        #expect(p.transcript.toolState(cell2) == .waiting)
        #expect(p.transcript.toolState(cell1) == .running)
        #expect(p.agents.chip?.tone == .waiting)
        #expect(p.agents.chip?.label == "4 sub-agents · 1 waiting")
        let line = try #require(p.status.line())
        #expect(line.glyph == .approval && !line.stops)
        #expect(
            line.text == "2 sub-agents working" && line.detail == " · 1 waiting for you · 1 queued")
        guard case .step(let step)? = p.transcript.rows.last else {
            Issue.record("no step")
            return
        }
        #expect(step.state == .waiting)
    }

    @Test("selecting a live sub-agent asks for it once; its detail has the strip and facts")
    func selectLive() async throws {
        let s = try Self.script()
        let p = Self.parts(s)
        p.apply(s.updates[0])
        p.agents.select("agent/toolu_02")
        await p.agents.settle()
        p.agents.select("agent/toolu_02")
        await p.agents.settle()
        let asks = p.host.params(of: "session.agent")
        #expect(asks.count == 1)
        #expect(asks.first?["call"]?.stringValue == "toolu_02")
        let e = try #require(p.agents.entry("toolu_02"))
        #expect(e.steps.map(\.id) == ["toolu_c1", "toolu_c2", "toolu_c3"])
        #expect(e.prompt?.hasPrefix("Run the lexer tests") == true)
        let d = try #require(p.agents.detail())
        #expect(d.needs == .init(request: 7, words: "Needs approval · bash cargo test lexer"))
        #expect(d.factsHead == "So far" && d.canStop && d.report == nil)
        let facts = Dictionary(
            d.facts.map { ($0.label, $0.value) }, uniquingKeysWith: { a, _ in a })
        #expect(facts["Steps"] == "2 of 25")
        #expect(facts["Input tokens"] == "12.4K of 300K")
        #expect(facts["Output tokens"] == "310")
        #expect(facts["Cost"] == "$0.006")
        #expect(facts["Status"]?.hasPrefix("Waiting for your approval") == true)
        // Opened, its steps hang under it; a step's detail.
        p.agents.setOpen("agent/toolu_02", true)
        let keys = p.agents.rows().map(\.key)
        #expect(keys.contains("step/toolu_02/toolu_c3"))
        p.agents.select("step/toolu_02/toolu_c1")
        let step = try #require(p.agents.detail())
        #expect(step.title == "glob tests/**/*.rs" && step.result == "6 files.")
        #expect(step.facts.last?.value == "1 of 3 · 0.1 s")
    }

    @Test("two requests: Next request and the keys step through them; Review in chat shows one")
    func queue() throws {
        let s = try Self.script()
        let p = Self.parts(s)
        p.apply(s.updates[0])
        p.apply(s.updates[1])
        #expect(p.approvals.current?.id == 7 && p.approvals.moreWaiting == 1)
        p.approvals.step(forward: true)
        #expect(p.approvals.current?.id == 8)
        #expect(p.approvals.key(.next, ApprovalKeyContext(cardFocused: true)))
        #expect(p.approvals.current?.id == 7)
        #expect(!p.approvals.key(.previous, ApprovalKeyContext()))
        p.agents.reviewInChat(8)
        #expect(p.approvals.current?.id == 8)
        // Both rows wait; the others keep running.
        let waiting = (1...4).compactMap { p.transcript.cell(at: $0) }.map {
            p.transcript.toolState($0)
        }
        #expect(waiting == [.running, .waiting, .waiting, .running])
        // The request shown is answered: the card falls back to the oldest.
        p.apply(s.updates[2])
        #expect(p.approvals.current == nil && p.approvals.shown == nil)
    }

    @Test("the from-line's link names the sub-agent that asks")
    func fromLine() throws {
        let s = try Self.script()
        let p = Self.parts(s)
        p.apply(s.updates[0])
        var shown: String?
        p.approvals.onShowAgent = { shown = $0 }
        p.approvals.showAgent()
        #expect(shown == "toolu_02")
        p.agents.reveal(call: "toolu_02")
        #expect(p.agents.selected == "agent/toolu_02")
    }

    @Test("Stop this sub-agent sends Op::StopAgent with its call; an ended one is not stopped")
    func stop() async throws {
        let s = try Self.script()
        let p = Self.parts(s)
        p.agents.stop("toolu_04")
        await p.agents.settle()
        let ops = DockTestKit.ops(p.host)
        #expect(ops == [try DockTestKit.json(#"{"type":"stop_agent","data":{"call":"toolu_04"}}"#)])
        #expect(p.agents.stops == 1)
        for u in s.updates { p.apply(u) }
        p.agents.stop("toolu_04")
        await p.agents.settle()
        #expect(DockTestKit.ops(p.host).count == 1)
    }

    @Test("ended: the chip rests quiet, a finished one's steps are read, a removed log says so")
    func ended() async throws {
        let s = try Self.script()
        let p = Self.parts(s)
        for u in s.updates { p.apply(u) }
        let chip = try #require(p.agents.chip)
        #expect(chip.tone == .failed && chip.label == "4 sub-agents · 1 failed")
        #expect(chip.value == "1 done, 1 failed, 2 stopped")
        #expect(!p.agents.isLive)
        // The finished one: its newest steps from its log, and how many came before.
        p.agents.setOpen("agent/toolu_01", true)
        await p.agents.settle()
        let e = try #require(p.agents.entry("toolu_01"))
        #expect(e.trace == .loaded && e.earlier == 9 && e.steps.count == 3)
        let rows = p.agents.rows()
        #expect(
            rows.contains { $0.key == "earlier/toolu_01" && $0.title == "Show 9 earlier steps" })
        p.agents.select("agent/toolu_01")
        let done = try #require(p.agents.detail())
        #expect(done.factsHead == "In all" && !done.canStop)
        #expect(done.report == "Tokens are made in src/lexer.rs:88 (Lexer::next_token).")
        // The removed log.
        p.agents.select("agent/toolu_03")
        await p.agents.settle()
        let gone = try #require(p.agents.detail())
        #expect(gone.notice == AgentWordsText.logGone && gone.log == nil)
        #expect(
            gone.facts.contains { $0.label == "Stopped by" && $0.value == "the step limit (25)" })
        // The failed one says why.
        p.agents.select("agent/toolu_02")
        #expect(p.agents.detail()?.failure == "Failed: the provider limited requests")
    }

    @Test("a rewind drops the sub-agents whose cells it removes; the turn's end hides the chip")
    func rewind() throws {
        let s = try Self.script()
        let p = Self.parts(s)
        p.agents.select("agent/toolu_04")
        p.apply(SessionUpdate(id: Self.id, seq: 41, truncate: 3))
        #expect(p.agents.nodes.map(\.call) == ["toolu_01", "toolu_02"])
        #expect(p.agents.selected == nil)
        #expect(p.transcript.agentNodes.all.count == 2)
        var idle = s.state.status
        idle.busy = false
        idle.phase = .idle
        p.apply(SessionUpdate(id: Self.id, seq: 42, status: idle))
        #expect(p.agents.chip == nil && p.agents.counts == AgentCounts())
        #expect(p.agents.headSummary == "2 sub-agents in 1 turn")
    }

    @Test("the tab: there once a sub-agent was, or when asked; Agents falls back to Review")
    func tab() {
        let host = FakeHost()
        let env = AppEnvironment.testing()
        let agents = AgentsModel(session: "s", client: host, env: env)
        let inspector = InspectorModel(session: "s", client: host, env: env)
        #expect(!inspector.hasAgentsTab && inspector.tabs == [.changes, .plan, .context, .model])
        inspector.show(.agents)
        #expect(inspector.shownTab == .changes)
        agents.ask()
        #expect(inspector.hasAgentsTab && inspector.tabs.last == .agents)
        #expect(inspector.shownTab == .agents && !inspector.agentsLive)
    }

    @Test("the agents screen: the second sub-agent open and selected gives outline-agents' rows")
    func screen() async throws {
        let url = Fixture.directory.deletingLastPathComponent()
            .appendingPathComponent("ui/screens/agents.jsonl")
        let fixture = try Fixture(contentsOf: url)
        var state: SessionState?
        var detail: AgentDetail?
        for line in fixture.lines where line.isReply {
            guard let result = line.message["result"] else { continue }
            if result["agents"] != nil, result["cells"] != nil {
                state = try result.decode(SessionState.self)
            } else if result["missing"] != nil {
                detail = try result.decode(AgentDetail.self)
            }
        }
        let host = FakeHost()
        let answer = try #require(detail)
        host.on(RPC.SessionAgent.self) { _ in answer }
        let agents = AgentsModel(
            session: try #require(state).id, client: host, env: .testing(now: Self.now))
        agents.reset(try #require(state))
        agents.setOpen("agent/toolu_02", true)
        agents.select("agent/toolu_02")
        await agents.settle()
        #expect(
            agents.rows().map(\.name) == [
                "Turn 6", "Sub-agent: Find where tokens are made",
                "Sub-agent: Check the lexer tests",
                "glob tests/**/*.rs", "read tests/lexer.rs:1-150", "bash cargo test lexer",
                "Sub-agent: Read the parser docs", "Sub-agent: Summarise the open issues", "Turn 4",
            ])
        let d = try #require(agents.detail())
        #expect(d.name == "Sub-agent: Check the lexer tests")
        #expect(d.needs?.request == 7 && d.canStop && d.log != nil)
        #expect(agents.chip?.label == "4 sub-agents · 1 waiting")
        #expect(agents.headSummary == "2 working · 1 waiting · 1 queued")
    }

    @Test("Open transcript, a double-click and T open the selected sub-agent's transcript")
    func openTranscript() throws {
        let p = Self.parts(try Self.script())
        var opened: [String] = []
        p.agents.onOpenTranscript = { opened.append($0) }
        p.agents.openTranscript()
        #expect(opened.isEmpty, "nothing is selected")
        p.agents.select(AgentTreeRows.turnKey(6))
        p.agents.openTranscript()
        #expect(opened.isEmpty, "a turn is no sub-agent")
        p.agents.select(AgentTreeRows.agentKey("toolu_02"))
        p.agents.openTranscript()
        // A step's row opens its sub-agent's.
        p.agents.select("step/toolu_03/toolu_c1")
        p.agents.openTranscript()
        // "Open transcript" names its sub-agent; a call that is none opens nothing.
        p.agents.openTranscript("toolu_01")
        p.agents.openTranscript("toolu_99")
        #expect(opened == ["toolu_02", "toolu_03", "toolu_01"])
    }

    @Test("the sheet hears of the nodes after the update: a rewind that drops its sub-agent")
    func tellsTheSheet() throws {
        let s = try Self.script()
        let env = AppEnvironment.testing(now: Self.now)
        let p = Self.parts(s, env: env)
        let sheet = AgentSheetModel(parent: Self.id, call: "toolu_03", client: p.host, env: env)
        sheet.open()
        #expect(sheet.call == "toolu_03")
        #expect(sheet.calls == ["toolu_01", "toolu_02", "toolu_03", "toolu_04"])
        var closed = 0
        sheet.onClose = { closed += 1 }
        p.apply(SessionUpdate(id: Self.id, seq: 41, truncate: 4))
        #expect(sheet.isOpen && sheet.calls == ["toolu_01", "toolu_02", "toolu_03"])
        p.apply(SessionUpdate(id: Self.id, seq: 42, truncate: 3))
        #expect(!sheet.isOpen && closed == 1)
        p.apply(SessionUpdate(id: Self.id, seq: 43, truncate: 1))
        #expect(closed == 1)
    }
}
