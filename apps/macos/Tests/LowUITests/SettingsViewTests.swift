import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

private struct HelloReply: Decodable {
    let result: Hello
}

/// The settings fixture on a FakeHost, with each theme `themes.list` names sent with its
/// resolved palette, as the real host sends them.
@MainActor
private func settingsModel(_ configure: (FakeHost) -> Void = { _ in }) async throws
    -> (FakeHost, SettingsModel)
{
    let host = FakeHost()
    FixturePlayer.install(try Fixture.named("settings"), on: host)
    var themes: [String: Theme] = [:]
    for name in ["low-dark", "low-light", "high-contrast", "mono", "sunset"] {
        let palette = Palette.builtin[name] ?? .lowLight
        themes[name] = try theme(name, palette)
    }
    let resolved = themes
    host.on(RPC.ThemesGet.self) { params in
        guard let theme = resolved[params.name] else {
            throw RPCError(.badParams, "unknown theme `\(params.name)`")
        }
        return theme
    }
    host.reply(
        RPC.ProjectsList.self,
        with: ProjectList(projects: [
            Project(
                id: "5c1e0a9f3b7d", path: "/Users/demo/code/parsekit", name: "parsekit",
                lastOpened: 0, pinned: true, trusted: true)
        ]))
    configure(host)
    let line = try #require(try Fixture.named("hello").lines.first { $0.method == nil })
    let hello = try line.decode(HelloReply.self).result
    let model = SettingsModel(client: host, env: .testing(hello: hello))
    model.system = SettingsSystem(isSet: { _ in false }, fileExists: { _ in true })
    await model.load()
    return (host, model)
}

/// A theme as `themes.get` sends it: its colours and its resolved palette.
private func theme(_ name: String, _ palette: Palette) throws -> Theme {
    let wire = try JSONDecoder().decode(ThemePalette.self, from: JSONEncoder().encode(palette))
    return Theme(name: name, dark: palette.dark, colors: wire.base, palette: wire)
}

@MainActor
@Suite("The Settings window")
struct SettingsViewTests {
    private func image(_ view: some View, width: CGFloat = 900, height: CGFloat = 640)
        -> NSBitmapImageRep?
    {
        let renderer = ImageRenderer(content: view.frame(width: width, height: height))
        renderer.scale = 1
        return renderer.cgImage.map(NSBitmapImageRep.init(cgImage:))
    }

    private func pixel(_ rep: NSBitmapImageRep, _ x: Int, _ y: Int) -> Rgb {
        var samples = [Int](repeating: 0, count: max(4, rep.samplesPerPixel))
        rep.getPixel(&samples, atX: x, y: y)
        return Rgb(
            UInt8(clamping: samples[0]), UInt8(clamping: samples[1]), UInt8(clamping: samples[2]))
    }

    /// Lay a view out in an offscreen window, as the app would.
    private func hosted(_ view: some View) -> NSView {
        let window = TestWindow(
            contentRect: NSRect(origin: .zero, size: Tokens.Layout.settingsWindowMacos),
            styleMask: [.titled], backing: .buffered, defer: true)
        let host = NSHostingView(rootView: view)
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        return host
    }

    @Test("every page renders in every palette, and lays out in a window")
    func pages() async throws {
        let (_, model) = try await settingsModel()
        for section in SettingsSection.allCases {
            model.open(section)
            for name in Palette.builtinNames {
                let look = try #require(Look(theme: name))
                let rendered = image(SettingsWindow(model: model).look(look))
                #expect(rendered != nil, "\(section) in \(name)")
            }
            let view = hosted(SettingsWindow(model: model).lowRoot(settings: model))
            #expect(view.frame.size == Tokens.Layout.settingsWindowMacos, "\(section)")
        }
    }

    @Test("the open rows render: a key being typed, a server, a conflict, a renamed project")
    func openRows() async throws {
        let (_, model) = try await settingsModel()
        model.editKey("openrouter")
        model.keyDraft = "test-key-not-real"
        model.addServer()
        model.open(.providers)
        #expect(image(SettingsWindow(model: model).lowRoot(settings: model)) != nil)
        model.keybindings.capture("view.inspector", chord: "cmd+b")
        model.open(.keybindings)
        #expect(image(SettingsWindow(model: model).lowRoot(settings: model)) != nil)
        model.startRenaming("5c1e0a9f3b7d")
        model.open(.projects)
        #expect(image(SettingsWindow(model: model).lowRoot(settings: model)) != nil)
        model.ruleDrafts["permissions.allow"] = "bash(cargo test"
        model.open(.permissions)
        #expect(image(SettingsWindow(model: model).lowRoot(settings: model)) != nil)
    }

