import Foundation
import LowProtocol

/// A `LowClient` without a host process: a table of handlers, a record of every call, and
/// `emit(_:)` for events. Model tests and `LowApp --demo` run on it.
///
/// Params and results make a JSON round trip, as they would on the wire, so a handler that
/// returns the wrong type fails like a real host would.
public final class FakeHost: LowClient, @unchecked Sendable {
    /// Receives the params as JSON and returns the result as JSON. Throw `RPCError` to
    /// answer with an error.
    public typealias Handler = @Sendable (JSONValue) async throws -> JSONValue

    public struct Call: Sendable, Equatable {
        public let method: String
        public let params: JSONValue

        public init(method: String, params: JSONValue) {
            self.method = method
            self.params = params
        }
    }

    private let lock = NSLock()
    private var handlers: [String: Handler] = [:]
    private var deliver: (@MainActor @Sendable ([HostEvent]) -> Void)?
    private var early: [HostEvent] = []
    private var recorded: [Call] = []
    /// Batches handed to the main queue and not delivered yet.
    private var inFlight = 0
    /// Scripted work still running (see `run(_:)`).
    private var working = 0

    public init() {}

    // MARK: Scripting

    public func on(_ method: String, _ handler: @escaping Handler) {
        lock.withLock { handlers[method] = handler }
    }

    public func on<M: RPCMethod>(
        _ method: M.Type, _ handler: @escaping @Sendable (M.Params) async throws -> M.Result
    ) {
        on(M.name) { params in
            try JSONValue(encoding: try await handler(try params.decode(M.Params.self)))
        }
    }

    /// Always answer `method` with `result`.
    public func reply<M: RPCMethod>(_ method: M.Type, with result: M.Result) {
        on(M.name) { _ in try JSONValue(encoding: result) }
    }

    /// The three built-in profiles, as `profiles.list` lists them before any of the user's.
    public static let builtinProfiles: [ProfileInfo] = [
        ProfileInfo(
            id: "code", name: "Code",
            about: "LOW, an AI coding assistant that works in the user's project",
            builtin: true),
        ProfileInfo(
            id: "general", name: "General",
            about: "Works with the files in this folder: documents, data, notes and scripts",
            builtin: true, defaultMode: .ask),
        ProfileInfo(
            id: "research", name: "Research", about: "Find, read, compare and cite",
            builtin: true, defaultMode: .plan,
            tools: ["read", "glob", "grep", "fetch", "web_search", "todo", "ask", "task", "write"]),
    ]

    /// Answer the general harness's lists as a host would: `profiles.list` with
    /// `profiles`, `skills.list` with `skills`, and `projects.scratch` with a new scratch
    /// project each time.
    public func replyHarness(
        profiles: [ProfileInfo] = FakeHost.builtinProfiles, skills: [SkillInfo] = []
    ) {
        reply(RPC.ProfilesList.self, with: ProfileList(profiles: profiles, default: "code"))
        reply(RPC.SkillsList.self, with: SkillList(skills: skills))
        let count = ScratchCount()
        on(RPC.ProjectsScratch.self) { _ in
            let n = count.next()
            return Project(
                id: ProjectID(rawValue: "scratch-\(n)"), path: "/scratch/\(n)",
                name: "Scratch \(n)", lastOpened: 0, trusted: true, scratch: true)
        }
    }

    /// A report as `app.diagnostics` sends it from a host run with `--mock`: `low doctor`'s
    /// headings, no llama-server, no key.
    public static let diagnosticsReport = """
        low 0.1.0

        System
          OS            macOS 27.0.1 (aarch64)
          CPU           Apple M5 · 10 threads

        Paths
          config        ~/.config/low/config.toml

        Local models (llama.cpp)
          llama-server  not found

        """

    /// Answer `app.diagnostics` ("Copy diagnostics") with `text`.
    public func replyDiagnostics(_ text: String = FakeHost.diagnosticsReport) {
        reply(RPC.AppDiagnostics.self, with: Diagnostics(text: text))
    }

    /// Answer the `permissions.*` methods as a host would: `allow_all_info` says `info`,
    /// with `acked` set for a project by `ack_allow_all` and cleared everywhere by
    /// `forget_acks`.
    public func replyAllowAll(_ info: AllowAllInfo = AllowAllInfo()) {
        let acked = AckedProjects()
        on(RPC.PermissionsAllowAllInfo.self) { p in
            var answer = info
            answer.acked = info.acked || acked.contains(p.project)
            return answer
        }
        on(RPC.PermissionsAckAllowAll.self) { p in
            acked.insert(p.project)
            return Empty()
        }
        on(RPC.PermissionsForgetAcks.self) { _ in
            acked.removeAll()
            return Empty()
        }
    }

