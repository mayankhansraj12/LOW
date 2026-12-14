import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The background commands' words (plan-windows-shell 2.3) against the cases
/// `low_view::procs` meets (`tests/fixtures/ui/agents.json`'s `processes`), and the Agents
/// model's background commands replayed from `tests/fixtures/bridge/processes.jsonl`.
@MainActor
@Suite("Background commands: words as agents.json has them, and the Agents model")
struct ProcessWordsTests {
    static func processes() throws -> (now: Int, cases: [String: Any]) {
        let fixture = try AgentsWordsTests.ui("agents.json")
        let now = try #require(fixture["now_ms"] as? Int)
        return (now, try #require(fixture["processes"] as? [String: Any]))
    }

    static func cases(_ name: String) throws -> [[String: Any]] {
        try #require(try processes().cases[name] as? [[String: Any]])
    }

    @Test("a command's row words: glyph, title, command under a label, state, name, value")
    func nodes() throws {
        let now = try Self.processes().now
        let cases = try Self.cases("nodes")
        #expect(cases.count >= 10)
        for c in cases {
            let p = try AgentsWordsTests.decode(ProcessView.self, c["node"]!)
            let w = ProcessWords.row(p, nowMs: now)
            let got: [String: Any] = [
                "glyph": w.glyph.rawValue, "title": w.title,
                "command": w.command as Any? ?? NSNull(), "state": w.state, "name": w.name,
                "value": w.value,
            ]
            #expect(try AgentsWordsTests.same(got, c["words"]!), "\(c["name"] ?? "?"): \(got)")
        }
    }

    @Test("the section's rows and its actions")
    func sections() throws {
        let now = try Self.processes().now
        for c in try Self.cases("sections") {
            let ps = try AgentsWordsTests.decode([ProcessView].self, c["nodes"]!)
            let open = AgentOpenRows(try #require(c["open"] as? [String: Bool]))
            let rows = ProcessWords.rows(
                ps, open: open, agentsBelow: c["agents_below"] as? Bool ?? false, nowMs: now)
            let got: [[String: Any]] = rows.map { r in
                [
                    "key": r.key, "kind": r.kind.rawValue, "depth": r.depth,
                    "glyph": r.glyph?.rawValue as Any? ?? NSNull(), "title": r.title,
                    "doing": r.doing, "meta": r.meta, "open": r.open as Any? ?? NSNull(),
                    "last": r.last, "name": r.name, "proc": r.proc as Any? ?? NSNull(),
                ]
            }
            #expect(try AgentsWordsTests.same(got, c["rows"]!), "\(c["name"] ?? "?"): \(got)")
            let actions = ProcessWords.sectionActions(ps).map(\.rawValue)
            #expect(try AgentsWordsTests.same(actions, c["actions"]!), "\(c["name"] ?? "?")")
        }
    }

    @Test("the status line, the close dialog and the notice, by how many run")
    func counts() throws {
        for c in try Self.cases("counts") {
            let n = try #require(c["running"] as? Int)
            let got: [String: Any] = [
                "status": ProcessWords.status(n) as Any? ?? NSNull(),
                "close": ProcessWords.close(n) as Any? ?? NSNull(),
                "stopped": ProcessWords.stopped(n) as Any? ?? NSNull(),
            ]
            let want: [String: Any] = [
                "status": c["status"]!, "close": c["close"]!, "stopped": c["stopped"]!,
            ]
            #expect(try AgentsWordsTests.same(got, want), "\(n) running: \(got)")
        }
    }

    @Test("a bash row's tag and its start card's line")
    func tags() throws {
        for c in try Self.cases("tags") {
            let id = try #require(c["id"] as? String)
            let moved = try #require(c["moved"] as? Bool)
            #expect(ProcessWords.tag(id, moved: moved) == c["tag"] as? String)
            #expect(ProcessWords.card(id) == c["card"] as? String)
        }
        #expect(ProcessWords.moved("[moved to the background as b2 by the user]"))
        #expect(!ProcessWords.moved("Started in the background as b1 (pid 48213)."))
    }

    @Test("a command's actions, detail, clock and tail")
    func detail() {
        var p = ProcessView(
            id: "b1", call: "toolu_07", command: "npm run dev\n", label: "Start the dev server",
            startedMs: 1_000_000, lines: 42, bytes: 3120, log: "/tmp/b1.txt", cell: 1)
        let d = ProcessWords.detail(p, cell: 1, nowMs: 1_192_000)
        #expect(d.command == "npm run dev")
        #expect(d.actions == [.stop, .showOutput, .showInChat, .copyCommand, .openLog])
        #expect(d.facts.map(\.value) == ["running · 3:12 · 42 lines", "42 lines · 3.1 KB"])
        #expect(ProcessWords.nextTickMs([p], nowMs: 1_000_300) == 700)
        p.state = .exited
        p.log = nil
        #expect(ProcessWords.actions(p, inChat: false) == [.showOutput, .copyCommand])
        #expect(ProcessWords.nextTickMs([p], nowMs: 1_000_300) == nil)
        #expect(ProcessWords.tail("a\nb\nc\n", max: 2) == ("b\nc", 1))
        #expect(ProcessWords.tail("", max: 2) == ("", 0))
        #expect(ProcessWords.smallBytes(812) == "812 B")
    }

    // MARK: The model, from processes.jsonl

    static let id: SessionID = "20261214-1002-p3c8mk"

    struct Script {
        var state: SessionState
        var updates: [SessionUpdate]
        var output: ProcessOutput
    }

    static func script() throws -> Script {
        let fixture = try Fixture.named("processes")
        var state: SessionState?
        var updates: [SessionUpdate] = []
        var output: ProcessOutput?
        for line in fixture.lines {
            if line.isNotification, line.method == "session.update" {
                updates.append(try #require(line.message["params"]).decode(SessionUpdate.self))
            } else if line.isReply, let id = line.id, let result = line.message["result"] {
                if id == 1 { state = try result.decode(SessionState.self) }
                if id == 2 { output = try result.decode(ProcessOutput.self) }
            }
        }
        return Script(
            state: try #require(state), updates: updates, output: try #require(output))
    }

    static func model(_ script: Script) -> (FakeHost, AgentsModel) {
        let host = FakeHost()
        host.reply(RPC.SessionOp.self, with: Empty())
        host.reply(RPC.SessionProcessOutput.self, with: script.output)
        let env = AppEnvironment.testing(now: Date(timeIntervalSince1970: 1_797_250_012))
        let agents = AgentsModel(session: id, client: host, env: env)
        agents.reset(script.state)
        return (host, agents)
    }

    private func ops(_ host: FakeHost) throws -> [Op] {
        try host.params(of: "session.op").map { try #require($0["op"]).decode(Op.self) }
    }

    @Test("a session with only a background command has the tab, the section and the count")
    func tab() throws {
        let (_, agents) = Self.model(try Self.script())
        #expect(!agents.hasAgents && agents.hasProcesses && agents.hasTab && agents.hasRows)
        #expect(agents.runningProcesses == 1)
        #expect(agents.processStatus == "1 background command running")
        #expect(
            agents.closeQuestion
                == "This session has 1 background command running. Closing it stops it.")
        let rows = agents.rows()
        #expect(rows.map(\.key) == ["procs", "proc/b1"])
        #expect(rows[0].title == "Background commands · 1 running")
        #expect(rows[1].doing == "running · 0:12 · 3 lines")
    }

    @Test("Stop, Stop all, Copy command and the output, asked again only when it grew")
    func actions() async throws {
        let script = try Self.script()
        let (host, agents) = Self.model(script)
        agents.select("proc/b1")
        let d = try #require(agents.processDetail())
        #expect(d.actions.first == .stop)
        agents.showOutput("b1")
        await agents.settle()
        #expect(host.params(of: "session.process_output").count == 1)
        #expect(agents.outputs["b1"]?.text.contains("VITE") == true)
        // Asked again: nothing has changed.
        agents.showOutput("b1")
        await agents.settle()
        #expect(host.params(of: "session.process_output").count == 1)
        // An update with new counters reads it again while it shows.
        agents.apply(script.updates[0])
        await agents.settle()
        #expect(host.params(of: "session.process_output").count == 2)
        // Another row hides it; nothing more is read.
        agents.select("procs")
        #expect(agents.shownOutput == nil)
        // b2 joins (the moved call), then Stop all stops both.
        for u in script.updates.dropFirst() { agents.apply(u) }
        #expect(agents.processes.map(\.id) == ["b1", "b2"])
        var p = agents.process("b1")!
        p.state = .running
        var q = agents.process("b2")!
        q.state = .running
        agents.apply(SessionUpdate(id: Self.id, seq: 99, processes: [p, q]))
        #expect(agents.sectionActions == [.stopAll])
        agents.stopAllProcesses()
        agents.stopProcess("b1")
        await agents.settle()
        // Each op goes on its own task: their order is not kept.
        let sent = try ops(host)
        #expect(sent.count == 3)
        #expect(sent.filter { $0 == .stopProcess(id: "b1") }.count == 2)
        #expect(sent.filter { $0 == .stopProcess(id: "b2") }.count == 1)
        #expect(agents.processStops == 2)
        agents.background(call: "toolu_11")
        await agents.settle()
        #expect(try ops(host).last == .backgroundCall(call: "toolu_11"))
    }

    @Test("Show output from the start card: the command's call reveals it with its output")
    func reveal() async throws {
        let (host, agents) = Self.model(try Self.script())
        agents.reveal(call: "toolu_07")
        await agents.settle()
        #expect(agents.selected == "proc/b1")
        #expect(agents.shownOutput == "b1")
        #expect(agents.asked)
        #expect(host.params(of: "session.process_output").count == 1)
    }
}
