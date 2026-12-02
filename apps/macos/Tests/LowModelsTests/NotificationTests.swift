import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// A notifier that records instead of posting, and can be clicked and sent to the back.
@MainActor final class FakeNotifier: Notifier, NotifierControl {
    private(set) var posted: [UserNote] = []
    private(set) var badges: [Int] = []
    private(set) var withdrawn: [String] = []
    var playsSound = false
    var isFrontmost = true
    var onOpen: (@MainActor (SessionID) -> Void)?
    var onFrontmost: (@MainActor (Bool) -> Void)?
    var onPermission: (@MainActor (Bool) -> Void)?

    func post(_ note: UserNote) { posted.append(note) }
    func setBadge(_ count: Int) { badges.append(count) }
    func withdraw(_ id: String) { withdrawn.append(id) }

    /// The user clicks the note about `session`.
    func click(_ session: SessionID) { onOpen?(session) }

    /// LOW comes to the front or leaves it.
    func setFront(_ front: Bool) {
        isFrontmost = front
        onFrontmost?(front)
    }
}

/// A clock the test moves.
final class StepClock: WallClock, @unchecked Sendable {
    private let lock = NSLock()
    private var date = Date(timeIntervalSince1970: 1_795_773_000)

    func now() -> Date { lock.withLock { date } }
    func advance(_ seconds: TimeInterval) { lock.withLock { date += seconds } }
}

@MainActor
private func environment(_ notifier: FakeNotifier, clock: StepClock = StepClock()) -> AppEnvironment
{
    AppEnvironment(
        notifier: notifier, clipboard: MemoryClipboard(), folders: FixedFolderPicker(),
        urls: RecordingURLOpener(), defaults: MemoryDefaults(), clock: clock, info: HostInfo())
}

/// Polls until `condition` holds, yielding to the tasks it waits for; at most 2 seconds,
/// scaled by `Slowdown`.
@MainActor
func eventually(_ condition: () -> Bool) async {
    let end = Date().addingTimeInterval(Slowdown.seconds(2))
    while !condition() && Date() < end {
        try? await Task.sleep(for: .milliseconds(5))
    }
}

@MainActor
@Suite("Notifications: when, what and how many")
struct NotificationPolicyTests {
    let subjects: [SessionID: NoteSubject] = [
        "s1": NoteSubject(title: "Fix flaky parser test", project: "api-server"),
        "s2": NoteSubject(title: "Upgrade dependencies", project: "api-server"),
        "s3": NoteSubject(title: "Draft the 0.4 changelog", project: "notes-site"),
    ]

    private func policy(front: Bool, clock: StepClock = StepClock()) -> (
        NotificationPolicy, FakeNotifier
    ) {
        let notifier = FakeNotifier()
        notifier.isFrontmost = front
        let policy = NotificationPolicy(
            client: FakeHost(), env: environment(notifier, clock: clock))
        let subjects = self.subjects
        policy.subject = { subjects[$0] }
        policy.show("s1")
        return (policy, notifier)
    }

    private func status(_ id: SessionID, _ status: SessionStatus, _ detail: String? = nil)
        -> HostEvent
    {
        .app(.status(id: id, status: status, detail: detail))
    }

