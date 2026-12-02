import Foundation
import LowClient
import LowProtocol
import Observation

/// What a notification is about (6.7).
public enum NoteKind: String, CaseIterable, Hashable, Sendable {
    case approval
    case question
    case finished
    case failed
    case modelReady
    case downloadFailed

    /// The note's title, as 6.7's table writes it.
    public var title: String {
        switch self {
        case .approval: "Approval needed"
        case .question: "LOW has a question"
        case .finished: "Finished"
        case .failed: "Session failed"
        case .modelReady: "Model ready"
        case .downloadFailed: "Download failed"
        }
    }

    /// The toast LOW shows instead while it is in front, by its level; nil for "Finished",
    /// which the sidebar's unread mark shows (6.7, "In the app").
    public var toastLevel: Level? {
        switch self {
        case .approval, .question: .warn
        case .failed, .downloadFailed: .error
        case .modelReady: .info
        case .finished: nil
        }
    }
}

/// A note LOW shows as a toast instead, because it is in front (6.7 rule 2).
public struct InAppNote: Hashable, Sendable {
    public var kind: NoteKind
    public var note: UserNote
    public var level: Level

    public init(kind: NoteKind, note: UserNote, level: Level) {
        self.kind = kind
        self.note = note
        self.level = level
    }
}

/// A session as a note names it: "Fix flaky parser test (api-server)".
public struct NoteSubject: Hashable, Sendable {
    public var title: String
    public var project: String?

    public init(title: String, project: String? = nil) {
        self.title = title
        self.project = project
    }

    public var text: String {
        let title = title.isEmpty ? "New session" : title
        return project.map { "\(title) (\($0))" } ?? title
    }
}

/// When to notify (ui-spec 6.7): a session not on screen finished, failed, needs approval
/// or asked, or a download finished or failed. Each change of state makes at most one note
/// (a status repeated with new words is not a change), never one for the session on screen
/// in the focused window; a later note about the same session replaces the earlier, and
/// viewing the session takes it back. With "Only when LOW is in the background" on, LOW in
/// front shows a toast (`onToast`) instead. The `[app.notify]` settings switch each kind
/// off. The Dock badge counts the sessions that need the user.
///
/// The app tells it what is on screen (`show`) and how to name a session (`subject`);
/// `AppModel.connectNotifications()` does both. It hears clicks and LOW's coming to the
/// front from the system notifier (`NotifierControl`).
@MainActor @Observable public final class NotificationPolicy: AppPart {
    /// The notify settings; `loadPrefs()` reads them from config.toml.
    public var prefs = NotifyPrefs() {
        didSet { control?.playsSound = prefs.sound }
    }
    /// The session on screen in LOW's window.
    public private(set) var onScreen: SessionID?
    /// LOW is the front application.
    public private(set) var isFrontmost = true
    /// The sessions that need the user, whose number the Dock badge shows.
    public private(set) var waiting: Set<SessionID> = []
    /// The system refused to show LOW's notifications: Settings › General says so (6.7
    /// rule 6).
    public private(set) var turnedOff = false

