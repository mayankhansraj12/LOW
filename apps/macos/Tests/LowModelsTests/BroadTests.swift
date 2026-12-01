import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// A very broad folder (docs/trust.md): no chat works in the home folder without asking.
/// New session with the home folder as the last project goes to a scratch folder; the
/// project named asks "This is your home folder.", and "Work here" goes to the host
/// (`projects.update {work_here}`) before the session opens and is not asked again.
@MainActor
@Suite("Very broad folders")
struct BroadTests {
    let home: ProjectID = "home"
    let api: ProjectID = "api"

    /// The home folder is the most recently used project, as a terminal run left it.
    private func playing(canAsk: Bool = true) async -> (ScriptedHost, AppModel) {
        var me = project(home, "demo", opened: 0)
        me.path = "/Users/demo"
        me.broad = .home
        let host = ScriptedHost(projects: [me, project(api, "api-server", opened: 60)])
        scripted(host, home: me)
        let env = AppEnvironment.testing(now: Date(timeIntervalSince1970: TimeInterval(shellNow)))
        let app = AppModel(client: host.fake, env: env)
        app.broad.canAsk = canAsk
        await app.start()
        return (host, app)
    }

    /// `projects.scratch` makes "scratch-1", ...; `projects.update {work_here}` clears
    /// `broad`; `projects.add` of `/Users/demo` gives the home folder back, broad.
    private func scripted(_ host: ScriptedHost, home me: Project) {
        host.fake.replyHarness()
        host.fake.on(RPC.ProjectsUpdate.self) { u in
            var p = me
            if u.workHere == true { p.broad = nil }
            return p
        }
        host.fake.on(RPC.ProjectsAdd.self) { p in
            var project = me
            project.path = p.path
            return project
        }
    }

    private func waitForQuestion(_ app: AppModel) async {
        for _ in 0..<1000 where app.broad.asking == nil {
            await Task.yield()
        }
    }

    private func openedIn(_ host: ScriptedHost) -> [String?] {
        host.fake.params(of: "session.open").map { $0["new"]?["project"]?.stringValue }
    }

    @Test("New session with the home folder as the last project starts in a scratch folder")
    func implicitGoesToScratch() async {
        let (host, app) = await playing()
        await app.newSession()
        #expect(app.broad.asking == nil, "nothing asked")
        #expect(host.fake.params(of: "projects.scratch").count == 1)
        #expect(openedIn(host) == ["scratch-1"])
        // A project that is not broad is used as before.
        await app.newSession(in: api)
        #expect(openedIn(host).last == "api")
    }

    @Test("the home folder named asks; Work here goes to the host first and is remembered")
    func workHere() async throws {
        let (host, app) = await playing()
        let opening = Task { await app.newSession(in: home) }
        await waitForQuestion(app)
        #expect(app.broad.asking?.kind == .home)
        #expect(BroadModel.title(.home) == "This is your home folder.")
        #expect(!host.methods().contains("session.open"), "held")
        app.broad.choose(.workHere)
        #expect(app.broad.asking == nil, "the dialog closes at once")
        _ = await opening.value
        #expect(host.fake.params(of: "projects.update") == [["id": "home", "work_here": true]])
        let methods = host.methods()
        let update = try #require(methods.firstIndex(of: "projects.update"))
        let open = try #require(methods.firstIndex(of: "session.open"))
        #expect(update < open)
        #expect(openedIn(host) == ["home"])
        // Remembered: not asked again, whatever the sidebar's list still says.
        #expect(await app.broad.ask(app.sidebar.project(home)) == nil)
    }

    @Test("Use a scratch folder and Cancel open nothing in the home folder")
    func scratchAndCancel() async {
        let (host, app) = await playing()
        let first = Task { await app.newSession(in: home) }
        await waitForQuestion(app)
        app.broad.choose(.scratch)
        _ = await first.value
        #expect(openedIn(host) == ["scratch-1"])
        #expect(host.fake.params(of: "projects.update").isEmpty)

        let second = Task { await app.newSession(in: home) }
        await waitForQuestion(app)
        #expect(app.broad.asking != nil, "asked again: nothing was remembered")
        app.broad.choose(.cancel)
        #expect(await second.value == nil)
        #expect(openedIn(host) == ["scratch-1"])
        #expect(app.sidebar.project(home) != nil, "the project is kept")
    }

    @Test("adding the home folder asks; Cancel takes the new project away again")
    func addingAsks() async {
        var me = project("home", "demo")
        me.path = "/Users/demo"
        me.broad = .home
        let host = ScriptedHost(projects: [project(api, "api-server")])
        scripted(host, home: me)
        let env = AppEnvironment.testing(now: Date(timeIntervalSince1970: TimeInterval(shellNow)))
        let app = AppModel(client: host.fake, env: env)
        app.broad.canAsk = true
        await app.start()
        let adding = Task { await app.addProject(path: "/Users/demo", thenStartSession: true) }
        await waitForQuestion(app)
        #expect(app.broad.asking?.project.id == "home")
        app.broad.choose(.cancel)
        await adding.value
        #expect(host.fake.params(of: "projects.remove").map { $0["id"] } == ["home"])
        #expect(!host.methods().contains("session.open"))
    }

    @Test("with no window to ask in, a scratch folder")
    func noWindow() async {
        let (host, app) = await playing(canAsk: false)
        await app.newSession(in: home)
        #expect(openedIn(host) == ["scratch-1"])
    }

    @Test("the words are low_view's (words.json)")
    func words() throws {
        let url = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("tests/fixtures/ui/words.json")
        let json = try JSONSerialization.jsonObject(with: Data(contentsOf: url))
        let words = try #require((json as? [String: Any])?["words"] as? [String: String])
        #expect(words["BROAD_HOME"] == BroadModel.homeTitle)
        #expect(words["BROAD_WIDE"] == BroadModel.wideTitle)
        #expect(words["BROAD_DETAIL"] == BroadModel.detail)
        #expect(words["USE_SCRATCH"] == BroadModel.useScratch)
        #expect(words["WORK_HERE"] == BroadModel.workHere)
        #expect(words["CANCEL"] == BroadModel.cancel)
        #expect(words["CHOOSE_FOLDER"] == BroadModel.chooseFolder)
        #expect(words["WORKING_IN"] == BroadModel.workingIn("{path}"))
    }
}
