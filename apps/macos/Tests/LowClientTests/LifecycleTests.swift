import Darwin
import Foundation
import LowClient
import LowProtocol
import Testing

private let me = ClientInfo(name: "LowClientTests", version: "1")

/// What happens when a host exits, on its own or because it was told to, over real pipes
/// to LowFakeHost processes.
@Suite("HostConnection lifecycle")
@MainActor
struct LifecycleTests {
    @Test("a crash fails waiting calls, reports the stderr tail, and a new host answers")
    func crashAndRestart() async throws {
        let host = try HostConnection.fake("hello", ["--log-requests"])
        defer { host.close() }
        let recorder = Recorder()
        host.start(into: recorder)
        _ = try await host.hello(client: me)
        let first = try #require(host.processIdentifier)

        let waiting = Task { try await host.fake("sleep", ["ms": 10_000]) }
        try await eventually("the host reading the sleep") {
            host.stderrTail.contains { $0.hasPrefix("request fake.sleep ") }
        }
        let log = (1...60).map { "log line \($0)" }
        let gone = LowError.disconnected("the host exited with status 3")
        await #expect(throws: gone) {
            try await host.fake("exit", ["status": 3, "stderr": JSONValue(strings: log)])
        }
        await #expect(throws: gone) { try await waiting.value }

        try await recorder.wait("the new host") { recorder.events.contains(.reconnected) }
        let disconnected = HostEvent.disconnected(
            reason: "the host exited with status 3", stderrTail: Array(log.suffix(50)))
        #expect(recorder.events == [disconnected, .reconnected])
        #expect(recorder.offMain == 0)

        let second = try #require(host.processIdentifier)
        #expect(second != first)
        // The supervisor said hello to the new host as the app had.
        try await eventually("the new host's log of its hello") {
            host.stderrTail.contains {
                $0.hasPrefix("request hello ") && $0.contains("\"name\":\"LowClientTests\"")
            }
        }
        #expect(try await host.hello(client: me).protocol == 1)
    }

    @Test("a host stopped by a signal is reported as such")
    func killed() async throws {
        let host = try HostConnection.fake()
        defer { host.close() }
        let recorder = Recorder()
        host.start(into: recorder)
        _ = try? await host.fake("exit", ["signal": JSONValue(Int(SIGKILL))])
        try await recorder.wait("the new host") { recorder.events.contains(.reconnected) }
        #expect(
            recorder.events.first
                == .disconnected(reason: "the host was stopped by signal 9", stderrTail: []))
    }

    @Test("an exit is reported even when a process the host started holds its pipes open")
    func childHoldsPipes() async throws {
        let host = try HostConnection.fake()
        defer { host.close() }
        let recorder = Recorder()
        host.start(into: recorder)
        // A child that outlives the test by far: the exit must be reported while it lives.
        let child = try await host.fake(
            "spawn", ["argv": JSONValue(strings: ["/bin/sleep", "300"])])
        let pid = try #require(child["pid"]?.intValue)
        defer { kill(pid_t(pid), SIGKILL) }

        let start = ContinuousClock.now
        await #expect(throws: LowError.disconnected("the host exited with status 3")) {
            try await host.fake("exit")
        }
        try await recorder.wait("the new host") { recorder.events.contains(.reconnected) }
        // Half a second of quiet pipes, not the child's life: it still holds them.
        #expect(kill(pid_t(pid), 0) == 0, "the child still runs")
        #expect(ContinuousClock.now - start < Slowdown.duration(.seconds(3)))
        #expect(try await host.fake("echo", ["n": 3])["n"] == 3)
    }

    @Test("restarts stay within the budget; restart() starts one anyway")
    func budget() async throws {
        // A window far longer than the test, however slowly the machine runs it.
        let host = try HostConnection.fake(
            supervisor: Supervisor(limit: 2, window: .seconds(3600)))
        defer { host.close() }
        let recorder = Recorder()
        host.start(into: recorder)
        let reconnects = { recorder.count { $0 == .reconnected } }
        for round in 1...2 {
            _ = try? await host.fake("exit")
            try await recorder.wait("restart \(round)") { reconnects() == round }
        }
        _ = try? await host.fake("exit")
        try await recorder.wait("the third exit") { recorder.count(\.isDisconnection) == 3 }
        try await Task.sleep(for: .milliseconds(300))
        #expect(reconnects() == 2)
        #expect(host.processIdentifier == nil)
        await #expect(throws: LowError.disconnected("the host exited with status 3")) {
            try await host.fake("echo")
        }

        host.restart()
        try await recorder.wait("a restart by hand") { reconnects() == 3 }
        #expect(try await host.fake("echo", ["n": 2])["n"] == 2)
    }

    @Test("a new host that does not answer hello in time is stopped and counts as failed")
    func silentNewHost() async throws {
        let rules = Supervisor(limit: 1, window: .seconds(60), helloTimeout: .milliseconds(200))
        let host = try HostConnection.fake(
            "hello", ["--delay-ms", "hello=10000"], supervisor: rules)
        defer { host.close() }
        let recorder = Recorder()
        host.start(into: recorder)
        _ = try await host.fake("echo")
        _ = try? await host.fake("exit")
        try await recorder.wait("two disconnects") { recorder.count(\.isDisconnection) == 2 }
        let reasons = recorder.events.compactMap { event -> String? in
            if case .disconnected(let reason, _) = event { return reason }
            return nil
        }
        #expect(
            reasons == [
                "the host exited with status 3",
                "the host did not answer hello within \(Duration.milliseconds(200))",
            ])
        try await Task.sleep(for: .milliseconds(200))
        #expect(!recorder.events.contains(.reconnected))
        #expect(host.processIdentifier == nil)
    }

    @Test("close() ends the host's input: it answers what waits, exits 0, and stays down")
    func closeEndsInput() async throws {
        let host = try HostConnection.fake("hello", ["--log-requests"])
        let recorder = Recorder()
        host.start(into: recorder)
        _ = try await host.fake("echo")
        let waiting = Task { try await host.fake("sleep", ["ms": 10_000]) }
        // The host has the call before its input ends, however long the call took to go.
        try await eventually("the host reading the sleep") {
            host.stderrTail.contains { $0.hasPrefix("request fake.sleep ") }
        }

        host.close()
        #expect(await host.waitForExit() == HostExit(status: 0))
        // As the real host does at the end of its input, it answered the waiting call.
        await #expect(throws: LowError.rpc(RPCError(.cancelled, "the host is shutting down"))) {
            try await waiting.value
        }
        try await Task.sleep(for: .milliseconds(200))
        #expect(recorder.events.isEmpty)
        #expect(host.processIdentifier == nil)
        await #expect(throws: LowError.disconnected("the connection was closed")) {
            try await host.fake("echo")
        }
    }

    @Test("shutdown: the host replies and exits 0; no event, no new host")
    func shutdown() async throws {
        let host = try HostConnection.fake("hello")
        let recorder = Recorder()
        host.start(into: recorder)
        _ = try await host.hello(client: me)
        try await host.shutdown()
        #expect(await host.waitForExit() == HostExit(status: 0))
        try await Task.sleep(for: .milliseconds(200))
        #expect(recorder.events.isEmpty)
        #expect(host.processIdentifier == nil)
        await #expect(throws: LowError.disconnected("the host was shut down")) {
            try await host.hello(client: me)
        }
    }
}
