import SwiftUI
import Testing

@testable import LowUI

/// Each component's descriptor against the rows of ui-spec 8.3 it serves.
@Suite("Descriptors match 8.3")
struct ComponentsA11yTests {
    @Test("buttons: New session, the approval card's, Send and Stop, Revert")
    func buttons() {
        for name in [
            A11y.newSession, A11y.allowOnce, A11y.alwaysAllow, A11y.deny, A11y.stopTurn,
            A11y.send, A11y.stop, A11y.revertThisFile, A11y.revertAll,
        ] {
            #expect(LowButton.descriptor(name) == A11yDescriptor(.button, name))
        }
        // "disabled when so"; the keycap is the shortcut, not part of the name.
        let send = LowButton.descriptor(A11y.send, isEnabled: false)
        #expect(send.role == .button && send.name == "Send" && send.state == .disabled)
        let allow = LowButton.descriptor(A11y.allowOnce, keycap: KeyAction.allowOnce.defaultChord)
        #expect(allow.name == "Allow once" && allow.shortcut == "⌘↩")
        #expect(LowButton.descriptor("Always allow", hasMenu: true).role == .menuButton)
    }

    @Test("toggle buttons: Sidebar and Inspector report pressed; More has a menu")
    func iconButtons() {
        for name in [A11y.sidebar, A11y.inspector] {
            #expect(
                IconButton.descriptor(name: name, isOn: true)
                    == A11yDescriptor(.toggleButton, name, state: .pressed))
            #expect(
                IconButton.descriptor(name: name, isOn: false)
                    == A11yDescriptor(.toggleButton, name))
        }
        #expect(
            IconButton.descriptor(name: A11y.moreActions, hasMenu: true)
                == A11yDescriptor(.menuButton, "More actions"))
        #expect(
            IconButton.descriptor(name: A11y.add, hasMenu: true)
                == A11yDescriptor(.menuButton, "Add"))
        let copy = IconButton.descriptor(name: "Copy message")
        #expect(copy.role == .button && copy.name == "Copy message")
        let sidebar = IconButton.descriptor(
            name: A11y.sidebar, isOn: true, shortcut: KeyAction.sidebar.defaultChord)
        #expect(sidebar.shortcut == "⌘B")
    }

    @Test("composer controls: buttons with menus whose value is the current choice")
    func pickers() {
        let cases = [
            (A11y.permissionMode, "Ask"), (A11y.model, "bonsai-2.5-27b"),
            (A11y.reasoningEffort, "Effort: medium"),
        ]
        for (name, value) in cases {
            #expect(
                LowPicker.descriptor(name: name, value: value)
                    == A11yDescriptor(.menuButton, name, value: value))
        }
    }

    @Test("fit chip: text, Fits, Tight or Too big; a chip that can be clicked is a button")
    func chips() {
        for verdict in [FitVerdict.fits, .tight, .tooBig] {
            #expect(
                Chip.descriptor(verdict.word, clickable: false)
                    == A11yDescriptor(.text, verdict.word))
        }
        #expect(
            [FitVerdict.fits, .tight, .tooBig].map(\.word) == [A11y.fits, A11y.tight, A11y.tooBig])
        #expect(
            Chip.descriptor("src/lexer.rs", clickable: true)
                == A11yDescriptor(.button, "src/lexer.rs"))
        #expect(
            Chip.descriptor("Custom", clickable: true, isSelected: true).state == .selected)
    }

    @Test("descriptors read as role, name, value and state")
    func description() {
        let d = A11yDescriptor(.row, "api-server, project", value: "2 need you", state: .expanded)
        #expect(d.description == "row | api-server, project | 2 need you | expanded")
        #expect(d.spokenValue == "2 need you, expanded")
        #expect(A11yDescriptor(.button, "Send").spokenValue == "")
    }
}
