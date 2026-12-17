import AppKit
import Foundation
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// The Mac's views for sub-agents (plan-parallel-agents 4.2 to 4.7, 4.12; 6.7), on the
/// agents screen (`tests/fixtures/ui/screens/agents.jsonl`: a batch of four in turn 6, the
/// second waiting for approval, turn 4's two done) and the workspace screen (none).
@MainActor
@Suite("Sub-agents: the chip, the Agents tab, the tree, the rows, the card")
struct AgentsViewTests {
    /// The agents screen with the Agents tab on the second sub-agent, open.
    static func agents() async throws -> (AppModel, SessionModel) {
        let (app, _) = try await OutlineTests.agentsScreen()
        let id = try #require(app.selection)
        return (app, try #require(app.sessions.model(for: id)))
    }

    // MARK: The tab

    @Test("the Agents tab is the fifth, only in a session that had a sub-agent, with its dot")
    func tab() async throws {
        let workspace = try await OutlineTests.screen("workspace")
        let plain = try #require(workspace.selection.flatMap { workspace.sessions.model(for: $0) })
        #expect(
            InspectorView.tabs(plain.inspector).map(\.value) == [.changes, .plan, .context, .model])

        let (_, session) = try await Self.agents()
        let tabs = InspectorView.tabs(session.inspector)
        #expect(tabs.map(\.value) == [.changes, .plan, .context, .model, .agents])
        let agents = try #require(tabs.last)
        #expect(agents.label == "Agents" && agents.icon == .agents)
        // A sub-agent is live: the dot, and the tab's value "live".
        #expect(agents.dot && agents.badgeValue == "live")
        #expect(session.inspector.shownTab == .agents)
    }

    @Test("⇧⌘G, the menu and the palette show the tab; again they close the inspector")
    func showAgents() async throws {
        #expect(KeyAction.agents.defaultChord == KeyChord(.character("g"), [.shift, .command]))
        #expect(AppMenu.item(.agents)?.title == "Show agents")
        #expect(AppMenu.item(.agents)?.shortcut(Keymap()) == KeyAction.agents.defaultChord)
        #expect(AppMenu.globalActions.contains(.agents))
        #expect(PaletteRoute.of(.action("view.agents")) == .command(.agents))
        #expect(PaletteAction.all.contains { $0.id == "view.agents" && $0.title == "Show agents" })

        // A session without a sub-agent: the tab is there once asked, with its empty state.
        let app = try await OutlineTests.screen("workspace")
        let id = try #require(app.selection)
        let session = try #require(app.sessions.model(for: id))
        app.window.setInspector(false)
        AppMenu.perform(.agents, on: app)
        #expect(app.window.inspectorOpen && session.inspector.shownTab == .agents)
        let panel = ParityOutline.subtree(
            ParityOutline.lines("workspace", model: app), head: "tab-panel Agents")
        #expect(panel.map(\.description) == ["tab-panel Agents", "  group No sub-agents yet"])
        AppMenu.perform(.agents, on: app)
        #expect(!app.window.inspectorOpen)
    }

    // MARK: The chip

    @Test("the header's chip: Sub-agents, its counts as its value, before the view switch")
    func chip() async throws {
        let (app, session) = try await Self.agents()
        let chip = try #require(session.agents.chip)
        #expect(chip.tone == .waiting)
        let header = HeaderContent.descriptors(app, keymap: Keymap())
        let at = try #require(header.firstIndex { $0.name == A11y.subAgents })
        #expect(header[at].role == .button && header[at].value == chip.value)
        let view = try #require(header.firstIndex { $0.name == A11y.view })
        #expect(at < view)

        let (variant, glyph, role) = AgentsChip.look(.waiting)
        #expect(variant == .warn && glyph == .diamondFilled && role == .warning)
        #expect(AgentsChip.look(.done) == (.quiet, .check, .successQuiet))
        #expect(AgentsChip.look(.failed) == (.quiet, .cross, .errorQuiet))
        #expect(AgentsChip.look(.live) == (.accent, .ringDot, .accent))
        #expect(
            AgentsChip.tooltip(
                AgentChip(tone: .waiting, label: "", compact: "", value: "2 working, 1 waiting"),
                time: "0:42") == "2 working · 1 waiting · 0:42")

