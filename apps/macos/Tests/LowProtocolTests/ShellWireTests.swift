import Foundation
import LowProtocol
import Testing

// The protocol's additions for the shell, background commands, command rewind and the
// sandboxes (plan-windows-shell 2): written as the host writes them, and read from an
// older host that leaves them out. processes.jsonl, sandbox.jsonl and review.jsonl
// round-trip in FixtureRoundTripTests.

private func json<T: Encodable>(_ value: T) throws -> String {
    let e = Wire.encoder()
    e.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
    return String(decoding: try e.encode(value), as: UTF8.self)
}

private func decode<T: Decodable>(_ type: T.Type, _ text: String) throws -> T {
    try Wire.decode(type, from: Data(text.utf8))
}

@Suite("Shell and background commands on the wire")
struct ShellWireTests {
    @Test("stop_process and background_call are written as the engine's serde writes them")
    func ops() throws {
        #expect(
            try json(Op.stopProcess(id: "b1")) == #"{"data":{"id":"b1"},"type":"stop_process"}"#)
        #expect(
            try json(Op.backgroundCall(call: "toolu_09"))
                == #"{"data":{"call":"toolu_09"},"type":"background_call"}"#)
        #expect(
            try decode(Op.self, #"{"type":"stop_process","data":{"id":"b2"}}"#)
                == .stopProcess(id: "b2"))
    }

    @Test("a background command reads with its cell, and an unknown state as unknown")
    func processes() throws {
        let p = try decode(
            ProcessView.self,
            #"{"id":"b1","call":"toolu_07","command":"npm run dev","state":"running","started_ms":5,"lines":2,"bytes":9,"pid":4,"sandboxed":true,"cell":1}"#
        )
        #expect(p.running && p.sandboxed && p.cell == 1 && p.pid == 4)
        let later = try decode(
            ProcessView.self,
            #"{"id":"b1","call":"c","command":"x","state":"paused","started_ms":5,"lines":0,"bytes":0}"#
        )
        #expect(later.state == .unknown && !later.sandboxed && later.cell == nil)
        #expect(
            try json(ProcessView(id: "b2", call: "c", command: "x", state: .stopped, why: .user))
                == #"{"bytes":0,"call":"c","command":"x","id":"b2","lines":0,"started_ms":0,"state":"stopped","why":"user"}"#
        )
    }

    @Test("an older host's cells, status, files and preview read with the defaults")
    func olderHost() throws {
        let file = try decode(
            ChangedFile.self, #"{"path":"a.rs","created":false,"added":1,"removed":0,"edits":1}"#)
        #expect(file.commands == 0 && file.unkept == nil)
        #expect(
            try json(file) == #"{"added":1,"created":false,"edits":1,"path":"a.rs","removed":0}"#)
        let byCommand = ChangedFile(path: "b.bin", added: 0, removed: 0, commands: 1, unkept: 9)
        #expect(try json(byCommand).contains(#""commands":1"#))
        let preview = try decode(RewindPreview.self, #"{"to":3,"files":[]}"#)
        #expect(preview.notes == nil)
        let cell = try decode(
            Cell.self,
            #"{"index":1,"version":2,"kind":"tool","title":"bash ls","text":"","text_len":0,"blocks":[],"streaming":false}"#
        )
        #expect(cell.process == nil)
        #expect(Status(model: "m").processes == 0)
        #expect(!(try json(Status(model: "m")).contains("processes")))
        #expect(try json(Status(model: "m", processes: 2)).contains(#""processes":2"#))
    }

    @Test("the sandbox's network mode comes from net, else from network")
    func netMode() throws {
        let old = try decode(
            SandboxStatus.self,
            #"{"kind":"seatbelt","state":"verified","enabled":true,"network":true,"auto":true,"probes":[]}"#
        )
        #expect(old.net == nil && old.netMode == .on && old.readers == nil)
        let windows = try decode(
            SandboxStatus.self,
            #"{"kind":"restricted","state":"verified","enabled":true,"network":false,"net":"allowlist","auto":true,"probes":[],"readers":"appcontainer + job"}"#
        )
        #expect(windows.kind == .restricted && windows.netMode == .allowlist)
        #expect(windows.readers == "appcontainer + job")
    }
}
