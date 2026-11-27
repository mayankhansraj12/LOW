import Darwin
import Foundation
import LowProtocol
import os

/// A `LowClient` that runs `low host --stdio` and talks to it over the host's stdin and
/// stdout, one JSON message per line (docs/bridge-protocol.md, section 1).
///
/// - A reader thread per host blocks in `read(2)` on its stdout, splits lines and decodes
///   them. A reply resumes the call waiting for its `id`; the caller decodes the result off
///   the main thread. Notifications go into a buffer, those of one read together: when it
///   goes from empty to non-empty, one main-queue hop hands the whole buffer to `deliver`.
///   Nothing runs while nothing arrives.
/// - A second thread per host drains its stderr and keeps the last lines for the banner.
/// - A serial queue per host writes its stdin, so a host that stops reading holds up only
///   its own requests.
/// - Every request has a timeout (`RPCMethod.timeout`: 10 s, `session.open` 180 s).
///
/// The first call or `start(deliver:)` starts the host. When a host exits on its own,
/// `Supervisor.swift` reports `.disconnected`, starts a new one within the restart budget,
/// and reports `.reconnected` once it has answered `hello`. `close()`, a `shutdown` call and
/// the app quitting end the host for good.
public final class HostConnection: LowClient, @unchecked Sendable {
    public struct Configuration: Sendable {
        /// The `low` binary. `nil`: `HostLocator` finds it each time a host starts.
        public var executable: URL?
        public var arguments: [String]
        /// Set for the host on top of the app's own environment, e.g. `LOW_HOME`.
        public var environment: [String: String]
        /// When to start a new host after one exits unexpectedly.
        public var supervisor: Supervisor
        /// Who the supervisor says it is in `hello` to a restarted host, until the app has
        /// said hello itself; after that the app's own params are repeated.
        public var client: ClientInfo
        /// Lines of stderr kept for `.disconnected` and `stderrTail`.
        public var stderrLines: Int
        /// Longer stdout lines are dropped. The protocol asks readers for at least 16 MB.
        public var maxLineBytes: Int
        /// How long a host has to exit after `close()` before it is stopped.
        public var closeGrace: Duration

        public init(
            executable: URL? = nil, arguments: [String] = ["host", "--stdio"],
            environment: [String: String] = [:], supervisor: Supervisor = Supervisor(),
            client: ClientInfo = ClientInfo(name: "LOW.app", version: "0"),
            stderrLines: Int = 50, maxLineBytes: Int = 64 << 20,
            closeGrace: Duration = .seconds(5)
        ) {
            self.executable = executable
            self.arguments = arguments
            self.environment = environment
            self.supervisor = supervisor
            self.client = client
            self.stderrLines = stderrLines
            self.maxLineBytes = maxLineBytes
            self.closeGrace = closeGrace
        }
    }

    public let configuration: Configuration

    /// Everything that changes, behind one lock. Nothing blocks while holding it.
    let state = OSAllocatedUnfairLock(uncheckedState: State())
    /// Starts, exits and restarts happen here, one at a time; timeouts fire here.
    let control = DispatchQueue(label: "LOW host control", qos: .userInitiated)

    public init(_ configuration: Configuration = Configuration()) {
        self.configuration = configuration
        observeAppQuit()
    }

    deinit {
        let (host, observer) = state.withLockUnchecked {
            ($0.live ? $0.host : nil, $0.quitObserver)
        }
        if let observer { NotificationCenter.default.removeObserver(observer) }
        host?.closeInput()
    }

    // MARK: State

    enum Phase {
        /// Nothing started yet: the first call or `start(deliver:)` starts a host.
        case idle
        /// `host` answers calls.
        case running
        /// `host` was started after a disconnect and has not answered `hello` yet.
        case restarting
        /// No host, and why. The supervisor may start one later.
        case down(String)
        /// Closed or shut down: no more hosts.
        case closed(String)
    }

    struct Call {
        let method: String
        /// The generation of the host the request went to; `nil` until it is sent.
        var host: Int?
        var continuation: CheckedContinuation<Data, any Error>?
        var timer: (any DispatchSourceTimer)?
        /// Cancelled before it was sent.
        var cancelled = false
    }

