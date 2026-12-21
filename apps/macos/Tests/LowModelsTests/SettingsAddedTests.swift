import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// What the terminal's settings round gave the apps too (plan-tui-settings, owner decision
/// Q2), against `tests/fixtures/ui/settings-terminal.json`: the rows the apps show, when a
/// change of each row applies, the shared words, "Forget confirmations" and the store keys
/// are kept in.
@MainActor
@Suite("Settings: the terminal round's rows, words and confirmations")
struct SettingsAddedTests {
    /// `settings-terminal.json`, written from `low_view::app::terminal`.
    static func fixture() throws -> JSONValue {
        let url = UsageFormatTests.ui.appendingPathComponent("settings-terminal.json")
        return try JSONDecoder().decode(JSONValue.self, from: Data(contentsOf: url))
    }

    static func word(_ name: String) throws -> String {
        try #require(try fixture()["words"]?[name]?.stringValue, "\(name)")
    }

    /// An added row as `rows_terminal` writes it, without what the Mac decides itself
    /// (`shows` is the test's subject; the group is where the Mac's page puts it).
    static func json(_ row: SettingRow) -> JSONValue {
        var control: JSONValue
        switch row.control {
        case .toggle(let on, let off): control = ["kind": "toggle", "on": on, "off": off]
        case .segmented(let c), .picker(let c):
            control = [
                "kind": "choice",
                "choices": .array(c.map { ["label": .string($0.label), "value": $0.value] }),
            ]
        case .number(let unit, let range):
            control = [
                "kind": "number", "unit": .string(unit),
                "min": .number(Double(range.lowerBound)), "max": .number(Double(range.upperBound)),
            ]
        case .names: control = ["kind": "names"]
        case .text(let placeholder):
            control = ["kind": "text", "placeholder": .string(placeholder)]
        default: control = ["kind": "other"]
        }
        var out: [String: JSONValue] = [
            "id": .string(row.id), "key": .string(row.key ?? ""), "label": .string(row.label),
            "control": control, "applies": .string(row.applies.rawValue),
        ]
        if let detail = row.detail { out["detail"] = .string(detail) }
        if let value = row.defaultValue { out["default"] = value }
        return .object(out)
    }