    /// Always answer `method` with an error.
    public func fail(
        _ method: String, _ kind: ErrorKind, _ message: String, data: ErrorData? = nil
    ) {
        on(method) { _ in throw RPCError(kind, message, data: data) }
    }

    // MARK: Inspection

    /// Every call so far, in order.
    public var calls: [Call] { lock.withLock { recorded } }

    /// The params of every call to `method`, in order.
    public func params(of method: String) -> [JSONValue] {
        calls.filter { $0.method == method }.map(\.params)
    }

    public func clearCalls() {
        lock.withLock { recorded.removeAll() }
    }

    // MARK: Events

    /// Deliver events as the real transport does: in order, one main-queue hop per batch.
    /// Events emitted before `start(deliver:)` wait for it.
    public func emit(_ events: [HostEvent]) {
        guard !events.isEmpty else { return }
        let target = lock.withLock { () -> (@MainActor @Sendable ([HostEvent]) -> Void)? in
            guard let deliver else {
                early.append(contentsOf: events)
                return nil
            }
            inFlight += 1
            return deliver
        }
        guard let target else { return }
        DispatchQueue.main.async {
            MainActor.assumeIsolated { target(events) }
            self.lock.withLock { self.inFlight -= 1 }
        }
    }

    public func emit(_ event: HostEvent) {
        emit([event])
    }

    /// Run scripted work that emits later (a fixture's streaming), counted by `settle()`.
    public func run(_ work: @escaping @Sendable () async -> Void) {
        lock.withLock { working += 1 }
        Task {
            await work()
            self.lock.withLock { self.working -= 1 }
        }
    }

    /// Wait until scripted work has finished and every emitted event was delivered.
    public func settle() async {
        while lock.withLock({ inFlight > 0 || working > 0 }) {
            try? await Task.sleep(for: .milliseconds(1))
        }
    }

    // MARK: LowClient

    public func call<P: Encodable & Sendable, R: Decodable & Sendable>(
        _ method: String, _ params: P, as: R.Type, timeout: Duration
    ) async throws -> R {
        let json: JSONValue
        do {
            json = try JSONValue(encoding: params)
        } catch {
            throw LowError.encoding("\(error)")
        }
        let handler = lock.withLock { () -> Handler? in
            recorded.append(Call(method: method, params: json))
            return handlers[method]
        }
        guard let handler else {
            throw LowError.rpc(RPCError(.unsupported, "FakeHost has no reply for `\(method)`"))
        }
        let result = try await Self.answer(method, json, handler, timeout)
        do {
            return try result.decode(R.self)
        } catch {
            throw LowError.badReply(method: method, detail: "\(error)")
        }
    }

    public func start(deliver: @escaping @MainActor @Sendable ([HostEvent]) -> Void) {
        let waiting = lock.withLock { () -> [HostEvent] in
            self.deliver = deliver
            defer { early.removeAll() }
            return early
        }
        emit(waiting)
    }

    private static func answer(
        _ method: String, _ params: JSONValue, _ handler: @escaping Handler, _ timeout: Duration
    ) async throws -> JSONValue {
        do {
            return try await withThrowingTaskGroup(of: JSONValue?.self) { group in
                group.addTask { try await handler(params) }
                group.addTask {
                    try await Task.sleep(for: timeout)
                    return nil
                }
                defer { group.cancelAll() }
                guard let first = try await group.next(), let result = first else {
                    throw LowError.timeout(method: method, after: timeout)
                }
                return result
            }
        } catch let e as RPCError {
            throw LowError.rpc(e)
        } catch let e as LowError {
            throw e
        } catch {
            throw LowError.rpc(RPCError(.badParams, "\(method): \(error)"))
        }
    }
}

/// The projects `replyAllowAll` has seen confirmed.
private final class AckedProjects: @unchecked Sendable {
    private let lock = NSLock()
    private var projects: Set<ProjectID> = []

    func contains(_ id: ProjectID) -> Bool { lock.withLock { projects.contains(id) } }
    func insert(_ id: ProjectID) { _ = lock.withLock { projects.insert(id) } }
    func removeAll() { lock.withLock { projects.removeAll() } }
}

/// Numbers the scratch projects `replyHarness` makes.
private final class ScratchCount: @unchecked Sendable {
    private let lock = NSLock()
    private var n = 0

    func next() -> Int { lock.withLock { n += 1; return n } }
}
