import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// How a case changes its row's control.
enum RowChange: Sendable {
    /// Turn the row's toggle on or off.
    case toggle(Bool)
    /// Choose the choice with this label, as the row's control shows it.
    case choose(String)
    /// Set the value a field, a picker of themes or models, or a path chooser gives.
    case value(JSONValue)
    /// Anything else: a list's Add or trash button, a key's row, a project's toggles.
    case act(@MainActor @Sendable (SettingsModel) async -> Void)
}

/// One row of ui-spec 6.4: the change, and the call it must make (the "Stored as" column).
struct RowCase: Sendable, CustomTestStringConvertible {
    let row: String
    let change: RowChange
    let method: String
    let params: JSONValue

    init(_ row: String, _ change: RowChange, _ method: String, _ params: JSONValue) {
        self.row = row
        self.change = change
        self.method = method
        self.params = params
    }

    /// `settings.set` of one key.
    static func set(_ row: String, _ change: RowChange, _ value: JSONValue) -> RowCase {
        RowCase(row, change, "settings.set", ["key": .string(row), "value": value])
    }

    var testDescription: String { "\(row): \(method)" }

    /// Every row of 6.4 that stores something, against settings.jsonl's configuration.
    static let all: [RowCase] = [
        // General
        .set("app.default_view", .choose("Terminal"), "terminal"),
        .set("app.on_start", .choose("Start with a new session"), "new"),
        .set("tools.web_search", .toggle(false), false),
        .set("app.send_key", .choose("⌘↩"), "mod_enter"),
        .set("app.notify.finished", .toggle(false), false),
        .set("app.notify.needs_user", .toggle(false), false),
        .set("app.notify.failed", .toggle(false), false),
        .set("app.notify.downloads", .toggle(false), false),
        .set("app.notify.background_only", .toggle(false), false),
        .set("app.notify.sound", .toggle(true), true),
        .set("attachments.image_detail", .choose("Standard"), "standard"),
        .set("attachments.pdf", .choose("Always as text"), "text"),
        .set("attachments.strip_metadata", .toggle(false), false),
        // Appearance
        RowCase("theme", .value("low-light"), "prefs.set", ["theme": "low-light"]),
        .set("ui.follow_system", .toggle(true), true),
        .set("ui.theme_light", .value("high-contrast"), "high-contrast"),
        .set("ui.theme_dark", .value("sunset"), "sunset"),
        .set("app.density", .choose("Compact"), "compact"),
        .set("app.text_scale", .choose("125 %"), 125),
        .set("app.wide_transcript", .toggle(true), true),
        RowCase("show_thinking", .toggle(true), "prefs.set", ["show_thinking": true]),
        .set("ui.reasoning", .choose("Summaries"), "summaries"),
        .set("app.tool_steps", .choose("Each on its own row"), "each"),
        .set("app.wrap_code", .toggle(true), true),
        .set("app.motion", .choose("Reduced"), "reduced"),
        .set("app.intro", .choose("Never"), "never"),
        .set("app.low_memory", .choose("On"), "on"),
        // Providers
        RowCase(
            "provider.openrouter",
            .act { model in
                model.editKey("openrouter")
                model.keyDraft = "test-key-not-real"
                await model.saveAndTestKey()
            }, "keys.set", ["provider": "openrouter", "key": "test-key-not-real"]),
        RowCase(
            "provider.anthropic", .act { await $0.testKey("anthropic") }, "jobs.start",
            ["spec": ["kind": "validate_key", "provider": "anthropic"]]),
        RowCase(
            "provider.work-proxy", .act { await $0.removeKey("work-proxy") }, "keys.remove",
            ["provider": "work-proxy"]),
        .set("default_model", .value("anthropic/claude-opus-5-5"), "anthropic/claude-opus-5-5"),
        .set("default_effort", .choose("Extra high"), "xhigh"),
        // Local models
        .set(
            "local.server_binary", .value("/opt/llama.cpp/bin/llama-server"),
            "/opt/llama.cpp/bin/llama-server"),
        .set("local.keep_alive", .choose("Always"), "always"),
        .set(
            "local.port",
            .act { model in
                model.choosePort(fixed: true)
                await model.change("local.port", to: 8090)
            }, 8090),
        .set("local.gpu_headroom_mib", .value(2048), 2048),
        // Permissions
        .set("permissions.default_mode", .choose("Accept edits"), "accept-edits"),
        .set("sandbox.enabled", .toggle(true), true),
        .set("sandbox.network", .choose("Allowlist"), "allowlist"),
        .set(
            "permissions.allow",
            .act { model in
                model.editRule("bash(cargo fmt*)", in: "permissions.allow")
                await model.addRule(to: "permissions.allow")
            }, ["read", "bash(cargo test*)", "bash(cargo fmt*)"]),
        .set(
            "permissions.ask",
            .act { model in
                model.editRule("bash(git *)", in: "permissions.ask")
                await model.addRule(to: "permissions.ask")
            }, ["bash(git *)"]),
        .set(
            "permissions.deny",
            .act { await $0.removeRule("bash(rm -rf*)", from: "permissions.deny") }, []),
        .set("permissions.add_dirs", .act { await $0.addFolder() }, ["/Users/demo/shared"]),
        // Context
        .set("context.auto_compact", .toggle(false), false),
        .set("context.warn_pct", .value(75), 75),
        .set("context.compact_pct_local", .value(85), 85),
        .set("context.compact_pct_cloud", .value(75), 75),
        .set("context.max_read_secs_per_result", .value(20), 20),
        .set("context.cloud_result_cap", .value(12_000), 12_000),
        .set("context.cloud_max_tokens", .value(100_000), 100_000),
        .set(
            "memory.files",
            .act { model in
                model.memoryFileDraft = "CLAUDE.md"
                await model.addMemoryFile()
            }, ["LOW.md", "AGENTS.md", "CLAUDE.md"]),
        .set("memory.budget_local", .value(4000), 4000),
        .set("memory.budget_cloud", .value(16_000), 16_000),
        .set("cache.stable_ttl", .choose("5 minutes"), "5m"),
        .set("cache.tail_ttl", .choose("1 hour"), "1h"),
        .set("agent.narrate", .toggle(false), "off"),
        .set("agent.max_steps", .value(300), 300),
        // Projects
        RowCase(
            "project.trusted",
            .act { model in
                await model.setTrusted(SettingsFixture.notes, true)
                await model.confirmTrust()
            }, "projects.update", ["id": "9a2f61c04e88", "trusted": true]),
        RowCase(
            "project.pinned", .act { await $0.setPinned(SettingsFixture.notes, true) },
            "projects.update", ["id": "9a2f61c04e88", "pinned": true]),
        RowCase(
            "project.name",
            .act { model in
                model.startRenaming(SettingsFixture.notes)
                model.renameDraft = "my notes"
                await model.finishRenaming()
            }, "projects.update", ["id": "9a2f61c04e88", "name": "my notes"]),
        RowCase(
            "project.remove",
            .act { model in
                model.askToRemove(SettingsFixture.notes)
                await model.confirmRemoval()
            }, "projects.remove", ["id": "9a2f61c04e88"]),
        RowCase(
            "project.add", .act { await $0.addProject() }, "projects.add",
            ["path": "/Users/demo/shared"]),
        // Advanced
        .set("anthropic.fallbacks", .toggle(false), "off"),
    ]

