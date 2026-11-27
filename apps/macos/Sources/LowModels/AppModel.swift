import Foundation
import LowClient
import LowProtocol
import Observation

/// Whether the app has a host to talk to.
public enum HostState: Equatable, Sendable {
    case connecting
    case connected
    /// `stderrTail`: the host's last lines of output, for the banner.
    case disconnected(reason: String, stderrTail: [String])
}

/// A short message at the bottom of the window.
public struct Toast: Identifiable, Hashable, Sendable {
    public let id: Int
    public var level: Level
    public var text: String
}

/// The whole app: projects and their sessions, the selection, the attached sessions and
/// the app-level parts. One per window.
@MainActor @Observable public final class AppModel {
    public var route: Route = .workspace
    public private(set) var projects: [Project] = []
    public private(set) var sessionsByProject: [ProjectID: [SessionRow]] = [:]
    public private(set) var selection: SessionID?
    public let sessions: SessionStore
    public let sidebar: SidebarModel
    public let jobs: JobsModel
    public let models: ModelsModel
    public let onboarding: OnboardingModel
    public let settings: SettingsModel
    public let notifications: NotificationPolicy
    public var palette: PaletteModel?
    public private(set) var toasts: [Toast] = []
    public private(set) var host: HostState = .connecting

    @ObservationIgnored public let client: any LowClient
    @ObservationIgnored public let env: AppEnvironment
    /// Event batches applied so far (one per main-actor hop); the self-test counts them.
    @ObservationIgnored public private(set) var batchesApplied = 0
    @ObservationIgnored public private(set) var eventsApplied = 0
    @ObservationIgnored private var started = false
    @ObservationIgnored private var nextToast = 1

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
        sessions = SessionStore(client: client, env: env)
        sidebar = SidebarModel(client: client, env: env)
        jobs = JobsModel(client: client, env: env)
        models = ModelsModel(client: client, env: env)
        onboarding = OnboardingModel(client: client, env: env)
        settings = SettingsModel(client: client, env: env)
        notifications = NotificationPolicy(client: client, env: env)
    }

    /// Every app-level part, in the order events reach them.
    public var parts: [any AppPart] {
        [sessions, sidebar, jobs, models, onboarding, settings, notifications]
    }

    /// The client's version, sent in `hello`.
    public static var clientVersion: String {
        Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.1.0"
    }

    /// Start event delivery, say hello, and list projects and sessions. Call once.
    public func start() async {
        guard !started else { return }
        started = true
        client.start { [weak self] events in self?.apply(events) }
        await connect()
    }

    private func connect() async {
        do {
            let info = ClientInfo(name: "LOW.app", version: Self.clientVersion)
            let hello = try await client.hello(client: info)
            env.info.update(hello)
            host = .connected
            if !hello.hasConfig { route = .onboarding }
            await refreshProjects()
        } catch {
            host = .disconnected(reason: "\(error)", stderrTail: [])
        }
    }

    public func refreshProjects() async {
        do {
            projects = try await client.projects()
            for project in projects { await refreshSessions(project.id) }
        } catch {
            toast("\(error)", level: .error)
        }
    }

    public func refreshSessions(_ project: ProjectID) async {
        do {
            sessionsByProject[project] = try await client.sessions(in: project)
        } catch {
            toast("\(error)", level: .error)
        }
    }

    /// The project a listed session belongs to.
    public func project(of session: SessionID) -> ProjectID? {
        sessionsByProject.first { $0.value.contains { $0.id == session } }?.key
    }

    /// Select a session: open it if needed, attach, mark it seen. `nil` clears the selection.
    public func select(_ id: SessionID?) async {
        let previous = selection
        selection = id
        if let id, let project = project(of: id) {
            do {
                _ = try await sessions.show(id, project: project)
                try? await client.seen(id)
            } catch {
                toast("\(error)", level: .error)
            }
        }
        if let previous, previous != id {
            await sessions.leave(previous)
        }
    }

    public func toast(_ text: String, level: Level = .info) {
        toasts.append(Toast(id: nextToast, level: level, text: text))
        nextToast += 1
    }

    public func dismissToast(_ id: Toast.ID) {
        toasts.removeAll { $0.id == id }
    }

    /// Apply one batch of host events (what `LowClient.start` delivers).
    public func apply(_ events: [HostEvent]) {
        batchesApplied += 1
        for event in events {
            eventsApplied += 1
            switch event {
            case .app(let e):
                apply(e)
            case .disconnected(let reason, let tail):
                host = .disconnected(reason: reason, stderrTail: tail)
            case .reconnected:
                host = .connecting
                Task {
                    await connect()
                    if let selection { await select(selection) }
                }
            case .session, .term, .job:
                break
            }
            for part in parts { part.apply(event) }
        }
    }

    private func apply(_ event: AppEvent) {
        switch event {
        case .status(let id, let status, let detail):
            updateRow(id) {
                $0.status = status
                $0.detail = detail
            }
        case .titled(let id, let title):
            updateRow(id) { $0.title = title }
            sessions.model(for: id)?.title = title
        case .sessionsChanged(let project):
            Task { await refreshSessions(project) }
        case .projectsChanged:
            Task { await refreshProjects() }
        case .notice(let level, let text):
            toast(text, level: level)
        case .openFailed(_, let error):
            toast(error, level: .error)
        case .sessionOpened, .sessionClosed, .unknown:
            break
        }
    }

    private func updateRow(_ id: SessionID, _ change: (inout SessionRow) -> Void) {
        for (project, rows) in sessionsByProject {
            guard let i = rows.firstIndex(where: { $0.id == id }) else { continue }
            change(&sessionsByProject[project]![i])
        }
    }
}
