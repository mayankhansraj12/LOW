import Foundation
import LowProtocol
import Testing

private func json<T: Encodable>(_ value: T) throws -> String {
    let e = Wire.encoder()
    e.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
    return String(decoding: try e.encode(value), as: UTF8.self)
}

private func decode<T: Decodable>(_ type: T.Type, _ text: String) throws -> T {
    try Wire.decode(type, from: Data(text.utf8))
}

@Suite("Wire details")
struct WireTests {
    @Test("ops are written exactly as the engine's serde writes them")
    func opShapes() throws {
        #expect(try json(Op.interrupt) == #"{"type":"interrupt"}"#)
        #expect(
            try json(Op.setReasoning(nil)) == #"{"data":{"level":null},"type":"set_reasoning"}"#)
        #expect(
            try json(Op.approval(request: 7, decision: .deny()))
                == #"{"data":{"decision":{"data":{},"type":"deny"},"request":7},"type":"approval"}"#
        )
        #expect(
            try json(Op.approval(request: 7, decision: .allowOnce))
                == #"{"data":{"decision":{"type":"allow_once"},"request":7},"type":"approval"}"#)
        #expect(
            try json(Op.revertFile(path: "src/a.rs"))
                == #"{"data":{"path":"src\/a.rs"},"type":"revert_file"}"#
                .replacingOccurrences(of: "\\/", with: "/"))
        #expect(
            try json(Op.command(.unpin(id: 2)))
                == #"{"data":{"command":{"data":{"id":2},"type":"unpin"}},"type":"command"}"#)
        #expect(
            try json(Op.setMode(.acceptEdits))
                == #"{"data":{"mode":"accept-edits"},"type":"set_mode"}"#)
    }

    @Test("a new session without a model writes model: null")
    func openSessionShapes() throws {
        #expect(
            try json(OpenSession.new(project: "p1"))
                == #"{"new":{"model":null,"project":"p1"}}"#)
        #expect(
            try json(OpenSession.resume(project: "p1", id: "s1"))
                == #"{"resume":{"id":"s1","project":"p1"}}"#)
        #expect(OpenSession.new(project: "p1").project == "p1")
    }

    @Test("style bits are left out when empty")
    func compactSpans() throws {
        #expect(try json(Span("plain")) == #"{"t":"plain"}"#)
        #expect(try json(Span("b", [.bold, .code])) == #"{"s":5,"t":"b"}"#)
        #expect(try decode(Span.self, #"{"t":"x","s":3}"#).s == [.bold, .italic])
        #expect(try json(TermRun(x: 2, "hi")) == #"{"t":"hi","x":2}"#)
        #expect(try json(TermCursor(x: 4, y: 21)) == "[4,21]")
    }

    @Test("values a newer host may send decode as unknown instead of failing")
    func lenientDecoding() throws {
        #expect(try decode(CellKind.self, #""hologram""#) == .unknown)
        #expect(try decode(SessionStatus.self, #""paused""#) == .unknown)
        #expect(try decode(PermissionMode.self, #""accept-edits""#) == .acceptEdits)
        #expect(
            try decode(AppEvent.self, #"{"type":"job","data":{"id":1}}"#) == .unknown(type: "job"))
        let patch = try decode(CellPatch.self, #"{"op":"splice","index":3}"#)
        #expect(patch == .unknown(op: "splice"))
        let block = try decode(Block.self, #"{"kind":"math","spans":[{"t":"x²"}]}"#)
        #expect(block.kind == .unknown("math"))
        let n = try decode(HostNotification.self, #"{"method":"host.frobnicate","params":{}}"#)
        #expect(n == .unknown(method: "host.frobnicate"))
        let external = try decode(ExternalRequest.self, #"{"kind":"teleport","to":"mars"}"#)
        #expect(external == .unknown(kind: "teleport"))
        #expect(try decode(SessionStatus.self, #""queued""#).isActive)
        // An unknown field is ignored.
        let cell = try decode(
            Cell.self,
            #"{"index":0,"version":1,"kind":"user","title":"","text":"hi","text_len":2,"blocks":[],"streaming":false,"later":true}"#
        )
        #expect(cell.text == "hi")
    }

    @Test("replies and notifications are told apart in one parse")
    func inbound() throws {
        let ok = Data(#"{"id":3,"result":{"text":"full output"}}"#.utf8)
        guard case .result(let id) = try Inbound.parse(ok) else {
            Issue.record("not a result")
            return
        }
        #expect(id == 3)
        #expect(try Inbound.result(CellText.self, from: ok).text == "full output")

        let empty = Data(#"{"id":4,"result":{}}"#.utf8)
        _ = try Inbound.result(Empty.self, from: empty)

        let failed = Data(
            #"{"id":5,"error":{"code":-32000,"kind":"locked","message":"busy"}}"#.utf8)
        guard case .failure(5, let e) = try Inbound.parse(failed) else {
            Issue.record("not a failure")
            return
        }
        #expect(e.kind == .locked)
        #expect(e.data == nil)

        let elsewhere = Data(
            #"{"id":6,"error":{"code":-32000,"kind":"locked","message":"open in a terminal","data":{"pid":4242,"app":"terminal"}}}"#
                .utf8)
        guard case .failure(6, let held) = try Inbound.parse(elsewhere) else {
            Issue.record("not a failure")
            return
        }
        #expect(held.data == ErrorData(pid: 4242, app: "terminal"))

        let note = Data(
            #"{"method":"app.event","params":{"type":"projects_changed"}}"#.utf8)
        guard case .notification(.appEvent(.projectsChanged)) = try Inbound.parse(note) else {
            Issue.record("not a notification")
            return
        }
    }

    @Test("requests carry id, method and params, never jsonrpc")
    func requestLine() throws {
        let line = try Wire.requestLine(id: 9, method: "session.seen", params: SessionRef(id: "s1"))
        let tree = try Wire.decode(JSONValue.self, from: line)
        #expect(tree == ["id": 9, "method": "session.seen", "params": ["id": "s1"]])
        #expect(try json(Empty()) == "{}")
    }

    @Test("whole numbers in free-form JSON go out as integers")
    func jsonNumbers() throws {
        #expect(try json(JSONValue.number(75)) == "75")
        #expect(try json(JSONValue.number(1.5)) == "1.5")
        let tree = try decode(JSONValue.self, #"{"a":[true,null,"x",2]}"#)
        #expect(tree["a"] == [true, nil, "x", 2])
        let settings = Settings(
            file: "/c", exists: true, config: ["ui": ["theme": "low-dark"]])
        #expect(settings.value("ui.theme") == "low-dark")
    }

    @Test("method names are unique, with long timeouts only where the plan says")
    func methodTable() {
        let names = RPC.all.map { $0.name }
        #expect(Set(names).count == names.count)
        #expect(names.count == 85)
        #expect(RPC.AttachStage.timeout == .seconds(120))
        #expect(RPC.AppDiagnostics.timeout == .seconds(90))
        #expect(RPC.SessionsFork.timeout == .seconds(60))
        #expect(RPC.UsageExport.timeout == .seconds(60))
        #expect(RPC.UsageUpdatePrices.timeout == .seconds(20))
        #expect(RPC.SessionOpen.timeout == .seconds(180))
        #expect(RPC.ModelsFiles.timeout == .seconds(60))
        #expect(RPC.McpRefresh.timeout == .seconds(60))
        #expect(RPC.SandboxCheck.timeout == .seconds(60))
        #expect(RPC.McpList.timeout == .seconds(10))
        #expect(RPC.SessionAttach.timeout == .seconds(10))
        #expect(RPC.method(named: "session.frobnicate") == nil)
    }

    @Test("server states keep the engine's shapes, and unknown ones decode as unknown")
    func localStates() throws {
        #expect(try json(LocalState.stopped) == #"{"type":"stopped"}"#)
        #expect(try json(LocalState.loading()) == #"{"data":{},"type":"loading"}"#)
        #expect(
            try decode(
                AppEvent.self,
                #"{"type":"server","data":{"model":"m","state":{"type":"ready","data":{"port":1,"ctx":2,"owned":true}}}}"#
            )
                == .server(model: "m", state: .ready(port: 1, ctx: 2, owned: true)))
        #expect(
            try decode(LocalState.self, #"{"type":"hibernating"}"#) == .unknown(type: "hibernating")
        )
        #expect(try decode(AppEvent.self, #"{"type":"models_changed"}"#) == .modelsChanged)
    }

    @Test("MCP servers, the sandbox's status and updates decode as the host writes them")
    func waveFive() throws {
        let sandbox = try decode(
            SandboxStatus.self,
            #"{"kind":"seatbelt","state":"verified","enabled":true,"network":false,"auto":true,"checked":"2026-11-28 22:10","probes":[{"name":"write_outside_refused","ok":true},{"name":"network_refused","ok":false,"detail":"connected"}]}"#
        )
        #expect(sandbox.state == .verified && sandbox.auto)
        #expect(sandbox.probes.map(\.ok) == [true, false])
        #expect(sandbox.reason == nil)
        #expect(
            try decode(
                AppEvent.self,
                #"{"type":"sandbox","data":{"kind":"none","state":"off","enabled":false,"network":false,"auto":false,"probes":[]}}"#
            )
                == .sandbox(SandboxStatus()))
        #expect(try decode(AppEvent.self, #"{"type":"mcp_changed"}"#) == .mcpChanged)
        #expect(try json(AppEvent.mcpChanged) == #"{"type":"mcp_changed"}"#)
        let server = try decode(
            McpServer.self,
            #"{"name":"tracker","scope":"user","transport":"http","target":"https://mcp.example.com/mcp","enabled":true,"state":"needs_oauth","key":"missing","tools_total":1,"offered":{"full":1,"lean":0},"spec_tokens":{"full":90,"lean":0},"tools":[{"name":"create_issue","exposed":"mcp__tracker__create_issue","offered":["full"],"hints":["destructive"]}]}"#
        )
        #expect(server.state == .needsOauth && server.key == .missing)
        #expect(server.tools.first?.offered == [.full])
        #expect(server.log == nil && server.protocol == nil)
        #expect(try decode(McpState.self, #""hibernating""#) == .unknown)
        #expect(try decode(ToolKind.self, #""mcp""#) == .mcp)
        #expect(try json(UpdateInfo(current: "0.2.0")) == #"{"current":"0.2.0"}"#)
    }

    @Test("session problems and remedies a newer host sends decode as unknown")
    func problems() throws {
        #expect(
            try decode(SessionProblem.self, #"{"kind":"gpu_lost","gpu":"m3"}"#)
                == .unknown(kind: "gpu_lost"))
        #expect(try decode(SessionProblem.self, #"{"kind":"llama_missing"}"#) == .llamaMissing)
        #expect(try decode(MemoryRemedy.self, #"{"kind":"buy_ram"}"#) == .unknown(kind: "buy_ram"))
        #expect(
            try decode(AppEvent.self, #"{"type":"config_problem","data":{}}"#)
                == .configProblem(nil))
        #expect(try json(Status(model: "m")).contains("compacting") == false)
        let status = try decode(
            Status.self,
            #"{"busy":false,"phase":"idle","phase_since_ms":0,"mode":"ask","model":"m","meter":{"window":0,"used":0,"reserved_output":0,"free":0,"by":{"system":0,"tools":0,"memory":0,"pins":0,"user":0,"assistant":0,"thinking":0,"tool_results":0,"images":0},"cached_prefix":0,"read_tps":0.0,"full_reread_secs":0.0,"warn_at":0,"compact_at":0,"epoch":0},"stats":{"turns":0,"requests":0,"usage":{"input":0,"cache_read":0,"cache_write":0,"output":0},"read_ms":0.0,"gen_ms":0.0,"tool_ms":0,"cost_usd":0.0},"compacting":true,"problem":{"kind":"context_full"}}"#
        )
        #expect(status.compacting && status.problem == .contextFull)
    }

    @Test("model refs split at the first slash")
    func modelRef() {
        let r = ModelRef("openrouter/meta-llama/llama-4")
        #expect(r?.provider == "openrouter")
        #expect(r?.model == "meta-llama/llama-4")
        #expect(ModelRef("nope") == nil)
    }

    @Test("in-app updates: install ways, the update job, its result and hello's update")
    func inAppUpdates() throws {
        let own = try decode(InstallUpdate.self, #"{"how":"own","kind":"mac_app"}"#)
        #expect(own == .own(kind: .macApp))
        #expect(try json(own) == #"{"how":"own","kind":"mac_app"}"#)
        let deb = try decode(
            InstallUpdate.self, #"{"how":"own","kind":"deb","asks_password":true}"#)
        #expect(deb == .own(kind: .deb, asksPassword: true))
        #expect(try json(deb) == #"{"asks_password":true,"how":"own","kind":"deb"}"#)
        let brew = try decode(
            InstallUpdate.self,
            #"{"how":"other","kind":"homebrew","why":"Homebrew updates it.","command":"brew upgrade low"}"#
        )
        #expect(
            brew
                == .other(kind: .homebrew, why: "Homebrew updates it.", command: "brew upgrade low")
        )
        #expect(
            try json(brew)
                == #"{"command":"brew upgrade low","how":"other","kind":"homebrew","why":"Homebrew updates it."}"#
        )
        // What a newer host may send.
        #expect(
            try decode(InstallUpdate.self, #"{"how":"store","kind":"mac_app_store"}"#)
                == .unknown(how: "store"))
        #expect(
            try decode(InstallUpdate.self, #"{"how":"own","kind":"flatpak"}"#)
                == .own(kind: .unknown))
        let info = try decode(
            UpdateInfo.self,
            #"{"current":"0.2.0","latest":"0.3.0","url":"https://x.invalid/r","install":{"how":"own","kind":"mac_app"}}"#
        )
        #expect(info.install == .own(kind: .macApp))
        #expect(try decode(UpdateInfo.self, #"{"current":"0.2.0"}"#).install == nil)

        #expect(try json(JobSpec.update) == #"{"kind":"update"}"#)
        #expect(try decode(JobSpec.self, #"{"kind":"update"}"#) == .update)
        let done = try decode(JobResult.self, #"{"kind":"update","version":"0.3.0"}"#)
        #expect(done == .update(UpdateDone(version: "0.3.0")))
        #expect(try json(done) == #"{"kind":"update","version":"0.3.0"}"#)
        let deb2 = JobResult.update(UpdateDone(version: "0.3.0", command: "sudo apt install x"))
        #expect(try decode(JobResult.self, try json(deb2)) == deb2)

        #expect(RPC.method(named: "app.update_restart")?.name == RPC.AppUpdateRestart.name)
        let outcome = try decode(UpdateOutcome.self, #"{"from":"0.2.0","to":"0.3.0"}"#)
        #expect(outcome == UpdateOutcome(from: "0.2.0", to: "0.3.0"))
        #expect(try json(outcome) == #"{"from":"0.2.0","to":"0.3.0"}"#)
        let failed = UpdateOutcome(from: "0.2.0", to: "0.2.0", error: "no room")
        #expect(try decode(UpdateOutcome.self, try json(failed)) == failed)
    }
}
