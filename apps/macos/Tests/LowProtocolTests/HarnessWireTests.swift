import Foundation
import LowProtocol
import Testing

// The finish round's protocol additions: steering, images, handles, profiles, fork, the
// load stages and syntax classes on diff lines. The fixtures that carry them
// (harness.jsonl, load_progress.jsonl, review.jsonl) round-trip in FixtureRoundTripTests.

private func json<T: Encodable>(_ value: T) throws -> String {
    let e = Wire.encoder()
    e.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
    return String(decoding: try e.encode(value), as: UTF8.self)
}

/// tests/fixtures/ui/refs.json, from this file's path.
private let refsURL: URL = {
    var url = URL(fileURLWithPath: #filePath)
    for _ in 0..<5 { url.deleteLastPathComponent() }
    return url.appendingPathComponent("tests/fixtures/ui/refs.json")
}()

private struct RefVectors: Decodable {
    struct Parse: Decodable {
        let text: String
        let ok: Bool
        let turn: Int?
        let call: Int?
        let lines: [Int]?
        let display: String?
        let line: String?
    }

    struct Strip: Decodable {
        let text: String
        let handle: String?
        let rest: String
    }

    let parse: [Parse]
    let strip: [Strip]
}

@Suite("Wire: the general harness")
struct HarnessWireTests {
    private func vectors() throws -> RefVectors {
        try JSONDecoder().decode(RefVectors.self, from: Data(contentsOf: refsURL))
    }

    @Test("handles parse and print as refs.json says, the same as in Rust")
    func handleGrammar() throws {
        for c in try vectors().parse {
            let h = Handle(c.text)
            #expect((h != nil) == c.ok, "\(c.text)")
            guard let h else { continue }
            #expect(h.turn == c.turn, "\(c.text)")
            #expect(h.call == c.call, "\(c.text)")
            #expect(h.lines.map { [$0.lowerBound, $0.upperBound] } == c.lines, "\(c.text)")
            #expect(h.description == c.display, "\(c.text)")
            #expect(h.line == c.line, "\(c.text)")
            #expect(Handle(h.description) == h, "round trip of \(c.text)")
        }
    }

    @Test("a tool result's leading handle line strips as refs.json says")
    func handleStrip() throws {
        for c in try vectors().strip {
            let (h, rest) = Handle.strip(c.text)
            #expect(h?.description == c.handle, "\(c.text.debugDescription)")
            #expect(String(rest) == c.rest, "\(c.text.debugDescription)")
        }
    }

    @Test("steer is written as the engine's serde writes it")
    func steerShape() throws {
        #expect(
            try json(Op.steer(text: "only 2025"))
                == #"{"data":{"text":"only 2025"},"type":"steer"}"#)
        #expect(
            try json(Op.steer(text: "", queued: 2))
                == #"{"data":{"queued":2,"text":""},"type":"steer"}"#)
    }

    @Test("a new session names its profile only when one is chosen")
    func openWithProfile() throws {
        let p = ProjectID(rawValue: "5c1e0a9f3b7d")
        #expect(
            try json(OpenSession.new(project: p))
                == #"{"new":{"model":null,"project":"5c1e0a9f3b7d"}}"#)
        #expect(
            try json(OpenSession.new(project: p, profile: "research"))
                == #"{"new":{"model":null,"profile":"research","project":"5c1e0a9f3b7d"}}"#)
    }

    @Test("images go to session.send as paths, and are left out when there are none")
    func sendImages() throws {
        let id = SessionID(rawValue: "s")
        #expect(try json(SendParams(id: id, text: "hi")) == #"{"id":"s","text":"hi"}"#)
        #expect(
            try json(SendParams(id: id, text: "hi", images: [ImageRef(path: "/p/a.png")]))
                == #"{"id":"s","images":[{"path":"/p/a.png"}],"text":"hi"}"#)
    }

    @Test("a steered user cell says so; the flag is left out when false and read as false")
    func steeredCell() throws {
        let plain = Cell(index: 4, version: 1, kind: .user, text: "also run clippy")
        #expect(!(try json(plain)).contains("steered"))
        var steered = plain
        steered.steered = true
        #expect(try json(steered).contains(#""steered":true"#))
        #expect(try Wire.decode(Cell.self, from: Data(try json(steered).utf8)) == steered)
        #expect(try Wire.decode(Cell.self, from: Data(try json(plain).utf8)).steered == false)
    }

    @Test("a diff line's syntax classes are a run list with null for plain text")
    func diffRuns() throws {
        let line = DiffLine(.add, "let x", n: 3, c: [DiffRun(3, .keyword), DiffRun(2)])
        #expect(try json(line) == #"{"c":[[3,"keyword"],[2,null]],"k":"add","n":3,"t":"let x"}"#)
        let back = try Wire.decode(DiffLine.self, from: Data(try json(line).utf8))
        #expect(back == line)
        #expect(try json(DiffLine(.hunk, "@@ -1 +1 @@")) == #"{"k":"hunk","t":"@@ -1 +1 @@"}"#)
    }

    @Test("a load's stage, share and time left ride on the loading state")
    func loadingState() throws {
        let state = LocalState.loading(stage: .weights, progress: 0.25, etaMs: 9600)
        #expect(
            try json(state)
                == #"{"data":{"eta_ms":9600,"progress":0.25,"stage":"weights"},"type":"loading"}"#)
        #expect(LocalState.loading() == LocalState.loading(neededMib: nil))
    }
}
