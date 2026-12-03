import Foundation
import LowClient
import LowProtocol
import Testing

@Suite("FakeHost and fixture playback")
struct FakeHostTests {
    @Test("calls are recorded and make a JSON round trip")
    func calls() async throws {
        let host = FakeHost()
        host.on(RPC.SessionSend.self) { params in
            SendResult(action: params.text.hasPrefix("/") ? .help : .sent)
        }
        let r = try await host.send("s1", text: "/help")
        #expect(r.action == .help)
        #expect(
            host.calls == [
                FakeHost.Call(method: "session.send", params: ["id": "s1", "text": "/help"])
            ])
    }

    @Test("replyAllowAll keeps a confirmation per project until it is forgotten")
    func allowAll() async throws {
        let host = FakeHost()
        host.replyAllowAll(AllowAllInfo(sandbox: true, askRules: ["bash(git push*)"]))
        let before = try await host.allowAllInfo(project: "5c1e0a9f3b7d")
        #expect(!before.acked && before.sandbox && before.askRules == ["bash(git push*)"])
        try await host.ackAllowAll(project: "5c1e0a9f3b7d")
        #expect(try await host.allowAllInfo(project: "5c1e0a9f3b7d").acked)
        #expect(try await !host.allowAllInfo(project: "9a2f61c04e88").acked)
        try await host.forgetAcks()
        #expect(try await !host.allowAllInfo(project: "5c1e0a9f3b7d").acked)
    }

    @Test("session.visible answers {} until a test scripts it")
    func visible() async throws {
        let host = FakeHost()
        try await host.visible("s1", false)
        #expect(
            host.calls == [
                FakeHost.Call(method: "session.visible", params: ["id": "s1", "visible": false])
            ])
        host.fail("session.visible", .notAttached, "s1 is not attached")
        await #expect(throws: LowError.self) { try await host.visible("s1", true) }
    }

    @Test("a missing handler answers unsupported; a thrown RPCError is the host's error")
    func errors() async throws {
        let host = FakeHost()
        await #expect(
            throws: LowError.rpc(
                RPCError(.unsupported, "FakeHost has no reply for `projects.list`"))
        ) {
            _ = try await host.projects()
        }
        host.fail(
            "session.attach", .locked, "open in a terminal",
            data: ErrorData(pid: 4242, app: "terminal"))
        do {
            _ = try await host.attach("s1", window: 200)
            Issue.record("expected an error")
        } catch let error as LowError {
            #expect(error.kind == .locked)
            #expect(error.data?.pid == 4242)
        }
    }

    @Test("a handler that does not answer in time fails with a timeout")
    func timeout() async throws {
        let host = FakeHost()
        host.on("session.seen") { _ in
            try await Task.sleep(for: .seconds(5))
            return [:]
        }
        do {
            _ = try await host.call(
                RPC.SessionSeen.self, SessionRef(id: "s1"), timeout: .milliseconds(20))
            Issue.record("expected a timeout")
        } catch let error as LowError {
            guard case .timeout(let method, _) = error else {
                Issue.record("expected a timeout, got \(error)")
                return
            }
            #expect(method == "session.seen")
        }
    }

    @MainActor
    @Test("events emitted before start arrive after it, in order")
    func eventOrder() async {
        let host = FakeHost()
        host.emit(.app(.projectsChanged))
        var got: [HostEvent] = []
        host.start { got.append(contentsOf: $0) }
        host.emit(.app(.notice(level: .info, text: "one")))
        host.emit(.app(.notice(level: .info, text: "two")))
        await host.settle()
        #expect(
            got == [
                .app(.projectsChanged), .app(.notice(level: .info, text: "one")),
                .app(.notice(level: .info, text: "two")),
            ])
    }

    @Test("every fixture loads, and its notifications decode")
    func fixturesLoad() throws {
        let names = try Fixture.names()
        #expect(names.contains("chat_basic"))
        for name in names {
            let fixture = try Fixture.named(name)
            #expect(!fixture.lines.isEmpty)
            _ = try fixture.events()
        }
    }

    @Test("the script prefers matching params and repeats the last reply quietly")
    func scriptMatching() throws {
        var script = FixtureScript(try Fixture.named("sidebar"))
        let archived: JSONValue = ["project": "9a2f61c04e88", "archived": true]
        // Asked second in the file, but matched first by its params.
        let notes = script.next("sessions.list", params: archived)
        #expect(notes?.request["params"] == archived)
        // The two status events follow the second reply in the file.
        #expect(notes?.after.count == 2)
        let first = script.next("sessions.list", params: ["project": "5c1e0a9f3b7d"])
        #expect(first?.after.isEmpty == true)
        let again = script.next("sessions.list", params: ["project": "5c1e0a9f3b7d"])
        #expect(again?.after.isEmpty == true)
        #expect(again?.reply != nil)
        #expect(script.next("session.frobnicate") == nil)
    }

    @Test("a fixture's reply is played back with the notifications around it")
    func playback() async throws {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("chat_basic"), on: host)
        let opened = try await host.openSession(
            .resume(project: "5c1e0a9f3b7d", id: "20261127-0915-k3f9aq"))
        #expect(opened.model == "local/granite-4.2-3b")
        let state = try await host.attach(opened.id, window: 200)
        #expect(state.totalCells == 2)
        do {
            _ = try await host.themes()
            Issue.record("chat_basic never calls themes.list")
        } catch let error as LowError {
            #expect(error.kind == .unsupported)
        }
    }
}