    struct State {
        var phase = Phase.idle
        /// The newest host, running or not. `live` until its exit has been dealt with.
        var host: HostProcess?
        var live = false
        var generation = 0
        var calls: [Int: Call] = [:]
        var nextID = 1
        var deliver: (@MainActor @Sendable ([HostEvent]) -> Void)?
        /// Events not delivered yet, and whether a main-queue hop will deliver them.
        var inbox: [HostEvent] = []
        var hopScheduled = false
        /// The params of the app's last `hello`, repeated to a restarted host.
        var hello: JSONValue?
        /// When the supervisor started hosts, for its budget.
        var restarts: [ContinuousClock.Instant] = []
        var pendingRestart: DispatchWorkItem?
        var quitObserver: (any NSObjectProtocol)?
    }

    /// How a call ends.
    enum Ending {
        case reply(Data)
        case rpc(RPCError)
        case unreadable(String)
        case timeout(Duration)
        case disconnected(String)

        func error(_ method: String) -> LowError {
            switch self {
            case .reply: .badReply(method: method, detail: "a reply is not an error")
            case .rpc(let e): .rpc(e)
            case .unreadable(let why): .badReply(method: method, detail: why)
            case .timeout(let after): .timeout(method: method, after: after)
            case .disconnected(let why): .disconnected(why)
            }
        }
    }

    // MARK: LowClient

    public func call<P: Encodable & Sendable, R: Decodable & Sendable>(
        _ method: String, _ params: P, as: R.Type, timeout: Duration
    ) async throws -> R {
        let line = try await request(method, params, timeout: timeout, on: nil)
        do {
            return try Inbound.result(R.self, from: line)
        } catch {
            throw LowError.badReply(method: method, detail: "\(error)")
        }
    }

    public func start(deliver: @escaping @MainActor @Sendable ([HostEvent]) -> Void) {
        let hop = state.withLockUnchecked { s in
            s.deliver = deliver
            return s.claimHop()
        }
        if hop { scheduleHop() }
        startIfIdle(wait: false)
    }

    // MARK: More than LowClient

    /// The running host's process id.
    public var processIdentifier: Int32? {
        state.withLockUnchecked { $0.live ? $0.host?.pid : nil }
    }

    /// The last lines the newest host wrote to stderr, oldest first, without colour codes.
    public var stderrTail: [String] {
        state.withLockUnchecked { $0.host }?.stderrTail ?? []
    }

    /// Close the host's stdin and start no more hosts. The host shuts down and exits (it is
    /// stopped if it has not after `closeGrace`); calls still waiting get its answer or fail
    /// when it exits, and later calls fail with `LowError.disconnected`. No `.disconnected`
    /// event follows. The app quitting does this too.
    public func close() {
        let (host, restart, observer) = state.withLockUnchecked { s in
            if case .closed = s.phase {} else { s.phase = .closed("the connection was closed") }
            defer {
                s.pendingRestart = nil
                s.quitObserver = nil
            }
            return (s.live ? s.host : nil, s.pendingRestart, s.quitObserver)
        }
        restart?.cancel()
        if let observer { NotificationCenter.default.removeObserver(observer) }
        host?.closeInput()
        host?.stop(after: configuration.closeGrace)
    }

    /// Wait until the newest host has exited and the connection has dealt with it (failed
    /// its calls, reported `.disconnected`, scheduled a restart). `nil` when no host started.
    public func waitForExit() async -> HostExit? {
        guard let host = state.withLockUnchecked({ $0.host }) else { return nil }
        return await host.waitForExit()
    }

    // MARK: Requests

