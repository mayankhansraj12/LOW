import Darwin
import Foundation
import LowClient
import LowProtocol

// LowFakeHost: speaks the protocol on stdin and stdout from a fixture, as `low host --stdio`
// would, for the transport tests in Tests/LowClientTests. A request is answered with the
// reply the fixture recorded for its method (with the request's id), and the notifications
// recorded around that reply are written before and after it. After answering `shutdown`
// it exits 0. At the end of stdin, requests still waiting are answered `cancelled` and it
// exits 0, as the real host does.
//
//   LowFakeHost FIXTURE [--pace-ms N] [--delay-ms METHOD=N]... [--stderr TEXT]
//                       [--exit-after N]
//
//   FIXTURE              a name in tests/fixtures/bridge, or a path to a .jsonl file
//   --pace-ms N          wait N ms before each notification that follows a reply
//   --delay-ms METHOD=N  answer METHOD after N ms, reading on meanwhile (replies out of order)
//   --stderr TEXT        write a line to stderr first
//   --exit-after N       exit with status 3 after answering N requests (a crash)
//   --log-requests       write each request's method and params to stderr
//
// It also answers `fake.*` methods, which no fixture has, to drive the transport tests:
//
//   fake.echo {...}                        the params, at once
//   fake.sleep {ms, ...}                   the params, after `ms`; other requests go on
//   fake.emit {count, bytes?, every_ms?}   `count` app.event notices, then {}. Each text is
//                                          "<i> <time written, CLOCK_UPTIME_RAW ns>", padded
//                                          with x to `bytes`; all in one write, or one every
//                                          `every_ms`
//   fake.big {bytes}                       {"text": "xxx…"} of `bytes` characters
//   fake.stderr {lines}                    writes the lines to stderr, then {}
//   fake.raw {lines, reply?}               writes the lines to stdout as they are ($ID is the
//                                          request's id), then {} unless `reply` is false
//   fake.exit {status?, signal?, stderr?}  no reply: writes the `stderr` lines, then exits
//                                          with `status` (default 3) or kills itself with
//                                          `signal`
//   fake.spawn {argv}                      starts a process that shares this one's stdout and
//                                          stderr (as a local model server might), then
//                                          {"pid": its pid}

let usage = """
    usage: LowFakeHost FIXTURE [--pace-ms N] [--delay-ms METHOD=N]... [--stderr TEXT] \
    [--exit-after N] [--log-requests]

    """

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data("LowFakeHost: \(message)\n".utf8))
    exit(2)
}

/// Write all of `data` to `fd`. A client that has gone away ends the fake host.
func writeAll(_ fd: Int32, _ data: Data) {
    data.withUnsafeBytes { bytes in
        var done = 0
        while done < bytes.count {
            let n = write(fd, bytes.baseAddress! + done, bytes.count - done)
            if n > 0 {
                done += n
            } else if n < 0 && errno == EINTR {
                continue
            } else {
                exit(0)
            }
        }
    }
}

/// Answers requests. `handle` runs on the main thread; everything written to stdout goes
/// through `out`, one message at a time, in order.
final class Server: @unchecked Sendable {
    private let fixture: Fixture
    /// Main thread only.
    private var script: FixtureScript
    private let paceMs: Int
    private let delays: [String: Int]
    private let exitAfter: Int?
    private let logRequests: Bool
    private let out = DispatchQueue(label: "LowFakeHost stdout")
    /// On `out`: requests that will be answered later, and how many were answered.
    private var waiting: Set<Int> = []
    private var answeredCount = 0

    init(
        fixture: Fixture, paceMs: Int, delays: [String: Int], exitAfter: Int?, logRequests: Bool
    ) {
        self.fixture = fixture
        script = FixtureScript(fixture)
        self.paceMs = paceMs
        self.delays = delays
        self.exitAfter = exitAfter
        self.logRequests = logRequests
    }

