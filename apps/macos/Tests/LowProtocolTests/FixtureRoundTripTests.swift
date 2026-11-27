import Foundation
import LowProtocol
import Testing

// Every line of every fixture in tests/fixtures/bridge decodes into the Swift wire types
// and encodes back to the same JSON tree. A field the types do not model disappears on the
// way back, and an enum value they do not know comes back as "unknown", so both fail here.
// crates/low-bridge/tests/wire_fixtures.rs checks the same files against the Rust types.

/// tests/fixtures/bridge, from this file's path.
private let fixturesDirectory: URL = {
    // .../apps/macos/Tests/LowProtocolTests/FixtureRoundTripTests.swift -> the repository.
    var url = URL(fileURLWithPath: #filePath)
    for _ in 0..<5 { url.deleteLastPathComponent() }
    return url.appendingPathComponent("tests/fixtures/bridge", isDirectory: true)
}()

private let fixtureNames: [String] = {
    let files = (try? FileManager.default.contentsOfDirectory(atPath: fixturesDirectory.path))
    return (files ?? []).filter { $0.hasSuffix(".jsonl") }.map { String($0.dropLast(6)) }.sorted()
}()

private struct Line {
    let number: Int
    let dir: String
    let invalid: Bool
    let raw: Data
    let msg: JSONValue
}

private struct Wrapper: Decodable {
    let dir: String
    let invalid: Bool?
    let msg: JSONValue
}

private struct Wrapped<T: Decodable>: Decodable {
    let msg: T
}

private struct RequestBody<P: Codable>: Codable {
    let id: Int
    let method: String
    let params: P
}

private struct ResultBody<R: Codable>: Codable {
    let id: Int
    let result: R
}

private struct ErrorBody: Codable {
    let id: Int
    let error: RPCError
}

private func lines(of name: String) throws -> [Line] {
    let url = fixturesDirectory.appendingPathComponent("\(name).jsonl")
    let text = try String(contentsOf: url, encoding: .utf8)
    var out: [Line] = []
    for (i, line) in text.split(separator: "\n", omittingEmptySubsequences: false).enumerated()
    where !line.isEmpty {
        let raw = Data(line.utf8)
        let w = try Wire.decode(Wrapper.self, from: raw)
        out.append(
            Line(number: i + 1, dir: w.dir, invalid: w.invalid ?? false, raw: raw, msg: w.msg))
    }
    return out
}

/// Paths where two trees differ, for readable failures.
private func differences(_ a: JSONValue, _ b: JSONValue, _ path: String = "msg") -> [String] {
    switch (a, b) {
    case (.object(let x), .object(let y)):
        return Set(x.keys).union(y.keys).sorted().flatMap { key -> [String] in
            switch (x[key], y[key]) {
            case (let v?, let w?): differences(v, w, "\(path).\(key)")
            case (let v?, nil): ["\(path).\(key): lost on re-encoding (was \(v))"]
            case (nil, let w?): ["\(path).\(key): added on re-encoding (\(w))"]
            default: []
            }
        }
    case (.array(let x), .array(let y)) where x.count == y.count:
        return zip(x, y).enumerated().flatMap { i, pair in
            differences(pair.0, pair.1, "\(path)[\(i)]")
        }
    default:
        return a == b ? [] : ["\(path): \(a) became \(b)"]
    }
}

private func expectSame(_ original: JSONValue, _ rebuilt: JSONValue, _ at: String) {
    let diffs = differences(original, rebuilt)
    #expect(diffs.isEmpty, "\(at): \(diffs.joined(separator: "; "))")
}

private func reencodeRequest<M: RPCMethod>(_ method: M.Type, _ raw: Data) throws -> JSONValue {
    let r = try Wire.decode(Wrapped<RequestBody<M.Params>>.self, from: raw).msg
    return try JSONValue(encoding: RequestLine(id: r.id, method: r.method, params: r.params))
}

private func decodeParams<M: RPCMethod>(_ method: M.Type, _ raw: Data) throws {
    _ = try Wire.decode(Wrapped<RequestBody<M.Params>>.self, from: raw)
}

private func reencodeResult<M: RPCMethod>(_ method: M.Type, _ raw: Data) throws -> JSONValue {
    let r = try Wire.decode(Wrapped<ResultBody<M.Result>>.self, from: raw).msg
    // The client's own path for replies must agree with the typed decode.
    let viaInbound = try Inbound.result(M.Result.self, from: Wire.encode(r))
    return try JSONValue(encoding: ResultBody(id: r.id, result: viaInbound))
}

@Suite("Fixtures round-trip through the Swift wire types")
struct FixtureRoundTripTests {
    @Test("the required fixtures exist")
    func requiredFixturesExist() {
        let required = [
            "hello", "chat_basic", "chat_tools_approval", "paging", "jobs_pull", "term_basic",
            "errors",
        ]
        for name in required {
            #expect(fixtureNames.contains(name), "missing tests/fixtures/bridge/\(name).jsonl")
        }
    }

    @Test("every line decodes and encodes back unchanged", arguments: fixtureNames)
    func roundTrip(_ name: String) throws {
        var open: [Int: String] = [:]
        for line in try lines(of: name) {
            let at = "\(name).jsonl:\(line.number)"
            switch line.dir {
            case "c2h":
                let id = try #require(line.msg["id"]?.intValue, "\(at): no id")
                let method = try #require(line.msg["method"]?.stringValue, "\(at): no method")
                open[id] = method
                let known = RPC.method(named: method)
                if line.invalid {
                    if let known {
                        #expect(throws: (any Error).self, "\(at): marked invalid but decodes") {
                            try decodeParams(known, line.raw)
                        }
                    }
                    continue
                }
                let m = try #require(known, "\(at): `\(method)` is not in RPC.all")
                expectSame(line.msg, try reencodeRequest(m, line.raw), at)
            case "h2c":
                if line.msg["method"] != nil {
                    let n = try Wire.decode(Wrapped<HostNotification>.self, from: line.raw).msg
                    if case .unknown(let method) = n {
                        Issue.record("\(at): unknown notification \(method)")
                    }
                    expectSame(line.msg, try JSONValue(encoding: n), at)
                    guard case .notification = try Inbound.parse(Wire.encode(line.msg)) else {
                        Issue.record("\(at): Inbound.parse did not see a notification")
                        continue
                    }
                } else {
                    let id = try #require(line.msg["id"]?.intValue, "\(at): no id")
                    let asked = open.removeValue(forKey: id)
                    let method = try #require(asked, "\(at): answers no open request")
                    if line.msg["error"] != nil {
                        let e = try Wire.decode(Wrapped<ErrorBody>.self, from: line.raw).msg
                        #expect(e.error.kind != .unknown, "\(at): unknown error kind")
                        #expect(e.error.code == e.error.kind.code, "\(at): wrong code")
                        expectSame(line.msg, try JSONValue(encoding: e), at)
                        guard case .failure = try Inbound.parse(Wire.encode(line.msg)) else {
                            Issue.record("\(at): Inbound.parse did not see a failure")
                            continue
                        }
                    } else {
                        let m = try #require(RPC.method(named: method))
                        expectSame(line.msg, try reencodeResult(m, line.raw), at)
                        guard case .result = try Inbound.parse(Wire.encode(line.msg)) else {
                            Issue.record("\(at): Inbound.parse did not see a result")
                            continue
                        }
                    }
                }
            default:
                Issue.record("\(at): `dir` must be c2h or h2c")
            }
        }
        #expect(open.isEmpty, "\(name).jsonl: requests without a reply: \(open)")
    }

    @Test("the fixtures call every method and send every notification")
    func coverage() throws {
        var methods = Set<String>()
        var notifications = Set<String>()
        for name in fixtureNames {
            for line in try lines(of: name) where !line.invalid {
                guard let method = line.msg["method"]?.stringValue else { continue }
                if line.dir == "c2h" {
                    methods.insert(method)
                } else {
                    notifications.insert(method)
                }
            }
        }
        let all = Set(RPC.all.map { $0.name })
        #expect(all.subtracting(methods).isEmpty, "never called: \(all.subtracting(methods))")
        #expect(methods.subtracting(all).isEmpty, "not in RPC.all: \(methods.subtracting(all))")
        #expect(notifications == Set(HostNotification.methods))
    }
}
