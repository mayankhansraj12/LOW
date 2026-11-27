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

    @Test("project row: an expandable row '{name}, project', '{n} need you' when so")
    func projectRow() {
        #expect(
            ProjectListRow.descriptor(name: "api-server", isOpen: true, needYou: 0)
                == A11yDescriptor(.row, "api-server, project", state: .expanded))
        #expect(
            ProjectListRow.descriptor(name: "notes-site", isOpen: false, needYou: 2)
                == A11yDescriptor(
                    .row, "notes-site, project", value: "2 need you", state: .collapsed))
    }

    @Test("session row: a row '{title}'; value '{state word}, {detail}, {project}, {time}'")
    func sessionRow() {
        #expect(
            SessionListRow.descriptor(
                title: "Fix flaky parser test", state: .needsApproval,
                detail: "edit tests/parser.rs", project: "api-server", time: "now",
                isSelected: true)
                == A11yDescriptor(
                    .row, "Fix flaky parser test",
                    value: "Needs approval, edit tests/parser.rs, api-server, now",
                    state: .selected))
        #expect(
            SessionListRow.descriptor(
                title: "Explain the build", state: .idle, detail: nil, project: "api-server",
                time: "3d", isSelected: false
            ).value == "Idle, api-server, 3d")
    }

    @Test("an untitled session row is named by what it shows")
    func untitledSessionRow() {
        let d = SessionListRow.descriptor(
            title: "", state: .idle, detail: nil, project: "api-server", time: "now",
            isSelected: false)
        #expect(d.name == SessionListRow.untitled)
        #expect(!d.name.isEmpty)
    }

    @Test("navigation rows: buttons Local models and Settings, selected")
    func navigationRows() {
        #expect(
            NavRow.descriptor(A11y.localModels, isSelected: false)
                == A11yDescriptor(.button, "Local models"))
        #expect(
            NavRow.descriptor(A11y.settings, isSelected: true)
                == A11yDescriptor(.button, "Settings", state: .selected))
    }

    @Test("file row: a row '{path}', 'changed (or created), 18 added, 4 removed, reviewed'")
    func fileRow() {
        #expect(
            FileRow.descriptor(
                path: "src/lexer.rs", change: .changed, added: 18, removed: 4, isReviewed: true,
                isSelected: false)
                == A11yDescriptor(
                    .row, "src/lexer.rs", value: "changed, 18 added, 4 removed, reviewed"))
        #expect(
            FileRow.descriptor(
                path: "tests/lexer_peek.rs", change: .created, added: 24, removed: 0,
                isReviewed: false, isSelected: true
            ).value == "created, 24 added, 0 removed")
    }

    @Test("reasoning and group rows: expandable buttons with their value")
    func disclosures() {
        #expect(
            Disclosure<EmptyView, EmptyView>.descriptor(
                name: A11y.reasoning, value: "96 words", isExpanded: false)
                == A11yDescriptor(.button, "Reasoning", value: "96 words", state: .collapsed))
        #expect(
            Disclosure<EmptyView, EmptyView>.descriptor(
                name: A11y.explored, value: "4 files, 2 searches", isExpanded: true
            ).state == .expanded)
    }

    @Test("toasts and banners: alerts for errors and warnings, else status; named by text")
    func notices() {
        #expect(
            ToastView.descriptor(title: "The download failed", message: "Try again.", kind: .error)
                == A11yDescriptor(.alert, "The download failed. Try again."))
        #expect(ToastView.descriptor(title: "Added", message: nil, kind: .warning).role == .alert)
        #expect(ToastView.descriptor(title: "Added", message: nil, kind: .success).role == .status)
        #expect(ToastView.descriptor(title: "Added", message: nil, kind: .info).role == .status)
        #expect(
            Banner.descriptor("No model is set up.", kind: .neutral)
                == A11yDescriptor(.status, "No model is set up."))
        #expect(Banner.descriptor("No connection.", kind: .warning).role == .alert)
        #expect(Banner.descriptor("The engine stopped.", kind: .error).role == .alert)
        #expect(DialogShell<EmptyView, EmptyView>.descriptor("Revert all files?").role == .dialog)
    }

    @Test("every other component that is read has a descriptor")
    func others() {
        #expect(
            SearchField.descriptor(A11y.searchSessions, value: "par")
                == A11yDescriptor(.textField, "Search sessions", value: "par"))
        #expect(
            LowField.descriptor("Server address", value: "x")
                == A11yDescriptor(.textField, "Server address", value: "x"))
        #expect(
            NumberField.descriptor("Context window", text: "32768", unit: "tokens").value
                == "32768 tokens")
        #expect(SecretField.descriptor("API key") == A11yDescriptor(.textField, "API key"))
        #expect(Skeleton.descriptor == A11yDescriptor(.status, "Loading"))
        #expect(ShowMoreRow.descriptor(7) == A11yDescriptor(.button, "Show 7 more"))
        #expect(
            EmptyState.descriptor("No changes yet", message: "Files appear here.")
                == A11yDescriptor(.group, "No changes yet", value: "Files appear here."))
        #expect(
            SettingsRow<EmptyView>.descriptor("Default model", detail: nil)
                == A11yDescriptor(.group, "Default model"))
        #expect(RadioCardGroup<Int>.descriptor("Where should the model run?").role == .radioGroup)
        #expect(TooltipView.descriptor("Sidebar (⌘B)") == A11yDescriptor(.text, "Sidebar (⌘B)"))
        let current = MenuItem("Ask", detail: "Edits and commands ask first.", isCurrent: true) {}
        #expect(
            current.descriptor
                == A11yDescriptor(
                    .button, "Ask", value: "Edits and commands ask first.", state: .checked))
        let off = MenuItem("claude-sonnet", isEnabled: false, reason: "No key") {}
        #expect(
            off.descriptor
                == A11yDescriptor(.button, "claude-sonnet", value: "No key", state: .disabled))
    }

    @Test("descriptors read as role, name, value and state")
    func description() {
        let d = A11yDescriptor(.row, "api-server, project", value: "2 need you", state: .expanded)
        #expect(d.description == "row | api-server, project | 2 need you | expanded")
        #expect(d.spokenValue == "2 need you, expanded")
        #expect(A11yDescriptor(.button, "Send").spokenValue == "")
    }
}
