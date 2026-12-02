import Darwin
import Foundation
import LowClient
import LowProtocol
import Testing

/// What the transport costs, measured against LowFakeHost and printed as `[overhead]` lines.
/// The bounds are loose so a loaded machine passes; run alone for clean numbers:
///
///   scripts/swift.sh test --filter OverheadTests
///
/// Delivery is a hop to the main queue, so these measure whatever else holds it: in a
/// parallel run, the UI tests that pump the run loop hold it for seconds at a time. CI
/// runs the tests one at a time (`--no-parallel`) for that reason.
@Suite("Transport overhead", .serialized)
@MainActor
struct OverheadTests {
    /// Host write to main-actor delivery, per notice.
    private func latencies(_ recorder: Recorder, from first: Int = 0) -> [UInt64] {
        zip(recorder.events, recorder.deliveredAt).dropFirst(first).compactMap { event, at in
            event.noticeSentAt.map { at > $0 ? at - $0 : 0 }
        }
    }

    private func report(_ what: String, _ values: [UInt64]) {
        print(
            "[overhead] \(what): p50 \(ms(percentile(values, 0.5))), "
                + "p99 \(ms(percentile(values, 0.99))), max \(ms(values.max() ?? 0)) "
                + "(\(values.count) samples)")
    }

    @Test("a burst of 1000 notices: write to main-actor delivery")
    func burst() async throws {
        let host = try HostConnection.fake()
        defer { host.close() }
        let recorder = Recorder()
        host.start(into: recorder)
        _ = try await host.fake("echo")
        _ = try await host.fake("emit", ["count": 1000])
        try await recorder.wait("the burst") { recorder.events.count == 1000 }
        let values = latencies(recorder)
        report("burst of 1000, in \(recorder.batches.count) batches", values)
        #expect(percentile(values, 0.99) < 250_000_000)
    }

    @Test("single notices 20 ms apart: one hop each")
    func paced() async throws {
        let host = try HostConnection.fake()
        defer { host.close() }
        let recorder = Recorder()
        host.start(into: recorder)
        _ = try await host.fake("echo")
        _ = try await host.fake("emit", ["count": 50, "every_ms": 20])
        try await recorder.wait("the notices") { recorder.events.count == 50 }
        let values = latencies(recorder)
        report("single notices, in \(recorder.batches.count) batches", values)
        #expect(percentile(values, 0.5) < 50_000_000)
    }

    @Test("request round trips, one at a time")
    func roundTrips() async throws {
        let host = try HostConnection.fake()
        defer { host.close() }
        _ = try await host.fake("echo")
        var values: [UInt64] = []
        for i in 0..<500 {
            let start = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
            _ = try await host.fake("echo", ["i": JSONValue(i)])
            values.append(clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - start)
        }
        report("fake.echo round trip", values)
        #expect(percentile(values, 0.5) < 50_000_000)
    }

    @Test("throughput: 20000 notices in one burst")
    func throughput() async throws {
        let host = try HostConnection.fake()
        defer { host.close() }
        let recorder = Recorder()
        host.start(into: recorder)
        _ = try await host.fake("echo")
        let start = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
        _ = try await host.fake("emit", ["count": 20_000])
        try await recorder.wait("the notices", timeout: .seconds(30)) {
            recorder.events.count == 20_000
        }
        let took = clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - start
        let rate = Double(20_000) / (Double(took) / 1e9)
        print(
            "[overhead] 20000 notices in \(ms(took)), \(Int(rate)) a second, "
                + "\(recorder.batches.count) batches")
        #expect(took < 10_000_000_000)
    }

    @Test("5 MB: a reply and a notice")
    func fiveMegabytes() async throws {
        let host = try HostConnection.fake()
        defer { host.close() }
        let recorder = Recorder()
        host.start(into: recorder)
        _ = try await host.fake("echo")
        let start = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
        let reply = try await host.fake("big", ["bytes": 5_000_000])
        let replyTook = clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - start
        #expect(reply["text"]?.stringValue?.utf8.count == 5_000_000)

        _ = try await host.fake("emit", ["count": 1, "bytes": 5_000_000])
        try await recorder.wait("the big notice") { recorder.events.count == 1 }
        let notice = latencies(recorder).first ?? 0
        print(
            "[overhead] 5 MB reply: \(ms(replyTook)) from call to decoded result; "
                + "5 MB notice: \(ms(notice)) from write to delivery")
        #expect(replyTook < 5_000_000_000)
    }
}
