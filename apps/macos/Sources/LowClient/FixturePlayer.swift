import Foundation
import LowProtocol

/// One file of `tests/fixtures/bridge/`: a recorded conversation, one message per line,
/// wrapped as `{"dir":"c2h"|"h2c","msg":{...}}` with optional `"note"` and `"invalid"`.
public struct Fixture: Sendable {
    public enum Direction: String, Sendable {
        /// Client to host: a request.
        case c2h
        /// Host to client: a reply or a notification.
        case h2c
    }

    public struct Line: Sendable {
        /// 1-based, for messages.
        public let number: Int
        public let dir: Direction
        public let note: String?
        /// A request the host must reject (an unknown method, bad params).
        public let invalid: Bool
        public let message: JSONValue
        /// The whole line as it is in the file.
        public let raw: Data

        /// Decode `msg` straight from the file's bytes.
        public func decode<T: Decodable>(_ type: T.Type) throws -> T {
            try Wire.decode(Wrapped<T>.self, from: raw).msg
        }

        public var id: Int? { message["id"]?.intValue }
        public var method: String? { message["method"]?.stringValue }
        public var isRequest: Bool { dir == .c2h }
        public var isNotification: Bool { dir == .h2c && method != nil }
        public var isReply: Bool { dir == .h2c && method == nil }
    }

    private struct Wrapped<T: Decodable>: Decodable {
        let msg: T
    }

    private struct Wrapper: Decodable {
        let dir: String
        let note: String?
        let invalid: Bool?
        let msg: JSONValue
    }

    public let name: String
    public let lines: [Line]

    public init(name: String, jsonl: String) throws {
        self.name = name
        var lines: [Line] = []
        for (i, text) in jsonl.split(separator: "\n", omittingEmptySubsequences: false)
            .enumerated()
        where !text.trimmingCharacters(in: .whitespaces).isEmpty {
            let raw = Data(text.utf8)
            let w = try Wire.decode(Wrapper.self, from: raw)
            guard let dir = Direction(rawValue: w.dir) else {
                throw FixtureError.badLine(name, i + 1, "`dir` must be c2h or h2c")
            }
            lines.append(
                Line(
                    number: i + 1, dir: dir, note: w.note, invalid: w.invalid ?? false,
                    message: w.msg, raw: raw))
        }
        self.lines = lines
    }

    public init(contentsOf url: URL) throws {
        try self.init(
            name: url.deletingPathExtension().lastPathComponent,
            jsonl: String(contentsOf: url, encoding: .utf8))
    }

    /// `tests/fixtures/bridge` of this source tree, found from this file's path when it was
    /// compiled. `LOW_FIXTURES` overrides it.
    public static var directory: URL {
        if let dir = ProcessInfo.processInfo.environment["LOW_FIXTURES"], !dir.isEmpty {
            return URL(fileURLWithPath: dir, isDirectory: true)
        }
        // .../apps/macos/Sources/LowClient/FixturePlayer.swift -> the repository root.
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { url.deleteLastPathComponent() }
        return url.appendingPathComponent("tests/fixtures/bridge", isDirectory: true)
    }

    /// A fixture by name, e.g. `chat_basic`.
    public static func named(_ name: String) throws -> Fixture {
        try Fixture(contentsOf: directory.appendingPathComponent("\(name).jsonl"))
    }

    /// The names of every fixture, sorted.
    public static func names() throws -> [String] {
        try FileManager.default.contentsOfDirectory(atPath: directory.path)
            .filter { $0.hasSuffix(".jsonl") }
            .map { String($0.dropLast(".jsonl".count)) }
            .sorted()
    }

    /// Every notification, decoded, in order.
    public func notifications() throws -> [HostNotification] {
        try lines.filter(\.isNotification).map { try $0.decode(HostNotification.self) }
    }

    /// Every notification as the app receives it.
    public func events() throws -> [HostEvent] {
        try notifications().compactMap(HostEvent.init)
    }
}

public enum FixtureError: Error, CustomStringConvertible {
    case badLine(String, Int, String)

    public var description: String {
        switch self {
        case .badLine(let file, let line, let why): "\(file).jsonl:\(line): \(why)"
        }
    }
}

