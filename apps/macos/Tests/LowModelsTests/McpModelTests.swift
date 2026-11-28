import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// Settings › MCP servers on a FakeHost: the page lists, refreshes, toggles and takes a key,
/// each with the project whose servers it shows, and a card says what its state means.
@MainActor
struct McpModelTests {
    nonisolated static let tracker = McpServer(
        name: "tracker", transport: .http, target: "https://mcp.example.com/mcp",
        state: .listed, protocol: "2026-07-28", key: .missing, toolsTotal: 31,
        offered: McpCounts(full: 31, lean: 8), specTokens: McpCounts(full: 4210, lean: 960),
        tools: [
            McpTool(
                name: "create_issue", exposed: "mcp__tracker__create_issue",
                offered: [.full], hints: ["destructive"])
        ])
    nonisolated static let files = McpServer(
        name: "files", scope: .project, target: "npx -y @modelcontextprotocol/server-filesystem .")

    @Test("lists, refreshes, toggles and sets and removes a key, with the project")
    func calls() async throws {
        let host = FakeHost()
        let project = ProjectID("9d41c7e2a0b3")
        let listed = Listed([Self.tracker, Self.files])
        host.on(RPC.McpList.self) { _ in McpServerList(servers: listed.servers) }
        host.on(RPC.McpRefresh.self) { p in
            var s = Self.files
            s.state = .running
            s.toolsTotal = 2
            #expect(p.name == "files")
            return s
        }
        host.reply(RPC.SettingsSet.self, with: Empty())
        host.reply(RPC.McpSetKey.self, with: Empty())
        host.reply(RPC.McpRemoveKey.self, with: Empty())
        let model = McpModel(client: host)
        model.project = project
        await model.load()
        #expect(model.loaded && model.servers.map(\.name) == ["tracker", "files"])
        #expect(host.params(of: "mcp.list") == [["project": "9d41c7e2a0b3"]])

        await model.refresh("files")
        #expect(model.server("files")?.state == .running)
        #expect(model.refreshing.isEmpty)

        listed.disable(1)
        await model.setEnabled("files", false)
        #expect(
            host.params(of: "settings.set") == [
                ["key": "mcp.servers.files.enabled", "value": false, "project": "9d41c7e2a0b3"]
            ])
        #expect(model.server("files")?.enabled == false)

        model.editKey("tracker")
        model.keyDraft = "   "
        await model.saveKey()
        #expect(host.params(of: "mcp.set_key").isEmpty, "a blank key is not sent")
        model.keyDraft = " tk-1\n"
        await model.saveKey()
        #expect(
            host.params(of: "mcp.set_key") == [
                ["name": "tracker", "project": "9d41c7e2a0b3", "key": "tk-1"]
            ])
        #expect(model.keyEdit == nil && model.keyDraft.isEmpty)
        await model.removeKey("tracker")
        #expect(host.params(of: "mcp.remove_key").count == 1)

        host.fail("mcp.refresh", .badParams, "there is no MCP server named `nope`")
        await model.refresh("nope")
        #expect(
            model.failed
                == McpModel.Failure(server: "nope", message: "there is no MCP server named `nope`"))

        host.clearCalls()
        await model.apply(.app(.mcpChanged))
        #expect(host.calls.map(\.method) == ["mcp.list"])
    }

    @Test("the app passes mcp_changed to the page, which shows the selected session's project")
    func fromTheApp() async throws {
        let api: ProjectID = "api"
        let host = ScriptedHost(
            projects: [project(api, "api-server")], sessions: [api: [session("s1", "One")]])
        host.fake.on(RPC.McpList.self) { _ in McpServerList(servers: [Self.tracker]) }
        let app = AppModel(client: host.fake, env: .testing())
        await app.start()
        await app.select("s1")
        let page = app.settings.makeMcpModel()
        #expect(page.project == api)
        await page.load()
        #expect(page.loaded)

        host.fake.clearCalls()
        app.apply([.app(.mcpChanged)])
        await eventually { !host.fake.params(of: "mcp.list").isEmpty }
        #expect(host.fake.params(of: "mcp.list") == [["project": "api"]])
    }

    @Test("a card says its state, chips, tools and hints")
    func words() {
        #expect(
            McpModel.detailLine(Self.tracker)
                == "31 tools · 8 offered to local models · about 4.2K tokens in every prompt")
        #expect(McpModel.chips(Self.tracker) == ["yours", "http"])
        #expect(McpModel.chips(Self.files) == ["this project", "stdio"])
        #expect(McpModel.stateWords(.needsKey) == "Needs a key")
        var s = Self.files
        s.state = .shadowed
        #expect(McpModel.detailLine(s) == "Hidden by your server of the same name")
        #expect(!McpModel.canToggle(s) && !McpModel.canRefresh(s))
        s.state = .needsOauth
        #expect(McpModel.detailLine(s) == "Asks for OAuth sign-in, which LOW does not do yet")
        #expect(McpModel.tokens(960) == "960" && McpModel.tokens(31_400) == "31K")
        #expect(
            McpModel.cutMiddle("npx -y @modelcontextprotocol/server-filesystem .", 20)
                == "npx -y @mo…esystem .")
        let tool = Self.tracker.tools[0]
        #expect(McpModel.toolStatus(tool) == "offered to cloud models; not to local ones (cap)")
        #expect(McpModel.hintWords(tool) == ["says destructive"])
        #expect(!McpModel.hasSavedKey(Self.tracker))
    }
}

/// What the fake host lists, changed by the test.
private final class Listed: @unchecked Sendable {
    private let lock = NSLock()
    private var all: [McpServer]

    init(_ all: [McpServer]) { self.all = all }

    var servers: [McpServer] { lock.withLock { all } }

    func disable(_ i: Int) { lock.withLock { all[i].enabled = false } }
}
