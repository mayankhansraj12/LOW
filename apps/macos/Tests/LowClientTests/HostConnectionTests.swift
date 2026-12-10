import Darwin
import Foundation
import LowClient
import LowProtocol
import Testing
import os

private let me = ClientInfo(name: "LowClientTests", version: "1")

/// `HostConnection` over real pipes to LowFakeHost processes. Tests that time the
/// transport run off the main actor, so other tests keeping it busy do not skew them; those
/// that watch delivery run on it.
@Suite("HostConnection")
struct HostConnectionTests {
    @Test("typed replies are matched to their calls by id, many at once")
    func repliesByID() async throws {
        let host = try HostConnection.fake("chat_basic")
        defer { host.close() }
        #expect(host.processIdentifier == nil, "a host starts on first use")

        async let hello = host.hello(client: me)
        async let projects = host.projects()
        async let sessions = host.sessions(in: "5c1e0a9f3b7d")
        async let state = host.attach("20261127-0915-k3f9aq", window: 200)
        let (h, p, s, a) = try await (hello, projects, sessions, state)
        #expect(h.protocol == 1 && h.totalRamMb == 16384)
        #expect(p.map(\.id) == ["5c1e0a9f3b7d", "9a2f61c04e88"])
        #expect(s.first?.id == "20261127-0915-k3f9aq")
        #expect(a.totalCells == 2)

        try await withThrowingTaskGroup(of: (Int, JSONValue).self) { group in
            for i in 0..<100 {
                group.addTask {
                    (
                        i,
                        try await host.fake("sleep", ["ms": JSONValue(i % 9), "tag": JSONValue(i)])
                    )
                }
            }
            for try await (i, reply) in group {
                #expect(reply["tag"]?.intValue == i)
            }
        }
    }

    @Test("a slow reply holds up neither a fast one nor the reader")
    func outOfOrder() async throws {
        let host = try HostConnection.fake("chat_basic", ["--delay-ms", "session.attach=1500"])
        defer { host.close() }
        _ = try await host.fake("echo")
        let done = Log()
        let start = ContinuousClock.now
        let attach = Task {
            let state = try await host.attach("20261127-0915-k3f9aq", window: 200)
            done.add("attach")
            return state
        }
        let slow = Task {
            let reply = try await host.fake("sleep", ["ms": 1000, "tag": "slow"])
            done.add("sleep")
            return reply
        }
        try await Task.sleep(for: .milliseconds(30))
        let hello = try await host.hello(client: me)
        done.add("hello")
        #expect(ContinuousClock.now - start < .milliseconds(900))
        #expect(hello.version == "0.2.2")
        #expect(try await slow.value["tag"] == "slow")
        #expect(try await attach.value.totalCells == 2)
        #expect(done.all == ["hello", "sleep", "attach"])
    }

    @MainActor
    @Test("a burst of notifications reaches the main actor in order, as one batch")
    func oneBatchPerBurst() async throws {
        let host = try HostConnection.fake()
        defer { host.close() }
        let recorder = Recorder()
        host.start(into: recorder)
        _ = try await host.fake("echo")

        // Keep the main thread busy while the burst arrives, as a slow frame would: the whole
        // burst must then come in one main-queue hop.
        let replied = OSAllocatedUnfairLock(initialState: false)
        Task.detached {
            _ = try? await host.fake("emit", ["count": 1000])
            replied.withLock { $0 = true }
        }
        while !replied.withLock({ $0 }) { usleep(500) }

        try await recorder.wait("1000 notices") { recorder.events.count == 1000 }
        #expect(recorder.batches.count == 1)
        #expect(recorder.offMain == 0)
        #expect(recorder.events.compactMap(\.noticeIndex) == Array(0..<1000))

        // Nothing is delivered while nothing arrives.
        try await Task.sleep(for: .milliseconds(200))
        #expect(recorder.batches.count == 1)
    }

    @MainActor
    @Test("batches are delivered in order on the main thread; events before start wait for it")
    func deliveryOrder() async throws {
        let host = try HostConnection.fake()
        defer { host.close() }
        _ = try await host.fake("emit", ["count": 3])
        let recorder = Recorder()
        host.start(into: recorder)
        try await recorder.wait("the early notices") { recorder.events.count == 3 }
        #expect(recorder.batches.count == 1)

        for _ in 0..<20 {
            _ = try await host.fake("emit", ["count": 50])
        }
        try await recorder.wait("every notice") { recorder.events.count == 3 + 20 * 50 }
        #expect(recorder.offMain == 0)
        let indices = recorder.events.dropFirst(3).compactMap(\.noticeIndex)
        #expect(indices == (0..<20).flatMap { _ in Array(0..<50) })
        #expect(recorder.batches.count <= 1 + 20 * 50)
    }

