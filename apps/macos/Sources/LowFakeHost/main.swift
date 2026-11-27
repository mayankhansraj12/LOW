import Foundation
import LowClient
import LowProtocol

// LowFakeHost: speaks the protocol on stdin and stdout from a fixture, as `low host --stdio`
// would, for the transport tests (package S1 owns and extends it). Requests are answered
// with the reply the fixture recorded for their method; the notifications recorded around
// that reply are written before and after it. It exits at the end of stdin or after
// answering `shutdown`.
//
//   LowFakeHost FIXTURE [--pace-ms N] [--stderr TEXT] [--exit-after N]
//
// FIXTURE is a name in tests/fixtures/bridge or a path to a .jsonl file. --stderr writes a
// line to stderr first; --exit-after N exits with status 3 after N requests (a crash).

let usage = "usage: LowFakeHost FIXTURE [--pace-ms N] [--stderr TEXT] [--exit-after N]\n"

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data("LowFakeHost: \(message)\n".utf8))
    exit(2)
}

var fixtureArg: String?
var paceMs = 0
var exitAfter: Int?
var args = CommandLine.arguments.dropFirst().makeIterator()
while let arg = args.next() {
    switch arg {
    case "--pace-ms":
        guard let n = args.next().flatMap({ Int($0) }) else { fail("--pace-ms needs a number") }
        paceMs = n
    case "--stderr":
        guard let text = args.next() else { fail("--stderr needs text") }
        FileHandle.standardError.write(Data((text + "\n").utf8))
    case "--exit-after":
        guard let n = args.next().flatMap({ Int($0) }) else { fail("--exit-after needs a number") }
        exitAfter = n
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

var script = FixtureScript(fixture)
let out = FileHandle.standardOutput

func write(_ message: JSONValue) {
    guard var data = try? Wire.encode(message) else { return }
    data.append(0x0A)
    out.write(data)
}

func replying(_ reply: JSONValue?, id: Int, method: String) -> JSONValue {
    guard case .object(var fields)? = reply else {
        let error: JSONValue = [
            "code": .number(Double(ErrorKind.unsupported.code)), "kind": "unsupported",
            "message": .string("\(fixture.name) has no reply for `\(method)`"),
        ]
        return ["id": .number(Double(id)), "error": error]
    }
    fields["id"] = .number(Double(id))
    return .object(fields)
}

var answered = 0
while let line = readLine(strippingNewline: true) {
    guard !line.isEmpty,
        let message = try? Wire.decode(JSONValue.self, from: Data(line.utf8)),
        let id = message["id"]?.intValue, let method = message["method"]?.stringValue
    else { continue }
    let exchange = script.next(method, params: message["params"])
    for notification in exchange?.before ?? [] { write(notification) }
    write(replying(exchange?.reply, id: id, method: method))
    for notification in exchange?.after ?? [] {
        if paceMs > 0 { usleep(useconds_t(paceMs * 1000)) }
        write(notification)
    }
    answered += 1
    if method == "shutdown" { exit(0) }
    if let exitAfter, answered >= exitAfter { exit(3) }
}
