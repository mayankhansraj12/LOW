import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

@MainActor
@Suite("Settings: rules, shortcuts, search, themes, keys and projects")
struct SettingsBehaviourTests {
    // MARK: Rules

    @Test("a rule that does not parse stays in its field with the parser's message")
    func invalidRule() async throws {
        let (host, model) = try await SettingsFixture.playing()
        model.editRule("bash(cargo test", in: "permissions.allow")
        await model.addRule(to: "permissions.allow")
        #expect(host.params(of: "rules.check") == [["rule": "bash(cargo test"]])
        #expect(
            model.ruleErrors["permissions.allow"] == "missing `)` at the end of `bash(cargo test`")
        #expect(model.ruleDrafts["permissions.allow"] == "bash(cargo test")
        #expect(host.params(of: "settings.set").isEmpty)
        #expect(model.list("permissions.allow") == ["read", "bash(cargo test*)"])
        // Typing again clears the message until the rule is added again.
        model.editRule("bash(cargo test)", in: "permissions.allow")
        #expect(model.ruleErrors["permissions.allow"] == nil)
    }

    @Test("a rule that parses is added and its field is emptied; trash removes it")
    func validRule() async throws {
        let (host, model) = try await SettingsFixture.playing()
        model.editRule("  bash(cargo test*)  ", in: "permissions.ask")
        await model.addRule(to: "permissions.ask")
        #expect(host.params(of: "rules.check") == [["rule": "bash(cargo test*)"]])
        #expect(model.list("permissions.ask") == ["bash(cargo test*)"])
        #expect(model.ruleDrafts["permissions.ask"] == "")
        #expect(model.ruleErrors["permissions.ask"] == nil)
        await model.removeRule("bash(cargo test*)", from: "permissions.ask")
        #expect(model.list("permissions.ask") == [])
    }

    // MARK: Shortcuts

    @Test("a shortcut already in use shows the conflict until it is replaced")
    func shortcutConflict() {
        let keys = SettingsKeybindings()
        keys.capture("view.inspector", chord: "cmd+b")
        #expect(keys.conflict?.usedBy.action == "view.sidebar")
        #expect(keys.conflictTitle("view.inspector") == "Show or hide the sidebar")
        #expect(keys.shown("view.inspector") == "cmd+b")
        // Nothing changed yet.
        #expect(keys.chords("view.inspector").primary == "cmd+alt+b")
        #expect(keys.chords("view.sidebar").primary == "cmd+b")

        keys.replace()
        #expect(keys.conflict == nil)
        #expect(keys.chords("view.inspector").primary == "cmd+b")
        #expect(keys.chords("view.sidebar").primary == nil)
        #expect(keys.isChanged("view.inspector") && keys.isChanged("view.sidebar"))
        #expect(keys.bindings == [KeyBinding(action: "view.inspector", chord: "cmd+b")])
    }

    @Test("a second chord counts as in use; a free chord applies at once; reset goes back")
    func shortcutCapture() {
        let keys = SettingsKeybindings()
        // ⇧⌘P is the palette's second chord.
        keys.capture("app.models", chord: "cmd+shift+p")
        #expect(keys.conflictTitle("app.models") == "Command palette")
        keys.capture("app.models", chord: "cmd+alt+m")
        #expect(keys.conflict == nil)
        #expect(keys.chords("app.models").primary == "cmd+alt+m")
        #expect(keys.isChanged("app.models"))
        keys.capture("app.models", chord: nil)
        #expect(keys.chords("app.models").primary == nil)
        keys.reset("app.models")
        #expect(keys.chords("app.models").primary == "cmd+shift+m")
        #expect(!keys.isChanged("app.models"))
        keys.capture("app.quit", chord: "ctrl+q")
        keys.resetAll()
        #expect(keys.changed.isEmpty)
    }

    @Test("chords are compared in the one spelling of [keys]")
    func chordSpelling() {
        let cases: [(String, String?)] = [
            ("alt+cmd+i", "cmd+alt+i"), ("Shift+Cmd+P", "cmd+shift+p"),
            ("command+return", "cmd+enter"), ("ctrl+pagedown", "ctrl+page_down"),
            ("cmd++", "cmd++"), ("esc", "esc"), ("f12", "f12"), ("hyper+k", nil), ("", nil),
        ]
        for (chord, normal) in cases {
            #expect(SettingsChord.normalize(chord) == normal, "\(chord)")
        }
    }

    struct ChordVectors: Decodable {
        struct Case: Decodable {
            var input: String
            var canonical: String?
        }
        var chords: [Case]
    }

    @Test("the shared chord vectors read and print as the Rust keymap does")
    func sharedChordVectors() throws {
        let url = Fixture.directory.deletingLastPathComponent()
            .appendingPathComponent("ui/chords.json")
        let v = try JSONDecoder().decode(ChordVectors.self, from: Data(contentsOf: url))
        #expect(v.chords.count >= 20)
        for c in v.chords {
            #expect(SettingsChord.normalize(c.input) == c.canonical, "\(c.input)")
        }
    }

    @Test("a changed shortcut goes to keymap.set; [keys] from settings.get is loaded")
    func shortcutsAreWritten() async throws {
        let (host, model) = try await SettingsFixture.playing()
        let keys = model.keybindings
        keys.capture("app.models", chord: "alt+cmd+m")
        keys.capture("view.inspector", chord: "cmd+b")
        keys.replace()
        keys.reset("app.models")
        await model.keymapWritten()
        let sent = host.params(of: "keymap.set")
        #expect(
            sent == [
                ["action": "app.models", "chords": ["cmd+alt+m"]],
                ["action": "view.sidebar", "chords": []],
                ["action": "view.inspector", "chords": ["cmd+b"]],
                ["action": "app.models"],
            ])
        // The app's keymap follows at once.
        let palette = model.info.keymap.first { $0.action == "view.inspector" }
        #expect(palette?.chord == "cmd+b")
        keys.load(.object(["app.palette": .string("shift+cmd+p"), "turn.stop": .array([])]))
        #expect(keys.chords("app.palette").all == ["cmd+shift+p"])
        #expect(keys.chords("turn.stop").all.isEmpty)
        #expect(keys.isChanged("app.palette") && !keys.isChanged("view.inspector"))
    }

    @Test("the defaults of 7.1 are in one spelling and no two actions share a chord")
    func shortcutDefaults() {
        var seen: [String: String] = [:]
        // 7.1 leaves these without a default; the user may give them one.
        let unbound: Set<String> = ["session.fork", "queued.send_now", "composer.files"]
        for shortcut in SettingsShortcut.all {
            #expect(
                !shortcut.defaults.isEmpty || unbound.contains(shortcut.action),
                "\(shortcut.action)")
            for chord in shortcut.defaults {
                #expect(SettingsChord.normalize(chord) == chord, "\(chord)")
                #expect(seen[chord] == nil, "\(chord): \(shortcut.action) and \(seen[chord] ?? "")")
                seen[chord] = shortcut.action
            }
        }
        #expect(
            SettingsShortcutGroup.allCases.map(\.rawValue) == [
                "General", "Session", "Composer", "Approvals",
            ])
    }

    @Test("the table filters by title, name and chord")
    func shortcutFilter() {
        let keys = SettingsKeybindings()
        keys.query = "sidebar"
        #expect(
            keys.visible(in: .general).map(\.action) == [
                "view.sidebar", "session.goto_n", "sidebar.search",
            ])
        #expect(keys.visible(in: .session).isEmpty)
        keys.query = "inspector"
        #expect(
            keys.visible(in: .general).map(\.action) == ["view.inspector", "inspector.changes"])
        keys.query = "alt cmd b"
        #expect(keys.visible(in: .general).map(\.action) == ["view.inspector"])
        keys.query = ""
        #expect(keys.visible(in: .approvals).count == 3)
    }

    // MARK: Search

    @Test("search dims the sections without a match and highlights the rows that match")
    func search() async throws {
        let (_, model) = try await SettingsFixture.playing()
        #expect(SettingsSection.allCases.allSatisfy { !model.isDimmed($0) })
        model.query = "theme"
        #expect(model.isHighlighted("theme"))
        #expect(model.isHighlighted("ui.theme_light") && model.isHighlighted("ui.theme_dark"))
        #expect(!model.isHighlighted("app.density"))
        #expect(!model.isDimmed(.appearance))
        let dimmed = SettingsSection.allCases.filter { model.isDimmed($0) }
        #expect(dimmed == SettingsSection.allCases.filter { $0 != .appearance })

        model.query = "MEM"
        #expect(model.isHighlighted("app.low_memory") && model.isHighlighted("memory.files"))
        #expect(model.isHighlighted("local.gpu_headroom_mib"))
        #expect(!model.isDimmed(.context) && !model.isDimmed(.localModels))
        #expect(model.isDimmed(.general))

        // Section titles, providers, shortcuts and projects are searched too.
        model.query = "keyb"
        #expect(!model.isDimmed(.keybindings))
        model.query = "anthropic"
        #expect(model.isHighlighted("provider.anthropic") && !model.isDimmed(.providers))
        model.query = "sidebar"
        #expect(model.isHighlighted("shortcut.view.sidebar") && !model.isDimmed(.keybindings))
        model.query = "parsekit"
        #expect(model.isHighlighted("project.5c1e0a9f3b7d"))

        model.query = "   "
        #expect(model.search == .none)
        #expect(!model.isHighlighted("theme"))
    }

    @Test("the palette opens a setting's section with the row highlighted")
    func reveal() async throws {
        let (_, model) = try await SettingsFixture.playing()
        model.reveal("context.warn_pct")
        #expect(model.section == .context)
        #expect(model.isHighlighted("context.warn_pct"))
        model.open(.general)
        #expect(!model.isHighlighted("context.warn_pct"))
    }

    // MARK: Themes and the look

    @Test("choosing a theme saves it in ui.toml and changes the look at once")
    func chooseTheme() async throws {
        let (host, model) = try await SettingsFixture.playing()
        #expect(model.appearance(systemIsDark: true).themeName == "low-dark")
        await model.chooseTheme("low-light")
        #expect(host.params(of: "prefs.set") == [["theme": "low-light"]])
        #expect(model.info.theme.name == "low-light")
        let look = model.appearance(systemIsDark: true)
        #expect(look.themeName == "low-light")
        #expect(look.theme?.colors.background == "#ffffff")
    }

    @Test("a theme the host refuses leaves the look as it was")
    func themeRefused() async throws {
        let (_, model) = try await SettingsFixture.playing { host in
            host.fail("prefs.set", .badParams, "unknown theme `sunset`")
        }
        await model.chooseTheme("sunset")
        #expect(model.info.theme.name == "low-dark")
        #expect(model.writeError == "unknown theme `sunset`")
    }

    @Test("the look follows the system with the light and dark themes, and NO_COLOR")
    func appearance() async throws {
        let (_, model) = try await SettingsFixture.playing()
        await model.change("ui.follow_system", to: true)
        #expect(model.appearance(systemIsDark: false).themeName == "low-light")
        #expect(model.appearance(systemIsDark: false).theme?.dark == false)
        #expect(model.appearance(systemIsDark: true).themeName == "low-dark")
        await model.change("app.density", to: "compact")
        await model.change("app.text_scale", to: 125)
        let look = model.appearance(systemIsDark: true)
        #expect(look.density == "compact" && look.textScale == 1.25)
        model.system = SettingsSystem(isSet: { $0 == "NO_COLOR" }, fileExists: { _ in true })
        #expect(model.noColor)
        #expect(model.appearance(systemIsDark: true).themeName == "mono")
    }

    @Test("low-memory mode states what it is and why")
    func lowMemory() async throws {
        let (_, model) = try await SettingsFixture.playing()
        #expect(!model.lowMemoryOn)
        #expect(model.lowMemoryState == "Off: this computer has 16 GB of memory.")
        await model.change("app.low_memory", to: "on")
        #expect(model.lowMemoryOn && model.lowMemoryState == "On.")
        #expect(model.appearance(systemIsDark: true).lowMemory)

        var small = try SettingsFixture.hello()
        small.lowMemory = true
        small.totalRamMb = 8192
        let (_, eight) = try await SettingsFixture.playing(hello: small)
        #expect(eight.lowMemoryState == "On: this computer has 8 GB of memory.")
    }

    // MARK: Providers and keys

    @Test("the providers card says where each key comes from")
    func providers() async throws {
        let (host, model) = try await SettingsFixture.playing()
        let rows = model.providers
        #expect(rows.map(\.name) == ["Anthropic", "OpenAI", "OpenRouter", "Venice", "work-proxy"])
        #expect(
            rows.map(model.statusLine) == [
                "Key in the keychain", "Key from OPENAI_API_KEY in your environment", "No key",
                "No key", "Key in credentials.toml",
            ])

        await model.probe()
        #expect(
            host.params(of: "jobs.start") == [
                ["spec": ["kind": "list_models", "provider": "ollama"]]
            ])
        #expect(model.servers["ollama"] == .probing)
        host.emit(.job(SettingsFixture.modelList(1, "ollama", ["qwen3.5:4b", "granite4.2:3b"])))
        await host.settle()
        let ollama = try #require(model.providers.last)
        #expect(ollama.name == "Ollama")
        #expect(model.statusLine(ollama) == "127.0.0.1:11434 · running · 2 models")
        #expect(model.modelChoices.map(\.model).contains("ollama/qwen3.5:4b"))
        // Once per window.
        await model.probe()
        #expect(host.params(of: "jobs.start").count == 1)
    }

    @Test("Test checks the stored key; a key that works was last tested today")
    func testKey() async throws {
        let (host, model) = try await SettingsFixture.playing()
        await model.testKey("anthropic")
        #expect(model.keyTests["anthropic"] == .testing)
        host.emit(
            .job(SettingsFixture.keyCheck(1, "anthropic", .works, models: ["claude-opus-5-5"])))
        await host.settle()
        let anthropic = try #require(model.providers.first)
        #expect(model.statusLine(anthropic) == "Key in the keychain · last tested today")
        #expect(model.modelChoices.map(\.model).contains("anthropic/claude-opus-5-5"))
        guard case .done(.works, let message, _) = model.keyTests["anthropic"] else {
            Issue.record("expected a finished check, got \(String(describing: model.keyTests))")
            return
        }
        #expect(message == "the key works")
    }

    @Test("Save and test stores the key once, keeps the row open while it is checked")
    func saveKey() async throws {
        let (host, model) = try await SettingsFixture.playing()
        model.editKey("openrouter")
        model.keyDraft = "test-key-not-real"
        await model.saveAndTestKey()
        #expect(
            host.params(of: "keys.set") == [["provider": "openrouter", "key": "test-key-not-real"]])
        // The check names the provider only: the host uses the key it stored.
        #expect(
            host.params(of: "jobs.start") == [
                ["spec": ["kind": "validate_key", "provider": "openrouter"]]
            ])
        #expect(model.editingKey == "openrouter")
        #expect(model.keyTests["openrouter"] == .testing)
        // The key went out in keys.set and nowhere else.
        let mentions = host.calls.filter { "\($0.params)".contains("test-key-not-real") }
        #expect(mentions.map(\.method) == ["keys.set"])

        host.emit(.job(SettingsFixture.keyCheck(1, "openrouter", .works)))
        await host.settle()
        #expect(model.editingKey == nil)
        #expect(model.keyDraft.isEmpty)
    }

    @Test("a key the host cannot store keeps the row open with its reason")
    func keyRefused() async throws {
        let (host, model) = try await SettingsFixture.playing { host in
            host.fail("keys.set", .badParams, "keys.set: the key is empty")
        }
        model.editKey("openai")
        model.keyDraft = "x"
        await model.saveAndTestKey()
        #expect(model.keyError == "keys.set: the key is empty")
        #expect(model.editingKey == "openai")
        #expect(host.params(of: "jobs.start").isEmpty)
        model.cancelKey()
        #expect(model.editingKey == nil && model.keyDraft.isEmpty && model.keyError == nil)
    }

    @Test("a custom server is added type first, then its address, then its key")
    func addServer() async throws {
        let (host, model) = try await SettingsFixture.playing()
        model.addServer()
        model.serverDraft?.name = "lab"
        model.serverDraft?.address = "http://10.0.0.5:8000/v1"
        model.serverDraft?.key = "lab-key-not-real"
        await model.saveServer()
        #expect(
            host.params(of: "settings.set") == [
                ["key": "providers.lab.type", "value": "openai-compatible"],
                ["key": "providers.lab.base_url", "value": "http://10.0.0.5:8000/v1"],
            ])
        #expect(host.params(of: "keys.set") == [["provider": "lab", "key": "lab-key-not-real"]])
        #expect(model.serverDraft == nil)
        #expect(
            host.params(of: "jobs.start").last == [
                "spec": ["kind": "list_models", "provider": "lab"]
            ])
    }

    @Test("Remove takes a custom server's table out of config.toml, and its stored key")
    func removeServer() async throws {
        let (host, model) = try await SettingsFixture.playing { host in
            host.on(RPC.SettingsUnset.self) { _ in Empty() }
            host.on(RPC.KeysRemove.self) { _ in Empty() }
            host.reply(
                RPC.KeysStatus.self,
                with: KeyList(keys: [KeyStatus(provider: "lab", source: .keychain)]))
        }
        await model.load()
        var changed: [String] = []
        model.hooks.changed = { changed.append($0) }
        await model.removeServer("lab")
        #expect(host.params(of: "settings.unset") == [["key": "providers.lab"]])
        #expect(host.params(of: "keys.remove") == [["provider": "lab"]])
        #expect(model.writeError == nil)
        #expect(changed == ["providers"])

        // A key from the environment stays; one the host refuses says why.
        host.reply(
            RPC.KeysStatus.self,
            with: KeyList(keys: [KeyStatus(provider: "lab", source: .env, env: "LAB_KEY")]))
        await model.load()
        host.clearCalls()
        await model.removeServer("lab")
        #expect(host.params(of: "keys.remove").isEmpty)
        host.fail("settings.unset", .io, "config.toml could not be written")
        await model.removeServer("lab")
        #expect(model.writeError == "config.toml could not be written")
    }

    // MARK: Projects

    @Test("trusting a project asks first; not trusting applies at once")
    func trust() async throws {
        let (host, model) = try await SettingsFixture.playing()
        await model.setTrusted(SettingsFixture.notes, true)
        #expect(model.confirmingTrust == SettingsFixture.notes)
        #expect(host.params(of: "projects.update").isEmpty)
        model.confirmingTrust = nil
        await model.setTrusted(SettingsFixture.parsekit, false)
        #expect(host.params(of: "projects.update") == [["id": "5c1e0a9f3b7d", "trusted": false]])
        #expect(model.projects.first?.trusted == false)
    }

    @Test("a project change the host refuses goes back, with the reason in the banner")
    func projectRefused() async throws {
        let (_, model) = try await SettingsFixture.playing { host in
            host.fail("projects.update", .unknownProject, "no project has the id 9a2f61c04e88")
        }
        await model.setPinned(SettingsFixture.notes, true)
        #expect(model.projects.last?.pinned == false)
        #expect(model.writeError == "no project has the id 9a2f61c04e88")
    }

    @Test("a folder that is gone is shown as missing; projects_changed lists them again")
    func missingFolder() async throws {
        let (host, model) = try await SettingsFixture.playing()
        model.system = SettingsSystem(
            isSet: { _ in false }, fileExists: { $0 != "/Users/demo/notes" })
        #expect(model.projects.map(model.isMissing) == [false, true])
        host.emit(.app(.projectsChanged))
        await host.settle()
        for _ in 0..<100 where host.params(of: "projects.list").isEmpty {
            try await Task.sleep(for: .milliseconds(1))
        }
        #expect(host.params(of: "projects.list").count == 1)
    }

    @Test("Locate… moves a missing project to the folder chosen")
    func locate() async throws {
        let (host, model) = try await SettingsFixture.playing()
        model.system = SettingsSystem(
            isSet: { _ in false }, fileExists: { $0 != "/Users/demo/notes" })
        #expect(model.isMissing(model.projects[1]))
        (model.env.folders as? FixedFolderPicker)?.folder = URL(fileURLWithPath: "/Users/demo/n2")
        await model.locate(SettingsFixture.notes)
        #expect(host.params(of: "projects.update").last?["path"] == "/Users/demo/n2")
        #expect(model.projects[1].path == "/Users/demo/n2")
        #expect(!model.isMissing(model.projects[1]))
    }

    // MARK: Facts and files

    @Test("facts from this computer, and the files of Advanced")
    func facts() async throws {
        let (_, model) = try await SettingsFixture.playing()
        #expect(model.lowCommandInstalled && !model.hfTokenSet && !model.noColor)
        model.system = SettingsSystem(isSet: { $0 == "HF_TOKEN" }, fileExists: { _ in false })
        #expect(model.hfTokenSet && !model.lowCommandInstalled)
        #expect(
            model.files.map(\.label) == [
                "config.toml", "The themes folder", "Sessions", "Logs", "credentials.toml",
            ])
        #expect(
            model.files.map(\.path).prefix(4) == [
                "/Users/demo/.config/low/config.toml", "/Users/demo/.config/low/themes",
                "/Users/demo/.local/state/low/sessions", "/Users/demo/.local/state/low/logs",
            ])
        let credentials = try #require(model.files.last)
        #expect(!credentials.canOpen && credentials.path.isEmpty)
        model.open(credentials)
        model.open(model.files[0])
        let opened = (model.env.urls as? RecordingURLOpener)?.opened.map(\.path)
        #expect(opened == ["/Users/demo/.config/low/config.toml"])
        #expect(model.modelsFolder == "/Users/demo/.local/share/low/models")
    }

    @Test("the engine's state follows the connection")
    func engine() async throws {
        let (_, model) = try await SettingsFixture.playing()
        #expect(model.engineRunning)
        model.apply(.disconnected(reason: "exited", stderrTail: []))
        #expect(!model.engineRunning)
        model.apply(.reconnected)
        #expect(model.engineRunning)
    }

    // MARK: Keys kept out of sight

    @Test("closing the window drops a key typed and not saved")
    func windowClosed() async throws {
        let (host, model) = try await SettingsFixture.playing()
        model.editKey("openrouter")
        model.keyDraft = "test-key-not-real"
        model.addServer()
        model.serverDraft?.key = "lab-key-not-real"
        model.windowClosed()
        #expect(model.editingKey == nil && model.keyDraft.isEmpty)
        #expect(model.serverDraft == nil)
        #expect(host.calls.isEmpty)
    }

    @Test("a server row being typed prints without its key")
    func draftDescription() {
        var draft = SettingsServerDraft(name: "lab", address: "http://10.0.0.5:8000/v1")
        draft.key = "lab-key-not-real"
        for text in [String(describing: draft), String(reflecting: draft), dumped(draft)] {
            #expect(!text.contains("lab-key-not-real"), "\(text)")
            #expect(text.contains("lab"))
        }
    }

    // MARK: Diagnostics

    @Test("Copy diagnostics copies the host's report and toasts; an older host disables it")
    func copyDiagnostics() async throws {
        let report = FakeHost.diagnosticsReport
        let (host, model) = try await SettingsFixture.playing { $0.replyDiagnostics() }
        var toasts: [Toast] = []
        model.hooks.toast = { toasts.append($0) }
        await model.copyDiagnostics()
        #expect(host.params(of: "app.diagnostics") == [[:]])
        #expect((model.env.clipboard as? MemoryClipboard)?.contents == report)
        #expect(toasts.map(\.title) == ["Copied the diagnostics"])
        #expect(toasts.first?.kind == .success && toasts.first?.message == nil)
        #expect(!model.copyingDiagnostics && !model.diagnosticsUnsupported)

        // A failure says why, and the button stays.
        host.fail("app.diagnostics", .io, "the report could not be made")
        await model.copyDiagnostics()
        #expect(toasts.last?.kind == .error)
        #expect(toasts.last?.title.contains("the report could not be made") == true)
        #expect(!model.diagnosticsUnsupported)

        // An older host: no toast, and the button is disabled with its reason.
        host.fail("app.diagnostics", .unsupported, "unknown method `app.diagnostics`")
        await model.copyDiagnostics()
        #expect(toasts.count == 2)
        #expect(model.diagnosticsUnsupported)
        await model.copyDiagnostics()
        #expect(host.params(of: "app.diagnostics").count == 3)
        // A host from before the method answers `unknown_method`: the same.
        let (old, older) = try await SettingsFixture.playing { host in
            host.fail("app.diagnostics", .unknownMethod, "unknown method `app.diagnostics`")
        }
        await older.copyDiagnostics()
        #expect(old.params(of: "app.diagnostics").count == 1)
        #expect(older.diagnosticsUnsupported)
    }

    private func dumped(_ value: some Any) -> String {
        var out = ""
        dump(value, to: &out)
        return out
    }

    // MARK: Before and after the window

    @Test("projects are listed again only once the window has read them")
    func projectsChangedBeforeLoad() async throws {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("settings"), on: host)
        let model = SettingsModel(client: host, env: .testing())
        model.apply(.app(.projectsChanged))
        try await Task.sleep(for: .milliseconds(20))
        #expect(host.calls.isEmpty)
    }

    @Test("each time the window opens the servers are asked again")
    func probeAgain() async throws {
        let (host, model) = try await SettingsFixture.playing()
        await model.probe()
        await model.probe()
        #expect(host.params(of: "jobs.start").count == 1)
        await model.load()
        await model.probe()
        #expect(host.params(of: "jobs.start").count == 2)
    }
}
