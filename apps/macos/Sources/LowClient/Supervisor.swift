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

// The host's lifecycle: what happens when it exits, restarting it, and quitting.
//
//   exit on its own  -> calls waiting on it fail with `LowError.disconnected`, the app gets
//                       `.disconnected(reason:stderrTail:)`, and a new host starts within
//                       the budget; once it answers `hello`, the app gets `.reconnected`.
//   close() or quit  -> stdin closes and the host shuts down; no event, no new host.
//   `shutdown` call  -> the host replies and exits; no event, no new host.
extension HostConnection {
    /// A host exited and its output has been read. On the control queue.
    func hostExited(_ host: HostProcess, _ exit: HostExit) {
        dispatchPrecondition(condition: .onQueue(control))
        let tail = host.stderrTail
        let why = "the host " + (host.stopReason ?? exit.description)
        let (calls, crashed, reason) = state.withLockUnchecked { s -> ([Call], Bool, String) in
            guard s.live, s.host === host else { return ([], false, why) }
            s.live = false
            let ids = s.calls.filter { $0.value.host == host.generation }.map(\.key)
            let calls = ids.compactMap { s.calls.removeValue(forKey: $0) }
            if case .closed(let reason) = s.phase { return (calls, false, reason) }
            s.phase = .down(why)
            return (calls, true, why)
        }
        for call in calls {
            call.timer?.cancel()
            call.continuation?.resume(throwing: LowError.disconnected(reason))
        }
        guard crashed else { return }
        enqueue([.disconnected(reason: why, stderrTail: tail)])
        scheduleRestart()
    }

    /// Start a new host now, or when the budget allows. On the control queue.
    func scheduleRestart() {
        dispatchPrecondition(condition: .onQueue(control))
        let rules = configuration.supervisor
        let now = ContinuousClock.now
        let wait = state.withLockUnchecked { s -> Duration? in
            guard case .down = s.phase else { return nil }
            s.restarts.removeAll { now - $0 >= rules.window }
            return rules.delay(after: s.restarts, now: now)
        }
        guard let wait else { return }
        guard wait > .zero else { return restartNow() }
        let work = DispatchWorkItem { [weak self] in self?.restartNow() }
        state.withLockUnchecked { $0.pendingRestart = work }
        control.asyncAfter(deadline: .now() + wait.dispatchInterval, execute: work)
    }

    private func restartNow() {
        dispatchPrecondition(condition: .onQueue(control))
        let go = state.withLockUnchecked { s -> Bool in
            s.pendingRestart = nil
            guard case .down = s.phase else { return false }
            s.restarts.append(.now)
            return true
        }
        if go { launch(restarting: true) }
    }

    /// Start a new host now if there is none, without waiting for the budget: for a "Try
    /// again" button after a host kept failing. Does nothing once closed.
    public func restart() {
        control.async { [self] in
            let pending = state.withLockUnchecked { s in
                defer { s.pendingRestart = nil }
                return s.pendingRestart
            }
            pending?.cancel()
            restartNow()
        }
    }

    /// Say hello to a host started after a disconnect; report `.reconnected` when it answers.
    func handshake(_ host: HostProcess) async {
        let rules = configuration.supervisor
        let params =
            state.withLockUnchecked { $0.hello }
            ?? (try? JSONValue(encoding: HelloParams(client: configuration.client))) ?? [:]
        do {
            _ = try await request(RPC.Hello.name, params, timeout: rules.helloTimeout, on: host)
        } catch LowError.rpc {
            // An error is an answer too. The app's own hello will get it again and show it.
        } catch LowError.timeout {
            host.terminate(because: "did not answer hello within \(rules.helloTimeout)")
            return
        } catch {
            // It exited before answering, and that was dealt with as an exit.
            return
        }
        let answered = state.withLockUnchecked { s -> Bool in
            guard s.live, s.host === host, case .restarting = s.phase else { return false }
            s.phase = .running
            return true
        }
        if answered { enqueue([.reconnected]) }
    }

    /// Close when the app quits, so the host shuts down cleanly. (A crashed app closes the
    /// pipe too: the kernel closes its descriptors and the host reads end of file.)
    func observeAppQuit() {
        // AppKit's NSApplication.willTerminateNotification, by name: LowClient is
        // Foundation only.
        let quit = Notification.Name("NSApplicationWillTerminateNotification")
        let token = NotificationCenter.default.addObserver(
            forName: quit, object: nil, queue: nil
        ) { [weak self] _ in
            self?.close()
        }
        state.withLockUnchecked { $0.quitObserver = token }
    }
}