    /// Send a request and wait for its reply line. `target`: only to this host (the
    /// supervisor's `hello` to a new one); `nil`: to the host that is running, starting the
    /// first one if needed.
    func request<P: Encodable & Sendable>(
        _ method: String, _ params: P, timeout: Duration, on target: HostProcess?
    ) async throws -> Data {
        if target == nil { startIfIdle(wait: true) }
        let id = state.withLockUnchecked { s in
            defer { s.nextID += 1 }
            s.calls[s.nextID] = Call(method: method)
            return s.nextID
        }
        var line: Data
        do {
            line = try Wire.requestLine(id: id, method: method, params: params)
            line.append(0x0A)
        } catch {
            state.withLockUnchecked { _ = $0.calls.removeValue(forKey: id) }
            throw LowError.encoding("\(error)")
        }
        let hello =
            target == nil && method == RPC.Hello.name ? try? JSONValue(encoding: params) : nil
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                send(id, line, timeout: timeout, to: target, hello: hello, continuation)
            }
        } onCancel: {
            cancel(id)
        }
    }

    private func send(
        _ id: Int, _ line: Data, timeout: Duration, to target: HostProcess?, hello: JSONValue?,
        _ continuation: CheckedContinuation<Data, any Error>
    ) {
        let outcome = state.withLockUnchecked { s -> Result<HostProcess, any Error> in
            guard var call = s.calls[id], !call.cancelled else {
                s.calls[id] = nil
                return .failure(CancellationError())
            }
            let refusal: String? =
                switch s.phase {
                case .running: target == nil ? nil : "the host was replaced"
                case .restarting:
                    target != nil && target === s.host ? nil : "the host is restarting"
                case .idle: "the host has not started"
                case .down(let why), .closed(let why): why
                }
            guard refusal == nil, s.live, let host = s.host else {
                s.calls[id] = nil
                return .failure(LowError.disconnected(refusal ?? "the host is not running"))
            }
            call.host = host.generation
            call.continuation = continuation
            call.timer = timer(for: id, after: timeout)
            s.calls[id] = call
            if let hello { s.hello = hello }
            if call.method == RPC.Shutdown.name {
                // The host replies and exits: no crash, and no host after it.
                s.phase = .closed("the host was shut down")
            }
            return .success(host)
        }
        switch outcome {
        case .success(let host): host.write(line)
        case .failure(let error): continuation.resume(throwing: error)
        }
    }

    private func timer(for id: Int, after timeout: Duration) -> any DispatchSourceTimer {
        let timer = DispatchSource.makeTimerSource(queue: control)
        timer.schedule(deadline: .now() + timeout.dispatchInterval)
        timer.setEventHandler { [weak self] in self?.finish(id, .timeout(timeout)) }
        timer.activate()
        return timer
    }

    /// End a waiting call. One that already ended (a reply after its timeout) is ignored.
    func finish(_ id: Int, _ ending: Ending) {
        let call = state.withLockUnchecked { s -> Call? in
            guard let call = s.calls[id], call.continuation != nil else { return nil }
            s.calls[id] = nil
            return call
        }
        guard let call, let continuation = call.continuation else { return }
        call.timer?.cancel()
        if case .reply(let line) = ending {
            continuation.resume(returning: line)
        } else {
            continuation.resume(throwing: ending.error(call.method))
        }
    }

    private func cancel(_ id: Int) {
        let call = state.withLockUnchecked { s -> Call? in
            guard var call = s.calls[id] else { return nil }
            guard call.continuation != nil else {
                call.cancelled = true
                s.calls[id] = call
                return nil
            }
            s.calls[id] = nil
            return call
        }
        call?.timer?.cancel()
        call?.continuation?.resume(throwing: CancellationError())
    }

    // MARK: Lines and events

    private struct ReplyID: Decodable {
        let id: Int
    }

    /// Lines of a host's stdout as one read returned them, on its reader thread. The
    /// notifications among them go to the app as one batch, but those before a reply are
    /// queued before the reply resumes its caller: the order on the wire holds.
    func received(_ lines: [Data], from host: HostProcess) {
        var events: [HostEvent] = []
        for line in lines {
            switch Self.parse(line) {
            case .event(let event):
                events.append(event)
            case .reply(let id, let ending):
                if !events.isEmpty {
                    enqueue(events, from: host)
                    events = []
                }
                finish(id, ending)
            case .skip:
                continue
            }
        }
        if !events.isEmpty { enqueue(events, from: host) }
    }

    private enum Line {
        case event(HostEvent)
        case reply(Int, Ending)
        case skip
    }

    private static func parse(_ line: Data) -> Line {
        do {
            switch try Inbound.parse(line) {
            case .result(let id): return .reply(id, .reply(line))
            case .failure(let id, let error): return .reply(id, .rpc(error))
            case .notification(let notification):
                // A notification this client does not know is skipped.
                return HostEvent(notification).map(Line.event) ?? .skip
            }
        } catch {
            // A reply that does not read still ends its call now rather than at its timeout.
            guard let id = try? Wire.decode(ReplyID.self, from: line).id else { return .skip }
            return .reply(id, .unreadable("\(error)"))
        }
    }

    /// Queue events for the app. From a host: only while it is the live one.
    func enqueue(_ events: [HostEvent], from host: HostProcess? = nil) {
        let hop = state.withLockUnchecked { s -> Bool in
            if let host, !(s.live && s.host === host) { return false }
            s.inbox.append(contentsOf: events)
            return s.claimHop()
        }
        if hop { scheduleHop() }
    }

    private func scheduleHop() {
        DispatchQueue.main.async {
            MainActor.assumeIsolated { self.flush() }
        }
    }

    @MainActor private func flush() {
        let (events, deliver) = state.withLockUnchecked { s in
            s.hopScheduled = false
            defer { s.inbox = [] }
            return (s.inbox, s.deliver)
        }
        guard let deliver, !events.isEmpty else { return }
        deliver(events)
    }

    // MARK: Starting a host

    /// Start the first host, unless one was started already. `wait`: return once it runs
    /// (or failed to start), so a call can go to it; otherwise do not block the caller.
    func startIfIdle(wait: Bool) {
        guard state.withLockUnchecked({ $0.phase.isIdle }) else { return }
        let work: @Sendable () -> Void = { [self] in
            guard state.withLockUnchecked({ $0.phase.isIdle }) else { return }
            launch(restarting: false)
        }
        if wait {
            control.sync(execute: work)
        } else {
            control.async(execute: work)
        }
    }

    /// Start a host: the first one, or a new one after a disconnect.
    func launch(restarting: Bool) {
        dispatchPrecondition(condition: .onQueue(control))
        if case .closed = state.withLockUnchecked({ $0.phase }) { return }
        let executable: URL
        do {
            executable = try configuration.executable ?? HostLocator().locate()
        } catch {
            return failedToStart("\(error)")
        }
        let host = state.withLockUnchecked { s in
            s.generation += 1
            s.host = HostProcess(
                generation: s.generation, executable: executable, configuration: configuration)
            s.live = true
            return s.host!
        }
        do {
            try host.start(
                lines: { [weak self] host, lines in self?.received(lines, from: host) },
                exit: { [weak self] host, exit in
                    guard let self else { return }
                    self.control.sync { self.hostExited(host, exit) }
                })
        } catch {
            state.withLockUnchecked { s in
                s.host = nil
                s.live = false
            }
            return failedToStart("cannot start \(executable.path): \(error.localizedDescription)")
        }
        let closed = state.withLockUnchecked { s -> Bool in
            if case .closed = s.phase { return true }
            s.phase = restarting ? .restarting : .running
            return false
        }
        if closed {
            host.closeInput()
        } else if restarting {
            Task { await self.handshake(host) }
        }
    }

    private func failedToStart(_ reason: String) {
        let report = state.withLockUnchecked { s -> Bool in
            if case .closed = s.phase { return false }
            s.phase = .down(reason)
            return true
        }
        guard report else { return }
        enqueue([.disconnected(reason: reason, stderrTail: [])])
        scheduleRestart()
    }
}