    @Test("one note per change of state; the same state with new words makes none")
    func oncePerChange() {
        let (policy, notifier) = policy(front: false)
        policy.apply(status("s2", .running, "Writing"))
        #expect(notifier.posted.isEmpty)
        policy.apply(status("s2", .needsApproval, "edit tests/parser.rs"))
        policy.apply(status("s2", .needsApproval, "edit tests/lexer.rs"))
        #expect(
            notifier.posted == [
                UserNote(
                    id: "session-s2", title: "Approval needed",
                    body: "Upgrade dependencies (api-server): edit tests/parser.rs", session: "s2")
            ])
        // A new change: a new note, with the same id, so it replaces the first.
        policy.apply(status("s2", .running, "Running cargo test"))
        policy.apply(status("s2", .asked, String(repeating: "Which runner? ", count: 10)))
        #expect(notifier.posted.count == 2)
        #expect(notifier.posted[1].id == "session-s2")
        #expect(notifier.posted[1].title == "LOW has a question")
        #expect(
            notifier.posted[1].body == "Upgrade dependencies (api-server): "
                + String(repeating: "Which runner? ", count: 10).prefix(80))
        policy.apply(status("s3", .running))
        policy.apply(status("s3", .failed, "the server closed the connection\nat line 4"))
        #expect(notifier.posted.last?.title == "Session failed")
        #expect(
            notifier.posted.last?.body
                == "Draft the 0.4 changelog (notes-site): the server closed the connection")
        #expect(notifier.posted.count == 3)
    }

    @Test("never for the session on screen while LOW is in front")
    func notForTheSessionOnScreen() {
        let (policy, notifier) = policy(front: true)
        policy.prefs.backgroundOnly = false
        var toasts: [InAppNote] = []
        policy.onToast = { toasts.append($0) }
        policy.apply(status("s1", .running))
        policy.apply(status("s1", .needsApproval, "edit tests/parser.rs"))
        policy.apply(status("s1", .failed, "out of memory"))
        #expect(notifier.posted.isEmpty)
        #expect(toasts.isEmpty)
        // Another session is not on screen.
        policy.apply(status("s2", .needsApproval))
        #expect(notifier.posted.map(\.session) == ["s2"])
        // With LOW in the back, the session on screen is not being looked at.
        notifier.setFront(false)
        policy.apply(status("s1", .running))
        policy.apply(status("s1", .failed, "out of memory"))
        #expect(notifier.posted.map(\.session) == ["s2", "s1"])
        // Coming back changes no state, so nothing more is posted.
        notifier.setFront(true)
        policy.apply(status("s1", .failed, "out of memory"))
        #expect(notifier.posted.count == 2)
    }

    @Test("in front with 'Only when LOW is in the background': a toast instead, none when finished")
    func toastsInFront() {
        let (policy, notifier) = policy(front: true)
        var toasts: [InAppNote] = []
        policy.onToast = { toasts.append($0) }
        policy.apply(status("s2", .needsApproval, "edit a.rs"))
        policy.apply(status("s3", .running))
        policy.apply(status("s3", .finished, "2 files changed"))
        policy.apply(status("s3", .running))
        policy.apply(status("s3", .failed, "no model"))
        #expect(notifier.posted.isEmpty)
        #expect(toasts.map(\.kind) == [.approval, .failed])
        #expect(toasts.map(\.level) == [.warn, .error])
        #expect(toasts[0].note.body == "Upgrade dependencies (api-server): edit a.rs")
        // In the back, the system shows them.
        notifier.setFront(false)
        policy.apply(status("s3", .running))
        policy.apply(status("s3", .finished, "2 files changed"))
        #expect(notifier.posted.map(\.title) == ["Finished"])
        #expect(toasts.count == 2)
    }

    @Test("the notify settings switch each kind off")
    func settingsSwitchKindsOff() {
        let (policy, notifier) = policy(front: false)
        policy.prefs = NotifyPrefs(
            finished: false, needsUser: false, failed: false, downloads: false)
        for session: SessionID in ["s2", "s3"] {
            policy.apply(status(session, .running))
            policy.apply(status(session, .needsApproval))
            policy.apply(status(session, .asked))
            policy.apply(status(session, .running))
            policy.apply(status(session, .finished))
            policy.apply(status(session, .running))
            policy.apply(status(session, .failed))
        }
        #expect(notifier.posted.isEmpty)
        policy.prefs.failed = true
        policy.apply(status("s2", .running))
        policy.apply(status("s2", .failed))
        #expect(notifier.posted.map(\.title) == ["Session failed"])
        // The badge is not a notification: it still counts.
        policy.apply(status("s3", .asked))
        #expect(notifier.badges.last == 1)
    }

    @Test("finished: the host's words and the turn's length; also a turn ending while LOW is away")
    func finished() {
        let clock = StepClock()
        let (policy, notifier) = policy(front: false, clock: clock)
        policy.apply(status("s2", .running, "Thinking"))
        clock.advance(100)
        policy.apply(status("s2", .needsApproval, "edit Cargo.toml"))
        clock.advance(140)
        policy.apply(status("s2", .running, "Writing"))
        policy.apply(status("s2", .finished, "6 files changed"))
        #expect(
            notifier.posted.last?.body
                == "Upgrade dependencies (api-server) · 6 files changed · 4 min")
        // The session on screen is attached, so its turn ends as idle; LOW is in the back.
        policy.apply(status("s1", .running))
        clock.advance(42)
        policy.apply(status("s1", .idle))
        #expect(
            notifier.posted.last
                == UserNote(
                    id: "session-s1", title: "Finished",
                    body: "Fix flaky parser test (api-server) · 42 s",
                    session: "s1"))
        let count = notifier.posted.count
        // Opening a session, and seeing a finished one, end in idle too: no note.
        policy.apply(status("s3", .starting, "Opening"))
        policy.apply(status("s3", .idle))
        policy.apply(status("s2", .idle))
        #expect(notifier.posted.count == count)
        #expect(NotificationPolicy.duration(59.4) == "59 s")
        #expect(NotificationPolicy.duration(90) == "2 min")
    }

    @Test("viewing a session takes its note back")
    func viewingWithdraws() {
        let (policy, notifier) = policy(front: false)
        policy.apply(status("s2", .needsApproval))
        policy.apply(status("s3", .asked))
        // Selected while LOW is in the back: not viewed yet.
        policy.show("s2")
        #expect(notifier.withdrawn.isEmpty)
        notifier.setFront(true)
        #expect(notifier.withdrawn == ["session-s2"])
        policy.show("s3")
        policy.show("s2")
        policy.show("s3")
        #expect(notifier.withdrawn == ["session-s2", "session-s3"])
        // A closed session's note goes too.
        notifier.setFront(false)
        policy.apply(status("s1", .running))
        policy.apply(status("s1", .needsApproval))
        policy.apply(.app(.sessionClosed(id: "s1")))
        #expect(notifier.withdrawn.last == "session-s1")
    }

    @Test("the Dock badge counts the sessions that need the user, set only when it changes")
    func badge() {
        let (policy, notifier) = policy(front: true)
        policy.apply(status("s2", .needsApproval))
        policy.apply(status("s2", .needsApproval, "another request"))
        policy.apply(status("s3", .asked))
        policy.apply(status("s1", .needsApproval))
        policy.apply(status("s2", .running))
        policy.apply(.app(.sessionClosed(id: "s3")))
        policy.apply(.disconnected(reason: "exited", stderrTail: []))
        #expect(notifier.badges == [1, 2, 3, 2, 1, 0])
        #expect(policy.waiting.isEmpty)
    }

    @Test("the Dock badge starts from the listing; a seeded state posts nothing")
    func badgeFromListing() {
        let (policy, notifier) = policy(front: false)
        policy.seed([("s1", .needsApproval, "One"), ("s2", .idle, "Two"), ("s3", .asked, "")])
        #expect(notifier.badges == [2])
        #expect(notifier.posted.isEmpty)
        // An event's state is newer than a later listing's.
        policy.apply(status("s1", .running))
        policy.seed([("s1", .needsApproval, "One")])
        #expect(notifier.badges == [2, 1])
    }

    @Test("downloads: ready and failed, once each; cancelled and key checks make none")
    func downloads() throws {
        let (policy, notifier) = policy(front: false)
        let events = try Fixture.named("jobs_pull").events()
        for event in events { policy.apply(event) }
        // The same final states again change nothing.
        for case .job(let job) in events where job.state.isFinished { policy.apply(.job(job)) }
        #expect(
            notifier.posted == [
                UserNote(
                    id: "job-1", title: "Model ready",
                    body: "granite-4.2-3b (2.0 GB) is installed."),
                UserNote(
                    id: "job-5", title: "Download failed",
                    body:
                        "qwen3.5-4b: no model repo `ggml-org/Qwen3.5-4B-GGUF` with revision `main`"),
            ])
        #expect(NotificationPolicy.size(3_400_000_000) == "3.4 GB")
        #expect(NotificationPolicy.size(412_000_000) == "412 MB")
        #expect(NotificationPolicy.size(999_600_000) == "1.0 GB")
    }

    @Test("a note about a session nobody named still says something")
    func unnamed() {
        let notifier = FakeNotifier()
        notifier.isFrontmost = false
        let policy = NotificationPolicy(client: FakeHost(), env: environment(notifier))
        policy.apply(status("x", .needsApproval))
        policy.apply(.app(.titled(id: "y", title: "Bench many0")))
        policy.apply(status("y", .asked))
        #expect(notifier.posted.map(\.body) == ["New session", "Bench many0"])
    }

    @Test("a click that started LOW waits for the app; a refusal is remembered for Settings")
    func earlyClickAndRefusal() {
        let notifier = FakeNotifier()
        let policy = NotificationPolicy(client: FakeHost(), env: environment(notifier))
        notifier.click("s2")
        var opened: [SessionID] = []
        policy.onOpen = { opened.append($0) }
        notifier.click("s3")
        #expect(opened == ["s2", "s3"])
        #expect(!policy.turnedOff)
        notifier.onPermission?(false)
        #expect(policy.turnedOff)
    }

    @Test("the notify settings come from config.toml, with the sound for the notifier")
    func prefsFromSettings() async throws {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("settings"), on: host)
        let notifier = FakeNotifier()
        let policy = NotificationPolicy(client: host, env: environment(notifier))
        await policy.loadPrefs()
        #expect(policy.prefs == NotifyPrefs())
        let custom = Settings(
            file: "config.toml", exists: true,
            config: [
                "app": ["notify": ["finished": false, "sound": true, "background_only": false]]
            ])
        policy.prefs = NotifyPrefs(custom)
        #expect(policy.prefs == NotifyPrefs(finished: false, backgroundOnly: false, sound: true))
        #expect(notifier.playsSound)
        // Without a host the settings stay as they are.
        let alone = NotificationPolicy(client: FakeHost(), env: environment(FakeNotifier()))
        alone.prefs.sound = true
        await alone.loadPrefs()
        #expect(alone.prefs.sound)
    }
}

