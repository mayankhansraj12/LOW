import Foundation

// One JSON object per line, in JSON-RPC 2.0 shapes (the `jsonrpc` member is never sent):
//
//   request       {"id":7,"method":"session.send","params":{...}}
//   response      {"id":7,"result":{...}}   or   {"id":7,"error":{"code":..,"kind":..,"message":..}}
//   notification  {"method":"session.update","params":{...}}      host to client only

public enum ErrorKind: String, WireEnum {
    /// The params do not match the method.
    case badParams = "bad_params"
    case unknownMethod = "unknown_method"
    case unknownProject = "unknown_project"
    /// No open session has this id.
    case unknownSession = "unknown_session"
    /// The method needs `session.attach` first.
    case notAttached = "not_attached"
    /// The session is open in another LOW process ("open elsewhere"); `data` names it.
    case locked
    /// The session could not start (no model, a server that failed to load, ...).
    case openFailed = "open_failed"
    case io
    /// Cancelled, e.g. by `shutdown`.
    case cancelled
    /// The host does not implement this yet.
    case unsupported
    /// A request LOW made for the user did not get through (`usage.update_prices`).
    case offline
    /// The build lacks what the method needs (`usage.update_prices`: a prices address).
    case notConfigured = "not_configured"
    /// What came back could not be used; nothing was changed.
    case invalid
    case unknown

    /// The JSON-RPC code the host sends with this kind.
    public var code: Int {
        switch self {
        case .unknownMethod: -32601
        case .badParams: -32602
        default: -32000
        }
    }
}

/// A request that failed. Switch on `kind`; show `message` as it is.
public struct RPCError: Error, Codable, Hashable, Sendable, CustomStringConvertible {
    public var code: Int
    public var kind: ErrorKind
    public var message: String
    /// Facts for the app's own words, by kind: `locked` names the process. `nil`: none.
    public var data: ErrorData?

    public init(_ kind: ErrorKind, _ message: String, data: ErrorData? = nil) {
        code = kind.code
        self.kind = kind
        self.message = message
        self.data = data
    }

    public var description: String { message }
}

/// What an error says besides its message (`RPCError.data`).
public struct ErrorData: Codable, Hashable, Sendable {
    /// `locked`: the process that has the session open.
    public var pid: Int?
    /// `locked`: which program that is, as its lock names it: `app`, `terminal` (older
    /// versions wrote `interactive` or `headless`). `nil` when it is not known.
    public var app: String?

    public init(pid: Int? = nil, app: String? = nil) {
        self.pid = pid
        self.app = app
    }
}

/// A notification: host to client, without an id. (Not `Notification`, which Foundation has.)
public enum HostNotification: Codable, Hashable, Sendable {
    /// Sidebar-level events: sessions opened and closed, status dots, titles, notices.
    case appEvent(AppEvent)
    /// What changed in an attached session since the last update.
    case sessionUpdate(SessionUpdate)
    /// Changed rows of an open terminal view.
    case termFrame(TermFrame)
    /// The whole job, each time it changes.
    case jobEvent(Job)
    /// The terminal program ended (proposed, protocol section 16).
    case termExit(TermExit)
    /// Another LOW process asked the app to open something or come to the front.
    case hostExternal(ExternalRequest)
    /// How far `attach.stage` has got with one file.
    case attachProgress(AttachProgress)
    /// A notification this client does not know; ignore it.
    case unknown(method: String)

    /// Every notification method of protocol 1.
    public static let methods = [
        "app.event", "session.update", "term.frame", "job.event", "host.external",
        "attach.progress",
    ]

    enum Keys: String, CodingKey {
        case method
        case params
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        let method = try c.decode(String.self, forKey: .method)
        switch method {
        case "app.event": self = .appEvent(try c.decode(AppEvent.self, forKey: .params))
        case "session.update":
            self = .sessionUpdate(try c.decode(SessionUpdate.self, forKey: .params))
        case "term.frame": self = .termFrame(try c.decode(TermFrame.self, forKey: .params))
        case "job.event": self = .jobEvent(try c.decode(Job.self, forKey: .params))
        case "term.exit": self = .termExit(try c.decode(TermExit.self, forKey: .params))
        case "host.external":
            self = .hostExternal(try c.decode(ExternalRequest.self, forKey: .params))
        case "attach.progress":
            self = .attachProgress(try c.decode(AttachProgress.self, forKey: .params))
        default: self = .unknown(method: method)
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: Keys.self)
        switch self {
        case .appEvent(let e):
            try c.encode("app.event", forKey: .method)
            try c.encode(e, forKey: .params)
        case .sessionUpdate(let u):
            try c.encode("session.update", forKey: .method)
            try c.encode(u, forKey: .params)
        case .termFrame(let f):
            try c.encode("term.frame", forKey: .method)
            try c.encode(f, forKey: .params)
        case .jobEvent(let j):
            try c.encode("job.event", forKey: .method)
            try c.encode(j, forKey: .params)
        case .termExit(let x):
            try c.encode("term.exit", forKey: .method)
            try c.encode(x, forKey: .params)
        case .hostExternal(let r):
            try c.encode("host.external", forKey: .method)
            try c.encode(r, forKey: .params)
        case .attachProgress(let p):
            try c.encode("attach.progress", forKey: .method)
            try c.encode(p, forKey: .params)
        case .unknown(let method):
            try c.encode(method, forKey: .method)
            try c.encode(Empty(), forKey: .params)
        }
    }
}

/// One line from the host, sorted by what it is. Parsing reads the line once; a
/// successful reply's `result` is decoded later by the caller that knows its type.
public enum Inbound: Sendable {
    /// A successful reply: decode it with `Inbound.result(_:from:)`.
    case result(id: Int)
    case failure(id: Int, RPCError)
    case notification(HostNotification)

    public static func parse(_ line: Data) throws -> Inbound {
        try Wire.decode(InboundLine.self, from: line).value
    }

    /// The `result` of a reply line. A reply without one reads as `{}`.
    public static func result<R: Decodable>(_ type: R.Type, from line: Data) throws -> R {
        if let r = try Wire.decode(ResultLine<R>.self, from: line).result {
            return r
        }
        return try Wire.decode(R.self, from: Data("{}".utf8))
    }
}

private struct InboundLine: Decodable {
    let value: Inbound

    init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: AnyKey.self)
        if c.contains(AnyKey("method")) {
            value = .notification(try HostNotification(from: decoder))
        } else {
            let id = try c.decode(Int.self, forKey: AnyKey("id"))
            if let e = try c.decodeIfPresent(RPCError.self, forKey: AnyKey("error")) {
                value = .failure(id: id, e)
            } else {
                value = .result(id: id)
            }
        }
    }
}

private struct ResultLine<R: Decodable>: Decodable {
    let result: R?
}

/// A request as the client writes it.
public struct RequestLine<P: Encodable>: Encodable {
    public var id: Int
    public var method: String
    public var params: P

    public init(id: Int, method: String, params: P) {
        self.id = id
        self.method = method
        self.params = params
    }
}

extension Wire {
    /// A request line, without the trailing newline.
    public static func requestLine<P: Encodable>(id: Int, method: String, params: P) throws
        -> Data
    {
        try encode(RequestLine(id: id, method: method, params: params))
    }
}
