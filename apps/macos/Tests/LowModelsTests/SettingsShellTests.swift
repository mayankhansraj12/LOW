import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The settings of LOW's shell and sandbox work (plan-windows-shell) on the Mac: the
/// network's three states and the allowlist's sets, the status's lines, the rows only
/// Windows shows, and rewind's bounds. The words are low_view's (words.json).
@MainActor
@Suite("Settings: the shell, the allowlist and rewind")
struct SettingsShellTests {
    static func words() throws -> [String: String] {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("tests/fixtures/ui/words.json")
        let json = try JSONSerialization.jsonObject(with: Data(contentsOf: url))
        return try #require((json as? [String: Any])?["words"] as? [String: String])
    }

    @Test("the words are low_view's")
    func sharedWords() throws {
        let w = try Self.words()
        #expect(
            SettingsCatalog.allowSets.map(\.label)
                == [
                    w["SET_RUST"], w["SET_NPM"], w["SET_PYTHON"], w["SET_GO"], w["SET_MAVEN"],
                    w["SET_RUBYGEMS"], w["SET_NUGET"], w["SET_GITHUB"],
                ].compactMap { $0 })
        #expect(SettingsCatalog.allowSets.last?.note == w["SET_GITHUB_NOTE"])
        #expect(SettingsCatalog.allowlistNeedsBwrap == w["ALLOWLIST_NEEDS_BWRAP"])
        #expect(SettingsCatalog.allowlistNotOnWindows == w["ALLOWLIST_NOT_ON_WINDOWS"])
        #expect(SettingsCatalog.readers == w["READERS"])
        let allowlist = try #require(w["NETWORK_ALLOWLIST"])
            .replacingOccurrences(of: "{sets}", with: "2")
            .replacingOccurrences(of: "{domains}", with: "3")
        #expect(SettingsCatalog.networkAllowlist(sets: 2, domains: 3) == allowlist)
        #expect(SettingsCatalog.row("shell.timeout_secs")?.label == w["COMMAND_TIME_LIMIT"])
        #expect(SettingsCatalog.row("shell.max_timeout_secs")?.label == w["COMMAND_LONGEST"])
    }

    @Test("a set's switch writes the sets in their order and keeps names LOW does not know")
    func sets() {
        #expect(SettingsCatalog.sets([], with: "npm", on: true) == ["npm"])
        #expect(SettingsCatalog.sets(["npm"], with: "rust", on: true) == ["rust", "npm"])
        #expect(SettingsCatalog.sets(["rust", "npm"], with: "rust", on: false) == ["npm"])
        #expect(
            SettingsCatalog.sets(["mine", "GitHub"], with: "go", on: true)
                == ["go", "github", "mine"])
        #expect(
            SettingsCatalog.allowSets.last?.line
                == "github.com, githubusercontent.com. GitHub can also receive data.")
    }

    @Test("the network has three states, and the Allowlist needs a sandbox that holds it")
    func network() async throws {
        let (_, model) = try await SettingsFixture.playing()
        let row = try #require(SettingsCatalog.row("sandbox.network"))
        #expect(row.choices.map(\.label) == ["Off", "On", "Allowlist"])
        #expect(model.current(row) == false)
        let allowlist = try #require(row.choices.last)
        let sandbox = SandboxModel(settings: model)
        sandbox.apply(SandboxStatus(kind: .seatbelt, state: .verified, enabled: true))
        #expect(model.reasonUnavailable(allowlist, in: row) == nil)
        sandbox.apply(SandboxStatus(kind: .landlock, state: .verified, enabled: true))
        #expect(model.reasonUnavailable(allowlist, in: row) == SettingsCatalog.allowlistNeedsBwrap)
        #expect(model.reasonUnavailable(row.choices[1], in: row) == nil)
    }

    @Test("the status says the allowlist and the readers")
    func statusLines() async throws {
        let (_, model) = try await SettingsFixture.playing()
        await model.set("sandbox.allow_sets", ["rust", "npm"])
        var status = SandboxStatus(kind: .seatbelt, state: .verified, enabled: true)
        #expect(model.sandboxLines(status).isEmpty)
        status.net = .allowlist
        status.readers = "seatbelt"
        #expect(
            model.sandboxLines(status) == [
                "network allowlist (2 sets, 0 domains)", "Attached-file readers: seatbelt",
            ])
    }

    @Test("the shell is Windows' alone; the limits and rewind are Advanced's")
    func advanced() async throws {
        let (_, model) = try await SettingsFixture.playing()
        let advanced = SettingsCatalog.rows(in: .advanced).map(\.id)
        #expect(!advanced.contains("shell.windows") && !advanced.contains("shell.path"))
        #expect(advanced.contains("shell.timeout_secs") && advanced.contains("rewind.commands"))
        #expect(!model.searchRows.contains { $0.id == "shell.windows" })
        #expect(SettingsCatalog.row("shell.windows")?.applies == .nextContext)
        #expect(SettingsCatalog.row("shell.timeout_secs")?.applies == .now)
        #expect(SettingsCatalog.row("ui.bell") == nil, "the bell is the terminal's")
        #expect(
            model.rewindBounds
                == "Not tracked in a project with more than 20,000 files that are not ignored, "
                + "or for a command whose scan takes over 1.5 s. A file over 2 MB is noted as "
                + "changed but not kept. Set in config.toml's [rewind].")
        await model.set("rewind.max_files", 5000)
        #expect(model.rewindBounds.contains("than 5,000 files"))
    }
}