/// What a fixture says the host does: for each request, the reply recorded for its method
/// and the notifications around that reply. Requests are matched by method, not by order,
/// so a client may ask in its own order: the first unused exchange whose recorded params
/// equal the request's wins, else the first unused one for the method. Once a method's
/// exchanges are used up, the last one repeats without its notifications.
public struct FixtureScript: Sendable {
    public struct Exchange: Sendable {
        public let method: String
        /// The recorded request message.
        public let request: JSONValue
        /// The recorded reply message, `{"id":..,"result":..}` or `{"id":..,"error":..}`.
        public let reply: JSONValue?
        /// Notifications between the request and its reply.
        public let before: [JSONValue]
        /// Notifications after the reply, up to the next request.
        public let after: [JSONValue]
    }

    public private(set) var exchanges: [String: [Exchange]] = [:]
    private var used: [String: Set<Int>] = [:]

    public var methods: [String] { exchanges.keys.sorted() }

    public init(_ fixture: Fixture) {
        final class Builder {
            let method: String
            let request: JSONValue
            var reply: JSONValue?
            var before: [JSONValue] = []
            var after: [JSONValue] = []
            init(method: String, request: JSONValue) {
                self.method = method
                self.request = request
            }
        }
        var order: [Builder] = []
        var open: [Int: Builder] = [:]
        var lastRequest: Builder?
        var lastReply: Builder?
        var prelude: [JSONValue] = []
        for line in fixture.lines {
            if line.isRequest, let id = line.id, let method = line.method {
                let b = Builder(method: method, request: line.message)
                if order.isEmpty {
                    b.before = prelude
                }
                order.append(b)
                open[id] = b
                lastRequest = b
                lastReply = nil
            } else if line.isReply, let id = line.id, let b = open.removeValue(forKey: id) {
                b.reply = line.message
                lastReply = b
            } else if line.isNotification {
                if let b = lastReply {
                    b.after.append(line.message)
                } else if let b = lastRequest {
                    b.before.append(line.message)
                } else {
                    prelude.append(line.message)
                }
            }
        }
        for b in order {
            exchanges[b.method, default: []].append(
                Exchange(
                    method: b.method, request: b.request, reply: b.reply, before: b.before,
                    after: b.after))
        }
    }

    /// The exchange for a request, or `nil` if the fixture never calls `method`.
    public mutating func next(_ method: String, params: JSONValue? = nil) -> Exchange? {
        guard let list = exchanges[method], !list.isEmpty else { return nil }
        let done = used[method, default: []]
        let unused = list.indices.filter { !done.contains($0) }
        let pick =
            unused.first { params != nil && list[$0].request["params"] == params } ?? unused.first
        guard let pick else {
            let last = list[list.count - 1]
            return Exchange(
                method: method, request: last.request, reply: last.reply, before: [], after: [])
        }
        used[method, default: []].insert(pick)
        return list[pick]
    }
}

/// Plays a fixture on a `FakeHost`: every method the fixture calls gets its recorded reply,
/// the notifications recorded before the reply are emitted before it, and those after it
/// follow one by one, `pace` apart. Methods the fixture never calls answer `unsupported`.
public enum FixturePlayer {
    public static func install(_ fixture: Fixture, on host: FakeHost, pace: Duration = .zero) {
        let script = ScriptBox(FixtureScript(fixture))
        for method in script.methods {
            host.on(method) { [weak host] params in
                guard let exchange = script.next(method, params: params) else {
                    throw RPCError(.unsupported, "\(fixture.name) has no reply for `\(method)`")
                }
                host?.emit(events(exchange.before))
                let after = events(exchange.after)
                if let host, !after.isEmpty {
                    host.run { [weak host] in
                        for event in after {
                            if pace > .zero {
                                try? await Task.sleep(for: pace)
                            } else {
                                await Task.yield()
                            }
                            host?.emit(event)
                        }
                    }
                }
                guard let reply = exchange.reply else {
                    throw RPCError(.cancelled, "\(fixture.name) records no reply for `\(method)`")
                }
                if let error = reply["error"] {
                    throw try error.decode(RPCError.self)
                }
                return reply["result"] ?? [:]
            }
        }
    }

    private static func events(_ messages: [JSONValue]) -> [HostEvent] {
        messages.compactMap { m in
            (try? m.decode(HostNotification.self)).flatMap(HostEvent.init)
        }
    }
}

/// The script, shared by the handlers of one fixture.
private final class ScriptBox: @unchecked Sendable {
    private let lock = NSLock()
    private var script: FixtureScript

    init(_ script: FixtureScript) { self.script = script }

    var methods: [String] { lock.withLock { script.methods } }

    func next(_ method: String, params: JSONValue) -> FixtureScript.Exchange? {
        lock.withLock { script.next(method, params: params) }
    }
}