    /// The rows the terminal's round added that the Mac shows too (`SettingsCatalog.added`).
    static let added: [RowCase] = [
        .set("attachments.max_file_mb", .value(50), 50),
        .set("attachments.keep_days", .value(0), 0),
        .set("usage.record", .toggle(false), false),
        .set("secrets.store", .choose("A private file"), "file"),
        .set("local.idle_minutes", .value(0), 0),
        .set("mcp.max_tools_full", .value(20), 20),
        .set("mcp.max_tokens_full", .value(4000), 4000),
        .set("mcp.max_tools_lean", .value(0), 0),
        .set("mcp.max_tokens_lean", .value(500), 500),
        .set("mcp.idle_minutes", .value(30), 30),
        .set("agents.enabled", .toggle(false), false),
        .set("agents.local", .toggle(true), true),
        .set("agents.max_steps", .value(60), 60),
        .set("agents.timeout_secs", .value(600), 600),
        .set("agents.max_tokens", .value(0), 0),
        .set("agents.parallel", .value(2), 2),
        .set("agents.turn_max_tokens", .value(0), 0),
        .set("agents.turn_timeout_secs", .value(600), 600),
        .set("agents.turn_max_cost_usd", .value(2), 2),
        .set(
            "agents.tools", .act { await $0.addName("ls", to: "agents.tools") },
            ["bash", "fetch", "glob", "grep", "read", "ls"]),
        // plan-windows-shell: the allowlist's lists, a command's limits, the shell (listed
        // for Windows, never drawn on the Mac) and rewind of commands.
        .set(
            "sandbox.allow_sets", .act { await $0.setAllowSet("github", on: true) }, ["github"]),
        .set(
            "sandbox.allow_domains",
            .act { await $0.addName("internal.example.com", to: "sandbox.allow_domains") },
            ["internal.example.com"]),
        .set("shell.timeout_secs", .value(300), 300),
        .set("shell.max_timeout_secs", .value(1200), 1200),
        .set("shell.background_max", .value(4), 4),
        .set("shell.windows", .choose("PowerShell 7"), "pwsh"),
        .set(
            "shell.path", .act { await $0.setText(#"C:\Git\bin\bash.exe"#, for: "shell.path") },
            #"C:\Git\bin\bash.exe"#),
        .set("rewind.commands", .toggle(false), false),
        .set(
            "app.editor", .act { await $0.setText(" code -g {path}:{line} ", for: "app.editor") },
            "code -g {path}:{line}"),
    ]
}

@MainActor
@Suite("Settings rows write what 6.4 says")
struct SettingsRowsTests {
    @Test(
        "changing each row's control sends the stated key and value",
        arguments: RowCase.all + RowCase.added)
    func eachRow(_ c: RowCase) async throws {
        let (host, model) = try await SettingsFixture.playing()
        switch c.change {
        case .toggle(let on):
            let row = try #require(SettingsCatalog.row(c.row))
            #expect(model.isOn(row) != on, "\(c.row) is already \(on)")
            await model.toggle(row, on)
        case .choose(let label):
            let row = try #require(SettingsCatalog.row(c.row))
            let choice = try #require(row.choices.first { $0.label == label }, "\(label)")
            #expect(model.current(row) != choice.value, "\(c.row) is already \(label)")
            await model.change(row, to: choice.value)
        case .value(let value):
            let row = try #require(SettingsCatalog.row(c.row))
            #expect(model.current(row) != value, "\(c.row) is already \(value)")
            await model.change(row, to: value)
        case .act(let act):
            await act(model)
        }
        let calls = host.params(of: c.method)
        #expect(calls.last == c.params, "\(c.row): \(host.calls)")
        #expect(model.writeError == nil)
        if c.method == "settings.set", let key = c.params["key"]?.stringValue {
            #expect(model.value(key) == c.params["value"], "the control shows the new value")
        }
    }

    @Test("every row that stores a value is in the table, and the rest store nothing")
    func coverage() {
        let tested = Set((RowCase.all + RowCase.added).map(\.row))
        for row in SettingsCatalog.every {
            switch row.store {
            case .config, .prefsTheme, .prefsShowThinking:
                #expect(tested.contains(row.id), "\(row.id) has no case")
            case .none, .unavailable:
                #expect(!tested.contains(row.id), "\(row.id) stores nothing")
            }
        }
    }

    @Test("rows whose place the host does not have send nothing and say why")
    func unavailable() async throws {
        let renderer = try #require(SettingsCatalog.row("advanced.renderer"))
        #expect(renderer.eguiOnly)
        #expect(!SettingsCatalog.rows(in: .advanced).contains(renderer))
    }

    @Test("a write the host refuses shows its reason, and the control goes back")
    func refused() async throws {
        let (host, model) = try await SettingsFixture.playing { host in
            host.fail("settings.set", .badParams, "`app.density` must be comfortable or compact")
        }
        await model.change("app.density", to: "compact")
        #expect(model.writeError == "`app.density` must be comfortable or compact")
        #expect(model.string("app.density") == "comfortable")
        #expect(host.params(of: "settings.set").count == 1)
        model.dismissError()
        #expect(model.writeError == nil)
    }

    @Test("writes of one key go one at a time and end with the newest value")
    func newestLast() async throws {
        let (host, model) = try await SettingsFixture.playing { host in
            host.on(RPC.SettingsSet.self) { _ in
                try await Task.sleep(for: .milliseconds(20))
                return Empty()
            }
        }
        let first = Task { await model.set("context.warn_pct", 7) }
        for _ in 0..<1000 where host.params(of: "settings.set").isEmpty {
            try await Task.sleep(for: .milliseconds(1))
        }
        // Both wait behind 7, and 75 takes 71's place.
        await model.set("context.warn_pct", 71)
        await model.set("context.warn_pct", 75)
        await first.value
        let values = host.params(of: "settings.set").map { $0["value"] }
        #expect(values == [7, 75])
        #expect(model.int("context.warn_pct") == 75)
    }

    @Test("settings.get fills every page: values, keys, themes and projects")
    func load() async throws {
        let (_, model) = try await SettingsFixture.playing()
        #expect(model.settings?.file == "/Users/demo/.config/low/config.toml")
        #expect(model.string("permissions.default_mode") == "ask")
        #expect(model.list("permissions.allow") == ["read", "bash(cargo test*)"])
        #expect(model.int("context.warn_pct") == 70)
        #expect(
            model.keys.map(\.provider) == [
                "anthropic", "openai", "openrouter", "venice", "work-proxy",
            ])
        #expect(model.themeNames == ["low-dark", "low-light", "high-contrast", "mono", "sunset"])
        #expect(model.themes.count == 5)
        #expect(model.projects.map(\.name) == ["parsekit", "notes"])
        #expect(model.loadError == nil)
        #expect(model.isLoaded)
    }

    @Test("the defaults' choices: Default can always be chosen again")
    func defaults() async throws {
        let (_, model) = try await SettingsFixture.playing()
        let effort = try #require(SettingsCatalog.row("default_effort"))
        let none = try #require(effort.choices.first)
        #expect(none.label == "Default" && none.value == .null)
        #expect(model.reasonUnavailable(none, in: effort) == nil)
        await model.change(effort, to: "medium")
        #expect(model.reasonUnavailable(none, in: effort) == nil, "Default takes it out")
        #expect(
            effort.choices.map(\.label).dropFirst() == [
                "Off", "Low", "Medium", "High", "Extra high", "Max",
            ])
        #expect(model.modelChoices.map(\.model) == ["local/granite-4.2-3b"])
        #expect(model.modelChoices.first?.group == .local)
    }

    @Test("the port: Fixed writes nothing until a port is typed; Automatic takes it out")
    func port() async throws {
        let (host, model) = try await SettingsFixture.playing()
        #expect(!model.portIsFixed && model.portAutomaticReason == nil)
        model.choosePort(fixed: true)
        #expect(model.portIsFixed)
        #expect(host.calls.isEmpty)
        model.choosePort(fixed: false)
        #expect(!model.portIsFixed)
        await model.set("local.port", 8090)
        #expect(model.portIsFixed)
        #expect(model.portAutomaticReason == nil)
        model.choosePort(fixed: false)
        await model.portWrite?.value
        #expect(host.params(of: "settings.unset") == [["key": "local.port"]])
        #expect(!model.portIsFixed)
    }

    @Test("Default effort takes the key out of config.toml")
    func effortDefault() async throws {
        let (host, model) = try await SettingsFixture.playing()
        await model.set("default_effort", "high")
        await model.set("default_effort", .null)
        #expect(host.params(of: "settings.unset") == [["key": "default_effort"]])
        #expect(model.value("default_effort") == nil || model.value("default_effort") == .null)
    }

    // MARK: Parity with the egui app (12.7)

    /// `tests/fixtures/ui/settings-rows.json`, made from `low_view::app::settings::ROWS`.
    static func fixtureRows() throws -> JSONValue {
        let url = UsageFormatTests.ui.appendingPathComponent("settings-rows.json")
        return try JSONDecoder().decode(JSONValue.self, from: Data(contentsOf: url))
    }

    /// Rows whose choices the Mac labels its own way (12.4): keys drawn as symbols. Their
    /// values must still match.
    static let ownLabels: Set<String> = ["app.send_key"]
    /// Rows the Mac draws as a fact because the system decides (9.2): only where they sit
    /// and what they say must match.
    static let systemDecides: Set<String> = ["app.reduce_motion"]

    /// A catalog row as the fixture writes it.
    static func json(_ row: SettingRow) -> JSONValue {
        var out: [String: JSONValue] = [
            "id": .string(row.id), "section": .string(row.section.rawValue),
            "label": .string(row.label), "control": json(row.control),
        ]
        if let group = row.group { out["group"] = .string(group) }
        if let detail = row.detail { out["detail"] = .string(detail) }
        if let value = row.defaultValue { out["default"] = value }
        if row.eguiOnly {
            out["egui_only"] = true
        } else {
            out["store"] = json(row.store)
        }
        return .object(out)
    }

    static func json(_ control: SettingControl) -> JSONValue {
        func choices(_ kind: String, _ list: [SettingChoice]) -> JSONValue {
            let items: [JSONValue] = list.map { c in
                var o: [String: JSONValue] = ["value": c.value, "label": .string(c.label)]
                if let detail = c.detail { o["detail"] = .string(detail) }
                return .object(o)
            }
            return ["kind": .string(kind), "choices": .array(items)]
        }
        func kind(_ k: String) -> JSONValue { ["kind": .string(k)] }
        switch control {
        case .toggle(let on, let off): return ["kind": "toggle", "on": on, "off": off]
        case .segmented(let c): return choices("segmented", c)
        case .picker(let c): return choices("picker", c)
        case .radioCards(let c): return choices("radio_cards", c)
        case .number(let unit, let range):
            return [
                "kind": "number", "unit": .string(unit),
                "min": .number(Double(range.lowerBound)), "max": .number(Double(range.upperBound)),
            ]
        case .automaticOrNumber: return kind("port")
        case .themes: return kind("themes")
        case .themePicker: return kind("theme_picker")
        case .models: return kind("models")
        case .rules: return kind("rules")
        case .folders: return kind("folders")
        case .names: return kind("names")
        case .path: return kind("path")
        case .fact: return kind("fact")
        case .actions: return kind("actions")
        case .text(let placeholder): return ["kind": "text", "placeholder": .string(placeholder)]
        }
    }

    static func json(_ store: SettingStore) -> JSONValue {
        switch store {
        case .config(let key): ["config": .string(key)]
        case .prefsTheme: "prefs_theme"
        case .prefsShowThinking: "prefs_show_thinking"
        case .none: "none"
        case .unavailable(let what): ["unavailable": .string(what)]
        }
    }

    /// A row with its choices' labels left out, for the rows of `ownLabels`.
    static func withoutLabels(_ row: JSONValue) -> JSONValue {
        guard var o = row.objectValue, var control = o["control"]?.objectValue,
            case .array(let list)? = control["choices"]
        else { return row }
        control["choices"] = .array(
            list.map { c in
                var c = c.objectValue ?? [:]
                c["label"] = nil
                return .object(c)
            })
        o["control"] = .object(control)
        return .object(o)
    }

    @Test("the catalog lists the rows of settings-rows.json, in its order, as egui has them")
    func parity() throws {
        let fixture = try Self.fixtureRows()
        guard case .array(let rows)? = fixture["rows"] else {
            Issue.record("settings-rows.json has no rows")
            return
        }
        #expect(
            SettingsCatalog.rows.map(\.id) == rows.compactMap { $0["id"]?.stringValue },
            "the same rows in the same order")
        for expected in rows {
            guard let id = expected["id"]?.stringValue else { continue }
            guard let row = SettingsCatalog.row(id) else {
                Issue.record("\(id) is not in the Mac's catalog")
                continue
            }
            var mine = Self.json(row)
            var theirs = expected
            if Self.systemDecides.contains(id) {
                for key in ["id", "section", "label", "group"] {
                    #expect(mine[key] == theirs[key], "\(id): \(key)")
                }
                continue
            }
            if Self.ownLabels.contains(id) {
                mine = Self.withoutLabels(mine)
                theirs = Self.withoutLabels(theirs)
            }
            #expect(mine == theirs, "\(id)")
        }
    }

    @Test("each of the palette's composite settings names rows of its own section")
    func composites() throws {
        let fixture = try Self.fixtureRows()
        guard case .array(let composites)? = fixture["composites"] else {
            Issue.record("settings-rows.json has no composites")
            return
        }
        #expect(composites.count == 3)
        for composite in composites {
            let section = composite["section"]?.stringValue
            guard case .array(let ids)? = composite["rows"] else { continue }
            #expect(!ids.isEmpty)
            for id in ids.compactMap(\.stringValue) {
                let row = SettingsCatalog.row(id)
                #expect(row?.section.rawValue == section, "\(id) in \(section ?? "")")
            }
        }
    }
}
