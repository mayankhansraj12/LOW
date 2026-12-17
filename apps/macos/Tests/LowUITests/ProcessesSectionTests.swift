import AppKit
import Foundation
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// The Mac's background commands (plan-windows-shell 2.3) in the Agents tab and the
/// transcript, from `tests/fixtures/bridge/processes.jsonl`: `b1` (`npm run dev`, labelled)
/// runs, started by the `bash` cell 1.
@MainActor
@Suite("Background commands: the Agents tab's section, its keys and menu, the bash row")
struct ProcessesSectionTests {
    static let now = Date(timeIntervalSince1970: 1_797_250_012)

    static func parts(clipboard: MemoryClipboard = MemoryClipboard()) throws -> (
        FakeHost, AgentsModel, TranscriptModel
    ) {
        let script = try ProcessWordsTestsScript.load()
        let host = FakeHost()
        host.reply(RPC.SessionOp.self, with: Empty())
        host.reply(RPC.SessionProcessOutput.self, with: script.output)
        var env = AppEnvironment.testing(now: now)
        env.clipboard = clipboard
        let id: SessionID = "20261214-1002-p3c8mk"
        let agents = AgentsModel(session: id, client: host, env: env)
        let transcript = TranscriptModel(session: id, client: host, env: env)
        transcript.reset(script.state)
        agents.reset(script.state)
        return (host, agents, transcript)
    }

    @Test("the clock turns only while one runs; a quiet panel asks for no frame")
    func ticks() throws {
        let (_, agents, _) = try Self.parts()
        #expect(AgentsPanel.ticks(agents))
        var p = try #require(agents.process("b1"))
        p.state = .exited
        p.exit = 0
        p.endedMs = 1_797_250_010_000
        agents.apply(SessionUpdate(id: "20261214-1002-p3c8mk", seq: 20, processes: [p]))
        #expect(!AgentsPanel.ticks(agents))
        #expect(ProcessWords.nextTickMs(agents.processes, nowMs: agents.nowMs) == nil)
    }

    @Test("S stops the selected command, O shows its output, S on the section stops all")
    func keys() async throws {
        let clipboard = MemoryClipboard()
        let (host, agents, _) = try Self.parts(clipboard: clipboard)
        #expect(AgentTreeView.key(.home, model: agents))
        #expect(agents.selected == "procs")
        #expect(!AgentTreeView.letter("s", model: agents), "one runs: no Stop all")
        #expect(AgentTreeView.key(.downArrow, model: agents))
        #expect(agents.selected == "proc/b1")
        #expect(AgentTreeView.letter("o", model: agents))
        #expect(agents.shownOutput == "b1")
        // Y copies its command.
        #expect(AgentTreeView.letter("y", model: agents))
        #expect(clipboard.contents == "npm run dev")
        #expect(AgentTreeView.letter("s", model: agents))
        await agents.settle()
        let ops = host.params(of: "session.op").compactMap { $0["op"] }
        #expect(ops.contains { $0["type"]?.stringValue == "stop_process" })
        #expect(agents.processStops == 1)
        #expect(host.params(of: "session.process_output").count == 1)
        #expect(!AgentTreeView.letter("x", model: agents))
        // Enter on the section closes it.
        agents.select("procs")
        #expect(AgentTreeView.key(.return, model: agents))
        #expect(agents.rows().map(\.key) == ["procs"])
    }

    @Test("a command's row is named, its menu has its actions; the section's Stop all")
    func rowsAndMenus() throws {
        let (_, agents, _) = try Self.parts()
        let rows = agents.rows()
        let section = try #require(rows.first)
        let d = AgentTreeRowView.descriptor(section, isSelected: false)
        #expect(d.name == "Background commands" && d.state.contains(.expanded))
        #expect(d.value == "1 background command running")
        let row = try #require(rows.last)
        let r = AgentTreeRowView.descriptor(row, isSelected: true)
        #expect(r.role == .row && r.name == "Start the dev server")
        #expect(r.value == "running, 0:12, 3 lines")
        #expect(ProcessesSection.command(agents, "b1") == "npm run dev")
        let titles = AgentTreeView.menu(agents, row).compactMap { entry -> String? in
            if case .item(let item) = entry { return item.title }
            return nil
        }
        #expect(
            titles == [
                "Stop", "Show output", "Show in chat", "Copy command", "Open log",
                "Reveal in Finder", "Copy path",
            ])
        #expect(AgentTreeView.menu(agents, section).isEmpty)
        // A double-click on a command's row shows its output.
        let open = try #require(AgentTreeView.opener(agents, row))
        open()
        #expect(agents.selected == "proc/b1" && agents.shownOutput == "b1")
    }

    @Test("the bash row says started · b1 and its card offers Show output")
    func toolRow() throws {
        let (_, agents, transcript) = try Self.parts()
        let cell = try #require(transcript.cell(at: 1))
        let row = try #require(ToolRowInfo(transcript, cell, now: Self.now))
        #expect(ToolLine.details(row, cell: cell, model: transcript) == "started · b1")
        #expect(ToolCard.process(transcript, cell, row) == .started(id: "b1", call: "toolu_07"))
        #expect(transcript.process(call: "toolu_07")?.id == "b1")
        // Show output from the card: the command selected in the tab, its output asked.
        transcript.showProcess(call: "toolu_07")
        #expect(agents.selected == "proc/b1" && agents.shownOutput == "b1" && agents.asked)
        // A running call moves only where the app can say its call.
        #expect(transcript.foregroundCall(atCell: 1) == nil)
        agents.callOfCell = { $0 == 1 ? "toolu_07" : nil }
        #expect(transcript.foregroundCall(atCell: 1) == "toolu_07")
    }

    @Test("the panel renders a session with only background commands, in both themes")
    func renders() async throws {
        let (_, agents, _) = try Self.parts()
        agents.revealProcess("b1")
        await agents.settle()
        #expect(agents.outputs["b1"]?.text.isEmpty == false)
        for dark in [true, false] {
            var look = Look()
            look.palette = dark ? Palette.lowDark : Palette.lowLight
            let window = TestWindow(
                contentRect: NSRect(x: 0, y: 0, width: 360, height: 700), styleMask: [.titled],
                backing: .buffered, defer: true)
            let host = NSHostingView(
                rootView: AgentsPanel(model: agents).frame(width: 360, height: 700).lowRoot(look))
            window.contentView = host
            host.layoutSubtreeIfNeeded()
            #expect(host.fittingSize.width > 0)
        }
    }
}

/// `processes.jsonl`'s attach state and its first `session.process_output` answer.
enum ProcessWordsTestsScript {
    struct Script {
        var state: SessionState
        var output: ProcessOutput
    }

    static func load() throws -> Script {
        let fixture = try Fixture.named("processes")
        var state: SessionState?
        var output: ProcessOutput?
        for line in fixture.lines where line.isReply {
            guard let id = line.id, let result = line.message["result"] else { continue }
            if id == 1 { state = try result.decode(SessionState.self) }
            if id == 2 { output = try result.decode(ProcessOutput.self) }
        }
        return Script(state: try #require(state), output: try #require(output))
    }
}