/// LowFakeHost speaks the protocol over real pipes, as `low host --stdio` would.
@Suite("LowFakeHost")
struct LowFakeHostTests {
    @Test("answers hello and shutdown on stdio")
    func stdio() throws {
        let binary = try #require(FakeHostBinary.url, "LowFakeHost is not built")
        let process = Process()
        process.executableURL = binary
        process.arguments = ["hello"]
        let input = Pipe()
        let output = Pipe()
        process.standardInput = input
        process.standardOutput = output
        try process.run()
        var reader = Lines(output.fileHandleForReading)

        let hello = try Wire.requestLine(
            id: 41, method: "hello",
            params: HelloParams(client: ClientInfo(name: "test", version: "0")))
        input.fileHandleForWriting.write(hello + Data("\n".utf8))
        let first = reader.next()
        let reply = try #require(first)
        guard case .result(41) = try Inbound.parse(reply) else {
            Issue.record("expected the reply to 41, got \(String(decoding: reply, as: UTF8.self))")
            return
        }
        #expect(try Inbound.result(Hello.self, from: reply).totalRamMb == 16384)

        let shutdown = try Wire.requestLine(id: 42, method: "shutdown", params: Empty())
        input.fileHandleForWriting.write(shutdown + Data("\n".utf8))
        let second = reader.next()
        let last = try #require(second)
        guard case .result(42) = try Inbound.parse(last) else {
            Issue.record("expected the reply to 42")
            return
        }
        process.waitUntilExit()
        #expect(process.terminationStatus == 0)
    }
}

@Suite("FakeHost usage ranges")
struct FakeHostUsageTests {
    @Test("usage.summary answers the range asked for, not always the summary's (bug 16)")
    func ranges() {
        var week = UsageSummary(
            from: "2026-11-23", to: "2026-11-29", prices: PricesInfo(version: "t"))
        week.series = ["2026-11-25", "2026-11-29"].map { UsagePoint(key: $0) }
        let year = FakeHost.usage(week, for: UsageQuery(range: .year))
        #expect(year.from == "2025-11-30" && year.to == "2026-11-29")
        #expect(year.series.count == 365)
        #expect(year.series.last?.key == "2026-11-29")
        let day = FakeHost.usage(week, for: UsageQuery(range: .day))
        #expect(day.from == "2026-11-29" && day.series.map(\.key) == ["2026-11-29"])
        let all = FakeHost.usage(week, for: UsageQuery(range: .all))
        #expect(all.from == "2026-11-23" && all.series.count == 7)
    }
}

/// Blocking line reads for the test.
private struct Lines {
    let handle: FileHandle
    var reader = LineReader()
    var ready: [Data] = []

    init(_ handle: FileHandle) { self.handle = handle }

    mutating func next() -> Data? {
        while ready.isEmpty {
            let more = handle.availableData
            if more.isEmpty { return reader.finish() }
            ready = reader.feed(more)
        }
        return ready.removeFirst()
    }
}