    @Test("choosing a theme changes the look, and the window draws in it")
    func themeChangesLook() async throws {
        let (host, model) = try await settingsModel()
        #expect(Look(model.appearance(systemIsDark: true)).palette == .lowDark)
        let before = try #require(image(SettingsWindow(model: model).lowRoot(settings: model)))
        // The foot of the navigation is its `sidebar` fill.
        #expect(pixel(before, 110, 620) == Palette.lowDark.sidebar)

        await model.chooseTheme("low-light")
        #expect(host.params(of: "prefs.set") == [["theme": "low-light"]])
        #expect(Look(model.appearance(systemIsDark: true)).palette == .lowLight)
        let after = try #require(image(SettingsWindow(model: model).lowRoot(settings: model)))
        #expect(pixel(after, 110, 620) == Palette.lowLight.sidebar)

        // Density and text size come into the look the same way.
        await model.change("app.density", to: "compact")
        await model.change("app.text_scale", to: 125)
        let look = Look(model.appearance(systemIsDark: true))
        #expect(look.density == .compact && look.textScale == 1.25)
        #expect(look.size.control == (Tokens.Size.compact.control * 1.25).rounded())
    }

    @Test("a custom theme draws with the palette the host resolved")
    func customTheme() async throws {
        let (_, model) = try await settingsModel()
        await model.chooseTheme("sunset")
        // settingsModel() sends sunset with low-light's resolved colours.
        #expect(Look(model.appearance(systemIsDark: true)).palette == .lowLight)
        let card = ThemeCard.outline(isSelected: true, isHovered: false)
        #expect(card.role == .accent && card.width == Tokens.Stroke.focus)
        #expect(ThemeCard.descriptor("sunset", isSelected: true).state == .checked)
    }

    @Test("search dims sections without a match and highlights the rows that match")
    func searchLook() async throws {
        let (_, model) = try await settingsModel()
        model.query = "density"
        // A dimmed section's row is disabled, which NavRow draws in `text_disabled`.
        #expect(model.isDimmed(.general) && !model.isDimmed(.appearance))
        #expect(NavRow.foreground(state: ControlState(isEnabled: false)) == .textDisabled)
        #expect(NavRow.foreground(state: ControlState()) == .textMuted)
        #expect(SettingsHighlightLook.layer(model.isHighlighted("app.density")) == .accentSoft)
        #expect(SettingsHighlightLook.layer(model.isHighlighted("app.wrap_code")) == nil)
        model.open(.appearance)
        #expect(image(SettingsWindow(model: model).lowRoot(settings: model)) != nil)
    }

    @Test("a write the host refuses puts its reason in a banner that can be closed")
    func banner() async throws {
        let (_, model) = try await settingsModel { host in
            host.fail("settings.set", .badParams, "`app.density` must be comfortable or compact")
        }
        #expect(SettingsContent.banner(model) == nil)
        await model.change("app.density", to: "compact")
        let banner = try #require(SettingsContent.banner(model))
        #expect(banner.text == "`app.density` must be comfortable or compact")
        #expect(banner.kind == .error && banner.closes)
    }

