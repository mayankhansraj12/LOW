import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The session keys and the composer's slash commands as the app carries them out: the
/// user's messages one by one (⌥↑, ⌥↓), the other session keys through the app, `/help`,
/// `/theme`, a note, `/quit`, `/tui`, and the status line while a compaction runs.
@MainActor
@Suite("Session keys and composer intents")
struct SessionKeysTests {
    let id: SessionID = "s1"

    private func cell(_ index: Int, _ kind: CellKind) -> Cell {
        Cell(index: index, version: 1, kind: kind, text: "\(kind) \(index)", item: ItemID(index))
    }

    /// A transcript of `total` cells holding those from `first` on, a user message at each
    /// even index.
    private func transcript(host: FakeHost = FakeHost(), first: Int = 0, total: Int = 6)
        -> TranscriptModel
    {
        let model = TranscriptModel(session: id, client: host, env: .testing())
        model.reset(
            SessionState(
                id: id, cwd: "/p", totalCells: total,
                cells: (first..<total).map { cell($0, $0 % 2 == 0 ? .user : .assistant) },
                status: Status(model: "local/m")))
        return model
    }

    @Test("⌥↑ goes from the end to the latest message of the user's, then the ones before")
    func previousAndNext() async {
        let model = transcript()
        #expect(model.follow.following)
        await model.previousUserMessage()
        #expect(model.cellRequest?.index == 4)
        #expect(!model.follow.following)
        // The view lays the message out; the next ⌥↑ counts from it.
        model.rowAppeared(4)
        model.rowAppeared(5)
        await model.previousUserMessage()
        #expect(model.cellRequest?.index == 2)
        model.rowAppeared(2)
        model.rowDisappeared(5)
        await model.previousUserMessage()
        #expect(model.cellRequest?.index == 0)
        // At the first there is no earlier one: nothing moves.
        model.rowAppeared(0)
        let serial = model.cellRequest?.serial
        await model.previousUserMessage()
        #expect(model.cellRequest?.serial == serial)

        // ⌥↓ goes back down, and past the last to the end, following again.
        model.nextUserMessage()
        #expect(model.cellRequest?.index == 2)
        model.nextUserMessage()
        #expect(model.cellRequest?.index == 4)
        let ends = model.endRequests
        model.nextUserMessage()
        #expect(model.follow.following)
        #expect(model.endRequests == ends + 1)
    }

    @Test("⌥↑ before the first message held fetches the earlier cells first")
    func previousFetchesEarlier() async throws {
        let host = FakeHost()
        host.reply(
            RPC.SessionCells.self,
            with: CellList(cells: [cell(0, .user), cell(1, .assistant), cell(2, .user)]))
        // Cells 3 to 5 are held: 4 is the user's.
        let model = transcript(host: host, first: 3)
        await model.previousUserMessage()
        #expect(model.cellRequest?.index == 4)
        model.rowAppeared(4)
        await model.previousUserMessage()
        #expect(host.params(of: "session.cells").count == 1)
        #expect(model.cellRequest?.index == 2)
    }

    @Test("⌥↑ while a page waits for the view puts it in, then goes to the message")
    func previousWithPageWaiting() async {
        let host = PagingHost(total: 1_000)
        let model = TranscriptModel(session: host.id, client: host.fake, env: .testing())
        model.reset(host.state())
        model.commitsThroughView = true
        // The first message held (805) is laid out: the runway's page waits for the view.
        model.rowAppeared(805)
        await model.settle()
        #expect(model.staged == 1 && model.firstIndex == 800)
        model.userScrolled(.up, distanceFromEnd: 5_000)
        await model.previousUserMessage()
        #expect(model.cellRequest?.index == 798)
        #expect(model.firstIndex == 600)
        #expect(host.pages.count == 1)
    }

    @Test("a session key reaches the app; without it the session does what it can")
    func sessionRequests() async throws {
        let session = SessionModel(id: id, client: FakeHost(), env: .testing())
        session.reset(
            SessionState(
                id: id, cwd: "/p", totalCells: 2, cells: [cell(0, .user), cell(1, .tool)],
                status: Status(model: "local/m")))
        let thinking = session.transcript.showThinking
        session.perform(.toggleReasoning)
        #expect(session.transcript.showThinking == !thinking)
        let tool = try #require(session.transcript.cells.last)
        let open = session.transcript.isOpen(tool)
        session.perform(.toggleLastTool)
        #expect(session.transcript.isOpen(tool) == !open)

        var asked: [SessionRequest] = []
        session.onSessionRequest = { asked.append($0) }
        session.perform(.copyReply)
        session.perform(.previousUserMessage)
        #expect(asked == [.copyReply, .previousUserMessage])
    }