    @Test("the Mac shows the rows the shared table gives the apps, as the table words them")
    func addedRows() throws {
        guard case .array(let rows)? = try Self.fixture()["rows_terminal"] else {
            Issue.record("settings-terminal.json has no rows_terminal")
            return
        }
        let forApps = rows.filter { $0["shows"]?.stringValue != "terminal" }
        #expect(
            SettingsCatalog.added.map(\.id) == forApps.compactMap { $0["id"]?.stringValue },
            "the rows whose `shows` is not the terminal alone, in the table's order")
        for row in SettingsCatalog.added {
            guard var theirs = rows.first(where: { $0["id"]?.stringValue == row.id })?.objectValue
            else {
                Issue.record("\(row.id) is not in rows_terminal")
                continue
            }
            theirs["shows"] = nil
            #expect(Self.json(row) == .object(theirs), "\(row.id)")
            #expect(row.section != .about && !row.eguiOnly)
        }
    }

    @Test("every row says when a change applies, as the shared table does")
    func applies() throws {
        let fixture = try Self.fixture()
        for row in SettingsCatalog.every {
            let theirs = fixture["rows"]?[row.id]?["applies"]?.stringValue
            #expect(theirs == row.applies.rawValue, "\(row.id)")
        }
        for applies in SettingApplies.allCases {
            #expect(fixture["applies"]?[applies.rawValue]?["words"]?.stringValue == applies.words)
        }
        #expect(
            SettingApplies.allCases.map(\.tag) == [
                "now", "next context", "new sessions", "next load", "restart", "the app",
            ])
    }

    @Test("the words are the shared ones")
    func words() throws {
        #expect(SettingsCatalog.usageHistory == (try Self.word("USAGE_HISTORY")))
        #expect(SettingsCatalog.whereKeys == (try Self.word("WHERE_KEYS")))
        #expect(SettingsCatalog.limits == (try Self.word("LIMITS")))
        #expect(SettingsCatalog.subAgents == (try Self.word("SUB_AGENTS")))
        #expect(SettingsCatalog.review == (try Self.word("REVIEW")))
        #expect(SettingsModel.allowEverything == (try Self.word("ALLOW_EVERYTHING")))
        #expect(SettingsModel.forgetConfirmations == (try Self.word("FORGET_CONFIRMATIONS")))
        #expect(SettingsModel.forgetQuestion == (try Self.word("FORGET_QUESTION")))
        #expect(SettingsModel.forgetDetail == (try Self.word("FORGET_DETAIL")))
        #expect(SettingsModel.noProjectConfirmed == (try Self.word("NO_PROJECT_CONFIRMED")))
        #expect(SettingsModel.acksLine(0) == (try Self.word("NOT_CONFIRMED")))
        #expect(SettingsModel.acksLine(1) == (try Self.word("CONFIRMED_IN_ONE")))
        let many = try Self.word("CONFIRMED_IN").replacingOccurrences(of: "{n}", with: "3")
        #expect(SettingsModel.acksLine(3) == many)
        #expect(SettingsModel.acksLine(nil).isEmpty)
        #expect(SettingsModel.storeQuestion("file") == (try Self.word("STORE_FILE_QUESTION")))
        #expect(
            SettingsModel.storeQuestion("keychain") == (try Self.word("STORE_KEYCHAIN_QUESTION")))
        #expect(SettingsModel.storeDetail == (try Self.word("STORE_DETAIL")))
        let store = try #require(SettingsCatalog.row("secrets.store"))
        #expect(
            store.choices.map(\.label) == [
                try Self.word("SYSTEM_KEYCHAIN"), try Self.word("PRIVATE_FILE"),
            ])
        let editor = try #require(SettingsCatalog.row("app.editor"))
        #expect(editor.control == .text(placeholder: try Self.word("EDITOR_PLACEHOLDER")))
    }

    @Test("the six rows the Mac defined are drawn in their sections, and searched")
    func definedRows() async throws {
        let (_, model) = try await SettingsFixture.playing()
        let ids = [
            "ui.reasoning", "app.motion", "app.intro", "cache.stable_ttl", "cache.tail_ttl",
            "agent.narrate",
        ]
        for id in ids {
            let row = try #require(SettingsCatalog.row(id))
            #expect(model.searchRows.contains { $0.id == id && $0.section == row.section })
        }
        model.query = "sub-agents"
        #expect(!model.isDimmed(.advanced))
        #expect(model.isHighlighted("agents.enabled"))
        model.query = "forget confirmations"
        #expect(model.isHighlighted(SettingsModel.allowEverythingRow))
    }

    // MARK: Forget confirmations

    @Test("Forget confirmations gives the count, is disabled at 0, and asks the host again")
    func forget() async throws {
        let count = Counter(value: 2)
        let (host, model) = try await SettingsFixture.playing { host in
            host.on(RPC.PermissionsAcks.self) { _ in AcksCount(count: count.value) }
            host.on(RPC.PermissionsForgetAcks.self) { _ in
                count.value = 0
                return Empty()
            }
        }
        #expect(model.acks == nil)
        await model.loadAcks()
        #expect(model.acks == 2)
        #expect(SettingsModel.acksLine(model.acks) == "Confirmed in 2 projects")
        #expect(model.forgetReason == nil)
        await model.forgetConfirmations()
        #expect(host.params(of: "permissions.forget_acks").count == 1)
        #expect(model.acks == 0)
        #expect(model.forgetReason == "No project is confirmed.")
        #expect(model.writeError == nil)
        #expect(!model.forgettingAcks)
    }

    @Test("an older host without permissions.acks: the projects' confirmations are counted")
    func acksFallback() async throws {
        let (host, model) = try await SettingsFixture.playing { host in
            host.fail("permissions.acks", .unknownMethod, "unknown method")
            host.on(RPC.PermissionsAllowAllInfo.self) { p in
                AllowAllInfo(acked: p.project == SettingsFixture.parsekit)
            }
        }
        await model.loadAcks()
        #expect(model.acks == 1)
        #expect(host.params(of: "permissions.allow_all_info").count == 2)
    }

    @Test("a forget the host refuses shows its reason")
    func forgetRefused() async throws {
        let (_, model) = try await SettingsFixture.playing { host in
            host.on(RPC.PermissionsAcks.self) { _ in AcksCount(count: 1) }
            host.fail("permissions.forget_acks", .io, "acks.toml cannot be written")
        }
        await model.loadAcks()
        await model.forgetConfirmations()
        #expect(model.writeError == "acks.toml cannot be written")
        #expect(model.acks == 1)
    }

    // MARK: On this computer

    @Test("On this computer: off, not chosen yet, one at a time, or how many with which model")
    func localAgents() async throws {
        #expect(SettingsModel.agentsHereOff == (try Self.word("AGENTS_HERE_OFF")))
        #expect(SettingsModel.agentsHereUnknown == (try Self.word("AGENTS_HERE_UNKNOWN")))
        #expect(SettingsModel.agentsHereOne == (try Self.word("AGENTS_HERE_ONE")))
        #expect(SettingsModel.agentsHereUpTo == (try Self.word("AGENTS_HERE_UP_TO")))
        func line(_ agents: JSONValue, _ now: LocalAgents?) async -> String {
            let host = FakeHost()
            host.reply(
                RPC.SettingsGet.self,
                with: Settings(
                    file: "/tmp/config.toml", exists: true, config: ["agents": agents],
                    localAgents: now))
            let model = SettingsModel(client: host, env: .testing())
            await model.load()
            return model.localAgentsLine
        }
        let on: JSONValue = ["enabled": true, "local": true]
        let three = LocalAgents(model: "qwen3-8b", agents: 3)
        #expect(await line(["enabled": true, "local": false], three) == "Off for local models")
        #expect(await line(["enabled": false, "local": true], three) == "Off for local models")
        #expect(await line(["enabled": true], three) == "Off for local models", "local is off")
        #expect(await line(on, nil) == "Chosen when a local model is loaded")
        for n: UInt32 in [0, 1] {
            #expect(
                await line(on, LocalAgents(model: "qwen3-8b", agents: n))
                    == "One at a time on this computer", "\(n)")
        }
        #expect(await line(on, three) == "Up to 3 at once with qwen3-8b")
        #expect(await line(["local": true], three) == "Up to 3 at once with qwen3-8b")

        // The line follows the switches as they change.
        let (_, model) = try await SettingsFixture.playing()
        #expect(model.localAgentsLine == "Off for local models")
        await model.change("agents.local", to: true)
        #expect(
            model.localAgentsLine
                == SettingsModel.localAgentsLine(on: true, now: model.settings?.localAgents))
        #expect(model.localAgentsLine != "Off for local models")
    }

    @Test("settings.get's local_agents is read when the host sends it, and nil otherwise")
    func localAgentsDecode() throws {
        func decode(_ json: String) throws -> Settings {
            try JSONDecoder().decode(Settings.self, from: Data(json.utf8))
        }
        let older = try decode(#"{"file":"/c.toml","exists":true,"config":{}}"#)
        #expect(older.localAgents == nil)
        let newer = try decode(
            #"{"file":"/c.toml","exists":true,"config":{},"#
                + #""local_agents":{"model":"qwen3-8b","agents":3}}"#)
        #expect(newer.localAgents == LocalAgents(model: "qwen3-8b", agents: 3))
        let back = try JSONDecoder().decode(
            JSONValue.self, from: JSONEncoder().encode(newer))
        #expect(back["local_agents"] == ["model": "qwen3-8b", "agents": 3])
        let none = try JSONDecoder().decode(JSONValue.self, from: JSONEncoder().encode(older))
        #expect(none["local_agents"] == nil, "left out, as the host leaves it out")
    }

    // MARK: When a change applies, and where keys are kept

    @Test("a group whose rows apply alike, not at once, says when they do")
    func notes() throws {
        let sandbox = try #require(SettingsCatalog.row("sandbox.status")?.detail)
        #expect(SettingApplies.newSessions.note == sandbox)
        #expect(SettingApplies.now.note == nil && SettingApplies.app.note == nil)
        let rows = { (ids: [String]) in ids.compactMap(SettingsCatalog.row) }
        #expect(
            SettingApplies.note(rows(["local.keep_alive", "local.port", "local.idle_minutes"]))
                == "A change applies the next time a model loads.")
        #expect(
            SettingApplies.note(rows(["mcp.max_tools_full", "mcp.idle_minutes"]))
                == "A change applies to sessions opened afterwards.")
        #expect(
            SettingApplies.note(rows(["secrets.store"]))
                == "A change takes effect when LOW restarts.")
        #expect(
            SettingApplies.note(rows(["cache.stable_ttl"]))
                == "A change applies from a session's next context.")
        #expect(SettingApplies.note(rows(["agents.enabled", "agents.max_steps"])) == nil)
        #expect(SettingApplies.note(rows(["context.warn_pct"])) == nil, "it applies at once")
        #expect(SettingsModel.keychainOffText == (try Self.word("KEYCHAIN_OFF")))
    }

    @Test("the Providers intro and the key help name the store in use")
    func store() async throws {
        let (_, model) = try await SettingsFixture.playing()
        #expect(!model.fileStore)
        #expect(
            SettingsSection.providers.intro(fileStore: model.fileStore)?.contains("keychain")
                == true)
        await model.change("secrets.store", to: "file")
        #expect(model.fileStore)
        #expect(
            SettingsSection.providers.intro(fileStore: true)
                == "Where models come from. Keys are kept in credentials.toml, readable only by "
                + "you, or read from your environment, never in config.toml.")
        #expect(
            SettingsCatalog.keyHelp(fileStore: true)
                == "Stored in credentials.toml, readable only by you. Never written to config.toml."
        )
        #expect(
            SettingsCatalog.keyHelp(fileStore: false)
                == "Stored in the system keychain. Never written to config.toml.")
        #expect(SettingsSection.general.intro(fileStore: true) == nil)
        await model.change("secrets.store", to: "keychain")
        model.system = SettingsSystem(
            isSet: { _ in true }, fileExists: { _ in true },
            value: { $0 == "LOW_KEYCHAIN" ? "off" : nil })
        #expect(model.fileStore && model.keychainOff, "LOW_KEYCHAIN=off keeps keys in the file")
    }
}

/// A value a host handler changes.
private final class Counter: @unchecked Sendable {
    var value: Int
    init(value: Int) { self.value = value }
}