    /// One line of stdin. Lines that are not requests are ignored, as the host does.
    func handle(_ line: String) {
        guard !line.isEmpty,
            let message = try? Wire.decode(JSONValue.self, from: Data(line.utf8)),
            let id = message["id"]?.intValue, let method = message["method"]?.stringValue
        else { return }
        let params = message["params"] ?? [:]
        if logRequests, let json = try? Wire.encode(params) {
            writeAll(2, Data("request \(method) ".utf8) + json + Data("\n".utf8))
        }
        if method.hasPrefix("fake.") {
            return fake(method, id: id, params: params)
        }
        let exchange = script.next(method, params: message["params"])
        let answer: @Sendable () -> Void = { [self] in
            if method == RPC.Shutdown.name { cancelWaiting() }
            for notification in exchange?.before ?? [] { send(notification) }
            send(reply(to: exchange?.reply, id: id, method: method))
            for notification in exchange?.after ?? [] {
                if paceMs > 0 { usleep(useconds_t(paceMs * 1000)) }
                send(notification)
            }
            answered(id, method)
        }
        if let ms = delays[method] {
            later(id, ms: ms, answer)
        } else {
            out.async(execute: answer)
        }
    }

    /// The end of stdin: answer what is still waiting with `cancelled`, then exit.
    func endOfInput() -> Never {
        out.sync { cancelWaiting() }
        exit(0)
    }

    private func fake(_ method: String, id: Int, params: JSONValue) {
        let result: @Sendable (JSONValue) -> Void = { [self] value in
            send(["id": .number(Double(id)), "result": value])
            answered(id, method)
        }
        switch method {
        case "fake.echo":
            out.async { result(params) }
        case "fake.sleep":
            later(id, ms: params["ms"]?.intValue ?? 0) { result(params) }
        case "fake.emit":
            out.async { [self] in
                emit(
                    count: params["count"]?.intValue ?? 1, bytes: params["bytes"]?.intValue ?? 0,
                    everyMs: params["every_ms"]?.intValue ?? 0)
                result([:])
            }
        case "fake.big":
            out.async { [self] in
                let bytes = params["bytes"]?.intValue ?? 0
                var line = Data("{\"id\":\(id),\"result\":{\"text\":\"".utf8)
                line.append(Data(repeating: UInt8(ascii: "x"), count: bytes))
                line.append(Data("\"}}\n".utf8))
                writeAll(1, line)
                answered(id, method)
            }
        case "fake.stderr":
            out.async {
                for line in Self.strings(params["lines"]) { writeAll(2, Data((line + "\n").utf8)) }
                result([:])
            }
        case "fake.raw":
            out.async {
                for line in Self.strings(params["lines"]) {
                    let line = line.replacingOccurrences(of: "$ID", with: String(id))
                    writeAll(1, Data((line + "\n").utf8))
                }
                if params["reply"]?.boolValue != false { result([:]) }
            }
        case "fake.spawn":
            out.async { [self] in
                let child = Process()
                let argv = Self.strings(params["argv"])
                child.executableURL = URL(fileURLWithPath: argv.first ?? "/usr/bin/true")
                child.arguments = Array(argv.dropFirst())
                child.standardOutput = FileHandle.standardOutput
                child.standardError = FileHandle.standardError
                do {
                    try child.run()
                    result(["pid": JSONValue.number(Double(child.processIdentifier))])
                } catch {
                    send(self.error(id, .io, "cannot start \(argv): \(error)"))
                    answered(id, method)
                }
            }
        case "fake.exit":
            out.async {
                for line in Self.strings(params["stderr"]) { writeAll(2, Data((line + "\n").utf8)) }
                if let signal = params["signal"]?.intValue {
                    // kill(2) may return before the signal lands on another thread: wait for it.
                    kill(getpid(), Int32(signal))
                    while true { pause() }
                }
                exit(Int32(params["status"]?.intValue ?? 3))
            }
        default:
            out.async { [self] in
                send(error(id, .unknownMethod, "LowFakeHost has no method `\(method)`"))
                answered(id, method)
            }
        }
    }

    /// Run `work` on `out` after `ms`, unless the request was cancelled meanwhile.
    private func later(_ id: Int, ms: Int, _ work: @escaping @Sendable () -> Void) {
        out.async { [self] in waiting.insert(id) }
        out.asyncAfter(deadline: .now() + .milliseconds(ms)) { [self] in
            guard waiting.remove(id) != nil else { return }
            work()
        }
    }

    /// On `out`.
    private func cancelWaiting() {
        for id in waiting.sorted() {
            send(error(id, .cancelled, "the host is shutting down"))
        }
        waiting.removeAll()
    }