    // MARK: The composer's intents

    private func app() async -> (ScriptedHost, AppModel) {
        let host = ScriptedHost(
            projects: [project("api", "api-server")], sessions: ["api": [session("s1", "One")]])
        host.fake.reply(RPC.ThemesList.self, with: ThemeList(names: ["low-dark", "low-light"]))
        let app = AppModel(client: host.fake, env: .testing())
        await app.start()
        await app.select(id)
        return (host, app)
    }

    @Test("/help opens the palette's command list; /theme its themes; a note is a toast")
    func helpThemeNote() async throws {
        let (_, app) = await app()
        var handed: [PaletteItem.Target] = []
        app.paletteHandOff = { handed.append($0) }
        app.composerIntent(.help, for: id)
        #expect(app.palette?.query == "/")
        app.closePalette()
        #expect(app.palette == nil)

        app.composerIntent(.pickTheme, for: id)
        #expect(app.palette?.step == .theme)
        app.closePalette()

        app.composerIntent(.note("unknown command /frob (type /help)"), for: id)
        #expect(app.toasts.last?.title == "unknown command /frob (type /help)")
        #expect(handed.isEmpty)
    }

    @Test("/settings and /config open Settings on a section or a search; /models the manager")
    func settingsAndModels() async throws {
        let (_, app) = await app()
        var handed: [PaletteItem.Target] = []
        app.paletteHandOff = { handed.append($0) }
        let composer = try #require(app.sessions.model(for: id)).composer

        composer.openLink(SendResult(action: .settings, arg: "prov"))
        #expect(app.settings.section == .providers)
        #expect(handed.last == .action("settings.providers"))
        composer.openLink(SendResult(action: .settings, arg: "keys"))
        #expect(handed.last == .action("settings.keybindings"))
        // No words: the section last shown.
        composer.openLink(SendResult(action: .settings))
        #expect(handed.last == .action("settings.keybindings"))
        // Words that name no section: Settings searching for them.
        composer.openLink(SendResult(action: .settings, arg: "cache"))
        #expect(app.settings.query == "cache")
        #expect(handed.count == 4)
        // The skills are in Context.
        composer.openLink(SendResult(action: .skills))
        #expect(handed.last == .action("settings.context"))

        composer.openLink(SendResult(action: .models, arg: "discover"))
        #expect(app.route == .models)
        #expect(app.models.tab == .discover)
        app.back()
        composer.openLink(SendResult(action: .settings, arg: "models"))
        #expect(app.route == .models)
        #expect(handed.count == 5)

        // A window that has not handed its way of opening Settings yet says where it is.
        app.paletteHandOff = nil
        app.back()
        composer.openLink(SendResult(action: .settings, arg: "mcp"))
        #expect(app.settings.section == .mcp)
        #expect(app.toasts.last?.title == AppModel.settingsInTheApp)
    }

    @Test("/tui switches to the terminal view and back; /quit closes the session's view")
    func switchAndQuit() async throws {
        let (_, app) = await app()
        let model = try #require(app.sessions.model(for: id))
        app.composerIntent(.switchView, for: id)
        #expect(model.viewMode == .terminal)
        #expect(app.window.view(for: id) == .terminal)
        app.composerIntent(.switchView, for: id)
        #expect(model.viewMode == .rich)
        app.composerIntent(.quit, for: id)
        for _ in 0..<50 where app.selection != nil { await Task.yield() }
        #expect(app.selection == nil)
    }

    // MARK: Compaction

    @Test("while a compaction runs the status line says Compacting, whatever the phase")
    func compacting() {
        var status = Status(busy: true, phase: .writing, model: "local/m")
        #expect(ChatActivity.of(status, pending: []) == .writing(tokPerS: nil))
        status.compacting = true
        #expect(ChatActivity.of(status, pending: []) == .compacting)
        let line = ChatStatusLine.of(.compacting, elapsed: 8)
        #expect(line.text == "Compacting")
        #expect(line.glyph == .spinner)
        #expect(line.stops)
        #expect(ChatActivity.compacting.showsClock)
    }
}