        // The count alone when the chat column has no room for the words.
        app.windowResized(to: 1600)
        app.window.setSidebar(false)
        app.window.setInspector(false)
        #expect(!AgentsChip.compact(app))
        app.windowResized(to: 900)
        app.window.setSidebar(true)
        #expect(AgentsChip.compact(app))
    }

    @Test("a session without a sub-agent has no chip")
    func noChip() async throws {
        let app = try await OutlineTests.screen("workspace")
        let header = HeaderContent.descriptors(app, keymap: Keymap())
        #expect(!header.contains { $0.name == A11y.subAgents })
    }

    // MARK: The tree

    @Test("the tree's keys move, open and close; S stops the selected sub-agent")
    func treeKeys() async throws {
        let (app, session) = try await Self.agents()
        let agents = session.agents
        let host = try #require(app.client as? FakeHost)
        #expect(agents.selected == "agent/toolu_02")
        // → on an open sub-agent goes to its first step; ← goes back to it.
        #expect(AgentTreeView.key(.rightArrow, model: agents))
        #expect(agents.selected == "step/toolu_02/toolu_c1")
        #expect(AgentTreeView.key(.leftArrow, model: agents))
        #expect(agents.selected == "agent/toolu_02")
        // ← on an open row closes it.
        #expect(AgentTreeView.key(.leftArrow, model: agents))
        #expect(!agents.rows().contains { $0.kind == .step })
        // Home: Turn 6; Enter closes it.
        #expect(AgentTreeView.key(.home, model: agents))
        #expect(agents.selected == "turn/6")
        let before = agents.rows().count
        #expect(AgentTreeView.key(.return, model: agents))
        #expect(agents.rows().count < before)
        #expect(!AgentTreeView.key(.tab, model: agents))

        // S on a live sub-agent: Op::StopAgent; on a turn row nothing.
        #expect(!AgentTreeView.letter("s", model: agents))
        agents.select("agent/toolu_01")
        #expect(AgentTreeView.letter("s", model: agents))
        await agents.settle()
        let ops = host.params(of: "session.op").compactMap { $0["op"] }
        #expect(ops.contains { $0["type"]?.stringValue == "stop_agent" })
        #expect(agents.stops == 1)
        #expect(!AgentTreeView.letter("x", model: agents))
    }

    @Test("the tree's rows are named and say whether they are open")
    func rowDescriptors() async throws {
        let (_, session) = try await Self.agents()
        let rows = session.agents.rows()
        let open = try #require(rows.first { $0.key == "agent/toolu_02" })
        let d = AgentTreeRowView.descriptor(open, isSelected: true)
        #expect(d.role == .row && d.name == "Sub-agent: Check the lexer tests")
        #expect(d.state.contains(.expanded) && d.state.contains(.selected))
        let queued = try #require(rows.first { $0.key == "agent/toolu_04" })
        #expect(AgentTreeRowView.descriptor(queued, isSelected: false).state.isEmpty)
        let turn = try #require(rows.first { $0.key == "turn/4" })
        #expect(AgentTreeRowView.descriptor(turn, isSelected: false).state.contains(.collapsed))
        // The menu of a live sub-agent: Stop, Show in chat, then its log's items.
        let titles = AgentTreeView.menu(session.agents, open).compactMap { entry -> String? in
            if case .item(let item) = entry { return item.title }
            return nil
        }
        #expect(
            titles == [
                "Stop this sub-agent", "Show in chat", "Open log", "Reveal in Finder", "Copy path",
            ])
    }

    @Test("the panel renders, live and selected, in both themes")
    func renders() async throws {
        let (app, session) = try await Self.agents()
        for dark in [true, false] {
            var look = app.look
            look.palette = dark ? Palette.lowDark : Palette.lowLight
            let window = TestWindow(
                contentRect: NSRect(x: 0, y: 0, width: 360, height: 860), styleMask: [.titled],
                backing: .buffered, defer: true)
            let host = NSHostingView(
                rootView: InspectorView(
                    model: session.inspector, approvals: session.approvals,
                    agents: session.agents
                )
                .frame(width: 360, height: 860).lowRoot(look))
            window.contentView = host
            host.layoutSubtreeIfNeeded()
            #expect(host.fittingSize.width > 0)
        }
        #expect(AgentsPanel.isLong(String(repeating: "word ", count: 80), lines: 6))
        #expect(!AgentsPanel.isLong("Run the lexer's tests.", lines: 6))
        #expect(AgentsPanel.isLong("1\n2\n3\n4\n5\n6\n7", lines: 6))
    }

    // MARK: The transcript, the card, the sidebar

    @Test("a batch's step shows a line for each sub-agent while live, named after its task")
    func transcriptLines() async throws {
        let (_, session) = try await Self.agents()
        let transcript = session.transcript
        let step = try #require(
            transcript.rows.compactMap { row -> TraceStep? in
                if case .step(let s) = row, s.agents == 4 { return s }
                return nil
            }.first)
        #expect(step.title == "4 sub-agents")
        #expect(transcript.shownTrace(step).count == 4)
        let node = try #require(transcript.agent(at: 8))
        let d = AgentCellView.descriptor(node, nowMs: 0, isOpen: false, opens: false)
        #expect(d.name == "Sub-agent: Check the lexer tests" && d.state.isEmpty)
        #expect(AgentCellView.glyph(node) == .waiting)
        let running = try #require(transcript.agent(at: 9))
        #expect(AgentCellView.glyph(running) == .spinner)
        // The menu of a live sub-agent's line.
        let titles = AgentCellView.menu(transcript, node, report: nil).compactMap {
            entry -> String? in
            if case .item(let item) = entry { return item.title }
            return nil
        }
        #expect(
            titles == ["Open transcript", "Show in Agents", "Stop this sub-agent", "Open log"])
    }

    // MARK: Open transcript (ui-spec 6.1.6, 6.18)

    @Test("Open transcript: first in the foot's right group, T and a double-click open the sheet")
    func openTranscript() async throws {
        let (app, session) = try await Self.agents()
        let agents = session.agents
        #expect(agents.selected == "agent/toolu_02")
        let detail = try #require(agents.detail())
        #expect(AgentFoot.opensTranscript(detail))
        // The tab's outline: after Stop (at the left), then Show in chat and Open log.
        let panel = ParityOutline.subtree(
            ParityOutline.lines("agents", model: app), head: "tab-panel Agents"
        ).map(\.description)
        let stop = try #require(panel.firstIndex(of: "    button Stop this sub-agent"))
        #expect(panel[stop + 1] == "    button Open transcript")
        #expect(panel[stop + 2] == "    button Show in chat")
        // T with the sub-agent selected.
        #expect(AgentTreeView.letter("t", model: agents))
        #expect(app.agentSheet?.call == "toolu_02")
        #expect(app.agentSheet?.parent == session.id)
        app.closeAgentSheet()
        // A double-click on another sub-agent's row selects it and opens its sheet; a
        // turn's row has no opener (it opens and closes).
        let rows = agents.rows()
        let first = try #require(rows.first { $0.key == "agent/toolu_01" })
        let open = try #require(AgentTreeView.opener(agents, first))
        open()
        #expect(agents.selected == "agent/toolu_01")
        #expect(app.agentSheet?.call == "toolu_01")
        app.closeAgentSheet()
        let turn = try #require(rows.first { $0.kind == .turn })
        #expect(AgentTreeView.opener(agents, turn) == nil)
        // A step's row: no "Open transcript" in the foot.
        agents.select("step/toolu_02/toolu_c1")
        let step = try #require(agents.detail())
        #expect(!AgentFoot.opensTranscript(step))
        let stepPanel = ParityOutline.subtree(
            ParityOutline.lines("agents", model: app), head: "tab-panel Agents"
        ).map(\.description)
        #expect(!stepPanel.contains("    button Open transcript"))
    }

    @Test("the card: the from-line is a link, ] and [ step through the queue")
    func card() async throws {
        let (_, session) = try await Self.agents()
        #expect(ApprovalsView.cardKey("]", modifiers: []) == .next)
        #expect(ApprovalsView.cardKey("[", modifiers: []) == .previous)
        #expect(ApprovalsView.cardKey("]", modifiers: .command) == nil)
        let pending = try #require(session.approvals.current)
        let lines = ParityOutline.card(pending, session.approvals).map(\.description)
        #expect(lines.contains("    button From the sub-agent: Check the lexer tests"))
        #expect(!lines.contains("    button Next request"))
        #expect(NextRequestBadge.label(2) == "2 more waiting")
    }

    @Test("a sidebar row says its live sub-agents in its value")
    func sidebarValue() {
        let d = SessionListRow.descriptor(
            title: "Fix flaky parser test", state: .running, detail: "grep parse src",
            project: "api-server", time: "now", isSelected: false, agents: 3)
        #expect(d.value == "Working, grep parse src, 3 sub-agents working, api-server, now")
        let none = SessionListRow.descriptor(
            title: "Fix flaky parser test", state: .running, detail: nil, project: "api-server",
            time: "now", isSelected: false)
        #expect(none.value == "Working, api-server, now")
    }
}