extension HostConnection.Phase {
    var isIdle: Bool {
        if case .idle = self { return true }
        return false
    }
}

extension HostConnection.State {
    /// Whether the caller should schedule the main-queue hop for the inbox.
    mutating func claimHop() -> Bool {
        guard deliver != nil, !inbox.isEmpty, !hopScheduled else { return false }
        hopScheduled = true
        return true
    }
}

/// How a host process ended.
public struct HostExit: Sendable, Hashable, CustomStringConvertible {
    /// The exit status, or the number of the signal that stopped the host.
    public var status: Int32
    /// `status` is a signal number.
    public var signaled: Bool

    public init(status: Int32, signaled: Bool = false) {
        self.status = status
        self.signaled = signaled
    }

    /// The host ended by itself, with status 0.
    public var isClean: Bool { !signaled && status == 0 }

    public var description: String {
        signaled ? "was stopped by signal \(status)" : "exited with status \(status)"
    }
}

/// One `low host` process: its three pipes, the threads that read its stdout and stderr,
/// and the queue that writes its stdin.
final class HostProcess: @unchecked Sendable {
    let generation: Int
    private let process = Process()
    private let input = Pipe()
    private let output = Pipe()
    private let errors = Pipe()
    private let stdin: Int32
    private let stdout: Int32
    private let stderr: Int32
    private let writer: DispatchQueue
    private let lineLimit: Int
    private let tailLines: Int
    /// Left by each reader at the end of its pipe.
    private let drained = DispatchGroup()
    private let lock = OSAllocatedUnfairLock(uncheckedState: Mutable())

    private struct Mutable {
        var tail: [String] = []
        var inputClosed = false
        var exit: HostExit?
        var exitReported = false
        var waiters: [CheckedContinuation<HostExit, Never>] = []
        /// Why the connection stopped this host, for the `.disconnected` reason.
        var stopReason: String?
        /// Chunks read from stdout and stderr, to tell a pipe still busy from one held open.
        var reads = 0
    }

