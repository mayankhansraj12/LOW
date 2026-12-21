import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// The palette mockup's scene: the session on screen waits for an approval; dotfiles holds
/// the "com" session.
@MainActor
private func catalog(current: SessionID? = "s1") -> PaletteCatalog {
    let rows: [(String, String, String, SessionStatus)] = [
        ("s1", "Fix flaky parser test", "api-server", .needsApproval),
        ("s2", "Add retry to the fetch client", "api-server", .running),
        ("s3", "Upgrade dependencies", "api-server", .finished),
        ("s4", "Draft the 0.4 changelog", "notes-site", .failed),
        ("s5", "Check for dead links", "notes-site", .idle),
        ("s6", "Speed up zsh completion", "dotfiles", .finished),
        ("s7", "Tidy the git aliases", "dotfiles", .asked),
    ]
    let sessions = rows.enumerated().map { i, row in
        PaletteSession(
            id: SessionID(row.0), title: row.1, project: ProjectID(row.2), projectName: row.2,
            status: row.3, updated: 100 - i)
    }
    let projects = ["api-server", "notes-site", "dotfiles"].enumerated().map {
        Project(
            id: ProjectID($0.element), path: "/Users/demo/code/" + $0.element, name: $0.element,
            lastOpened: 3 - $0.offset)
    }
    return PaletteCatalog(
        sessions: sessions, projects: projects, current: current, recent: ["s1", "s6", "s3"],
        commands: [
            CommandInfo(name: "/compact", about: "summarise the conversation to free context"),
            CommandInfo(name: "/context", about: "what is in the context window and what it costs"),
            CommandInfo(
                name: "/pin", args: "<text>",
                about: "keep a note in mind for the rest of the session"),
        ])
}

@MainActor
private func palette(_ query: String = "") -> PaletteModel {
    let model = PaletteModel(client: FakeHost(), env: .testing())
    model.catalog = catalog()
    model.query = query
    return model
}

@MainActor
@Suite("The palette and switcher views")
struct PaletteViewTests {
    private func image(_ view: some View, look: Look) throws -> NSBitmapImageRep {
        let renderer = ImageRenderer(content: view.look(look))
        renderer.scale = 1
        let cg = try #require(renderer.cgImage)
        return NSBitmapImageRep(cgImage: cg)
    }

    private func distinctColors(_ rep: NSBitmapImageRep) -> Int {
        var seen = Set<[Int]>()
        for x in stride(from: 0, to: rep.pixelsWide, by: 5) {
            for y in stride(from: 0, to: rep.pixelsHigh, by: 5) {
                var samples = [Int](repeating: 0, count: max(4, rep.samplesPerPixel))
                rep.getPixel(&samples, atX: x, y: y)
                seen.insert(Array(samples.prefix(3)))
            }
        }
        return seen.count
    }

    @Test(
        "the palette renders in every palette and density, as wide as its token",
        arguments: Palette.builtinNames)
    func paletteRenders(theme: String) throws {
        for density in Density.allCases {
            let look = try #require(Look(theme: theme, density: density))
            for query in ["", "com", ">th", "/co", "xyzzy"] {
                let rep = try image(PaletteView(model: palette(query)), look: look)
                #expect(rep.pixelsWide == Int(Tokens.Layout.paletteW), "\(theme) \(query)")
                #expect(rep.pixelsHigh <= Int(Tokens.Layout.paletteMaxH))
                #expect(distinctColors(rep) > 4, "\(theme) \(density) '\(query)' is nearly blank")
            }
        }
    }

    @Test("a step shows its chip and its choices")
    func stepRenders() throws {
        let model = palette("switch theme")
        model.choose()
        #expect(model.step == .theme)
        let rep = try image(PaletteView(model: model), look: Look())
        #expect(rep.pixelsWide == Int(Tokens.Layout.paletteW))
        #expect(distinctColors(rep) > 4)
    }

    @Test("the switcher renders its rows, 420 wide", arguments: Palette.builtinNames)
    func switcherRenders(theme: String) throws {
        let look = try #require(Look(theme: theme))
        let switcher = SwitcherModel(catalog())
        let rep = try image(SessionSwitcherView(model: switcher), look: look)
        #expect(rep.pixelsWide == Int(Tokens.Layout.switcherW))
        let rows = CGFloat(switcher.rows.count) * look.size.paletteRow + 2 * Tokens.Space.sp4
        #expect(rep.pixelsHigh == Int(rows))
        #expect(distinctColors(rep) > 4)
    }

