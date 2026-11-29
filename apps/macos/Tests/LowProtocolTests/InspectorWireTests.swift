import Foundation
import LowProtocol
import Testing

// The optional fields the inspector adds (protocol section 16 and UI spec 11.4): the rewind
// preview, the pins and the queued messages. Each has the engine's shape, and a message
// without it reads and writes as before.

private func json<T: Encodable>(_ value: T) throws -> String {
    let e = Wire.encoder()
    e.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
    return String(decoding: try e.encode(value), as: UTF8.self)
}

private func tree(_ text: String) throws -> JSONValue {
    try Wire.decode(JSONValue.self, from: Data(text.utf8))
}

@Suite("Inspector wire additions")
struct InspectorWireTests {
    @Test("a hunk revert and a plan edit are written as the engine's serde writes them")
    func reviewOps() throws {
        #expect(
            try json(Op.revertHunks(path: "src/lexer.rs", rev: "5f1c2a9e07b3d468", hunks: [1]))
                == #"{"data":{"hunks":[1],"path":"src/lexer.rs","rev":"5f1c2a9e07b3d468"},"type":"revert_hunks"}"#
        )
        let edit = Op.editTodos([
            Todo(id: 2, text: "Fix peek", status: .inProgress),
            Todo(text: "Update the changelog", status: .pending),
        ])
        #expect(
            try json(edit)
                == #"{"data":{"todos":[{"id":2,"status":"in_progress","text":"Fix peek"},{"status":"pending","text":"Update the changelog"}]},"type":"edit_todos"}"#
        )
        #expect(try Wire.decode(Op.self, from: Data(try json(edit).utf8)) == edit)
    }

    @Test("a diff's rev and a to-do's id are left out when the host has none")
    func revAndId() throws {
        let old = try Wire.decode(Diff.self, from: Data(#"{"path":"a.rs","lines":[]}"#.utf8))
        #expect(old.rev == "")
        #expect(try json(old) == #"{"lines":[],"path":"a.rs"}"#)
        let new = try Wire.decode(
            Diff.self, from: Data(#"{"path":"a.rs","lines":[],"rev":"absent"}"#.utf8))
        #expect(new.rev == "absent")
        let todo = try Wire.decode(Todo.self, from: Data(#"{"text":"x","status":"done"}"#.utf8))
        #expect(todo.id == 0)
        #expect(
            try json(Todo(id: 3, text: "x", status: .done))
                == #"{"id":3,"status":"done","text":"x"}"#)
    }

    @Test("the rewind preview op is written as the engine's serde writes it")
    func rewindPreviewOp() throws {
        #expect(try json(Op.rewindPreview(to: 3)) == #"{"data":{"to":3},"type":"rewind_preview"}"#)
        let op = try Wire.decode(
            Op.self, from: Data(#"{"type":"rewind_preview","data":{"to":5}}"#.utf8))
        #expect(op == .rewindPreview(to: 5))
        let params = OpParams(id: "s1", op: .rewindPreview(to: 3))
        #expect(
            try JSONValue(encoding: params)
                == ["id": "s1", "op": ["type": "rewind_preview", "data": ["to": 3]]])
    }

    @Test("a session update carries the preview's answer and writes it back unchanged")
    func rewindPreviewUpdate() throws {
        let line = #"""
            {"method":"session.update","params":{"id":"s1","seq":4,"cells":[],"rewind_preview":{"to":3,"files":[{"path":"src/lexer.rs","created":false,"added":18,"removed":4,"edits":2},{"path":"tests/lexer_peek.rs","created":true,"added":24,"removed":0,"edits":1}]}}}
            """#
        let note = try Wire.decode(HostNotification.self, from: Data(line.utf8))
        guard case .sessionUpdate(let update) = note else {
            Issue.record("not a session update: \(note)")
            return
        }
        let preview = try #require(update.rewindPreview)
        #expect(preview.to == 3)
        #expect(preview.files.map(\.path) == ["src/lexer.rs", "tests/lexer_peek.rs"])
        #expect(preview.files.map(\.created) == [false, true])
        #expect(try JSONValue(encoding: note) == tree(line))

        // An empty answer: nothing would change.
        let none = try Wire.decode(
            SessionUpdate.self,
            from: Data(#"{"id":"s1","seq":5,"cells":[],"rewind_preview":{"to":9,"files":[]}}"#.utf8)
        )
        #expect(none.rewindPreview == RewindPreview(to: 9))
    }

    @Test("pins and queued messages are optional on the state and the update")
    func pinsAndQueued() throws {
        let update = try Wire.decode(
            SessionUpdate.self,
            from: Data(
                #"{"id":"s1","seq":2,"cells":[],"pins":[{"id":1,"text":"Always run cargo fmt before finishing"}],"queued":[{"id":3,"text":"then update the docs"}]}"#
                    .utf8))
        #expect(update.pins == [Pin(id: 1, text: "Always run cargo fmt before finishing")])
        #expect(update.queued == [QueuedMessage(id: 3, text: "then update the docs")])

        let state = SessionState(
            id: "s1", cwd: "/p", totalCells: 0, cells: [], status: Status(model: "local/m"),
            pins: [Pin(id: 1, text: "Keep the API stable")])
        let encoded = try JSONValue(encoding: state)
        #expect(encoded["pins"] == [["id": 1, "text": "Keep the API stable"]])
        #expect(encoded["queued"] == nil)
        #expect(try encoded.decode(SessionState.self) == state)
    }

    @Test("without the new fields, a message reads and writes as before")
    func absentFields() throws {
        let line = #"{"id":"s1","seq":7,"cells":[],"pending":[]}"#
        let update = try Wire.decode(SessionUpdate.self, from: Data(line.utf8))
        #expect(update.pins == nil && update.queued == nil && update.rewindPreview == nil)
        #expect(try JSONValue(encoding: update) == tree(line))
        let state = SessionState(
            id: "s1", cwd: "/p", totalCells: 0, cells: [], status: Status(model: "local/m"))
        let encoded = try JSONValue(encoding: state)
        #expect(encoded["pins"] == nil && encoded["queued"] == nil)
    }
}
