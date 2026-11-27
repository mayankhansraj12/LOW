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

    @Test("sidebar search and fields: text fields; a secret's value is never exposed")
    func fields() {
        #expect(
            FieldLook.descriptor(A11y.searchSessions, value: "")
                == A11yDescriptor(.textField, "Search sessions"))
        #expect(FieldLook.descriptor(A11y.search, value: "com").value == "com")
        #expect(FieldLook.descriptor("API key", value: "sk-123", isSecret: true).value == "")
        #expect(
            FieldLook.descriptor(A11y.message, value: "", multiline: true).role
                == .multilineTextField)
    }

    @Test("view switch: a radio group View, with radios Rich and Terminal, checked")
    func viewSwitch() {
        let d = Segmented<Int>.descriptor(
            name: A11y.view, labels: [A11y.rich, A11y.terminal], selected: 1)
        #expect(d.group == A11yDescriptor(.radioGroup, "View", value: "Terminal"))
        #expect(
            d.segments == [
                A11yDescriptor(.radio, "Rich"), A11yDescriptor(.radio, "Terminal", state: .checked),
            ])
    }

    @Test("inspector tabs: a tab list Inspector; tabs with their badge as words; selected")
    func inspectorTabs() {
        let d = TabBar<Int>.descriptor(
            name: A11y.inspector,
            tabs: [
                (A11y.changes, "2 files"), (A11y.plan, "3 of 5"), (A11y.context, nil),
                (A11y.model, nil),
            ],
            selected: 0)
        #expect(d.list == A11yDescriptor(.tabList, "Inspector"))
        #expect(
            d.tabs == [
                A11yDescriptor(.tab, "Changes", value: "2 files", state: .selected),
                A11yDescriptor(.tab, "Plan", value: "3 of 5"),
                A11yDescriptor(.tab, "Context"),
                A11yDescriptor(.tab, "Model"),
            ])
        #expect(TabBar<Int>.panelDescriptor(A11y.changes) == A11yDescriptor(.tabPanel, "Changes"))
    }

    @Test("reviewed checkbox: a checkbox Mark as reviewed, checked")
    func checkboxes() {
        #expect(
            Checkbox.descriptor(A11y.markAsReviewed, isOn: true)
                == A11yDescriptor(.checkbox, "Mark as reviewed", state: .checked))
        #expect(Checkbox.descriptor("x", isOn: false, isMixed: true).state == .mixed)
        #expect(LowToggle.descriptor("Low-memory mode", isOn: true).state == .checked)
        let radios = RadioGroup<Int>.descriptor(name: "Mode", labels: ["Ask", "Plan"], selected: 0)
        #expect(radios.group.role == .radioGroup)
        #expect(radios.radios[0] == A11yDescriptor(.radio, "Ask", state: .checked))
        #expect(
            RadioCard.descriptor("Ask first", detail: "Edits ask.", isSelected: true)
                == A11yDescriptor(.radio, "Ask first", value: "Edits ask.", state: .checked))
    }

    @Test("memory-fit bar: an image named Memory, with the amounts in words")
    func memory() {
        let plan = MemoryPlan(weightsMb: 5530, kvCacheMb: 2150, computeMb: 410, budgetMb: 10_854)
        #expect(
            FitBar.descriptor(plan)
                == A11yDescriptor(
                    .image, "Memory",
                    value:
                        "7.9 of 10.6 gigabytes. Weights 5.4, KV cache 2.1, compute 0.4, free 2.7"
                ))
    }

    @Test("progress bar: a progress indicator named for what it measures, in percent")
    func progress() {
        #expect(
            ProgressBar.descriptor(A11y.progress("Downloading granite-4.2-8b"), value: 0.62)
                == A11yDescriptor(
                    .progressIndicator, "Downloading granite-4.2-8b", value: "62 percent"))
        #expect(ProgressBar.descriptor("x", value: 1.5).value == "100 percent")
    }

    @Test("spinner: a progress indicator named Working")
    func spinner() {
        #expect(Spinner.descriptor == A11yDescriptor(.progressIndicator, A11y.working))
    }

    @Test("descriptors read as role, name, value and state")
    func description() {
        let d = A11yDescriptor(.row, "api-server, project", value: "2 need you", state: .expanded)
        #expect(d.description == "row | api-server, project | 2 need you | expanded")
        #expect(d.spokenValue == "2 need you, expanded")
        #expect(A11yDescriptor(.button, "Send").spokenValue == "")
    }
}