    /// Names a session for its note: its title and project, from the app's lists.
    @ObservationIgnored public var subject: (@MainActor (SessionID) -> NoteSubject?)?
    /// The user clicked a note: bring the session on screen. A click that came before this
    /// was set (LOW was started by it) is handed over when it is.
    @ObservationIgnored public var onOpen: (@MainActor (SessionID) -> Void)? {
        didSet {
            guard let onOpen, let clicked else { return }
            self.clicked = nil
            onOpen(clicked)
        }
    }
    /// Shows a toast in place of a note while LOW is in front.
    @ObservationIgnored public var onToast: (@MainActor (InAppNote) -> Void)?

    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment
    @ObservationIgnored private var control: NotifierControl?
    @ObservationIgnored private var clicked: SessionID?
    @ObservationIgnored private var statuses: [SessionID: SessionStatus] = [:]
    @ObservationIgnored private var titles: [SessionID: String] = [:]
    /// When each active session's turn started, for "Finished · 4 min".
    @ObservationIgnored private var since: [SessionID: Date] = [:]
    @ObservationIgnored private var jobs: [JobID: JobState] = [:]
    /// Notes posted and not taken back, by id.
    @ObservationIgnored private var shown: Set<String> = []
    @ObservationIgnored private var badge = 0

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
        if let control = env.notifier as? NotifierControl {
            self.control = control
            isFrontmost = control.isFrontmost
            control.playsSound = prefs.sound
            control.onOpen = { [weak self] id in self?.opened(id) }
            control.onFrontmost = { [weak self] front in self?.setFrontmost(front) }
            control.onPermission = { [weak self] allowed in self?.turnedOff = !allowed }
        }
    }

    /// A note about `session` was clicked.
    public func opened(_ session: SessionID) {
        if let onOpen {
            onOpen(session)
        } else {
            clicked = session
        }
    }

    /// The id of a session's note: the same for every note about it, so a later one
    /// replaces the earlier.
    public static func noteID(_ session: SessionID) -> String { "session-" + session.rawValue }

    /// The id of a download's note.
    public static func noteID(_ job: JobID) -> String { "job-" + job.description }

    // MARK: - What is on screen

    /// The session on screen changed (nil: none).
    public func show(_ session: SessionID?) {
        onScreen = session
        if isFrontmost, let session { withdraw(NotificationPolicy.noteID(session)) }
    }

    /// LOW came to the front or left it.
    public func setFrontmost(_ front: Bool) {
        isFrontmost = front
        if front, let onScreen { withdraw(NotificationPolicy.noteID(onScreen)) }
    }

    /// The session the user is looking at: on screen in the focused window.
    public var lookingAt: SessionID? { isFrontmost ? onScreen : nil }

    /// Read the notify settings from config.toml; on failure they stay as they are.
    public func loadPrefs() async {
        if let settings = try? await client.settings() { prefs = NotifyPrefs(settings) }
    }

    // MARK: - Host events

    public func apply(_ event: HostEvent) {
        switch event {
        case .app(.status(let id, let status, let detail, _)):
            changed(id, to: status, detail: detail)
        case .app(.titled(let id, let title)):
            titles[id] = title
        case .app(.sessionClosed(let id)):
            statuses[id] = nil
            since[id] = nil
            withdraw(NotificationPolicy.noteID(id))
            recount()
        case .job(let job):
            changed(job)
        case .disconnected:
            // The host is gone, and the sessions' states with it.
            statuses = [:]
            since = [:]
            recount()
        default:
            break
        }
    }

    /// The sessions as a listing has them (`sessions.list`), before any status event: the
    /// Dock badge counts those that wait from the start (6.7). Nothing is posted, and a
    /// status an event already said is kept.
    public func seed(_ rows: [(id: SessionID, status: SessionStatus, title: String)]) {
        for row in rows where statuses[row.id] == nil {
            statuses[row.id] = row.status
            if titles[row.id] == nil, !row.title.isEmpty { titles[row.id] = row.title }
        }
        recount()
    }

    // MARK: - Private

    private func changed(_ id: SessionID, to status: SessionStatus, detail: String?) {
        let previous = statuses[id]
        statuses[id] = status
        let wasActive = previous?.isActive ?? false
        let elapsed = since[id].map { env.clock.now().timeIntervalSince($0) }
        if status.isActive && !wasActive { since[id] = env.clock.now() }
        if !status.isActive { since[id] = nil }
        recount()
        guard previous != status else { return }
        let kind: NoteKind
        switch status {
        case .needsApproval: kind = .approval
        case .asked: kind = .question
        case .failed: kind = .failed
        case .finished: kind = .finished
        // A turn ended in a session the host counts as seen (attached), with LOW away.
        case .idle where previous == .running: kind = .finished
        default: return
        }
        let note = UserNote(
            id: NotificationPolicy.noteID(id), title: kind.title,
            body: body(kind, subject: name(id), detail: detail, elapsed: elapsed), session: id)
        deliver(note, kind)
    }

    private func changed(_ job: Job) {
        guard case .pull(let spec, let file) = job.spec else { return }
        let previous = jobs[job.id]
        jobs[job.id] = job.state
        guard previous != job.state else { return }
        let body: String
        let kind: NoteKind
        switch job.state {
        case .done:
            kind = .modelReady
            var name = spec
            var size = ""
            if case .pull(let pulled) = job.result {
                if let model = pulled.model {
                    name =
                        model.firstIndex(of: "/").map { String(model[model.index(after: $0)...]) }
                        ?? model
                }
                size = " (\(NotificationPolicy.size(pulled.bytes)))"
            }
            body = "\(name)\(size) is installed."
        case .failed:
            kind = .downloadFailed
            let what = file.map { "\(spec) (\($0))" } ?? spec
            let reason = job.message.map(NotificationPolicy.firstLine) ?? ""
            body = reason.isEmpty ? what : "\(what): \(reason)"
        default:
            return
        }
        deliver(
            UserNote(id: NotificationPolicy.noteID(job.id), title: kind.title, body: body), kind)
    }

    private func deliver(_ note: UserNote, _ kind: NoteKind) {
        guard wanted(kind) else { return }
        if let session = note.session, session == lookingAt { return }
        if isFrontmost && prefs.backgroundOnly {
            if let level = kind.toastLevel {
                onToast?(InAppNote(kind: kind, note: note, level: level))
            }
            return
        }
        env.notifier.post(note)
        shown.insert(note.id)
    }

    private func wanted(_ kind: NoteKind) -> Bool {
        switch kind {
        case .approval, .question: prefs.needsUser
        case .finished: prefs.finished
        case .failed: prefs.failed
        case .modelReady, .downloadFailed: prefs.downloads
        }
    }

    private func withdraw(_ id: String) {
        guard shown.remove(id) != nil else { return }
        control?.withdraw(id)
    }

    private func recount() {
        waiting = Set(statuses.filter { $0.value.needsUser }.keys)
        guard waiting.count != badge else { return }
        badge = waiting.count
        env.notifier.setBadge(badge)
    }

    private func name(_ id: SessionID) -> String {
        if let subject = subject?(id) { return subject.text }
        return NoteSubject(title: titles[id] ?? "").text
    }

    /// The note's text after its title (6.7): the session, then what happened.
    private func body(_ kind: NoteKind, subject: String, detail: String?, elapsed: TimeInterval?)
        -> String
    {
        let detail = detail.map(NotificationPolicy.firstLine).flatMap { $0.isEmpty ? nil : $0 }
        switch kind {
        case .approval, .failed:
            return detail.map { "\(subject): \($0)" } ?? subject
        case .question:
            return detail.map { "\(subject): \(String($0.prefix(80)))" } ?? subject
        case .finished:
            let parts = [subject, detail, elapsed.map(NotificationPolicy.duration)]
            return parts.compactMap { $0 }.joined(separator: " · ")
        case .modelReady, .downloadFailed:
            return subject
        }
    }

    static func firstLine(_ text: String) -> String {
        String(text.split(separator: "\n", omittingEmptySubsequences: false).first ?? "")
            .trimmingCharacters(in: .whitespaces)
    }

    /// How long a turn took, as the finished note says it: "42 s", "4 min".
    public static func duration(_ seconds: TimeInterval) -> String {
        let s = Int(seconds.rounded())
        return s < 60 ? "\(s) s" : "\(Int((Double(s) / 60).rounded())) min"
    }

    /// A size in bytes as 7.9 writes it: GB with one decimal from 1 GB, else whole MB, in
    /// units of 1,000 as downloads are measured.
    public static func size(_ bytes: Int) -> String {
        let n = max(bytes, 0)
        let mb = (n + 500_000) / 1_000_000
        if mb < 1000 { return "\(mb) MB" }
        let tenths = (n + 50_000_000) / 100_000_000
        return "\(tenths / 10).\(tenths % 10) GB"
    }
}
