import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// Allow everything only through its confirmation, the mode shown only once the engine
/// took it, one request for several sub-agents, and a default mode the cards do not list.
@MainActor
@Suite("Approvals and modes: the routes the engine takes")
struct ApprovalRoutesTests {
    typealias Kit = DockTestKit

    @Test("setMode(.allowAll) asks for the confirmation and never sends the mode itself")
    func allowAllAsks() async throws {
        let host = FakeHost()
        host.reply(RPC.SessionOp.self, with: Empty())
        let composer = try Kit.composer(host)
        var intents: [ComposerIntent] = []
        composer.onIntent = { intents.append($0) }
        composer.setMode(.allowAll)
        await composer.settle()
        #expect(intents == [.allowEverything])
        #expect(Kit.ops(host).isEmpty)
        #expect(composer.mode == .ask, "the picker shows the engine's mode")
    }

    @Test("a mode the engine refused with a notice is not shown")
    func refusedMode() async throws {
        let host = FakeHost()
        host.reply(RPC.SessionOp.self, with: Empty())
        let composer = try Kit.composer(host)
        composer.setMode(.auto)
        #expect(composer.mode == .auto)
        await composer.settle()
        let notice = Cell(
            index: 0, version: 1, kind: .notice, level: .warn,
            text: "auto mode needs the OS sandbox")
        composer.apply(Kit.update(1, cells: [.put(notice)]))
        #expect(composer.mode == .ask)
    }

    @Test("sub-agents that ask the same wait on one request: each of their rows waits")
    func oneRequestSeveralAgents() {
        let shared = PendingView.approval(
            PendingView.Approval(
                id: 7, title: "bash cat /etc/hosts", kind: .execute, previewKind: .command,
                agent: "Job one", call: "t1"))
        let state = { (call: String, requests: [RequestID]) in
            ToolCallState(
                streaming: true, summary: nil, pending: [shared], call: call, requests: requests)
        }
        #expect(state("t1", []) == .waiting)
        #expect(state("t2", [7]) == .waiting, "named by its node's requests, not the call")
        #expect(state("t3", []) == .running)
    }

    @Test("a default mode the cards do not list is shown as a card of its own, once")
    func defaultModeHeld() async throws {
        let row = try #require(SettingsCatalog.row("permissions.default_mode"))
        for (held, label) in [("allow-all", "Allow everything"), ("auto", "Auto")] {
            let host = FakeHost()
            host.reply(
                RPC.SettingsGet.self,
                with: Settings(
                    file: "/tmp/config.toml", exists: true,
                    config: .object(["permissions": .object(["default_mode": .string(held)])])))
            let model = SettingsModel(client: host, env: .testing())
            await model.load()
            let choices = model.defaultModeChoices(row)
            #expect(choices.contains { $0.value == .string(held) && $0.label == label }, "\(held)")
            #expect(choices.filter { $0.value == model.current(row) }.count == 1)
            // Allow everything is a card of the row's own; only auto is added.
            #expect(choices.count == row.choices.count + (held == "auto" ? 1 : 0), "\(held)")
        }
        let host = FakeHost()
        host.reply(
            RPC.SettingsGet.self,
            with: Settings(
                file: "/tmp/config.toml", exists: true,
                config: .object(["permissions": .object(["default_mode": "plan"])])))
        let model = SettingsModel(client: host, env: .testing())
        await model.load()
        #expect(model.defaultModeChoices(row) == row.choices)
    }
}
