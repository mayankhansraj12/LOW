import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

@MainActor
@Suite("The palette in the app")
struct PaletteWiringTests {
    let parsekit: ProjectID = "5c1e0a9f3b7d"
    let session: SessionID = "20261127-0915-k3f9aq"

    private func playing(_ name: String) async throws -> (FakeHost, AppModel) {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named(name), on: host)
        let app = AppModel(client: host, env: .testing())
        await app.start()
        return (host, app)
    }

    @Test("the catalog is the sidebar's lists, the selection and the slash commands")
    func catalog() async throws {
        let (_, app) = try await playing("chat_basic")
        var catalog = app.paletteCatalog()
        #expect(
            catalog.sessions.map(\.title) == [
                "What does this project do?", "Add a benchmark for many0",
            ])
        #expect(catalog.sessions.allSatisfy { $0.projectName == "parsekit" })
        #expect(catalog.projects.map(\.name) == ["parsekit", "notes"])
        #expect(catalog.current == nil)
        #expect(catalog.commands.contains { $0.name == "/compact" })
        // Auto is listed only when the host allows it.
        #expect(!catalog.choices(.mode).contains { $0.value == "auto" })
        #expect(catalog.choices(.theme).first { $0.isCurrent }?.value == "low-dark")
        await app.select(session)
        catalog = app.paletteCatalog()
        #expect(catalog.current == session)
        #expect(catalog.choices(.mode).first { $0.isCurrent }?.title == "Ask")
        #expect(catalog.choices(.effort).first { $0.isCurrent } != nil)
    }

    @Test("the shortcut opens and closes it; choosing a session selects it")
    func toggleAndSelect() async throws {
        let (_, app) = try await playing("chat_basic")
        var handedOff: [PaletteItem.Target] = []
        app.togglePalette { handedOff.append($0) }
        let palette = try #require(app.palette)
        app.togglePalette { handedOff.append($0) }
        #expect(app.palette == nil)
        app.openPalette { handedOff.append($0) }
        #expect(app.palette !== palette)
        app.palette?.query = "what does"
        app.palette?.choose()
        #expect(app.palette == nil)
        await eventually { app.selection == session }
        #expect(app.selection == session)
        #expect(handedOff.isEmpty)
    }

    @Test("actions and settings go to the window that opened it")
    func handOff() async throws {
        let (_, app) = try await playing("chat_basic")
        var handedOff: [PaletteItem.Target] = []
        app.openPalette { handedOff.append($0) }
        app.palette?.query = ">show or hide the sidebar"
        app.palette?.choose()
        app.openPalette { handedOff.append($0) }
        app.palette?.query = "wrap code"
        app.palette?.choose()
        await eventually { handedOff.count == 2 }
        #expect(
            handedOff == [
                .action("view.sidebar"), .setting(PaletteSetting("Appearance", "Wrap code")),
            ])
    }

    @Test(
        "a slash command runs in the session on screen; one that needs text waits in its composer")
    func commands() async throws {
        let (host, app) = try await playing("chat_basic")
        await app.select(session)
        let composer = try #require(app.sessions.model(for: session)?.composer)
        app.openPalette { _ in }
        app.palette?.query = "/pin"
        app.palette?.choose()
        await eventually { composer.draft == "/pin " }
        #expect(composer.draft == "/pin ")
        app.openPalette { _ in }
        app.palette?.query = "/compact"
        app.palette?.choose()
        await eventually { !host.params(of: "session.send").isEmpty }
        #expect(host.params(of: "session.send").first?["text"] == "/compact")
    }

    @Test("a mode chosen in the palette is set in the session on screen")
    func mode() async throws {
        let (host, app) = try await playing("chat_basic")
        await app.select(session)
        app.openPalette { _ in }
        app.palette?.query = "set mode"
        app.palette?.choose()
        #expect(app.palette?.step == .mode)
        app.palette?.query = "plan"
        app.palette?.choose()
        await eventually { !host.params(of: "session.op").isEmpty }
        #expect(
            host.params(of: "session.op").first?["op"] == [
                "type": "set_mode", "data": ["mode": "plan"],
            ])
    }

    @Test("the open palette follows the sidebar's states and titles, keeping its choices")
    func refresh() async throws {
        let (_, app) = try await playing("chat_basic")
        app.openPalette { _ in }
        let palette = try #require(app.palette)
        palette.catalog.options[.theme] = PaletteOption.themes(["low-dark", "sunset"])
        palette.query = "bench"
        #expect(palette.current?.status == .idle)
        app.apply([
            .app(.status(id: "20261126-1702-p8w2mz", status: .running)),
            .app(.titled(id: "20261126-1702-p8w2mz", title: "Bench many0")),
        ])
        app.refreshPalette()
        #expect(palette.current?.status == .running)
        #expect(palette.current?.title == "Bench many0")
        #expect(palette.catalog.choices(.theme).map(\.value) == ["low-dark", "sunset"])
    }
}
