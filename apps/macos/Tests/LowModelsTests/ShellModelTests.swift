import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

@MainActor
@Suite("Shell: row words, relative times, the pane rule and the window's state")
struct ShellModelTests {
    @Test("the nine states have the words of 5.9; unknown statuses read as idle")
    func states() {
        let words: [(RowState, String)] = [
            (.idle, "Idle"), (.starting, "Starting"), (.running, "Working"),
            (.needsApproval, "Needs approval"), (.asked, "Asked a question"),
            (.failed, "Failed"), (.finished, "Finished"), (.queued, "Queued"),
            (.disconnected, "Disconnected"),
        ]
        #expect(words.map(\.0) == RowState.allCases)
        for (state, word) in words { #expect(state.word == word) }
        for status in SessionStatus.allCases where status != .unknown {
            #expect(RowState(status).rawValue == status.rawValue)
            #expect(RowState(status, connected: false) == .disconnected)
        }
        #expect(RowState(.unknown) == .idle)
        #expect(RowState.allCases.filter(\.needsUser) == [.needsApproval, .asked])
    }

    @Test("second lines follow the table of 5.13, with and without the host's detail")
    func secondLines() {
        let model = "local/bonsai-2.5-27b"
        let table: [(RowState, String?, Int, String)] = [
            (.idle, nil, 4, "4 turns"),
            (.idle, nil, 1, "1 turn"),
            (.idle, "ignored", 0, "0 turns"),
            (.starting, "Opening", 0, "Starting"),
            (.running, nil, 2, "Working"),
            (.running, "Reading 4.1K of 8.1K", 2, "Reading 4.1K of 8.1K"),
            (.needsApproval, nil, 1, "Needs approval"),
            (.needsApproval, "edit tests/parser.rs", 1, "Needs approval · edit tests/parser.rs"),
            (.asked, "Which runner?", 1, "Asked a question"),
            (.failed, nil, 1, "Failed"),
            (.failed, "model ran out of memory", 1, "Failed · model ran out of memory"),
            (.finished, nil, 3, "Finished"),
            (.finished, "6 files changed", 3, "Finished · 6 files changed"),
            (.queued, nil, 1, "Queued"),
            (.disconnected, "Writing", 1, "Disconnected"),
        ]
        for (state, detail, turns, line) in table {
            #expect(
                RowText.secondLine(state: state, detail: detail, model: model, turns: turns)
                    == line, "\(state) \(detail ?? "-")")
        }
        // An empty detail is no detail; no line names the model (plan-frontier 4.3).
        #expect(RowText.secondLine(state: .failed, detail: "", model: model, turns: 1) == "Failed")
        #expect(
            RowText.secondLine(state: .running, detail: " ", model: model, turns: 1) == "Working")
        for state in RowState.allCases {
            let line = RowText.secondLine(state: state, detail: nil, model: model, turns: 2)
            #expect(!line.contains("bonsai"), "\(state)")
        }
        #expect(RowText.modelName("granite") == "granite")
        #expect(RowText.modelName("anthropic/claude-sonnet-5") == "claude-sonnet-5")
    }

    @Test("relative times follow 5.13 and low_view::format::relative")
    func relativeTimes() {
        // 2026-11-27 12:00 UTC, as the Rust test.
        let now = 1_795_780_800
        let table: [(Int, String)] = [
            (-5, "now"), (30, "now"), (59, "now"), (60, "1m"), (120, "2m"), (18 * 60, "18m"),
            (3599, "59m"), (2 * 3600 + 59, "2h"), (86_399, "23h"), (86_400, "1d"),
            (3 * 86_400, "3d"), (6 * 86_400 + 86_399, "6d"), (15 * 86_400, "12 Nov"),
            (400 * 86_400, "23 Oct 2025"),
        ]
        for (ago, text) in table {
            #expect(RowText.relative(now: now, then: now - ago) == text, "\(ago)")
        }
        // 23:30 UTC on 12 Nov is already 13 Nov two hours east.
        let late = 1_794_526_200
        #expect(RowText.relative(now: now, then: late) == "12 Nov")
        #expect(RowText.relative(now: now, then: late, utcOffset: 7200) == "13 Nov")
        #expect(RowText.relative(now: 951_782_400 + 30 * 86_400, then: 951_782_400) == "29 Feb")
        #expect(RowText.relative(now: now, then: 0) == "1 Jan 1970")
    }

    @Test("the pane rule of 4.5 at 1280, 1000, 700 and 600")
    func paneRule() {
        #expect(PaneRule.widthClass(1280) == .wide)
        #expect(PaneRule.widthClass(1180) == .wide)
        #expect(PaneRule.widthClass(1000) == .medium)
        #expect(PaneRule.widthClass(760) == .medium)
        #expect(PaneRule.widthClass(700) == .narrow)
        #expect(PaneRule.widthClass(600) == .narrow)
        #expect(PaneRule.windowMinWidth == 640)

        let both = Panes(sidebar: true, inspector: true)
        func arrangement(_ panes: Panes, _ width: Double) -> (PanePlacement, PanePlacement) {
            let a = panes.arrangement(at: width)
            return (a.sidebar, a.inspector)
        }
        // Wide: both docked. Below it, one at a time and the inspector gives way; on macOS
        // panes never become drawers.
        #expect(arrangement(both, 1280) == (.docked, .docked))
        for width in [1000.0, 700, 600] {
            #expect(arrangement(both, width) == (.docked, .hidden), "\(width)")
            #expect(
                arrangement(Panes(sidebar: false, inspector: true), width) == (.hidden, .docked))
            #expect(
                arrangement(Panes(sidebar: true, inspector: false), width) == (.docked, .hidden))
        }
        for width in [1280.0, 1000, 700, 600] {
            let a = both.arrangement(at: width)
            #expect(a.sidebar != .drawer && a.inspector != .drawer)
        }
        // The window the panes need: the chat area's 400 and each pane's smallest width.
        #expect(PaneRule.minimumWidth(sidebar: true, inspector: false) == 640)
        #expect(PaneRule.minimumWidth(sidebar: false, inspector: true) == 700)
        #expect(PaneRule.minimumWidth(sidebar: true, inspector: true) == 916)
    }

    @Test("shrinking with both open closes the inspector; growing back returns it")
    func paneTransitions() {
        var panes = Panes(sidebar: true, inspector: true)
        panes.resize(to: 1280)
        #expect(panes.sidebar && panes.inspector)
        panes.resize(to: 1000)
        #expect(panes.sidebar && !panes.inspector && panes.inspectorSuspended)
        panes.resize(to: 700)
        #expect(panes.sidebar && !panes.inspector)
        panes.resize(to: 1280)
        #expect(panes.sidebar && panes.inspector && !panes.inspectorSuspended)

        // Opening one closes the other outside the wide class.
        var medium = Panes(sidebar: true, inspector: false)
        #expect(medium.setInspector(true, at: 1000) == nil)
        #expect(!medium.sidebar && medium.inspector)
        medium.setSidebar(true, at: 1000)
        #expect(medium.sidebar && !medium.inspector)
        // In a wide window both stay.
        var wide = Panes(sidebar: true, inspector: false)
        wide.setInspector(true, at: 1280)
        #expect(wide.sidebar && wide.inspector)

        // The user's own closing is never undone.
        var closed = Panes(sidebar: true, inspector: true)
        closed.setInspector(false, at: 1280)
        closed.resize(to: 1000)
        closed.resize(to: 1280)
        #expect(!closed.inspector)

        // A narrow window grows to 700 for the inspector alone.
        var narrow = Panes(sidebar: true, inspector: false)
        #expect(narrow.setInspector(true, at: 660) == 700)
        #expect(!narrow.sidebar && narrow.inspector)
        var enough = Panes(sidebar: true, inspector: false)
        #expect(enough.setInspector(true, at: 700) == nil)
    }

    @Test("the window state is kept in defaults and survives missing fields")
    func windowState() throws {
        let defaults = MemoryDefaults()
        let window = WindowModel(defaults: defaults)
        #expect(window.sidebarOpen && !window.inspectorOpen)
        window.resized(to: 1280)
        window.toggleInspector()
        window.setTab(.plan, for: "s1")
        window.setView(.terminal, for: "s1")
        window.setDraft("half a thought", for: "s1")
        window.setSelection(OpenRef(project: "p1", id: "s1"))
        window.setRoute(.models)
        window.save()

        let again = WindowModel(defaults: defaults)
        #expect(again.sidebarOpen && again.inspectorOpen)
        #expect(again.tab(for: "s1") == .plan)
        #expect(again.tab(for: "s2") == .plan)
        #expect(again.view(for: "s1") == .terminal && again.view(for: "s2") == .rich)
        #expect(again.draft(for: "s1") == "half a thought")
        #expect(again.savedSelection == OpenRef(project: "p1", id: "s1"))
        #expect(again.savedRoute == "models")
        #expect(again.recent.map(\.id) == ["s1"])

        // An empty draft is forgotten; a file with fields missing keeps the defaults.
        again.setDraft("", for: "s1")
        #expect(again.state.drafts.isEmpty)
        defaults.set(
            Data(#"{"panes":{"sidebar":false,"inspector":false},"route":7}"#.utf8),
            forKey: WindowModel.key)
        let partial = WindowModel(defaults: defaults)
        #expect(!partial.sidebarOpen)
        #expect(partial.savedRoute == "workspace")
        #expect(partial.sidebarWidth == PaneRule.sidebarDefault)
    }

    @Test("the changes chip opens the inspector on Changes and closes it when there")
    func changesChip() {
        let window = WindowModel(defaults: MemoryDefaults())
        window.resized(to: 1280)
        window.toggleChanges(for: "s1")
        #expect(window.inspectorOpen && window.tab(for: "s1") == .changes)
        window.toggleChanges(for: "s1")
        #expect(!window.inspectorOpen)
        window.setTab(.context, for: "s1")
        window.setInspector(true)
        window.toggleChanges(for: "s1")
        #expect(window.inspectorOpen && window.tab(for: "s1") == .changes)
    }

    @Test("the inspector opens by itself once, unless the user closed it first")
    func inspectorOpensOnce() {
        let window = WindowModel(defaults: MemoryDefaults())
        window.resized(to: 1280)
        window.noteActivity(session: "s1", changes: false, plan: false)
        #expect(!window.inspectorOpen)
        window.noteActivity(session: "s1", changes: false, plan: true)
        #expect(window.inspectorOpen && window.tab(for: "s1") == .plan)
        window.setInspector(false)
        window.noteActivity(session: "s2", changes: true, plan: false)
        #expect(!window.inspectorOpen)

        let closedFirst = WindowModel(defaults: MemoryDefaults())
        closedFirst.setInspector(true)
        closedFirst.setInspector(false)
        closedFirst.noteActivity(session: "s1", changes: true, plan: false)
        #expect(!closedFirst.inspectorOpen)
    }

    @Test("moving between sessions: above and below, by number, the next that waits")
    func navigation() {
        let order: [SessionID] = ["a", "b", "c"]
        #expect(SessionNavigation.step(order, from: nil, by: 1) == "a")
        #expect(SessionNavigation.step(order, from: nil, by: -1) == "c")
        #expect(SessionNavigation.step(order, from: "a", by: 1) == "b")
        #expect(SessionNavigation.step(order, from: "a", by: -1) == nil)
        #expect(SessionNavigation.step(order, from: "c", by: 1) == nil)
        #expect(SessionNavigation.nth(order, 2) == "b")
        #expect(SessionNavigation.nth(order, 9) == nil)
        let waits: [(id: SessionID, waits: Bool)] = [
            ("a", true), ("b", false), ("c", true),
        ]
        #expect(SessionNavigation.nextWaiting(waits, after: nil) == "a")
        #expect(SessionNavigation.nextWaiting(waits, after: "a") == "c")
        #expect(SessionNavigation.nextWaiting(waits, after: "c") == "a")
        #expect(SessionNavigation.nextWaiting([("a", true)], after: "a") == nil)
        #expect(SessionNavigation.nextWaiting([], after: nil) == nil)
    }

    @Test("F6 visits the open regions in order; Next Mode follows the engine's cycle")
    func cycles() {
        let open: [Pane] = [.sidebar, .transcript, .composer]
        #expect(PaneCycle.next(after: nil, open: open, forward: true) == .sidebar)
        #expect(PaneCycle.next(after: .composer, open: open, forward: true) == .sidebar)
        #expect(PaneCycle.next(after: .sidebar, open: open, forward: false) == .composer)
        #expect(PaneCycle.next(after: .inspector, open: open, forward: true) == .sidebar)
        #expect(ModeCycle.next(after: .ask, autoAllowed: false) == .acceptEdits)
        #expect(ModeCycle.next(after: .acceptEdits, autoAllowed: false) == .plan)
        #expect(ModeCycle.next(after: .plan, autoAllowed: false) == .ask)
        #expect(ModeCycle.next(after: .plan, autoAllowed: true) == .auto)
        #expect(ModeCycle.next(after: .auto, autoAllowed: true) == .ask)
    }
}