    @Test("Copy diagnostics is enabled; an older host without the method disables it")
    func copyDiagnosticsButton() async throws {
        let (host, model) = try await settingsModel { $0.replyDiagnostics() }
        #expect(AdvancedPage.diagnosticsDisabled(model) == nil)
        model.open(.advanced)
        #expect(image(SettingsView(model: model)) != nil)
        await model.copyDiagnostics()
        #expect(AdvancedPage.diagnosticsDisabled(model) == nil)
        host.fail("app.diagnostics", .unsupported, "no such method")
        await model.copyDiagnostics()
        #expect(
            AdvancedPage.diagnosticsDisabled(model)
                == "Run low doctor in a terminal for the report.")
        #expect(image(SettingsView(model: model)) != nil)
    }

    @Test("a resolved palette converts to the generated Palette unchanged")
    func paletteFromWire() throws {
        for name in Palette.builtinNames {
            let palette = try #require(Palette.builtin[name])
            let wire = try JSONDecoder().decode(
                ThemePalette.self, from: JSONEncoder().encode(palette))
            #expect(Palette(wire: wire) == palette, "\(name)")
        }
        var broken = try JSONDecoder().decode(
            ThemePalette.self, from: JSONEncoder().encode(Palette.lowDark))
        broken.sidebar = "dark grey"
        #expect(Palette(wire: broken) == nil)
        let named = Theme(name: "high-contrast", dark: true, colors: Theme.lowDark.colors)
        #expect(Palette.resolved(named, name: "high-contrast") == .highContrast)
        let custom = Theme(name: "paper", dark: false, colors: Theme.lowDark.colors)
        #expect(Palette.resolved(custom, name: "paper") == .lowLight)
    }

    /// With `LOW_SETTINGS_OUT` set to a folder, writes each page in each palette there as
    /// PNG, drawn by AppKit so that fields and menus show too.
    @Test("snapshots for review")
    func snapshots() async throws {
        guard let out = ProcessInfo.processInfo.environment["LOW_SETTINGS_OUT"], !out.isEmpty
        else { return }
        let folder = URL(fileURLWithPath: out, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let (_, model) = try await settingsModel()
        model.editKey("openai")
        model.keyDraft = "test-key-not-real"
        model.keybindings.capture("view.inspector", chord: "cmd+b")
        for name in Palette.builtinNames {
            await model.chooseTheme(name)
            for section in SettingsSection.allCases {
                model.open(section)
                let view = SettingsWindow(model: model).lowRoot(settings: model)
                    .frame(width: 900, height: 1400)
                let data = try #require(png(view, size: CGSize(width: 900, height: 1400)))
                try data.write(to: folder.appendingPathComponent("settings-\(section)-\(name).png"))
            }
            // A search in progress: sections dimmed, matching rows highlighted.
            model.query = "theme"
            model.open(.appearance)
            let view = SettingsWindow(model: model).lowRoot(settings: model)
                .frame(width: 900, height: 1400)
            let data = try #require(png(view, size: CGSize(width: 900, height: 1400)))
            try data.write(to: folder.appendingPathComponent("settings-search-\(name).png"))
            model.query = ""
        }
    }

    private func png(_ view: some View, size: CGSize) -> Data? {
        let host = NSHostingView(rootView: view)
        let window = TestWindow(
            contentRect: NSRect(origin: .zero, size: size), styleMask: [.borderless],
            backing: .buffered, defer: false)
        window.contentView = host
        host.frame = NSRect(origin: .zero, size: size)
        host.layoutSubtreeIfNeeded()
        guard let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) else { return nil }
        host.cacheDisplay(in: host.bounds, to: rep)
        return rep.representation(using: .png, properties: [:])
    }

    @Test("the text size snaps to its steps")
    func textSteps() {
        #expect(Look.textStep(1.25) == 1.25)
        #expect(Look.textStep(0.86) == 0.85)
        #expect(Look.textStep(3) == 1.5)
    }

    @Test("the shortcuts of Settings have the defaults the keycaps show (7.1)")
    func shortcutDefaults() throws {
        for action in KeyAction.allCases {
            let shortcut = try #require(
                SettingsShortcut.all.first { $0.action == action.rawValue }, "\(action)")
            let chords = [action.defaultChord] + (action.alternateChord.map { [$0] } ?? [])
            #expect(shortcut.defaults == chords.map(\.wire), "\(action)")
        }
        // Every chord the model writes reads back as a keycap.
        for shortcut in SettingsShortcut.all {
            for chord in shortcut.defaults {
                #expect(KeyChord(wire: chord)?.wire == chord, "\(chord)")
            }
        }
    }
}

/// Settings › General › Attached files (plan-attachments 7.12).
extension SettingsViewTests {
    @Test("General has the attached files group, and Storage says what the store holds")
    func attachedFiles() async throws {
        let (host, model) = try await settingsModel { $0.replyAttach() }
        model.open(.general)
        let rows = SettingsCatalog.rows(in: .general).map(\.label)
        #expect(
            rows.contains("Image detail") && rows.contains("PDFs")
                && rows.contains("Remove location and camera details from images")
                && rows.contains("Storage"))
        #expect(
            SettingsCatalog.row("attachments.pdf")?.choices.map(\.label) == [
                "Automatic", "Always the original", "Always as text",
            ])
        await model.loadAttachUsage()
        let usage = try #require(model.attachUsage)
        #expect(SettingsModel.storageLine(usage) == "214 MB in 37 files · 12 are in no chat")
        #expect(SettingsModel.sweepQuestion(usage) == "Remove 12 files that no chat uses (80 MB)?")
        #expect(image(SettingsWindow(model: model).look(Look())) != nil)
        await model.sweepFiles()
        #expect(host.params(of: "attach.sweep").count == 1)
    }
}
