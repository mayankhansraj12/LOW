import Foundation
import LowProtocol
import Testing

// What the composer needs beyond protocol 1 (UI spec 11.4): taking back a queued message
// (D9) and the levels the effort picker offers (D6). Both have the engine's serde shape.

private func json<T: Encodable>(_ value: T) throws -> String {
    let e = Wire.encoder()
    e.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
    return String(decoding: try e.encode(value), as: UTF8.self)
}

@Suite("Composer wire additions")
struct ComposerWireTests {
    @Test("unqueue is written and read as the engine's serde does")
    func unqueue() throws {
        #expect(try json(Op.unqueue(id: 3)) == #"{"data":{"id":3},"type":"unqueue"}"#)
        let op = try Wire.decode(Op.self, from: Data(#"{"type":"unqueue","data":{"id":7}}"#.utf8))
        #expect(op == .unqueue(id: 7))
    }

    @Test("run_shell is written and read as the engine's serde does")
    func runShell() throws {
        let op = Op.command(.runShell(command: "cargo test", addToContext: true))
        #expect(
            try json(op)
                == #"{"data":{"command":{"data":{"add_to_context":true,"command":"cargo test"},"type":"run_shell"}},"type":"command"}"#
        )
        #expect(try Wire.decode(Op.self, from: Data(try json(op).utf8)) == op)
        let bare = try Wire.decode(
            Command.self, from: Data(#"{"type":"run_shell","data":{"command":"ls"}}"#.utf8))
        #expect(bare == .runShell(command: "ls"))
    }

    @Test("a status may carry the model's reasoning levels, and reads without them")
    func reasoningControl() throws {
        let control = try Wire.decode(
            ReasoningControl.self,
            from: Data(#"{"adjustable":true,"levels":["off","low","high"]}"#.utf8))
        #expect(control == ReasoningControl(adjustable: true, levels: [.off, .low, .high]))
        let fixed = try Wire.decode(
            ReasoningControl.self, from: Data(#"{"adjustable":false}"#.utf8))
        #expect(fixed == ReasoningControl(adjustable: false))

        var status = Status(model: "local/granite-4.2-3b")
        #expect(!(try json(status)).contains("reasoning_control"))
        status.reasoningControl = control
        let text = try json(status)
        let field = #""reasoning_control":{"adjustable":true,"levels":["off","low","high"]}"#
        #expect(text.contains(field))
        #expect(try Wire.decode(Status.self, from: Data(text.utf8)) == status)
    }
}
