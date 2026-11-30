import Foundation
import LowProtocol
import Testing

// Attached files (plan-attachments 8): the `attach.*` methods, `attach.progress`, the
// file types and file handles. `attach.jsonl` round-trips in FixtureRoundTripTests.

private func json<T: Encodable>(_ value: T) throws -> String {
    let e = Wire.encoder()
    e.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
    return String(decoding: try e.encode(value), as: UTF8.self)
}

private func decode<T: Decodable>(_ type: T.Type, _ text: String) throws -> T {
    try Wire.decode(type, from: Data(text.utf8))
}

/// tests/fixtures/ui/refs.json, from this file's path.
private let refsURL: URL = {
    var url = URL(fileURLWithPath: #filePath)
    for _ in 0..<5 { url.deleteLastPathComponent() }
    return url.appendingPathComponent("tests/fixtures/ui/refs.json")
}()

private struct FileVectors: Decodable {
    struct Parse: Decodable {
        let text: String
        let ok: Bool
        let file: Int?
        let pages: [Int]?
        let lines: [Int]?
    }

    let parse: [Parse]
}

@Suite("Wire: attached files")
struct AttachWireTests {
    @Test("file handles parse as refs.json says, the same as in Rust")
    func fileHandles() throws {
        let vectors = try JSONDecoder().decode(FileVectors.self, from: Data(contentsOf: refsURL))
        for c in vectors.parse {
            let h = Handle(c.text)
            #expect((h != nil) == c.ok, "\(c.text)")
            guard let h else { continue }
            #expect(h.file == c.file, "\(c.text)")
            #expect(h.pages.map { [$0.lowerBound, $0.upperBound] } == c.pages, "\(c.text)")
            #expect(h.lines.map { [$0.lowerBound, $0.upperBound] } == c.lines, "\(c.text)")
        }
        #expect(Handle(turn: 6, file: 1, pages: 3...5).description == "#6.f1:p3-5")
        #expect(Handle(turn: 6, file: 1, lines: 120...140).line == "[#6.f1:120-140]")
    }

    @Test("the methods are in RPC.all, and staging may take two minutes")
    func methods() {
        let names = [
            "attach.stage", "attach.again", "attach.plan", "attach.preview", "attach.text",
            "attach.page", "attach.remove", "attach.usage", "attach.sweep",
        ]
        for name in names {
            #expect(RPC.method(named: name) != nil, "\(name)")
        }
        #expect(RPC.AttachStage.timeout == .seconds(120))
        #expect(RPC.AttachPlan.timeout == .seconds(10))
        #expect(HostNotification.methods.contains("attach.progress"))
    }

    @Test("what the app sends leaves out what is default, as the host writes it")
    func sends() throws {
        let blob = String(repeating: "9f2c", count: 16)
        #expect(try json(FileSend(blob: blob)) == #"{"blob":"\#(blob)","form":"auto"}"#)
        #expect(
            try json(FileSend(blob: blob, form: .native, part: FilePart(pages: 1...58)))
                == #"{"blob":"\#(blob)","form":"native","part":{"pages":[1,58]}}"#)
        #expect(
            try json(StageFile(token: 1, path: "/tmp/a.pdf")) == #"{"path":"/tmp/a.pdf","token":1}"#
        )
        #expect(
            try json(StageFile(token: 2, path: "/tmp/p.png", name: "Pasted image", temp: true))
                == #"{"name":"Pasted image","path":"/tmp/p.png","temp":true,"token":2}"#)
        #expect(
            try json(SendParams(id: SessionID("s"), text: "hi", files: [FileSend(blob: blob)]))
                == #"{"files":[{"blob":"\#(blob)","form":"auto"}],"id":"s","text":"hi"}"#)
        #expect(try json(SendParams(id: SessionID("s"), text: "hi")) == #"{"id":"s","text":"hi"}"#)
        // A send without `form` is `auto`.
        #expect(try decode(FileSend.self, #"{"blob":"\#(blob)"}"#).form == .auto)
    }

    @Test("plans, limits and progress decode, and unknown values stay readable")
    func reads() throws {
        let plan = try decode(
            FilePlan.self,
            #"{"sent":"none","tokens":0,"bytes":0,"facts":"1456 × 819","level":"error","short":"this model does not read images"}"#
        )
        #expect(plan.sent == .leftOut && plan.offers.isEmpty && plan.level == .error)
        let limits = try decode(
            InputLimits.self,
            #"{"route":"chatgpt_plan","vision":true,"pdf":true,"image_types":["image/png"],"image_edge":1568,"image_max_bytes":256000,"image_tokens":{"rule":"patch","px":32,"max_tokens":3000,"times_1000":1200},"max_images":100,"pdf_max_pages":600,"pdf_max_bytes":8388608,"pdf_page_tokens":3000,"pdf_detail":true,"files_room":786432}"#
        )
        #expect(limits.route == .chatgptPlan && limits.filesRoom == 786_432)
        #expect(limits.imageTokens == .patch(px: 32, maxTokens: 3000, times1000: 1200))
        let odd = try decode(ImageTokens.self, #"{"rule":"later","n":1}"#)
        #expect(odd == .unknown(rule: "later"))
        #expect(try decode(AttachKind.self, #""audio""#) == .unknown)
        let n = try decode(
            HostNotification.self,
            #"{"method":"attach.progress","params":{"token":1,"phase":"reading","done":37,"total":120}}"#
        )
        let progress = AttachProgress(token: 1, phase: .reading, done: 37, total: 120)
        #expect(n == .attachProgress(progress))
    }

    @Test("a user cell carries its files, and the meter counts them")
    func cellsAndMeter() throws {
        let cell = try decode(
            Cell.self,
            ##"{"index":0,"version":1,"kind":"user","title":"","text":"","text_len":0,"blocks":[],"streaming":false,"files":[{"n":1,"handle":"#1.f1","blob":"ab","name":"report.pdf","kind":"pdf","facts":"PDF · 12 pages","state":"removed"}]}"##
        )
        #expect(cell.files?.first?.state == .removed)
        #expect(cell.files?.first?.handle == "#1.f1")
        var meter = ContextMeter()
        meter.by.images = 2
        meter.by.files = 100
        #expect(meter.by.total == 102)
        #expect(try json(Categories()).contains("files") == false)
    }
}
