import Darwin
import Foundation
import LowClient
import LowProtocol
import Testing
import os

/// The LowFakeHost this build made. SwiftPM puts every product of a build in one directory,
/// the test bundle among them; `LOW_FAKE_HOST_BIN` overrides it.
enum FakeHostBinary {
    private final class Marker {}

    static let url: URL? = {
        if let path = ProcessInfo.processInfo.environment["LOW_FAKE_HOST_BIN"], !path.isEmpty {
            return URL(fileURLWithPath: path)
        }
        var candidates = [
            Bundle(for: Marker.self).bundleURL.deletingLastPathComponent()
                .appendingPathComponent("LowFakeHost")
        ]
        var package = URL(fileURLWithPath: #filePath)
        for _ in 0..<3 { package.deleteLastPathComponent() }
        for dir in [
            ".build/out/Products/Debug", ".build/debug", ".build/arm64-apple-macosx/debug",
            ".build/x86_64-apple-macosx/debug",
        ] {
            candidates.append(
                package.appendingPathComponent(dir).appendingPathComponent("LowFakeHost"))
        }
        return candidates.first(where: HostLocator.isExecutable)
    }()
}

extension HostConnection {
    /// A connection to LowFakeHost playing `fixture`.
    static func fake(
        _ fixture: String = "hello", _ arguments: [String] = [],
        supervisor: Supervisor = Supervisor(), stderrLines: Int = 50,
        maxLineBytes: Int = 64 << 20
    ) throws -> HostConnection {
        let binary = try #require(FakeHostBinary.url, "LowFakeHost is not built")
        return HostConnection(
            .init(
                executable: binary, arguments: [fixture] + arguments, supervisor: supervisor,
                stderrLines: stderrLines, maxLineBytes: maxLineBytes))
    }

    /// Call one of LowFakeHost's `fake.*` methods; with no `timeout`, 10 seconds scaled by
    /// `Slowdown`.
    @discardableResult
    func fake(_ name: String, _ params: JSONValue = [:], timeout: Duration? = nil)
        async throws -> JSONValue
    {
        try await call(
            "fake.\(name)", params, as: JSONValue.self,
            timeout: timeout ?? Slowdown.duration(.seconds(10)))
    }

    @MainActor func start(into recorder: Recorder) {
        start { recorder.record($0) }
    }
}

/// What `start(deliver:)` hands the app, batch by batch.
@MainActor final class Recorder {
    private(set) var batches: [[HostEvent]] = []
    /// Batches delivered anywhere but the main thread. Must stay 0.
    private(set) var offMain = 0
    /// When each event was delivered: CLOCK_UPTIME_RAW nanoseconds, the clock LowFakeHost
    /// stamps its notices with.
    private(set) var deliveredAt: [UInt64] = []

    var events: [HostEvent] { batches.flatMap { $0 } }

    func record(_ batch: [HostEvent]) {
        if pthread_main_np() == 0 { offMain += 1 }
        let now = clock_gettime_nsec_np(CLOCK_UPTIME_RAW)
        batches.append(batch)
        deliveredAt.append(contentsOf: repeatElement(now, count: batch.count))
    }

    func count(_ match: (HostEvent) -> Bool) -> Int {
        events.filter(match).count
    }

    /// Poll until `condition` holds; fail after `timeout`.
    func wait(
        _ what: String, timeout: Duration = .seconds(10), until condition: () -> Bool
    ) async throws {
        do {
            try await eventually(what, timeout: timeout, condition)
        } catch let error as TimedOut {
            throw TimedOut(what: "\(error.what); events so far: \(events)")
        }
    }
}

struct TimedOut: Error, CustomStringConvertible {
    let what: String

    var description: String { "timed out waiting for \(what)" }
}

/// Poll until `condition` holds; throw `TimedOut` after `timeout` (scaled by `Slowdown`).
@MainActor func eventually(
    _ what: String, timeout: Duration = .seconds(10), _ condition: () -> Bool
) async throws {
    let deadline = ContinuousClock.now + Slowdown.duration(timeout)
    while !condition() {
        guard ContinuousClock.now < deadline else { throw TimedOut(what: what) }
        try await Task.sleep(for: .milliseconds(2))
    }
}

/// Things that finish in some order, from any task.
final class Log: Sendable {
    private let items = OSAllocatedUnfairLock(initialState: [String]())

    func add(_ item: String) {
        items.withLock { $0.append(item) }
    }

    var all: [String] { items.withLock { $0 } }
}

extension HostEvent {
    var noticeText: String? {
        if case .app(.notice(_, let text)) = self { return text }
        return nil
    }

    /// The index LowFakeHost's `fake.emit` puts first in a notice.
    var noticeIndex: Int? {
        noticeText.flatMap { $0.split(separator: " ").first }.flatMap { Int($0) }
    }

    /// When LowFakeHost wrote the notice (CLOCK_UPTIME_RAW ns).
    var noticeSentAt: UInt64? {
        guard let parts = noticeText?.split(separator: " "), parts.count >= 2 else { return nil }
        return UInt64(parts[1].prefix { $0.isNumber })
    }

    var isDisconnection: Bool {
        if case .disconnected = self { return true }
        return false
    }
}

extension JSONValue {
    init(_ number: Int) {
        self = .number(Double(number))
    }

    init(strings: [String]) {
        self = .array(strings.map { .string($0) })
    }
}

/// A fresh directory under the system's temporary directory.
func temporaryDirectory(_ tag: String) throws -> URL {
    let url = FileManager.default.temporaryDirectory
        .appendingPathComponent(
            "low-client-\(tag)-\(UUID().uuidString.prefix(8))", isDirectory: true)
    try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
    return url
}

/// Nanoseconds as milliseconds, for reports.
func ms(_ nanoseconds: UInt64) -> String {
    String(format: "%.2f ms", Double(nanoseconds) / 1e6)
}

func percentile(_ values: [UInt64], _ p: Double) -> UInt64 {
    guard !values.isEmpty else { return 0 }
    let sorted = values.sorted()
    return sorted[min(sorted.count - 1, Int(Double(sorted.count - 1) * p))]
}
