import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

@Suite("Keys and keycaps")
struct ComponentsKeysTests {
    @Test("the default chords read as the macOS column of 7.1")
    func defaults() {
        let expected: [KeyAction: String] = [
            .palette: "⌘K", .newSession: "⌘N", .newSessionIn: "⇧⌘N", .viewTerminal: "F2",
            .sidebar: "⌘B", .inspector: "⌥⌘B", .changes: "⇧⌘D", .agents: "⇧⌘G",
            .switcher: "⌃Tab",
            .previousSession: "⇧⌘[", .nextSession: "⇧⌘]", .nextAttention: "⇧⌘A",
            .searchSessions: "⇧⌘F", .models: "⇧⌘M", .usage: "⇧⌘U", .settings: "⌘,",
            .shortcuts: "⌘/",
            .nextPane: "F6", .previousPane: "⇧F6", .zoomIn: "⌘=", .zoomOut: "⌘−",
            .zoomReset: "⌘0", .quit: "⌘Q", .focusComposer: "⌘L", .stopTurn: "Esc",
            .cycleMode: "⇧Tab", .toggleReasoning: "⌃T", .toggleLastTool: "⌃O", .latest: "End",
            .previousUserMessage: "⌥↑", .nextUserMessage: "⌥↓", .copyReply: "⇧⌘C",
            .attachFiles: "⇧⌘I", .allowOnce: "⌘↩", .allowAlways: "⇧⌘↩", .deny: "⇧⌘⌫",
        ]
        #expect(Set(expected.keys) == Set(KeyAction.allCases))
        for action in KeyAction.allCases {
            #expect(action.defaultChord.display == expected[action], "\(action)")
        }
        #expect(KeyAction.palette.alternateChord?.display == "⇧⌘P")
        #expect(KeyAction.switcher.alternateChord?.display == "⌃⇧Tab")
        #expect(KeyAction.latest.alternateChord?.display == "⌘↓")
    }

    @Test("chords go to and from the wire form of KeyBinding")
    func wire() {
        for action in KeyAction.allCases {
            let chord = action.defaultChord
            #expect(KeyChord(wire: chord.wire) == chord, "\(chord.wire)")
        }
        #expect(KeyChord(wire: "cmd+shift+p") == KeyChord(.character("p"), [.shift, .command]))
        #expect(KeyChord(wire: "ctrl+t")?.display == "⌃T")
        #expect(KeyChord(wire: "shift+tab")?.display == "⇧Tab")
        #expect(KeyChord(wire: "f2")?.display == "F2")
        #expect(KeyChord(wire: "Ctrl+Alt+Delete")?.display == "⌃⌥⌦")
        #expect(KeyChord(wire: "cmd++")?.display == "⌘+")
        #expect(KeyChord(wire: "cmd+minus")?.display == "⌘−")
        #expect(KeyChord(wire: "hyper+k") == nil)
        #expect(KeyChord(wire: "cmd+") == nil)
        #expect(KeyChord(wire: "f99") == nil)
    }

    @Test("key presses become chords; bare function-key codes are named")
    func presses() {
        #expect(
            KeyChord(key: KeyEquivalent("K"), modifiers: [.command, .shift])
                == KeyChord(.character("k"), [.shift, .command]))
        #expect(KeyChord(key: .return, modifiers: .command)?.display == "⌘↩")
        #expect(KeyChord(key: .escape, modifiers: [])?.display == "Esc")
        let f2 = KeyEquivalent(Character(UnicodeScalar(0xF705)!))
        #expect(KeyChord(key: f2, modifiers: [])?.display == "F2")
        let f6 = KeyEquivalent(Character(UnicodeScalar(0xF709)!))
        #expect(KeyChord(.function(6)).keyEquivalent == f6)
        #expect(KeyAction.allowOnce.defaultChord.keyEquivalent == .return)
        #expect(KeyAction.allowOnce.defaultChord.eventModifiers == .command)
    }

    @Test("the user's bindings replace the defaults; unknown ones are ignored")
    func keymap() {
        let keymap = Keymap([
            KeyBinding(action: "view.sidebar", chord: "cmd+shift+s"),
            KeyBinding(action: "view.sidebar.typo", chord: "cmd+j"),
            KeyBinding(action: "app.palette", chord: "not a chord"),
        ])
        #expect(keymap.chord(.sidebar).display == "⇧⌘S")
        #expect(keymap.chord(.palette).display == "⌘K")
        #expect(KeycapLabel.action(.sidebar).text(keymap) == "⇧⌘S")
        #expect(KeycapLabel.text("1").text(keymap) == "1")
        let label: KeycapLabel = "Esc"
        #expect(label == .text("Esc"))
    }
}