    @Test("the overlay lays out over a window with the palette open and closed")
    func overlay() async throws {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("chat_basic"), on: host)
        let app = AppModel(client: host, env: .testing())
        await app.start()
        let root = Color.clear.frame(width: 1000, height: 700).paletteOverlay(app) { _ in }
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1000, height: 700), styleMask: [.titled],
            backing: .buffered, defer: true)
        let view = NSHostingView(rootView: root)
        window.contentView = view
        view.layoutSubtreeIfNeeded()
        app.openPalette { _ in }
        app.palette?.query = "what"
        view.layoutSubtreeIfNeeded()
        #expect(app.palette?.items.first?.title == "What does this project do?")
        app.closePalette()
        view.layoutSubtreeIfNeeded()
        #expect(app.palette == nil)
    }

    @Test("the results are as tall as their rows, up to what 440 leaves")
    func heights() {
        let look = Look()
        let few = palette("/co")
        let height = PaletteView.resultsHeight(few.groups, empty: false, look: look)
        #expect(
            height == Tokens.Space.sp8 + PaletteView.headHeight(look) + 2 * look.size.paletteRow)
        let all = palette(">")
        #expect(
            PaletteView.resultsHeight(all.groups, empty: false, look: look)
                <= PaletteView.maxResultsHeight(look))
        #expect(
            PaletteView.maxResultsHeight(look) + PaletteView.inputHeight(look)
                + PaletteView.footHeight(look) + 2 == Tokens.Layout.paletteMaxH)
        #expect(PaletteView.pageRows(look) >= 1)
        // A long list scrolls instead of growing.
        let model = palette("e")
        #expect(
            PaletteView.contentHeight(model.groups, empty: false, look: look)
                > PaletteView.maxResultsHeight(look))
    }

    /// Bug 22: a list that scrolls shows a whole number of heads and rows, never one cut
    /// by the foot.
    @Test("the list is a whole number of rows high")
    func theListIsAWholeNumberOfRows() {
        for look in [Look(), Look(density: .compact)] {
            let model = palette("e")
            let fitted = PaletteView.fittedHeight(model.groups, empty: false, look: look)
            #expect(fitted <= PaletteView.maxResultsHeight(look))
            var heights: [CGFloat] = []
            for group in model.groups {
                heights.append(PaletteView.headHeight(look))
                heights += group.items.map { _ in look.size.paletteRow }
            }
            // The fitted height is the top padding and a prefix of the elements, whole.
            var sum = Tokens.Space.sp4
            var whole = false
            for h in heights {
                if abs(sum - fitted) < 0.01 {
                    whole = true
                    break
                }
                sum += h
            }
            #expect(whole)
            // And the next element would not fit.
            #expect(
                fitted + look.size.paletteRow > PaletteView.maxResultsHeight(look) - 0.01
                    || fitted + PaletteView.headHeight(look) > PaletteView.maxResultsHeight(look))
        }
    }

    @Test("matched letters are drawn in accent at weight 600")
    func highlight() throws {
        let model = palette("com")
        let item = try #require(model.items.first { $0.title == "Copy the resume command" })
        let look = Look()
        let title = PaletteRow.title(item, look: look)
        let accented = title.runs.filter { $0.foregroundColor == look.color(.accent) }
            .map { String(title[$0.range].characters) }
        #expect(accented.joined() == "com")
        #expect(item.matched == [16, 17, 18])
    }

    @Test("descriptors: a dialog named Command palette; rows say their project and state")
    func descriptors() throws {
        #expect(PaletteView.descriptor == A11yDescriptor(.dialog, "Command palette"))
        let model = palette("speed")
        let session = try #require(model.current)
        #expect(
            PaletteRow.descriptor(session, isCurrent: true)
                == A11yDescriptor(
                    .button, "Speed up zsh completion", value: "dotfiles, Finished",
                    state: .selected))
        #expect(PaletteRow.subtitle(session) == "dotfiles · finished")
        model.query = ">new session"
        let action = try #require(model.current)
        #expect(PaletteRow.descriptor(action, isCurrent: false).shortcut == "⌘N")
        let rebound = Keymap([KeyBinding(action: "session.new", chord: "cmd+shift+o")])
        #expect(PaletteRow.descriptor(action, isCurrent: false, keymap: rebound).shortcut == "⇧⌘O")
        let row = SwitcherModel(catalog()).rows[0]
        #expect(
            SessionSwitcherView.descriptor(row, isHighlighted: false)
                == A11yDescriptor(
                    .row, "Fix flaky parser test", value: "api-server, Needs approval"))
    }

    @Test("the palette's numbers are the token file's")
    func tokens() {
        #expect(PaletteLimits.sessions == Tokens.Limits.paletteSessions)
        #expect(PaletteLimits.actions == Tokens.Limits.paletteActions)
        #expect(PaletteLimits.commands == Tokens.Limits.paletteCommands)
        #expect(PaletteLimits.projects == Tokens.Limits.paletteProjects)
        #expect(PaletteLimits.settings == Tokens.Limits.paletteSettings)
        #expect(PaletteLimits.switcher == Tokens.Limits.switcherSessions)
        #expect(PaletteOption.textSizePercents.map { CGFloat($0) / 100 } == Tokens.TextScale.steps)
        #expect(PaletteOption.builtinThemes == Palette.builtinNames)
    }

    @Test("every icon is one of 3.9 and every keyboard-map action is one of 7.1")
    func names() {
        for action in PaletteAction.all {
            #expect(Icon(rawValue: action.icon) != nil, "\(action.id): \(action.icon)")
            #expect(action.hasShortcut == (KeyAction(rawValue: action.id) != nil), "\(action.id)")
        }
        for step in PaletteStep.allCases {
            #expect(Icon(rawValue: step.icon) != nil)
        }
        for item in palette("s").items + palette("").items {
            #expect(Icon(rawValue: item.icon) != nil, "\(item.id)")
        }
        // Left out on purpose: the palette itself, the switcher, and "Session 1 to 9".
        let listed = Set(PaletteAction.keyboardMap.map(\.id))
        let missing = KeyAction.allCases.map(\.rawValue).filter { !listed.contains($0) }
        #expect(missing == ["app.palette", "session.switcher"])
    }

    @Test("keys: Mod+K toggles; Ctrl+Tab opens the switcher, Tab and Shift+Tab move, Ctrl up opens")
    func keys() {
        typealias Input = PaletteKeys.Input
        let keymap = Keymap()
        func effect(_ input: Input, switching: Bool = false) -> PaletteKeys.Effect {
            PaletteKeys.effect(of: input, switching: switching, keymap: keymap)
        }
        func down(_ key: KeyChord.Key, _ modifiers: KeyChord.Modifiers = []) -> Input {
            Input(isKeyDown: true, chord: KeyChord(key, modifiers), modifiers: modifiers)
        }
        func flags(_ modifiers: KeyChord.Modifiers) -> Input {
            Input(isKeyDown: false, chord: nil, modifiers: modifiers)
        }
        #expect(effect(down(.character("k"), .command)) == .togglePalette)
        #expect(effect(down(.character("p"), [.shift, .command])) == .togglePalette)
        #expect(effect(down(.character("k"))) == .pass)
        #expect(effect(down(.tab, .control)) == .begin(backwards: false))
        #expect(effect(down(.tab, [.control, .shift])) == .begin(backwards: true))
        #expect(effect(down(.tab)) == .pass)
        #expect(effect(down(.tab, .control), switching: true) == .next)
        #expect(effect(down(.tab, [.control, .shift]), switching: true) == .previous)
        #expect(effect(down(.escape, .control), switching: true) == .cancel)
        #expect(effect(down(.character("x"), .control), switching: true) == .pass)
        #expect(effect(flags([.control, .shift]), switching: true) == .pass)
        #expect(effect(flags([.shift]), switching: true) == .release)
        #expect(effect(flags([]), switching: false) == .pass)
        // A rebound palette key replaces both of 7.1's; the switcher follows its binding.
        let rebound = Keymap([
            KeyBinding(action: "app.palette", chord: "cmd+j"),
            KeyBinding(action: "session.switcher", chord: "alt+tab"),
        ])
        #expect(PaletteKeys.paletteChords(rebound) == [KeyChord(.character("j"), .command)])
        #expect(
            PaletteKeys.effect(of: down(.tab, .option), switching: false, keymap: rebound)
                == .begin(backwards: false))
        #expect(PaletteKeys.effect(of: flags([]), switching: true, keymap: rebound) == .release)
    }

    /// With `LOW_PALETTE_OUT` set to a folder, writes the palette and the switcher as PNG,
    /// drawn by AppKit so the input shows too.
    @Test("snapshots for review")
    func snapshots() throws {
        guard let out = ProcessInfo.processInfo.environment["LOW_PALETTE_OUT"], !out.isEmpty else {
            return
        }
        let folder = URL(fileURLWithPath: out, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        for name in Palette.builtinNames {
            let look = try #require(Look(theme: name))
            for (label, query) in [
                ("empty", ""), ("com", "com"), ("actions", ">th"), ("commands", "/co"),
            ] {
                let view = PaletteView(model: palette(query)).padding(24).background(
                    look.color(.background))
                try png(view.look(look)).write(
                    to: folder.appendingPathComponent("palette-\(name)-\(label).png"))
            }
            let switcher = SessionSwitcherView(model: SwitcherModel(catalog())).padding(24)
                .background(look.color(.background))
            try png(switcher.look(look)).write(
                to: folder.appendingPathComponent("switcher-\(name).png"))
        }
    }

    private func png(_ view: some View) throws -> Data {
        let host = NSHostingView(rootView: view)
        let window = TestWindow(
            contentRect: NSRect(origin: .zero, size: host.fittingSize), styleMask: [.borderless],
            backing: .buffered, defer: false)
        window.contentView = host
        host.frame = NSRect(origin: .zero, size: host.fittingSize)
        host.layoutSubtreeIfNeeded()
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        return try #require(rep.representation(using: .png, properties: [:]))
    }
}