    @Test("a call without a reply in time fails with a timeout; the late reply is dropped")
    func timeout() async throws {
        let host = try HostConnection.fake()
        defer { host.close() }
        _ = try await host.fake("echo")
        let start = ContinuousClock.now
        await #expect(throws: LowError.timeout(method: "fake.sleep", after: .milliseconds(100))) {
            try await host.fake("sleep", ["ms": 400], timeout: .milliseconds(100))
        }
        let took = ContinuousClock.now - start
        #expect(took >= .milliseconds(100) && took < .milliseconds(400))
        try await Task.sleep(for: .milliseconds(400))
        #expect(try await host.fake("echo", ["n": 7])["n"] == 7)
    }

    @Test("cancelling the calling task ends the call at once")
    func cancellation() async throws {
        let host = try HostConnection.fake()
        defer { host.close() }
        _ = try await host.fake("echo")
        let call = Task { try await host.fake("sleep", ["ms": 5000]) }
        try await Task.sleep(for: .milliseconds(30))
        let start = ContinuousClock.now
        call.cancel()
        await #expect(throws: CancellationError.self) { try await call.value }
        #expect(ContinuousClock.now - start < .seconds(1))
        #expect(try await host.fake("echo", ["n": 8])["n"] == 8)
    }

    @MainActor
    @Test("5 MB lines: a reply, a notification and a request")
    func fiveMegabyteLines() async throws {
        let host = try HostConnection.fake()
        defer { host.close() }
        let recorder = Recorder()
        host.start(into: recorder)
        let size = 5_000_000

        let reply = try await host.fake("big", ["bytes": JSONValue(size)])
        #expect(reply["text"]?.stringValue?.utf8.count == size)

        _ = try await host.fake("emit", ["count": 1, "bytes": JSONValue(size)])
        try await recorder.wait("the big notice") { recorder.events.count == 1 }
        #expect(recorder.events.first?.noticeText?.utf8.count == size)

        let text = String(repeating: "y", count: size)
        let echo = try await host.fake("echo", ["text": .string(text)])
        #expect(echo["text"]?.stringValue == text)
    }

    @Test("a line over the limit is dropped and the connection carries on")
    func overLimit() async throws {
        let host = try HostConnection.fake(maxLineBytes: 1 << 20)
        defer { host.close() }
        await #expect(throws: LowError.timeout(method: "fake.big", after: .milliseconds(300))) {
            try await host.fake("big", ["bytes": JSONValue(2 << 20)], timeout: .milliseconds(300))
        }
        #expect(try await host.fake("big", ["bytes": 1000])["text"]?.stringValue?.count == 1000)
    }

    @MainActor
    @Test("lines that do not read are skipped; a reply that does not read fails its call at once")
    func unreadable() async throws {
        let host = try HostConnection.fake()
        defer { host.close() }
        let recorder = Recorder()
        host.start(into: recorder)
        let junk = [
            "not json", "{}", "[1,2]", "{\"id\":\"seven\",\"result\":{}}",
            "{\"id\":999999,\"result\":{}}", "{\"method\":\"future.event\",\"params\":{}}",
            "{\"method\":\"app.event\",\"params\":{\"type\":\"from_the_future\",\"data\":{}}}",
        ]
        _ = try await host.fake("raw", ["lines": JSONValue(strings: junk)])
        try await recorder.wait("the unknown app event") { !recorder.events.isEmpty }
        #expect(recorder.events == [.app(.unknown(type: "from_the_future"))])

        let start = ContinuousClock.now
        do {
            let broken = "{\"id\":$ID,\"error\":{\"no\":\"kind\"}}"
            try await host.fake("raw", ["lines": JSONValue(strings: [broken]), "reply": false])
            Issue.record("expected a bad reply")
        } catch LowError.badReply(let method, _) {
            #expect(method == "fake.raw")
        }
        #expect(ContinuousClock.now - start < .seconds(2))

        do {
            _ = try await host.call("fake.echo", ["x": 1], as: Hello.self, timeout: .seconds(5))
            Issue.record("expected a bad reply")
        } catch LowError.badReply(let method, _) {
            #expect(method == "fake.echo")
        }
        #expect(try await host.fake("echo", ["n": 9])["n"] == 9)
    }

    @MainActor
    @Test("a host that cannot start is reported, and calls fail at once")
    func cannotStart() async throws {
        let missing = URL(fileURLWithPath: "/nonexistent/low")
        let host = HostConnection(.init(executable: missing, supervisor: Supervisor(limit: 0)))
        defer { host.close() }
        let recorder = Recorder()
        host.start(into: recorder)
        try await recorder.wait("the disconnect") { !recorder.events.isEmpty }
        guard case .disconnected(let reason, let tail)? = recorder.events.first else {
            Issue.record("expected a disconnect, got \(recorder.events)")
            return
        }
        #expect(reason.hasPrefix("cannot start /nonexistent/low"))
        #expect(tail.isEmpty)
        await #expect(throws: LowError.disconnected(reason)) { try await host.fake("echo") }
        #expect(await host.waitForExit() == nil)
    }

    @MainActor
    @Test("the stderr tail keeps the last lines, without colour codes, long lines cut")
    func stderrTail() async throws {
        let host = try HostConnection.fake(stderrLines: 3)
        defer { host.close() }
        let long = String(repeating: "e", count: 10_000)
        let lines = ["one", "\u{1B}[1;31mtwo\u{1B}[0m in red", "", "three", long]
        _ = try await host.fake("stderr", ["lines": JSONValue(strings: lines)])
        let expected = ["two in red", "three", String(long.prefix(4096))]
        try await eventually("the tail") { host.stderrTail == expected }
    }
}
