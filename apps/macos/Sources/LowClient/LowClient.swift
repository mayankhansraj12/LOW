import Foundation
import LowProtocol

/// What the app hears from the host: the protocol's notifications, and changes of the
/// connection itself.
public enum HostEvent: Sendable, Equatable {
    case app(AppEvent)
    case session(SessionUpdate)
    case term(TermFrame)
    case job(Job)
    /// The terminal program ended; the session is back in the rich view.
    case termExit(TermExit)
    /// Another LOW process asked the app to open something or come to the front.
    case external(ExternalRequest)
    /// How far staging an attached file has got (`attach.progress`).
    case attachProgress(AttachProgress)
    /// The host exited or could not start. `stderrTail` holds its last lines of output.
    case disconnected(reason: String, stderrTail: [String])
    /// A new host answered `hello` after a disconnect: reopen and re-attach sessions.
    case reconnected

    /// The event for a notification, or `nil` for one this client does not know.
    public init?(_ notification: HostNotification) {
        switch notification {
        case .appEvent(let e): self = .app(e)
        case .sessionUpdate(let u): self = .session(u)
        case .termFrame(let f): self = .term(f)
        case .jobEvent(let j): self = .job(j)
        case .termExit(let x): self = .termExit(x)
        case .hostExternal(let r): self = .external(r)
        case .attachProgress(let p): self = .attachProgress(p)
        case .unknown: return nil
        }
    }
}

/// The only way the app talks to the host. `HostConnection` (a `low host --stdio`
/// process) and `FakeHost` (tests, `--demo`) implement it.
public protocol LowClient: Sendable {
    /// Send one request and wait for its reply. Throws `LowError`.
    func call<P: Encodable & Sendable, R: Decodable & Sendable>(
        _ method: String, _ params: P, as: R.Type, timeout: Duration
    ) async throws -> R

    /// Start delivering host events. Events arrive in order, in batches: one main-actor
    /// hop per burst, nothing when nothing happens. Call once.
    func start(deliver: @escaping @MainActor @Sendable ([HostEvent]) -> Void)
}

/// Why a call failed.
public enum LowError: Error, Sendable, Equatable, CustomStringConvertible {
    /// The host answered with an error.
    case rpc(RPCError)
    /// No reply in time.
    case timeout(method: String, after: Duration)
    /// There is no host: it exited, or could not start.
    case disconnected(String)
    /// The reply did not decode as the method's result.
    case badReply(method: String, detail: String)
    /// The params could not be encoded.
    case encoding(String)

    /// The host's error kind, if the host answered.
    public var kind: ErrorKind? {
        if case .rpc(let e) = self { return e.kind }
        return nil
    }

    /// The host's facts besides its words: for `locked`, the process that has the session.
    public var data: ErrorData? {
        if case .rpc(let e) = self { return e.data }
        return nil
    }

    public var description: String {
        switch self {
        case .rpc(let e): e.message
        case .timeout(let method, let after): "\(method) did not answer within \(after)"
        case .disconnected(let reason): "the LOW host is not running: \(reason)"
        case .badReply(let method, let detail):
            "\(method) replied with something unexpected: \(detail)"
        case .encoding(let detail): "could not encode the request: \(detail)"
        }
    }
}

extension LowClient {
    /// A typed call: `try await client.call(RPC.SessionAttach.self, AttachParams(...))`.
    public func call<M: RPCMethod>(
        _ method: M.Type, _ params: M.Params, timeout: Duration? = nil
    ) async throws -> M.Result {
        try await call(M.name, params, as: M.Result.self, timeout: timeout ?? M.timeout)
    }

    /// A typed call for a method without params.
    public func call<M: RPCMethod>(_ method: M.Type, timeout: Duration? = nil) async throws
        -> M.Result
    where M.Params == Empty {
        try await call(M.name, Empty(), as: M.Result.self, timeout: timeout ?? M.timeout)
    }
}