@MainActor
@Suite("Notifications in the app")
struct NotificationWiringTests {
    private func playing(_ name: String, front: Bool) throws -> (FakeHost, AppModel, FakeNotifier) {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named(name), on: host)
        let notifier = FakeNotifier()
        notifier.isFrontmost = front
        let app = AppModel(client: host, env: environment(notifier))
        app.connectNotifications()
        return (host, app, notifier)
    }

    @Test("a background session failing is named by the sidebar's title and project")
    func sidebarFailure() async throws {
        let (host, app, notifier) = try playing("sidebar", front: false)
        await app.start()
        await host.settle()
        #expect(
            notifier.posted == [
                UserNote(
                    id: "session-20261126-1702-p8w2mz", title: "Session failed",
                    body: "Add a benchmark for many0 (parsekit): the server closed the connection",
                    session: "20261126-1702-p8w2mz")
            ])
    }

    @Test("the selection is what is on screen, and the order of use")
    func selection() async throws {
        let (host, app, notifier) = try playing("chat_basic", front: true)
        await app.start()
        await app.select("20261127-0915-k3f9aq")
        await eventually { app.notifications.onScreen == "20261127-0915-k3f9aq" }
        #expect(app.notifications.onScreen == "20261127-0915-k3f9aq")
        #expect(SessionHistory.load(app.env.defaults) == ["20261127-0915-k3f9aq"])
        await host.settle()
        #expect(notifier.posted.isEmpty, "nothing for the session on screen")
        await app.select(nil)
        await eventually { app.notifications.onScreen == nil }
        #expect(app.notifications.onScreen == nil)
    }

    @Test("a click on a note selects its session")
    func click() async throws {
        let (_, app, notifier) = try playing("chat_basic", front: false)
        await app.start()
        notifier.click("20261127-0915-k3f9aq")
        await eventually { app.selection == "20261127-0915-k3f9aq" }
        #expect(app.selection == "20261127-0915-k3f9aq")
        await eventually {
            app.sessions.model(for: "20261127-0915-k3f9aq")?.attachState == .attached
        }
        #expect(app.sessions.model(for: "20261127-0915-k3f9aq")?.attachState == .attached)
    }

    @Test("in front, a toast stands in for the note")
    func toast() async throws {
        let (_, app, notifier) = try playing("chat_basic", front: true)
        await app.start()
        app.apply([
            .app(.status(id: "20261126-1702-p8w2mz", status: .needsApproval, detail: "edit a.rs"))
        ])
        #expect(notifier.posted.isEmpty)
        #expect(
            app.toasts.last?.text
                == "Approval needed · Add a benchmark for many0 (parsekit): edit a.rs")
        #expect(app.toasts.last?.level == .warn)
    }
}