    /// On `out`.
    private func answered(_ id: Int, _ method: String) {
        answeredCount += 1
        if method == RPC.Shutdown.name { exit(0) }
        if let exitAfter, answeredCount >= exitAfter { exit(3) }
    }

    /// On `out`. The padding is made first, so the time in a notice is close to its write.
    private func emit(count: Int, bytes: Int, everyMs: Int) {
        let head = Data(
            ("{\"method\":\"app.event\",\"params\":{\"type\":\"notice\","
                + "\"data\":{\"level\":\"info\",\"text\":\"").utf8)
        let tail = Data("\"}}}\n".utf8)
        let padding = Data(repeating: UInt8(ascii: "x"), count: bytes)
        func notice(_ i: Int, into line: inout Data) {
            let text = Data("\(i) \(clock_gettime_nsec_np(CLOCK_UPTIME_RAW))".utf8)
            line.append(head)
            line.append(text)
            if text.count < bytes { line.append(padding[(padding.startIndex + text.count)...]) }
            line.append(tail)
        }
        if everyMs > 0 {
            for i in 0..<count {
                if i > 0 { usleep(useconds_t(everyMs * 1000)) }
                var line = Data()
                notice(i, into: &line)
                writeAll(1, line)
            }
        } else {
            var burst = Data()
            for i in 0..<count { notice(i, into: &burst) }
            writeAll(1, burst)
        }
    }

    /// On `out`.
    private func send(_ message: JSONValue) {
        guard var data = try? Wire.encode(message) else { return }
        data.append(0x0A)
        writeAll(1, data)
    }

    private func reply(to recorded: JSONValue?, id: Int, method: String) -> JSONValue {
        guard case .object(var fields)? = recorded else {
            return error(id, .unsupported, "\(fixture.name) has no reply for `\(method)`")
        }
        fields["id"] = .number(Double(id))
        return .object(fields)
    }

    private func error(_ id: Int, _ kind: ErrorKind, _ message: String) -> JSONValue {
        let error: JSONValue = [
            "code": .number(Double(kind.code)), "kind": .string(kind.rawValue),
            "message": .string(message),
        ]
        return ["id": .number(Double(id)), "error": error]
    }

    private static func strings(_ value: JSONValue?) -> [String] {
        guard case .array(let items)? = value else { return [] }
        return items.compactMap(\.stringValue)
    }
}

var fixtureArg: String?
var paceMs = 0
var delays: [String: Int] = [:]
var exitAfter: Int?
var logRequests = false
var args = CommandLine.arguments.dropFirst().makeIterator()
while let arg = args.next() {
    switch arg {
    case "--pace-ms":
        guard let n = args.next().flatMap({ Int($0) }) else { fail("--pace-ms needs a number") }
        paceMs = n
    case "--delay-ms":
        guard let spec = args.next(), let eq = spec.firstIndex(of: "="),
            let n = Int(spec[spec.index(after: eq)...])
        else { fail("--delay-ms needs METHOD=N") }
        delays[String(spec[..<eq])] = n
    case "--stderr":
        guard let text = args.next() else { fail("--stderr needs text") }
        writeAll(2, Data((text + "\n").utf8))
    case "--exit-after":
        guard let n = args.next().flatMap({ Int($0) }) else { fail("--exit-after needs a number") }
        exitAfter = n
    case "--log-requests":
        logRequests = true
    case "-h", "--help":
        print(usage, terminator: "")
        exit(0)
    default:
        fixtureArg = arg
    }
}
guard let fixtureArg else { fail("no fixture given\n" + usage) }

let fixture: Fixture
do {
    fixture =
        fixtureArg.hasSuffix(".jsonl")
        ? try Fixture(contentsOf: URL(fileURLWithPath: fixtureArg)) : try Fixture.named(fixtureArg)
} catch {
    fail("cannot load \(fixtureArg): \(error)")
}

// A client that has gone away shows up as a failed write, not a signal.
signal(SIGPIPE, SIG_IGN)
let server = Server(
    fixture: fixture, paceMs: paceMs, delays: delays, exitAfter: exitAfter,
    logRequests: logRequests)
while let line = readLine(strippingNewline: true) {
    server.handle(line)
}
server.endOfInput()
