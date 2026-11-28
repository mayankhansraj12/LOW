import Foundation
import LowProtocol
import Testing

// What the terminal view needs beyond protocol 1 (protocol section 16): `term.exit` and
// crossed-out runs. Both are what the host (R3) sends.

@Suite("Terminal wire additions")
struct TerminalWireTests {
    @Test("term.exit is read as the host writes it, with an unknown reason kept apart")
    func termExit() throws {
        let line = #"{"method":"term.exit","params":{"id":"20261127-0915-k3f9aq","reason":"gui"}}"#
        let n = try Wire.decode(HostNotification.self, from: Data(line.utf8))
        #expect(n == .termExit(TermExit(id: SessionID("20261127-0915-k3f9aq"), reason: .gui)))
        let quit = #"{"method":"term.exit","params":{"id":"s","reason":"quit"}}"#
        #expect(
            try Wire.decode(HostNotification.self, from: Data(quit.utf8))
                == .termExit(TermExit(id: SessionID("s"), reason: .quit)))
        let other = #"{"method":"term.exit","params":{"id":"s","reason":"later"}}"#
        #expect(
            try Wire.decode(HostNotification.self, from: Data(other.utf8))
                == .termExit(TermExit(id: SessionID("s"), reason: .unknown)))
    }

    @Test("bit 32 of a run's attributes is crossed-out text")
    func crossedOut() {
        let a = TermAttr(rawValue: 33)
        #expect(a.contains(.crossedOut) && a.contains(.bold) && !a.contains(.italic))
    }
}