    init(generation: Int, executable: URL, configuration: HostConnection.Configuration) {
        self.generation = generation
        lineLimit = configuration.maxLineBytes
        tailLines = configuration.stderrLines
        writer = DispatchQueue(label: "LOW host \(generation) stdin", qos: .userInitiated)
        stdin = input.fileHandleForWriting.fileDescriptor
        stdout = output.fileHandleForReading.fileDescriptor
        stderr = errors.fileHandleForReading.fileDescriptor
        // A write after the host has gone fails with EPIPE instead of killing the app.
        _ = fcntl(stdin, F_SETNOSIGPIPE, 1)
        process.executableURL = executable
        process.arguments = configuration.arguments
        if !configuration.environment.isEmpty {
            process.environment = ProcessInfo.processInfo.environment.merging(
                configuration.environment
            ) { $1 }
        }
        process.standardInput = input
        process.standardOutput = output
        process.standardError = errors
    }

    var pid: Int32 { process.processIdentifier }
    var stderrTail: [String] { lock.withLockUnchecked { $0.tail } }
    var stopReason: String? { lock.withLockUnchecked { $0.stopReason } }

    /// Run the host. `lines` gets the stdout lines of each read, on the reader thread;
    /// `exit` is called once, after the host exited and all it wrote was read (or, when a
    /// process it started holds the pipes open, once they have been quiet for half a second).
    func start(
        lines: @escaping @Sendable (HostProcess, [Data]) -> Void,
        exit: @escaping @Sendable (HostProcess, HostExit) -> Void
    ) throws {
        drained.enter()
        drained.enter()
        process.terminationHandler = { [weak self] process in
            let status = HostExit(
                status: process.terminationStatus,
                signaled: process.terminationReason == .uncaughtSignal)
            self?.exited(status, exit)
        }
        do {
            try process.run()
        } catch {
            process.terminationHandler = nil
            drained.leave()
            drained.leave()
            throw error
        }
        Self.thread("LOW host stdout") { [self] in readOutput(lines) }
        Self.thread("LOW host stderr") { [self] in drainErrors() }
    }

    func write(_ line: Data) {
        writer.async { [self] in
            guard !lock.withLockUnchecked({ $0.inputClosed }) else { return }
            line.withUnsafeBytes { bytes in
                var done = 0
                while done < bytes.count {
                    let n = Darwin.write(stdin, bytes.baseAddress! + done, bytes.count - done)
                    if n > 0 {
                        done += n
                    } else if n < 0 && errno == EINTR {
                        continue
                    } else {
                        // EPIPE: the host has gone, and its exit is dealt with elsewhere.
                        return
                    }
                }
            }
        }
    }

    /// End of input, after the writes queued before it: the host shuts down and exits.
    func closeInput() {
        writer.async { [self] in
            let open = lock.withLockUnchecked { m in
                defer { m.inputClosed = true }
                return !m.inputClosed
            }
            if open { try? input.fileHandleForWriting.close() }
        }
    }

    /// SIGTERM, then SIGKILL if the host is still running 2 s later.
    func terminate(because reason: String) {
        lock.withLockUnchecked { m in
            if m.stopReason == nil { m.stopReason = reason }
        }
        guard process.isRunning else { return }
        process.terminate()
        DispatchQueue.global().asyncAfter(deadline: .now() + .seconds(2)) { [self] in
            if process.isRunning { kill(process.processIdentifier, SIGKILL) }
        }
    }

    /// Stop the host if it is still running `grace` from now.
    func stop(after grace: Duration) {
        DispatchQueue.global().asyncAfter(deadline: .now() + grace.dispatchInterval) {
            [weak self] in
            guard let self, self.process.isRunning else { return }
            self.terminate(because: "did not exit within \(grace) of its input closing")
        }
    }

    func waitForExit() async -> HostExit {
        await withCheckedContinuation { continuation in
            let exit = lock.withLockUnchecked { m -> HostExit? in
                if m.exit == nil { m.waiters.append(continuation) }
                return m.exit
            }
            if let exit { continuation.resume(returning: exit) }
        }
    }

    // MARK: Threads

