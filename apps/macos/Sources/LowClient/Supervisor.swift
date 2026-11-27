import Foundation
import LowProtocol

/// When `HostConnection` starts a new host after one exits unexpectedly (a crash, a kill, a
/// host that would not start): at once, but at most `limit` times within `window`; past
/// that, as soon as the oldest of those restarts leaves the window. A new host has
/// `helloTimeout` to answer `hello`, or it is stopped and counts as failed.
public struct Supervisor: Sendable, Hashable {
    /// Restarts allowed within `window`. 0: never restart.
    public var limit: Int
    public var window: Duration
    public var helloTimeout: Duration

    public init(
        limit: Int = 3, window: Duration = .seconds(60),
        helloTimeout: Duration = RPC.Hello.timeout
    ) {
        self.limit = limit
        self.window = window
        self.helloTimeout = helloTimeout
    }

    /// How long to wait before the next restart, given when the earlier ones happened:
    /// zero when one is allowed now, `nil` when never.
    public func delay(
        after restarts: [ContinuousClock.Instant], now: ContinuousClock.Instant
    ) -> Duration? {
        guard limit > 0 else { return nil }
        let recent = restarts.filter { now - $0 < window }.sorted()
        guard recent.count >= limit else { return .zero }
        // The restart that has to leave the window before another one fits in it.
        return recent[recent.count - limit] + window - now
    }
}