    private func exited(
        _ exit: HostExit, _ report: @escaping @Sendable (HostProcess, HostExit) -> Void
    ) {
        let once: @Sendable () -> Void = { [self] in
            let first = lock.withLockUnchecked { m in
                defer { m.exitReported = true }
                return !m.exitReported
            }
            guard first else { return }
            report(self, exit)
            let waiters = lock.withLockUnchecked { m in
                m.exit = exit
                defer { m.waiters = [] }
                return m.waiters
            }
            for waiter in waiters { waiter.resume(returning: exit) }
        }
        // Read all the host wrote before it exited first.
        drained.notify(queue: .global(), execute: once)
        whenQuiet(since: lock.withLockUnchecked { $0.reads }, once)
    }

    /// A process the host started may hold its pipes open after it exited: run `report` once
    /// nothing has been read from them for half a second.
    private func whenQuiet(since reads: Int, _ report: @escaping @Sendable () -> Void) {
        DispatchQueue.global().asyncAfter(deadline: .now() + .milliseconds(500)) { [self] in
            let (now, reported) = lock.withLockUnchecked { ($0.reads, $0.exitReported) }
            guard !reported else { return }
            if now == reads {
                report()
            } else {
                whenQuiet(since: now, report)
            }
        }
    }

    private func readOutput(_ received: (HostProcess, [Data]) -> Void) {
        var reader = LineReader(limit: lineLimit)
        var lines: [Data] = []
        read(stdout) { chunk in
            reader.feed(chunk) { lines.append($0) }
            guard !lines.isEmpty else { return }
            received(self, lines)
            lines.removeAll(keepingCapacity: true)
        }
        if let last = reader.finish() { received(self, [last]) }
        drained.leave()
        // A host that runs on without its stdout cannot answer anything.
        DispatchQueue.global().asyncAfter(deadline: .now() + .seconds(2)) { [weak self] in
            guard let self, self.process.isRunning else { return }
            self.terminate(because: "closed its output")
        }
    }

    private func drainErrors() {
        var reader = LineReader(limit: 4096, overflow: .truncate)
        read(stderr) { chunk in reader.feed(chunk) { keep($0) } }
        if let last = reader.finish() { keep(last) }
        drained.leave()
    }

    private func keep(_ line: Data) {
        let text = Self.plain(line)
        guard !text.isEmpty else { return }
        lock.withLockUnchecked { m in
            m.tail.append(text)
            if m.tail.count > tailLines { m.tail.removeFirst(m.tail.count - tailLines) }
        }
    }

    /// A log line as text, without terminal colour codes (`ESC [ ... final`).
    static func plain(_ line: Data) -> String {
        let bytes = [UInt8](line)
        var kept: [UInt8] = []
        kept.reserveCapacity(bytes.count)
        var i = 0
        while i < bytes.count {
            if bytes[i] == 0x1B, i + 1 < bytes.count, bytes[i + 1] == 0x5B {
                i += 2
                while i < bytes.count, !(0x40...0x7E).contains(bytes[i]) { i += 1 }
                i += 1
                continue
            }
            kept.append(bytes[i])
            i += 1
        }
        return String(decoding: kept, as: UTF8.self)
    }

    /// Read `fd` to its end, a chunk at a time.
    private func read(_ fd: Int32, _ body: (UnsafeRawBufferPointer) -> Void) {
        let size = 128 << 10
        let buffer = UnsafeMutableRawBufferPointer.allocate(byteCount: size, alignment: 16)
        defer { buffer.deallocate() }
        while true {
            let n = Darwin.read(fd, buffer.baseAddress, size)
            if n > 0 {
                lock.withLockUnchecked { $0.reads += 1 }
                body(UnsafeRawBufferPointer(rebasing: buffer[..<n]))
            } else if n < 0 && errno == EINTR {
                continue
            } else {
                return
            }
        }
    }

    private static func thread(_ name: String, _ body: @escaping @Sendable () -> Void) {
        let thread = Thread(block: body)
        thread.name = name
        thread.stackSize = 1 << 20
        thread.qualityOfService = .userInitiated
        thread.start()
    }
}

extension Duration {
    /// For Dispatch deadlines; `.never` when too long to count in nanoseconds.
    var dispatchInterval: DispatchTimeInterval {
        let (seconds, attoseconds) = components
        let (whole, overflow) = seconds.multipliedReportingOverflow(by: 1_000_000_000)
        let (nanos, overflow2) = whole.addingReportingOverflow(attoseconds / 1_000_000_000)
        guard !overflow, !overflow2, let n = Int(exactly: nanos) else { return .never }
        return .nanoseconds(n)
    }
}
